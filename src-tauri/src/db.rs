// SQLite 连接管理：单例连接由 Tauri State 管理，通过 Mutex 保护并发访问

use rusqlite::{Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// 编译期嵌入所有迁移文件：按文件名升序排列，运行时依次执行。
///
/// 由于 Tauri 应用打包后源码目录不一定存在，这里通过 `include_str!` 把
/// `migrations/` 目录下所有 .sql 文件嵌入二进制，等价于"遍历目录"。
/// 新增迁移时只需在此数组末尾追加一项，并保持文件名升序。
///
/// 元组含义：(version, sql)，其中 version = 文件名去除 .sql 后缀。
/// 可见性 pub(crate)：commands/tests.rs 的防漏测试校验"目录文件全部注册"。
pub(crate) const MIGRATIONS: &[(&str, &str)] = &[
    ("001_init", include_str!("../migrations/001_init.sql")),
    (
        "002_seed_medicines",
        include_str!("../migrations/002_seed_medicines.sql"),
    ),
    (
        "003_patients",
        include_str!("../migrations/003_patients.sql"),
    ),
    (
        "004_supplement_herbs",
        include_str!("../migrations/004_supplement_herbs.sql"),
    ),
    (
        "005_redesign_prices",
        include_str!("../migrations/005_redesign_prices.sql"),
    ),
    (
        "006_fix_price_unit",
        include_str!("../migrations/006_fix_price_unit.sql"),
    ),
    (
        "007_expand_herbs",
        include_str!("../migrations/007_expand_herbs.sql"),
    ),
    (
        "008_batch_expiry",
        include_str!("../migrations/008_batch_expiry.sql"),
    ),
    (
        "009_prescription_item_batches",
        include_str!("../migrations/009_prescription_item_batches.sql"),
    ),
    (
        "010_add_indexes",
        include_str!("../migrations/010_add_indexes.sql"),
    ),
    (
        "011_cleanup_indexes",
        include_str!("../migrations/011_cleanup_indexes.sql"),
    ),
    (
        "012_prescription_patient_id",
        include_str!("../migrations/012_prescription_patient_id.sql"),
    ),
    (
        "013_expand_herbs_clinical",
        include_str!("../migrations/013_expand_herbs_clinical.sql"),
    ),
    (
        "014_prescription_dosage",
        include_str!("../migrations/014_prescription_dosage.sql"),
    ),
    (
        "015_settings_my_templates",
        include_str!("../migrations/015_settings_my_templates.sql"),
    ),
    (
        "016_payments",
        include_str!("../migrations/016_payments.sql"),
    ),
    (
        "017_payment_void_followup",
        include_str!("../migrations/017_payment_void_followup.sql"),
    ),
    (
        "018_money_to_cents",
        include_str!("../migrations/018_money_to_cents.sql"),
    ),
    (
        "019_safety_audit",
        include_str!("../migrations/019_safety_audit.sql"),
    ),
    (
        "020_daily_settlements",
        include_str!("../migrations/020_daily_settlements.sql"),
    ),
];

/// 迁移文件首行标记：需要在该迁移执行前后于**事务外**临时关闭外键。
///
/// SQLite 的 `PRAGMA foreign_keys` 在事务内无效，而「重建表」迁移必须
/// `DROP TABLE` 旧表——开着外键时会触发级联删除（如 inventory 的批次回扣表）。
const FK_OFF_MARKER: &str = "-- @foreign_keys=off";

/// 统一的连接级 PRAGMA 调优配置（new/reopen 共用，避免两处配置漂移）
///
/// - foreign_keys：启用外键约束
/// - WAL：写入不阻塞读，显著提升并发性能
/// - synchronous=NORMAL：配合 WAL，兼顾安全与性能（断电仍可能丢最后一个事务）
/// - busy_timeout=5000ms：锁争用时等待 5 秒而非立即报错
/// - cache_size=-8000：8MB 页缓存
/// - temp_store=MEMORY：临时表/排序走内存，加速 GROUP BY / ORDER BY
/// - mmap_size=128MB：内存映射读取，减少系统调用，加速只读查询
const CONNECTION_PRAGMAS: &str = "PRAGMA foreign_keys = ON;\
     PRAGMA journal_mode = WAL;\
     PRAGMA synchronous = NORMAL;\
     PRAGMA busy_timeout = 5000;\
     PRAGMA cache_size = -8000;\
     PRAGMA temp_store = MEMORY;\
     PRAGMA mmap_size = 134217728;";

/// 数据库状态：持有单个 SQLite 连接，通过 Mutex 序列化访问
pub struct DbState {
    conn: Mutex<Connection>,
    /// 数据库文件路径（`:memory:` 表示内存库，迁移前不做文件备份）
    path: std::path::PathBuf,
}

/// 打开连接并应用统一 PRAGMA（新建 / 重开 / 还原后重开共用，避免配置漂移）
fn open_connection(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| format!("打开数据库失败: {e}"))?;
    conn.execute_batch(CONNECTION_PRAGMAS)
        .map_err(|e| format!("设置数据库 PRAGMA 失败: {e}"))?;
    Ok(conn)
}

impl DbState {
    /// 打开（或创建）指定路径的数据库文件，并启用外键约束。
    ///
    /// 传入 `Path::new(":memory:")` 可创建内存数据库（用于单元测试）。
    pub fn new(path: &Path) -> Result<Self, String> {
        let conn = open_connection(path)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    /// 执行所有尚未应用的迁移文件。
    ///
    /// 实现策略：
    /// 1. 创建 `schema_migrations` 表（若不存在）记录已应用的迁移版本
    /// 2. 遍历编译期嵌入的 `MIGRATIONS` 数组（按文件名升序）
    /// 3. 对每个文件，若 `schema_migrations` 中已存在该 version 则跳过
    /// 4. 文件库在执行前自动生成 `pre_migration_<version>_<时间戳>.db` 备份
    /// 5. 文件首行标记 `-- @foreign_keys=off` 时，事务外关闭外键；提交前用
    ///    `pragma_foreign_key_check` 校验，有孤立引用则回滚，随后恢复外键
    /// 6. 迁移 SQL 与 `schema_migrations` 记录在同一事务内提交，保证原子性
    ///
    /// 该方法幂等：多次调用不会重复执行已应用的迁移。
    pub fn run_migrations(&self) -> Result<(), String> {
        let conn = self.lock()?;
        // 创建迁移追踪表（version = 文件名去除 .sql 后缀）
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version TEXT PRIMARY KEY,
                applied_at TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("创建 schema_migrations 表失败: {e}"))?;

        for (version, sql) in MIGRATIONS {
            // 检查是否已应用
            let already: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM schema_migrations WHERE version = ?1",
                    rusqlite::params![version],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("查询迁移状态失败: {e}"))?;
            if already.is_some() {
                continue;
            }

            self.backup_before_migration(&conn, version)?;

            // 重建表迁移需要临时关闭外键，否则 DROP TABLE 会级联删除子表数据
            let fk_off = sql.lines().any(|line| line.trim() == FK_OFF_MARKER);
            if fk_off {
                conn.execute_batch("PRAGMA foreign_keys = OFF;")
                    .map_err(|e| format!("关闭外键失败（{version}）: {e}"))?;
            }

            let applied = Self::apply_migration(&conn, version, sql);

            if fk_off {
                conn.execute_batch("PRAGMA foreign_keys = ON;")
                    .map_err(|e| format!("恢复外键失败（{version}）: {e}"))?;
            }
            applied?;
        }
        Ok(())
    }

    /// 迁移前备份（仅文件库）：`pre_migration_<version>_<时间戳>.db`
    ///
    /// 用 `VACUUM INTO` 生成一致性快照（包含已提交的 WAL 内容），无需停写。
    /// 备份失败则中止迁移；迁移失败时该文件保留，作为回滚来源。
    fn backup_before_migration(&self, conn: &Connection, version: &str) -> Result<(), String> {
        if self.path.as_os_str() == ":memory:" {
            return Ok(());
        }
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let target = dir.join(format!("pre_migration_{version}_{stamp}.db"));
        if target.exists() {
            return Ok(());
        }
        let escaped = target.to_string_lossy().replace('\'', "''");
        conn.execute_batch(&format!("VACUUM INTO '{escaped}'"))
            .map_err(|e| format!("迁移前备份失败（{version}），已中止迁移: {e}"))?;
        Ok(())
    }

    /// 在事务内执行单个迁移并记录版本；提交前统一检查外键孤立引用。
    fn apply_migration(conn: &Connection, version: &str, sql: &str) -> Result<(), String> {
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| format!("开启事务失败: {e}"))?;
        tx.execute_batch(sql)
            .map_err(|e| format!("执行迁移 {version} 失败: {e}"))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, datetime('now'))",
            rusqlite::params![version],
        )
        .map_err(|e| format!("记录迁移 {version} 状态失败: {e}"))?;
        let violations: i64 = tx
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .map_err(|e| format!("外键检查失败（{version}）: {e}"))?;
        if violations != 0 {
            return Err(format!(
                "迁移 {version} 后存在 {violations} 处外键孤立引用，已回滚"
            ));
        }
        tx.commit()
            .map_err(|e| format!("提交迁移 {version} 事务失败: {e}"))?;
        Ok(())
    }

    /// 获取连接的互斥锁守卫，供 commands 串行执行 SQL
    ///
    /// 设计说明：Mutex 一旦在持锁期间 panic 会进入 poisoned 状态，此后所有 lock() 都会失败，
    /// 导致应用在本次会话内彻底无法访问数据库。然而 panic 通常不会损坏 Connection 本身
    /// （rusqlite 连接仍可用），因此这里在遇到 poison 时强制取出 guard，避免一次 panic
    /// 雪崩为整个会话的数据库不可用。代价是可能读到 panic 时的中间状态，但这比"应用挂掉"
    /// 更可恢复——用户重启应用即可回到干净状态。
    pub fn lock(&self) -> Result<MutexGuard<'_, Connection>, String> {
        Ok(self
            .conn
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()))
    }

    /// 备份还原：持锁完成「关闭旧连接 → 清理 WAL → 替换文件 → 重新打开」
    ///
    /// 顺序是硬要求：Windows 下 SQLite 持有 db 文件句柄，旧连接未关闭时
    /// `std::fs::rename` 覆盖 `medicine_system.db` 必然失败（os error 5 拒绝访问）。
    /// 持锁是并发要求：保证替换间隙没有其它命令拿到刚被关闭的连接（否则查询会报 no such table）。
    /// 失败处理：清理或重命名失败时立即重开原库，应用仍可继续使用旧数据。
    pub fn replace_with_file(&self, tmp_path: &Path, db_path: &Path) -> Result<(), String> {
        let mut guard = self.conn.lock().map_err(|_| "锁中毒".to_string())?;

        // 1) 关闭旧连接，真正释放文件句柄
        *guard = Connection::open_in_memory().map_err(|e| format!("关闭数据库连接失败: {e}"))?;

        // 替换前留一份原库快照，供「新库重开失败」时回滚。
        // 复制失败不致命：只是失去自动回滚能力，调用方仍可从 pre_restore 备份恢复。
        let rollback_path = db_path.with_extension("db_restore_bak");
        if db_path.exists() {
            let _ = std::fs::copy(db_path, &rollback_path);
        }

        // 2) 清理旧库残留的 -wal/-shm：新连接打开新 .db 时若回放旧 WAL 帧会损坏数据。
        //    NotFound 视为正常（多数情况下 SQLite 关闭连接时已删除）；其它错误中止还原，此时原库未动。
        for ext in ["db-wal", "db-shm"] {
            let sidecar = db_path.with_extension(ext);
            if let Err(e) = std::fs::remove_file(&sidecar) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    *guard = open_connection(db_path)?;
                    return Err(format!("清理 {} 失败，已中止还原: {e}", sidecar.display()));
                }
            }
        }

        // 3) 原子替换；失败则恢复原库连接
        if let Err(e) = std::fs::rename(tmp_path, db_path) {
            *guard = open_connection(db_path)?;
            return Err(format!("替换数据库文件失败: {e}"));
        }

        // 4) 用新文件重新打开；失败则把回滚快照放回，避免磁盘原库已被替换却停在内存库
        match open_connection(db_path) {
            Ok(conn) => {
                *guard = conn;
                let _ = std::fs::remove_file(&rollback_path);
                Ok(())
            }
            Err(e) => {
                if rollback_path.exists() {
                    let _ = std::fs::rename(&rollback_path, db_path);
                }
                *guard = match open_connection(db_path) {
                    Ok(conn) => conn,
                    Err(reopen_err) => {
                        return Err(format!(
                            "还原后打开数据库失败: {e}；回滚后重开原库亦失败: {reopen_err}；请从 pre_restore 备份手动恢复"
                        ));
                    }
                };
                Err(format!("还原后打开数据库失败，已回滚到还原前状态: {e}"))
            }
        }
    }
}

// ==================== 单元测试 ====================

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    /// 种子药材期望总数 = 002(300) + 004(19) + 007(81) + 013(88)
    ///
    /// 001_init.sql 的 5 味与 002 重名，被 INSERT OR IGNORE 跳过，不计入。
    /// 若迁移文件增减药材，更新此常量即可，无需改动测试断言。
    const EXPECTED_MEDICINE_COUNT: i64 = 300 + 19 + 81 + 88;

    /// 辅助函数：打开内存数据库并执行所有迁移
    fn setup_in_memory() -> DbState {
        let db = DbState::new(Path::new(":memory:")).expect("打开内存数据库失败");
        db.run_migrations().expect("执行迁移失败");
        db
    }

    /// 测试 run_migrations 创建所有业务表 + schema_migrations 追踪表
    #[test]
    fn test_run_migrations_creates_all_tables() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap()
            .query_map((), |row| row.get::<_, String>(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        // 8 张业务表（001 六张 + 003 patients + 009 prescription_item_batches）
        for expected in [
            "medicines",
            "inventory",
            "prescriptions",
            "prescription_items",
            "inventory_history",
            "operation_logs",
            "patients",
            "prescription_item_batches",
        ] {
            assert!(
                tables.contains(&expected.to_string()),
                "缺少表: {expected}, 实际表: {tables:?}"
            );
        }
        // 迁移追踪表
        assert!(tables.contains(&"schema_migrations".to_string()));
        // 011 迁移已清理 001 遗留的 data_version 死表
        assert!(
            !tables.contains(&"data_version".to_string()),
            "data_version 死表应已被 011 迁移删除"
        );
        // 业务表数量恰好 12 张（原 11 张 + 020 的 daily_settlements）
        let business_tables: Vec<_> = tables
            .iter()
            .filter(|t| !t.starts_with("sqlite_") && t.as_str() != "schema_migrations")
            .collect();
        assert_eq!(
            business_tables.len(),
            12,
            "业务表应为 12 张: {business_tables:?}"
        );
    }

    /// 测试 schema_migrations 表正确记录了已应用的迁移版本
    #[test]
    fn test_schema_migrations_records_applied() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        let applied: Vec<String> = conn
            .prepare("SELECT version FROM schema_migrations ORDER BY version")
            .unwrap()
            .query_map((), |row| row.get::<_, String>(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(applied.len(), MIGRATIONS.len());
        for (version, _) in MIGRATIONS {
            assert!(applied.contains(&version.to_string()));
        }
    }

    /// 测试 run_migrations 幂等：多次调用不会重复执行迁移
    #[test]
    fn test_run_migrations_idempotent() {
        let db = setup_in_memory();
        // 再次调用不应报错，也不应重复应用迁移
        db.run_migrations().expect("重复执行迁移应成功");
        let conn = db.lock().unwrap();
        // schema_migrations 中记录数应等于 MIGRATIONS 长度，不重复
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", (), |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count as usize, MIGRATIONS.len());
    }

    /// 测试插入药材 + 查询能正确往返
    #[test]
    fn test_insert_and_query_medicine_roundtrip() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        // 插入一味新药材（避免与种子数据冲突）
        conn.execute(
            "INSERT INTO medicines (name, alias, category, nature, taste) VALUES (?1, ?2, ?3, ?4, ?5)",
            params!["测试药材A", "测试别名A", "补虚药", "温", "甘"],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        // 查询回来验证
        let (name, alias, category, nature, taste): (String, String, String, String, String) = conn
            .query_row(
                "SELECT name, alias, category, nature, taste FROM medicines WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(name, "测试药材A");
        assert_eq!(alias, "测试别名A");
        assert_eq!(category, "补虚药");
        assert_eq!(nature, "温");
        assert_eq!(taste, "甘");
    }

    /// 测试插入库存并验证外键关联
    #[test]
    fn test_insert_inventory_with_foreign_key() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        // 插入药材
        conn.execute(
            "INSERT INTO medicines (name) VALUES ('fk_test_medicine')",
            params![],
        )
        .unwrap();
        let medicine_id = conn.last_insert_rowid();
        // 插入库存
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 200, 'g', 5050, 30)",
            params![medicine_id],
        )
        .unwrap();
        // 联表查询
        let (mname, qty, price_cents): (String, f64, i64) = conn
            .query_row(
                "SELECT m.name, i.quantity, i.price_cents FROM inventory i \
                 JOIN medicines m ON i.medicine_id = m.id \
                 WHERE i.medicine_id = ?1",
                params![medicine_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(mname, "fk_test_medicine");
        assert_eq!(qty, 200.0);
        assert_eq!(price_cents, 5050);
    }

    /// 测试外键 CASCADE 删除：删除药材后 inventory 自动删除
    #[test]
    fn test_foreign_key_cascade_delete() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        // 插入药材 + 库存
        conn.execute(
            "INSERT INTO medicines (name) VALUES ('cascade_test_medicine')",
            params![],
        )
        .unwrap();
        let medicine_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 5000, 10)",
            params![medicine_id],
        )
        .unwrap();
        // 确认库存存在
        let count_before: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory WHERE medicine_id = ?1",
                params![medicine_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count_before, 1);
        // 删除药材，触发级联删除
        conn.execute("DELETE FROM medicines WHERE id = ?1", params![medicine_id])
            .unwrap();
        // 库存应被级联删除
        let count_after: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory WHERE medicine_id = ?1",
                params![medicine_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count_after, 0, "删除药材后库存应被级联删除");
    }

    /// 018 迁移 fixture：用 1.17.1 结构的旧库验证「重建 + ROUND + NULL 保留 + 外键检查」。
    ///
    /// 造数原则：金额均为两位小数（可精确对上分），另有一条 inventory_history 的
    /// price/total_amount 均为 NULL，用于确认迁移没有把 NULL 变成 0。
    #[test]
    fn test_migration_018_money_to_cents() {
        const M: i64 = 90_001;
        let db = DbState::new(Path::new(":memory:")).expect("打开内存数据库失败");

        // ---------- 1) 构造 1.17.1（017 为止）的旧库与样本数据 ----------
        let real_sums_before: Vec<(&str, i64)> = {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (
                    version TEXT PRIMARY KEY,
                    applied_at TEXT NOT NULL
                );",
            )
            .unwrap();
            // 只预置 018 之前的迁移（按版本号定位，不受其后新增迁移影响）
            let idx_018 = MIGRATIONS
                .iter()
                .position(|(v, _)| *v == "018_money_to_cents")
                .expect("018 迁移必须存在");
            for (version, sql) in &MIGRATIONS[..idx_018] {
                conn.execute_batch(sql)
                    .unwrap_or_else(|e| panic!("预置迁移 {version} 失败: {e}"));
                conn.execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, datetime('now'))",
                    params![version],
                )
                .unwrap();
            }
            conn.execute_batch(&format!(
                r#"
                INSERT INTO medicines (id, name) VALUES ({M}, '迁移测试药材');
                INSERT INTO inventory (id, medicine_id, batch_no, quantity, unit, price, min_stock)
                    VALUES (90001, {M}, 'B1', 100.0, 'g', 12.34, 10),
                           (90002, {M}, 'B2', 50.0, 'g', 0.07, 0);
                INSERT INTO prescriptions (id, patient_name, total_amount)
                    VALUES (90001, '迁移测试', 1999.99), (90002, '零金额', 0.0);
                INSERT INTO prescription_items
                    (id, prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id)
                    VALUES (90001, 90001, {M}, '迁移测试药材', 10.0, 'g', 12.34, 123.40, 90001);
                INSERT INTO inventory_history
                    (id, medicine_id, medicine_name, type, quantity, price, total_amount, batch_id)
                    VALUES (90001, {M}, '迁移测试药材', '入库', 100.0, 12.34, 1234.00, 90001),
                           (90002, {M}, '迁移测试药材', '盘点', 5.0, NULL, NULL, NULL);
                INSERT INTO payments (id, prescription_id, amount, method, paid_at)
                    VALUES (90001, 90001, 1999.00, 'cash', datetime('now'));
                INSERT INTO prescription_item_batches (id, prescription_item_id, batch_id, quantity, price)
                    VALUES (90001, 90001, 90001, 10.0, 12.34);
                "#
            ))
            .unwrap();

            let cents = |table: &str, column: &str| -> i64 {
                conn.query_row(
                    &format!(
                        "SELECT CAST(COALESCE(SUM(ROUND({column} * 100)), 0) AS INTEGER) FROM {table}"
                    ),
                    [],
                    |row| row.get(0),
                )
                .unwrap()
            };
            vec![
                ("inventory.price", cents("inventory", "price")),
                (
                    "prescriptions.total_amount",
                    cents("prescriptions", "total_amount"),
                ),
                (
                    "prescription_items.price",
                    cents("prescription_items", "price"),
                ),
                (
                    "prescription_items.amount",
                    cents("prescription_items", "amount"),
                ),
                (
                    "inventory_history.price",
                    cents("inventory_history", "price"),
                ),
                (
                    "inventory_history.total_amount",
                    cents("inventory_history", "total_amount"),
                ),
                ("payments.amount", cents("payments", "amount")),
                (
                    "prescription_item_batches.price",
                    cents("prescription_item_batches", "price"),
                ),
            ]
        };

        // ---------- 2) 执行 018 ----------
        db.run_migrations().expect("018 迁移应成功");
        // 幂等：再次执行不报错、不重复应用
        db.run_migrations().expect("重复执行迁移应成功");

        let conn = db.lock().unwrap();

        // ---------- 3) 列类型：8 个金额列变 INTEGER，quantity/min_stock 仍为 REAL ----------
        let column_type = |table: &str, column: &str| -> Option<String> {
            conn.query_row(
                &format!("SELECT type FROM pragma_table_info('{table}') WHERE name = ?1"),
                params![column],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .unwrap()
        };
        for (table, column) in [
            ("inventory", "price_cents"),
            ("prescriptions", "total_amount_cents"),
            ("prescription_items", "price_cents"),
            ("prescription_items", "amount_cents"),
            ("inventory_history", "price_cents"),
            ("inventory_history", "total_amount_cents"),
            ("payments", "amount_cents"),
            ("prescription_item_batches", "price_cents"),
        ] {
            assert_eq!(
                column_type(table, column).as_deref(),
                Some("INTEGER"),
                "{table}.{column} 应为 INTEGER"
            );
        }
        for (table, column) in [
            ("inventory", "quantity"),
            ("inventory", "min_stock"),
            ("prescription_items", "quantity"),
            ("prescription_item_batches", "quantity"),
        ] {
            assert_eq!(
                column_type(table, column).as_deref(),
                Some("REAL"),
                "{table}.{column} 应保持 REAL"
            );
        }
        for (table, column) in [
            ("inventory", "price"),
            ("prescriptions", "total_amount"),
            ("prescription_items", "amount"),
            ("inventory_history", "total_amount"),
            ("payments", "amount"),
            ("prescription_item_batches", "price"),
        ] {
            assert_eq!(
                column_type(table, column),
                None,
                "{table}.{column} 应已移除"
            );
        }

        // ---------- 4) 逐行金额：ROUND(x*100)，NULL 保持 NULL ----------
        let inv: Vec<i64> = conn
            .prepare("SELECT price_cents FROM inventory WHERE id IN (90001, 90002) ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(inv, vec![1234, 7]);

        let total: i64 = conn
            .query_row(
                "SELECT total_amount_cents FROM prescriptions WHERE id = 90001",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(total, 199_999);

        let (price_cents, amount_cents): (i64, i64) = conn
            .query_row(
                "SELECT price_cents, amount_cents FROM prescription_items WHERE id = 90001",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((price_cents, amount_cents), (1234, 12_340));

        let (history_total, history_price): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT total_amount_cents, price_cents FROM inventory_history WHERE id = 90001",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((history_total, history_price), (Some(123_400), Some(1234)));

        let null_row: (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT price_cents, total_amount_cents FROM inventory_history WHERE id = 90002",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(null_row, (None, None), "NULL 金额不得被 COALESCE 成 0");

        let paid: i64 = conn
            .query_row(
                "SELECT amount_cents FROM payments WHERE id = 90001",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(paid, 199_900);

        let batch_price: i64 = conn
            .query_row(
                "SELECT price_cents FROM prescription_item_batches WHERE id = 90001",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(batch_price, 1234);

        // 非金额列未受影响
        let qty: f64 = conn
            .query_row("SELECT quantity FROM inventory WHERE id = 90001", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(qty, 100.0);
        let follow_up: Option<i64> = conn
            .query_row(
                "SELECT follow_up_days FROM prescriptions WHERE id = 90001",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(follow_up, None);
        let dosage: i64 = conn
            .query_row(
                "SELECT dosage_count FROM prescriptions WHERE id = 90001",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dosage, 1);

        // ---------- 5) 逐表金额对账：迁移后分汇总 == 迁移前逐行 ROUND 汇总 ----------
        for (field, before) in &real_sums_before {
            let (table, column) = field.split_once('.').unwrap();
            let cents_column = match column {
                "price" | "amount" => format!("{column}_cents"),
                "total_amount" => "total_amount_cents".to_string(),
                other => panic!("未预期的金额列: {other}"),
            };
            let after: i64 = conn
                .query_row(
                    &format!("SELECT COALESCE(SUM({cents_column}), 0) FROM {table}"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(after, *before, "{field} 迁移前后金额不一致");
        }

        // ---------- 6) 外键：检查通过、约束仍生效 ----------
        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(violations, 0, "迁移后不应存在孤立外键引用");
        let fk_on: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk_on, 1, "迁移结束后外键必须恢复为 ON");

        // FK 定义在重建后仍然有效：合法引用可插入，非法引用被拒绝
        conn.execute(
            "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents)
             VALUES (90001, 90002, 1.0, 100)",
            [],
        )
        .unwrap();
        assert!(
            conn.execute(
                "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents)
                 VALUES (90001, 123456, 1.0, 100)",
                [],
            )
            .is_err(),
            "非法 batch_id 应违反外键约束"
        );

        // ---------- 7) 迁移记录 ----------
        let applied: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = '018_money_to_cents'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(applied, 1);
        let total_applied: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total_applied as usize, MIGRATIONS.len());
    }

    /// 测试种子数据已被迁移脚本插入：300 味种子药材 + 19 味补充药材 + 81 味扩充药材 = 400 味
    #[test]
    fn test_seed_data_inserted() {
        let db = setup_in_memory();
        let conn = db.lock().unwrap();
        // 002_seed_medicines.sql 插入 300 味药材，加上 001_init.sql 已有 5 味（重名被 IGNORE）
        // 004_supplement_herbs.sql 再补充 19 味方剂模板引用药材
        // 007_expand_herbs.sql 再扩充 81 味常用中药材
        // 所以最终 medicines 表应有 400 条
        let medicine_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM medicines", (), |row| row.get(0))
            .unwrap();
        assert_eq!(
            medicine_count, EXPECTED_MEDICINE_COUNT,
            "种子+补充+扩充应共 {} 味药材",
            EXPECTED_MEDICINE_COUNT
        );
        // 库存记录应至少与药材数一致（每味药材对应一条库存）
        let inventory_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM inventory", (), |row| row.get(0))
            .unwrap();
        assert!(
            inventory_count >= EXPECTED_MEDICINE_COUNT,
            "库存记录至少 {} 条（008 批次改造后每味药材至少 1 个批次），实际: {inventory_count}",
            EXPECTED_MEDICINE_COUNT
        );
        // 验证特定药材存在
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM medicines WHERE name = '人参'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(exists, 1);
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM medicines WHERE name = '水蛭'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(exists, 1);
    }

    /// 测试 DbState::new 在 :memory: 路径下能正常工作
    #[test]
    fn test_db_state_new_with_memory_path() {
        let db = DbState::new(Path::new(":memory:")).expect("打开 :memory: 数据库失败");
        // 验证连接可用
        let conn = db.lock().unwrap();
        let _: i64 = conn
            .query_row("SELECT 1", (), |row| row.get(0))
            .expect("基础查询应成功");
        // 外键约束应已启用
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", (), |row| row.get(0))
            .unwrap();
        assert_eq!(fk, 1, "外键约束应已启用");
    }

    /// 回归测试（v1.13.0）：还原必须在**关闭旧连接之后**再覆盖数据库文件。
    ///
    /// 历史 bug：restore_backup 先 `fs::rename` 再 `reopen`，而 Windows 下 SQLite 持有
    /// db 文件句柄，旧连接未关闭时 rename 覆盖必然报 os error 5（拒绝访问），
    /// 导致「还原备份」功能实际完全不可用。`replace_with_file` 持锁完成关闭→替换→重开。
    #[test]
    fn test_replace_with_file_while_connection_open() {
        let dir = std::env::temp_dir().join(format!(
            "medicine_system_restore_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录失败");
        let db_path = dir.join("medicine_system.db");

        // 当前库：正常打开并跑完迁移（连接保持打开，模拟应用运行中）
        let state = DbState::new(&db_path).expect("打开数据库失败");
        state.run_migrations().expect("执行迁移失败");

        // 备份文件：独立连接写入标记表后关闭
        let backup_src = dir.join("medicine_system_backup.db");
        {
            let conn = Connection::open(&backup_src).expect("创建备份库失败");
            conn.execute_batch(
                "CREATE TABLE restore_marker (id INTEGER PRIMARY KEY);
                 INSERT INTO restore_marker (id) VALUES (42);",
            )
            .expect("写入备份库失败");
        }

        let tmp_path = db_path.with_extension("db.restoring");
        std::fs::copy(&backup_src, &tmp_path).expect("复制备份失败");

        // 关键断言：旧连接仍打开时替换必须成功（修复前 Windows 下会在此处失败）
        state
            .replace_with_file(&tmp_path, &db_path)
            .expect("连接打开状态下替换数据库失败（Windows 文件占用问题未修复）");

        {
            let conn = state.lock().unwrap();
            let marker: i64 = conn
                .query_row("SELECT id FROM restore_marker", [], |r| r.get(0))
                .expect("还原后应能读到备份中的数据");
            assert_eq!(marker, 42);
            // 旧库的表结构应已被整体替换
            assert!(
                conn.query_row("SELECT COUNT(*) FROM medicines", [], |r| {
                    r.get::<_, i64>(0)
                })
                .is_err(),
                "还原后旧库表结构应不存在"
            );
        }

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
