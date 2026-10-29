// Tauri commands：前端通过 invoke 调用的后端接口
//
// 约定：
// - 所有命令返回 Result<T, String>，错误信息以中文返回前端
// - 所有 SQL 均使用参数化查询，杜绝 SQL 注入
// - 数据库连接由 Tauri State<DbState> 管理，通过 Mutex 串行访问
//
// ============================================================
// 模块目录（按业务域分区，行号为大致锚点，改动后会漂移）
// ------------------------------------------------------------
// [共享]   log_operation / round_amount / validate_ymd / parse_f64_or
//          html_escape / compute_file_sha256 / map_*_row 行映射
// [药材]   list/get/create/update/delete_medicine              ~L44-261
// [库存]   list_inventory / update_stock / adjust_stock /
//          list_inventory_history / list_expiring_batches /
//          BatchDeduction + select_batches_fefo（FEFO 核心）    ~L263-739
// [处方]   list/create/delete_prescription /
//          generate_prescription_html 及批次回扣辅助
//          （restore_* / fetch_* / find_fallback_batch_id）     ~L741-1230
// [患者]   list/get/create/update/delete_patient /
//          get_patient_prescriptions / get_patient_statistics   ~L1232-1443
// [统计]   get_dashboard_data / get_statistics                  ~L1445-1672
// [配伍]   check_compatibility（薄封装，规则在 compatibility.rs）~L1674
// [导入]   batch_import_medicines / export_medicines_csv /
//          download_import_template / save_text_to_downloads    ~L1686-2067
// [日志]   list_operation_logs                                  ~L2069
// [备份]   create/list/restore/delete_backup                    ~L2319-2563
// [测试]   mod tests（跨域集成式单测）                           ~L2632-末尾
//
// 重构预案：按上述域拆分为 commands/ 目录模块（medicine/inventory/
// prescription/patient/stats/import_export/logs/print/system），
// 共享辅助与 map_* 留在 mod.rs 并 pub(crate) 再导出，lib.rs 无需改动。
// 详见 docs/ARCHITECTURE.md。
// ============================================================

use crate::compatibility;
use crate::db::DbState;
use crate::models::*;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

/// 记录操作日志
pub(crate) fn log_operation(
    conn: &Connection,
    op_type: &str,
    target_type: &str,
    target_id: i64,
    details: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO operation_logs (operation_type, target_type, target_id, details) VALUES (?1,?2,?3,?4)",
        params![op_type, target_type, target_id, details],
    )
    .map_err(|e| format!("记录操作日志失败: {e}"))?;
    Ok(())
}

/// 金额四舍五入到分（避免浮点精度累积误差）
///
/// 财务计算关键点：每次乘法后立即四舍五入，避免误差累积
fn round_amount(amount: f64) -> f64 {
    (amount * 100.0).round() / 100.0
}

/// 归一化业务日期（开方日期）为 `YYYY-MM-DD HH:MM:SS` 的本地时间串
///
/// 接受 `YYYY-MM-DD`（补 00:00:00）或 `YYYY-MM-DD HH:MM:SS`，其余格式直接拒绝：
/// 脏格式会破坏 `created_at` 的字符串排序与按日期筛选（SQLite 按字符串比较）。
/// 注意：返回的是**本地墙上时间**，与 `prescriptions.created_at` 的存储口径一致。
fn normalize_local_datetime(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Ok(dt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(format!("{} 00:00:00", d.format("%Y-%m-%d")));
    }
    Err(format!(
        "开方日期格式必须为 YYYY-MM-DD 或 YYYY-MM-DD HH:MM:SS：'{raw}'"
    ))
}

// ==================== 药材管理 ====================

/// 药材列表（支持按分类、关键字搜索）
#[tauri::command]
pub fn list_medicines(
    keyword: Option<String>,
    category: Option<String>,
    nature: Option<String>,
    state: State<'_, DbState>,
) -> Result<Vec<Medicine>, String> {
    let conn = state.lock()?;
    let mut sql = String::from(
        "SELECT id, name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes, created_at, updated_at FROM medicines WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(cat) = &category {
        if !cat.is_empty() {
            sql.push_str(" AND category = ?");
            pv.push(SqlValue::Text(cat.clone()));
        }
    }
    if let Some(nat) = &nature {
        if !nat.is_empty() {
            sql.push_str(" AND nature = ?");
            pv.push(SqlValue::Text(nat.clone()));
        }
    }
    if let Some(kw) = &keyword {
        if !kw.is_empty() {
            sql.push_str(" AND (name LIKE ? OR alias LIKE ? OR efficacy LIKE ?)");
            let pat = format!("%{kw}%");
            pv.push(SqlValue::Text(pat.clone()));
            pv.push(SqlValue::Text(pat.clone()));
            pv.push(SqlValue::Text(pat));
        }
    }
    sql.push_str(" ORDER BY id ASC");

    let medicines: Vec<Medicine> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), map_medicine_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(medicines)
}

/// 获取单条药材
#[tauri::command]
pub fn get_medicine(id: i64, state: State<'_, DbState>) -> Result<Medicine, String> {
    let conn = state.lock()?;
    conn.query_row(
        "SELECT id, name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes, created_at, updated_at FROM medicines WHERE id=?1",
        params![id],
        map_medicine_row,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("药材 id={id} 不存在"))
}

/// 新增药材
#[tauri::command]
pub fn create_medicine(medicine: Medicine, state: State<'_, DbState>) -> Result<i64, String> {
    if medicine.name.trim().is_empty() {
        return Err("药材名称不能为空".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let exists: Option<i64> = tx
        .query_row(
            "SELECT id FROM medicines WHERE name = ?1",
            params![&medicine.name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_some() {
        return Err(format!("药材 '{}' 已存在", medicine.name));
    }
    tx.execute(
        "INSERT INTO medicines (name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            &medicine.name,
            &medicine.alias,
            &medicine.category,
            &medicine.nature,
            &medicine.taste,
            &medicine.meridian,
            &medicine.efficacy,
            &medicine.indications,
            &medicine.usage,
            &medicine.dosage,
            &medicine.contraindication,
            &medicine.notes,
        ],
    )
    .map_err(|e| format!("创建药材失败: {e}"))?;
    let id = tx.last_insert_rowid();
    log_operation(
        &tx,
        "CREATE",
        "medicine",
        id,
        &format!("创建药材: {}", medicine.name),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(id)
}

/// 更新药材
#[tauri::command]
pub fn update_medicine(medicine: Medicine, state: State<'_, DbState>) -> Result<(), String> {
    let id = medicine.id.ok_or("药材ID不能为空".to_string())?;
    if medicine.name.trim().is_empty() {
        return Err("药材名称不能为空".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let dup: Option<i64> = tx
        .query_row(
            "SELECT id FROM medicines WHERE name = ?1 AND id != ?2",
            params![&medicine.name, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if dup.is_some() {
        return Err(format!("药材 '{}' 已存在", medicine.name));
    }
    tx.execute(
        "UPDATE medicines SET name=?1, alias=?2, category=?3, nature=?4, taste=?5, meridian=?6, efficacy=?7, indications=?8, usage=?9, dosage=?10, contraindication=?11, notes=?12, updated_at=CURRENT_TIMESTAMP WHERE id=?13",
        params![
            &medicine.name,
            &medicine.alias,
            &medicine.category,
            &medicine.nature,
            &medicine.taste,
            &medicine.meridian,
            &medicine.efficacy,
            &medicine.indications,
            &medicine.usage,
            &medicine.dosage,
            &medicine.contraindication,
            &medicine.notes,
            id,
        ],
    )
    .map_err(|e| format!("更新药材失败: {e}"))?;
    log_operation(
        &tx,
        "UPDATE",
        "medicine",
        id,
        &format!("更新药材: {}", medicine.name),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(())
}

/// 删除药材（级联删除库存记录）
///
/// 安全检查：若药材已被处方引用或有库存历史，禁止删除（保留审计轨迹）
#[tauri::command]
pub fn delete_medicine(id: i64, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    // 检查是否被处方明细引用
    let ref_count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM prescription_items WHERE medicine_id=?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if ref_count > 0 {
        return Err(format!(
            "该药材已被 {ref_count} 张处方引用，无法删除。建议清零库存而非删除"
        ));
    }
    // 检查是否有库存变更历史（inventory_history 外键无 ON DELETE CASCADE）
    let hist_count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if hist_count > 0 {
        return Err(format!(
            "该药材有 {hist_count} 条库存变更历史，无法删除（需保留审计轨迹）。建议清零库存而非删除"
        ));
    }
    let name: Option<String> = tx
        .query_row(
            "SELECT name FROM medicines WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM medicines WHERE id=?1", params![id])
        .map_err(|e| format!("删除药材失败: {e}"))?;
    log_operation(
        &tx,
        "DELETE",
        "medicine",
        id,
        &format!("删除药材: {}", name.unwrap_or_default()),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(())
}

// ==================== 库存管理 ====================

/// 库存列表（按批次行返回，联表药材名与分类）
#[tauri::command]
pub fn list_inventory(state: State<'_, DbState>) -> Result<Vec<Inventory>, String> {
    let conn = state.lock()?;
    let list: Vec<Inventory> = {
        let mut stmt = conn
            .prepare(
                "SELECT i.id, i.medicine_id, i.batch_no, i.production_date, i.expiry_date,
                    i.quantity, i.unit, i.price, i.min_stock, i.notes, i.created_at, i.updated_at,
                    m.name, m.category
             FROM inventory i
             LEFT JOIN medicines m ON i.medicine_id = m.id
             ORDER BY i.medicine_id ASC, i.batch_no ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(Inventory {
                    id: row.get(0)?,
                    medicine_id: row.get(1)?,
                    batch_no: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    production_date: row.get(3)?,
                    expiry_date: row.get(4)?,
                    quantity: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                    unit: row
                        .get::<_, Option<String>>(6)?
                        .unwrap_or_else(|| "g".to_string()),
                    price: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
                    min_stock: row.get::<_, Option<f64>>(8)?.unwrap_or(0.0),
                    notes: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    created_at: row.get(10)?,
                    updated_at: row.get(11)?,
                    medicine_name: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
                    category: row.get::<_, Option<String>>(13)?.unwrap_or_default(),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(list)
}

/// 校验日期字符串为严格的 YYYY-MM-DD
///
/// 效期/生产日期直接参与 FEFO 字符串排序与 date() 效期预警计算，
/// 录入 "2026/9/1" 之类格式会静默导致排序错乱、预警漏报，必须在入口拒绝。
fn validate_ymd(s: &str, label: &str) -> Result<(), String> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| format!("{label} 格式必须为 YYYY-MM-DD：'{s}'"))
}

/// 入库 / 出库（批次版）
///
/// - `medicine_id`：药材 ID
/// - `change`：变更数量（正数）
/// - `is_in`：true=入库，false=出库
/// - `batch_no`：批次号（入库时指定，为空则自动生成；出库时忽略，按 FEFO 自动选批次）
/// - `production_date`：生产日期 YYYY-MM-DD（入库时录入，可选）
/// - `expiry_date`：效期 YYYY-MM-DD（入库时录入，可选）
// Tauri 命令的扁平参数即 IPC 契约，聚合为结构体反而破坏前端 invoke 调用形态
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn update_stock(
    medicine_id: i64,
    change: f64,
    is_in: bool,
    operator: Option<String>,
    notes: Option<String>,
    batch_no: Option<String>,
    production_date: Option<String>,
    expiry_date: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    if change <= 0.0 {
        return Err("变更数量必须大于 0".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let medicine_name: String = tx
        .query_row(
            "SELECT name FROM medicines WHERE id=?1",
            params![medicine_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("药材不存在: {e}"))?;

    let hist_type = if is_in { "入库" } else { "出库" };
    let operator_str = operator.unwrap_or_default();
    let notes_str = notes.unwrap_or_default();

    if is_in {
        // ========== 入库逻辑 ==========
        let batch = batch_no.unwrap_or_default();
        let batch = if batch.trim().is_empty() {
            // 自动生成批次号：时间戳
            format!("BATCH-{}", chrono::Local::now().format("%Y%m%d%H%M%S"))
        } else {
            batch.trim().to_string()
        };
        let prod = production_date.filter(|s| !s.is_empty());
        let exp = expiry_date.filter(|s| !s.is_empty());
        if let Some(p) = &prod {
            validate_ymd(p, "生产日期")?;
        }
        if let Some(e) = &exp {
            validate_ymd(e, "效期")?;
        }

        // 查是否已有同批次
        let row: Option<(i64, f64, f64, String)> = tx
            .query_row(
                "SELECT id, quantity, price, unit FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
                params![medicine_id, &batch],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let (inv_id, _old_qty, price, unit) = match row {
            Some(r) => {
                // 同批次已存在 → 合并入库（累加数量）
                let (id, qty, price, unit) = r;
                tx.execute(
                    "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                    params![qty + change, id],
                )
                .map_err(|e| e.to_string())?;
                // 用户重新填写了效期/生产日期时以新值覆盖（COALESCE 保留未填项），
                // 效期直接影响 FEFO 排序与效期预警，不能静默丢弃
                if prod.is_some() || exp.is_some() {
                    tx.execute(
                        "UPDATE inventory SET production_date=COALESCE(?1, production_date), expiry_date=COALESCE(?2, expiry_date), updated_at=CURRENT_TIMESTAMP WHERE id=?3",
                        params![prod, exp, id],
                    )
                    .map_err(|e| e.to_string())?;
                }
                (id, qty, price, unit)
            }
            None => {
                // 新批次 → 新建 inventory 行
                // 默认单价/单位/最低库存取该药材已有任意批次，无则 0/'g'/0
                let (price, unit, min_stock): (f64, String, f64) = tx
                    .query_row(
                        "SELECT price, unit, min_stock FROM inventory WHERE medicine_id=?1 LIMIT 1",
                        params![medicine_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .unwrap_or((0.0, "g".to_string(), 0.0));
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price, min_stock) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![medicine_id, &batch, &prod, &exp, change, &unit, price, min_stock],
                )
                .map_err(|e| e.to_string())?;
                (tx.last_insert_rowid(), 0.0, price, unit)
            }
        };

        let total_amount = change * price;
        tx.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![medicine_id, &medicine_name, hist_type, change, price, total_amount, &operator_str, &notes_str, inv_id],
        )
        .map_err(|e| e.to_string())?;

        log_operation(
            &tx,
            "STOCK",
            "inventory",
            inv_id,
            &format!(
                "{}: {} {}{} (批次:{})",
                hist_type, medicine_name, change, unit, batch
            ),
        )?;
    } else {
        // ========== 出库逻辑（FEFO 近效期优先） ==========
        // select_batches_fefo 内部已校验库存充足，不足时直接返回错误
        let batches = select_batches_fefo(&tx, medicine_id, change)?;
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .map_err(|e| e.to_string())?;
            let total_amount = b.deduct * b.price;
            tx.execute(
                "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![medicine_id, &medicine_name, hist_type, b.deduct, b.price, total_amount, &operator_str, &notes_str, b.batch_id],
            )
            .map_err(|e| e.to_string())?;
            log_operation(
                &tx,
                "STOCK",
                "inventory",
                b.batch_id,
                &format!(
                    "{}: {} {}{} (批次:{})",
                    hist_type, medicine_name, b.deduct, b.unit, b.batch_no
                ),
            )?;
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// FEFO 单批次的扣减计划（`select_batches_fefo` 的返回行）
struct BatchDeduction {
    batch_id: i64,
    /// 扣减前该批次的当前库存
    batch_qty: f64,
    /// 本次实际扣减量
    deduct: f64,
    price: f64,
    unit: String,
    batch_no: String,
}

/// FEFO 批次选择：近效期优先出库，无效期的最后出库
fn select_batches_fefo(
    tx: &Connection,
    medicine_id: i64,
    needed: f64,
) -> Result<Vec<BatchDeduction>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT id, batch_no, quantity, price, unit FROM inventory
             WHERE medicine_id=?1 AND quantity > 0
             ORDER BY
                CASE WHEN expiry_date IS NULL OR expiry_date = '' THEN 1 ELSE 0 END,
                expiry_date ASC,
                created_at ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![medicine_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
                row.get::<_, f64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut result = Vec::new();
    let mut remaining = needed;
    for r in rows {
        let (batch_id, batch_no, qty, price, unit) = r.map_err(|e| e.to_string())?;
        if remaining <= 0.0 {
            break;
        }
        let deduct = if qty >= remaining { remaining } else { qty };
        result.push(BatchDeduction {
            batch_id,
            batch_qty: qty,
            deduct,
            price,
            unit,
            batch_no,
        });
        remaining -= deduct;
    }
    // 浮点容差：1e-6 足过克/个单位的最小精度，避免浮点累加残值误判库存不足
    const STOCK_EPSILON: f64 = 1e-6;
    if remaining > STOCK_EPSILON {
        let available = needed - remaining;
        return Err(format!(
            "库存不足：需要 {needed}，可用 {available}，缺口 {remaining}"
        ));
    }
    Ok(result)
}

/// 库存变更历史查询（支持按药材、类型、日期范围筛选）
#[tauri::command]
pub fn list_inventory_history(
    medicine_id: Option<i64>,
    history_type: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<InventoryHistory>, String> {
    let conn = state.lock()?;
    let limit = limit.unwrap_or(200).clamp(1, 2000);

    let mut sql = String::from(
        "SELECT id, medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, created_at, batch_id FROM inventory_history WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(mid) = medicine_id {
        sql.push_str(" AND medicine_id = ?");
        pv.push(SqlValue::Integer(mid));
    }
    if let Some(ht) = &history_type {
        if !ht.is_empty() {
            sql.push_str(" AND type = ?");
            pv.push(SqlValue::Text(ht.clone()));
        }
    }
    // 半开区间过滤：该表 created_at 是 UTC 审计时间戳（列默认 CURRENT_TIMESTAMP），
    // 用户传入的是本地日期，需用 'utc' 转成 UTC 边界再比较
    // （注意：prescriptions.created_at 是本地业务日期，不能套用此逻辑）
    if let Some(sd) = &start_date {
        if !sd.is_empty() {
            sql.push_str(" AND created_at >= datetime(?, 'utc')");
            pv.push(SqlValue::Text(sd.clone()));
        }
    }
    if let Some(ed) = &end_date {
        if !ed.is_empty() {
            sql.push_str(" AND created_at < datetime(?, '+1 day', 'utc')");
            pv.push(SqlValue::Text(ed.clone()));
        }
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    pv.push(SqlValue::Integer(limit));

    let list: Vec<InventoryHistory> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok(InventoryHistory {
                    id: row.get(0)?,
                    medicine_id: row.get(1)?,
                    medicine_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    history_type: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    quantity: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
                    price: row.get(5)?,
                    total_amount: row.get(6)?,
                    operator: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    created_at: row.get(9)?,
                    batch_id: row.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(list)
}

/// 库存调整：将指定批次的库存设置为目标数量，差值记入变更历史
#[tauri::command]
pub fn adjust_stock(
    inventory_id: i64,
    target_quantity: f64,
    operator: Option<String>,
    notes: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    if target_quantity < 0.0 {
        return Err("目标库存不能为负数".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let (medicine_id, medicine_name, old_qty, price, unit): (i64, String, f64, f64, String) = tx
        .query_row(
            "SELECT i.medicine_id, m.name, i.quantity, i.price, i.unit
             FROM inventory i JOIN medicines m ON i.medicine_id=m.id
             WHERE i.id=?1",
            params![inventory_id],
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
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("库存记录 id={inventory_id} 不存在"))?;

    let diff = target_quantity - old_qty;
    if diff.abs() < 0.001 {
        return Ok(()); // 无变化，直接返回
    }

    let hist_type = if diff > 0.0 { "入库" } else { "出库" };
    let abs_diff = diff.abs();
    let operator_str = operator.unwrap_or_default();
    let notes_str = notes.unwrap_or_default();
    let detail = format!(
        "库存调整: {} {}{} → {}{} (差值:{}{})",
        medicine_name,
        old_qty,
        unit,
        target_quantity,
        unit,
        if diff > 0.0 { "+" } else { "" },
        diff
    );

    // 更新库存数量
    tx.execute(
        "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
        params![target_quantity, inventory_id],
    )
    .map_err(|e| e.to_string())?;

    // 写入变更历史
    let total_amount = abs_diff * price;
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, &medicine_name, hist_type, abs_diff, price, total_amount, &operator_str, &notes_str, inventory_id],
    )
    .map_err(|e| e.to_string())?;

    log_operation(&tx, "STOCK", "inventory", inventory_id, &detail)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// 更新单个库存批次单价（库存页行内改价）
#[tauri::command]
pub fn update_inventory_price(
    inventory_id: i64,
    price: f64,
    operator: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    if !(0.0..=1_000_000.0).contains(&price) {
        return Err("单价必须在 0 ~ 1000000 元/g 之间".to_string());
    }
    let conn = state.lock()?;
    let medicine_name: String = conn
        .query_row(
            "SELECT m.name FROM inventory i JOIN medicines m ON m.id = i.medicine_id WHERE i.id=?1",
            params![inventory_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten()
        .unwrap_or_default();
    let changed = conn
        .execute(
            "UPDATE inventory SET price=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![price, inventory_id],
        )
        .map_err(|e| format!("更新单价失败: {e}"))?;
    if changed == 0 {
        return Err(format!("库存批次 id={inventory_id} 不存在"));
    }
    log_operation(
        &conn,
        "UPDATE",
        "inventory",
        inventory_id,
        &format!(
            "修改批次单价: {} → {:.2} 元/g{}",
            medicine_name,
            price,
            operator
                .as_deref()
                .map(|o| format!("（操作人 {o}）"))
                .unwrap_or_default()
        ),
    )?;
    Ok(())
}

/// 按药材分类批量调价
///
/// mode: "set"（设为固定单价）| "percent"（按现价上下浮动百分比，-100~500）
/// 返回受影响的批次数量。
#[tauri::command]
pub fn batch_update_price(
    category: String,
    mode: String,
    value: f64,
    operator: Option<String>,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    if category.trim().is_empty() {
        return Err("分类不能为空".to_string());
    }
    let conn = state.lock()?;
    let affected = match mode.as_str() {
        "set" => {
            if !(0.0..=1_000_000.0).contains(&value) {
                return Err("固定单价必须在 0 ~ 1000000 元/g 之间".to_string());
            }
            conn.execute(
                "UPDATE inventory SET price=?1, updated_at=CURRENT_TIMESTAMP
                 WHERE medicine_id IN (SELECT id FROM medicines WHERE category=?2)",
                params![value, &category],
            )
        }
        "percent" => {
            if !(-95.0..=500.0).contains(&value) {
                return Err("调价幅度必须在 -95% ~ 500% 之间".to_string());
            }
            conn.execute(
                "UPDATE inventory SET price=ROUND(price*(1.0+?1/100.0), 2), updated_at=CURRENT_TIMESTAMP
                 WHERE medicine_id IN (SELECT id FROM medicines WHERE category=?2) AND price > 0",
                params![value, &category],
            )
        }
        _ => return Err(format!("未知调价模式: {mode}")),
    }
    .map_err(|e| format!("批量调价失败: {e}"))?;
    if affected == 0 {
        return Err(format!("分类「{category}」下没有可调价的库存批次"));
    }
    log_operation(
        &conn,
        "UPDATE",
        "inventory",
        0,
        &format!(
            "按分类「{category}」批量调价（{mode} {value}），影响 {affected} 个批次{}",
            operator
                .as_deref()
                .map(|o| format!("，操作人 {o}"))
                .unwrap_or_default()
        ),
    )?;
    Ok(affected as i64)
}

/// 效期预警：查询指定天数内到期的批次（默认 30 天）
#[tauri::command]
pub fn list_expiring_batches(
    days: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<ExpiringBatch>, String> {
    let conn = state.lock()?;
    let days = days.unwrap_or(30).clamp(1, 365);

    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.medicine_id, m.name, i.batch_no, i.expiry_date,
                    i.quantity, i.unit, i.price
             FROM inventory i
             JOIN medicines m ON i.medicine_id = m.id
             WHERE i.expiry_date IS NOT NULL
               AND i.expiry_date != ''
               AND date(i.expiry_date) <= date('now', 'localtime', ?1)
               AND i.quantity > 0
             ORDER BY i.expiry_date ASC",
        )
        .map_err(|e| e.to_string())?;
    let days_str = format!("+{days} days");
    let rows = stmt
        .query_map(params![&days_str], |row| {
            Ok(ExpiringBatch {
                id: row.get(0)?,
                medicine_id: row.get(1)?,
                medicine_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                batch_no: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                expiry_date: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                quantity: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                unit: row
                    .get::<_, Option<String>>(6)?
                    .unwrap_or_else(|| "g".to_string()),
                price: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ==================== 处方管理 ====================

/// 处方列表（含明细，支持按患者/诊断搜索 + 日期范围筛选）
#[tauri::command]
pub fn list_prescriptions(
    keyword: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<PrescriptionWithItems>, String> {
    let conn = state.lock()?;
    let limit = limit.unwrap_or(100).clamp(1, 1000);

    let mut sql = String::from(
        "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount, created_by, created_at, patient_id, dosage_count, usage_method FROM prescriptions WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(kw) = &keyword {
        if !kw.is_empty() {
            sql.push_str(" AND (patient_name LIKE ? OR diagnosis LIKE ?)");
            let pat = format!("%{kw}%");
            pv.push(SqlValue::Text(pat.clone()));
            pv.push(SqlValue::Text(pat));
        }
    }
    // 日期过滤用半开区间 [start, end+1day) 并直接比较 created_at，
    // 避免对列包 date() 函数导致 idx_prescriptions_created_at 失效。
    //
    // 时间口径约定（v1.13.0 修正，见 docs/ARCHITECTURE.md「时间口径」）：
    // - prescriptions.created_at = 业务日期，存**本地墙上时间**（前端 DatePicker 原样传入）；
    // - payments.paid_at / inventory_history.created_at / *_updated_at = 审计时间戳，存 UTC；
    // - 业务日期只做本地日期比较，不再经 'utc'/'localtime' 转换，否则整体偏移时区差（中国 +8h）。
    if let Some(sd) = &start_date {
        if !sd.is_empty() {
            sql.push_str(" AND created_at >= ?");
            pv.push(SqlValue::Text(sd.clone()));
        }
    }
    if let Some(ed) = &end_date {
        if !ed.is_empty() {
            sql.push_str(" AND created_at < datetime(?, '+1 day')");
            pv.push(SqlValue::Text(ed.clone()));
        }
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    pv.push(SqlValue::Integer(limit));

    let prescriptions: Vec<Prescription> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), map_prescription_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    // 收集所有处方 id（过滤掉 id 为 None 的异常数据，避免 panic）
    let ids: Vec<i64> = prescriptions.iter().filter_map(|p| p.id).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    // 一次性查询所有处方明细（IN 批量查询，消除 N+1）
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let items_sql = format!(
        "SELECT id, prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id FROM prescription_items WHERE prescription_id IN ({placeholders}) ORDER BY id ASC"
    );
    let id_params: Vec<SqlValue> = ids.iter().map(|id| SqlValue::Integer(*id)).collect();
    let all_items: Vec<PrescriptionItem> = {
        let mut stmt = conn.prepare(&items_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(
                params_from_iter(id_params.iter()),
                map_prescription_item_row,
            )
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    // 按 prescription_id 分组
    let mut items_map: std::collections::HashMap<i64, Vec<PrescriptionItem>> =
        std::collections::HashMap::new();
    for item in all_items {
        if let Some(pid) = item.prescription_id {
            items_map.entry(pid).or_default().push(item);
        }
    }

    // 一次性查询收款状态（IN 批量查询）：payment_id 为 None 表示未收款
    let mut payment_map: std::collections::HashMap<i64, (i64, String)> =
        std::collections::HashMap::new();
    if !ids.is_empty() {
        let pay_sql = format!(
            "SELECT prescription_id, id, method FROM payments WHERE prescription_id IN ({placeholders})"
        );
        let mut pay_stmt = conn.prepare(&pay_sql).map_err(|e| e.to_string())?;
        let pay_rows = pay_stmt
            .query_map(params_from_iter(ids.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for r in pay_rows {
            let (pid, pay_id, method) = r.map_err(|e| e.to_string())?;
            payment_map.insert(pid, (pay_id, method));
        }
    }

    // 组装结果
    let result = prescriptions
        .into_iter()
        .map(|p| {
            let pid = p.id.unwrap_or(0);
            let items = items_map.remove(&pid).unwrap_or_default();
            let payment = payment_map.get(&pid);
            PrescriptionWithItems {
                prescription: p,
                items,
                payment_id: payment.map(|(id, _)| *id),
                payment_method: payment.map(|(_, m)| m.clone()),
            }
        })
        .collect();
    Ok(result)
}

/// 创建处方（事务：写处方头 + 明细 + 扣减库存 + 库存历史）
#[tauri::command]
pub fn create_prescription(
    input: CreatePrescriptionInput,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    let conn = state.lock()?;
    create_prescription_impl(&conn, input)
}

/// create_prescription 的可测核心（同上事务语义），供单元测试直接调用
fn create_prescription_impl(
    conn: &Connection,
    input: CreatePrescriptionInput,
) -> Result<i64, String> {
    if input.items.is_empty() {
        return Err("处方至少需要一味药材".to_string());
    }
    // 校验每个明细的数量与价格合法性，防止前端传入 0/负数
    for item in &input.items {
        if item.quantity <= 0.0 {
            return Err(format!("药材 '{}' 数量必须大于 0", item.medicine_name));
        }
        if item.price < 0.0 {
            return Err(format!("药材 '{}' 单价不能为负", item.medicine_name));
        }
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let p = input.prescription;

    // patient_id 关联校验：传入时必须存在于患者档案，防止悬挂外键
    if let Some(pid) = p.patient_id {
        let exists: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM patients WHERE id=?1",
                params![pid],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if exists == 0 {
            return Err(format!("患者档案 id={pid} 不存在，无法关联"));
        }
    }

    // 帖数：缺省 1，限制 1..=1000（防误传导致巨额扣减）
    let dosage_count = p.dosage_count.clamp(1, 1000);

    // 服务端强制重新计算总金额，防止前端传入不一致数据
    // 注意：使用 round_amount 避免浮点精度累积
    let total: f64 = input
        .items
        .iter()
        .map(|i| round_amount(i.quantity * i.price))
        .sum::<f64>();
    // 总金额 = 单帖合计 × 帖数（明细 quantity 为单帖用量）
    let total = round_amount(total * dosage_count as f64);
    // 开方日期：一律写入**本地墙上时间**（业务日期口径）。
    // 前端 DatePicker 传入本地时间串；未提供时由后端取当前本地时间补全，
    // 不再依赖列默认值 CURRENT_TIMESTAMP —— 那是 UTC，会与业务日期口径混存
    // （v1.13.0 修复：历史版本中空值分支写入 UTC，导致日结/统计整体偏移时区差）。
    let created_at = match p.created_at.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => normalize_local_datetime(raw)?,
        None => chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };

    tx.execute(
        "INSERT INTO prescriptions (patient_id, patient_name, patient_age, patient_gender, diagnosis, total_amount, created_by, created_at, dosage_count, usage_method) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            p.patient_id,
            &p.patient_name,
            p.patient_age,
            &p.patient_gender,
            &p.diagnosis,
            total,
            &p.created_by,
            &created_at,
            dosage_count,
            &p.usage_method,
        ],
    )
    .map_err(|e| format!("创建处方失败: {e}"))?;
    let prescription_id = tx.last_insert_rowid();

    for item in &input.items {
        // FEFO 跨批次扣减库存：按 单帖用量 × 帖数 出库
        let demand = item.quantity * dosage_count as f64;
        let batches = select_batches_fefo(&tx, item.medicine_id, demand)
            .map_err(|e| format!("药材 '{}' {}", item.medicine_name, e))?;

        // 取第一个扣减批次作为处方明细的 batch_id（主要批次，用于列表展示参考）
        let primary_batch_id = batches.first().map(|b| b.batch_id);

        // 服务端重算 amount = quantity * price，防止前端传入不一致数据
        // 使用 round_amount 避免浮点精度问题
        let server_amount = round_amount(item.quantity * item.price);

        tx.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                prescription_id,
                item.medicine_id,
                &item.medicine_name,
                item.quantity,
                &item.unit,
                item.price,
                server_amount,
                primary_batch_id,
            ],
        )
        .map_err(|e| format!("写入处方明细失败: {e}"))?;
        let item_id = tx.last_insert_rowid();

        // 逐批次扣减库存 + 写出库历史 + 记录扣减明细（用于删除时精确回扣）
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .map_err(|e| format!("扣减库存失败: {e}"))?;

            tx.execute(
                "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    item.medicine_id,
                    &item.medicine_name,
                    "出库",
                    b.deduct,
                    b.price,
                    // 与处方明细口径一致：金额入库前四舍五入到分，避免浮点尾差（P2 修复）
                    round_amount(b.deduct * b.price),
                    &p.created_by,
                    "处方出库",
                    b.batch_id,
                ],
            )
            .map_err(|e| e.to_string())?;

            // 记录批次扣减明细，删除处方时按此精确回扣
            tx.execute(
                "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price) VALUES (?1,?2,?3,?4)",
                params![item_id, b.batch_id, b.deduct, b.price],
            )
            .map_err(|e| format!("写入批次扣减明细失败: {e}"))?;
        }
    }

    log_operation(
        &tx,
        "CREATE",
        "prescription",
        prescription_id,
        &format!("创建处方: 患者 {}（{} 帖）", p.patient_name, dosage_count),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(prescription_id)
}

// ---- delete_prescription 辅助函数 ----
//
// 将原 132 行、6 层嵌套的 delete_prescription 拆分为 7 个聚焦的小函数：
// - fetch_prescription_items / fetch_batch_deductions：查询
// - find_fallback_batch_id / batch_exists：批次定位
// - restore_stock_to_batch / insert_refund_history：写库存与历史
// - restore_old_data_stock / restore_new_data_stock：两条回扣路径
// 主函数降为 ~25 行、最深 2 层（函数 → for → if/else → 调用 helper）。

/// 查询处方明细列表：(medicine_id, medicine_name, quantity)
fn fetch_prescription_items(
    tx: &Connection,
    prescription_id: i64,
) -> Result<Vec<(i64, String, f64)>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT medicine_id, medicine_name, quantity FROM prescription_items WHERE prescription_id=?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![prescription_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 查询某处方明细的批次扣减明细：(batch_id, quantity, price)
fn fetch_batch_deductions(
    tx: &Connection,
    prescription_id: i64,
    medicine_id: i64,
) -> Result<Vec<(i64, f64, f64)>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT pib.batch_id, pib.quantity, pib.price
             FROM prescription_item_batches pib
             JOIN prescription_items pi ON pib.prescription_item_id = pi.id
             WHERE pi.prescription_id = ?1 AND pi.medicine_id = ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![prescription_id, medicine_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 查找回扣目标批次：优先"初始库存"，否则第一个批次
fn find_fallback_batch_id(tx: &Connection, medicine_id: i64) -> Result<Option<i64>, String> {
    tx.query_row(
        "SELECT id FROM inventory WHERE medicine_id=?1 ORDER BY CASE WHEN batch_no='初始库存' THEN 0 ELSE 1 END, id ASC LIMIT 1",
        params![medicine_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 检查指定批次是否仍存在
fn batch_exists(tx: &Connection, batch_id: i64) -> Result<bool, String> {
    let exists: Option<i64> = tx
        .query_row(
            "SELECT id FROM inventory WHERE id=?1",
            params![batch_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(exists.is_some())
}

/// 给指定批次加回库存
fn restore_stock_to_batch(tx: &Connection, batch_id: i64, qty: f64) -> Result<(), String> {
    tx.execute(
        "UPDATE inventory SET quantity = quantity + ?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
        params![qty, batch_id],
    )
    .map_err(|e| format!("回扣库存失败: {e}"))?;
    Ok(())
}

/// 写入一条退库历史（total_amount = qty * price）
fn insert_refund_history(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    qty: f64,
    price: f64,
    notes: &str,
    batch_id: Option<i64>,
) -> Result<(), String> {
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, medicine_name, "退库", qty, price, qty * price, "", notes, batch_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 老数据回扣（009 迁移前无批次扣减明细）：整量回扣到"初始库存"或第一个批次
///
/// 退库历史 price/total_amount 记为 0（无原始价格信息），batch_id 记实际回扣目标。
/// 若该药材所有批次均已删除（find_fallback_batch_id 返回 None），自动创建一个
/// "退库恢复"批次接收回扣库存，避免库存数据静默丢失。
fn restore_old_data_stock(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    total_qty: f64,
) -> Result<(), String> {
    let actual_batch_id = match find_fallback_batch_id(tx, medicine_id)? {
        Some(bid) => {
            restore_stock_to_batch(tx, bid, total_qty)?;
            bid
        }
        None => create_recovery_batch(tx, medicine_id, total_qty)?,
    };
    // 老数据无原始价格，记 0 以保持金额可追溯
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, medicine_name, "退库", total_qty, 0.0, 0.0, "", "删除处方回扣(老数据)", actual_batch_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 创建"退库恢复"批次接收回扣量（该药材所有批次均已删除时的兜底，避免库存静默丢失）
fn create_recovery_batch(tx: &Connection, medicine_id: i64, qty: f64) -> Result<i64, String> {
    tx.execute(
        "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price, min_stock) VALUES (?1, '退库恢复', NULL, NULL, ?2, 'g', 0, 0)",
        params![medicine_id, qty],
    )
    .map_err(|e| format!("创建退库恢复批次失败: {e}"))?;
    Ok(tx.last_insert_rowid())
}

/// 新数据回扣：按批次扣减明细逐条精确回扣
///
/// 原批次仍存在则回扣到原批次；原批次已删则回扣到"初始库存"或第一个批次；
/// 全部批次均已删除时懒创建一个"退库恢复"批次接收全部回扣量。
/// 退库历史 batch_id 记原始扣减批次（即使实际回扣到 fallback），保持可追溯。
fn restore_new_data_stock(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    pib_rows: &[(i64, f64, f64)],
) -> Result<(), String> {
    let mut recovery_batch: Option<i64> = None;
    for (batch_id, qty, price) in pib_rows {
        let target = if batch_exists(tx, *batch_id)? {
            Some(*batch_id)
        } else if let Some(bid) = find_fallback_batch_id(tx, medicine_id)? {
            Some(bid)
        } else {
            if recovery_batch.is_none() {
                recovery_batch = Some(create_recovery_batch(tx, medicine_id, 0.0)?);
            }
            recovery_batch
        };
        if let Some(bid) = target {
            restore_stock_to_batch(tx, bid, *qty)?;
        }
        // 历史记录使用原扣减批次与价格，保持金额可追溯
        insert_refund_history(
            tx,
            medicine_id,
            medicine_name,
            *qty,
            *price,
            "删除处方回扣",
            Some(*batch_id),
        )?;
    }
    Ok(())
}

/// 回扣处方占用的全部库存（删除处方时调用，命令与测试共用）
///
/// - 新数据（有批次扣减明细）：按明细精确回扣。
///   批次扣减明细按 (处方, 药材) 聚合、覆盖该药材的全部明细行，
///   因此同一药材出现多行时必须按药材去重，只回扣一次，否则库存虚增。
/// - 老数据（009 迁移前无明细记录）：各明细行独立整量回扣到 fallback 批次。
fn restore_prescription_stock(tx: &Connection, prescription_id: i64) -> Result<(), String> {
    let items = fetch_prescription_items(tx, prescription_id)?;
    let mut restored_via_pib: HashSet<i64> = HashSet::new();
    for (medicine_id, medicine_name, total_qty) in &items {
        let pib_rows = fetch_batch_deductions(tx, prescription_id, *medicine_id)?;
        if pib_rows.is_empty() {
            restore_old_data_stock(tx, *medicine_id, medicine_name, *total_qty)?;
        } else if restored_via_pib.insert(*medicine_id) {
            restore_new_data_stock(tx, *medicine_id, medicine_name, &pib_rows)?;
        }
    }
    Ok(())
}

/// 删除处方（事务：回扣库存 + 记录退库历史 + 级联删除明细）
#[tauri::command]
pub fn delete_prescription(id: i64, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    delete_prescription_impl(&conn, id)
}

/// delete_prescription 的可测核心
fn delete_prescription_impl(conn: &Connection, id: i64) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    // 校验处方存在，避免删除不存在的处方产生误导性审计日志
    let exists: Option<i64> = tx
        .query_row(
            "SELECT id FROM prescriptions WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err(format!("处方 id={id} 不存在"));
    }

    restore_prescription_stock(&tx, id)?;

    // 收款记录处理：删除处方同时作废收款（若有），提示线下退款
    let paid_amount: Option<f64> = tx
        .query_row(
            "SELECT amount FROM payments WHERE prescription_id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM payments WHERE prescription_id=?1", params![id])
        .map_err(|e| e.to_string())?;

    // 删除关联表明细、处方明细与处方（关联表 ON DELETE CASCADE 会自动清理 pib，但显式删更安全）
    tx.execute(
        "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM prescription_items WHERE prescription_id=?1",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM prescriptions WHERE id=?1", params![id])
        .map_err(|e| format!("删除处方失败: {e}"))?;
    let paid_note = match paid_amount {
        Some(a) => format!("，已同时作废收款 ¥{a:.2}（如已收现金请线下退款）"),
        None => String::new(),
    };
    log_operation(
        &tx,
        "DELETE",
        "prescription",
        id,
        &format!("删除处方（回扣库存）{paid_note}"),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

// ==================== 客户管理（患者档案） ====================

/// 患者列表（支持按姓名/电话搜索）
#[tauri::command]
pub fn list_patients(
    keyword: Option<String>,
    state: State<'_, DbState>,
) -> Result<Vec<Patient>, String> {
    let conn = state.lock()?;
    let mut sql = String::from(
        "SELECT id, name, gender, age, phone, address, allergy, medical_history, notes, created_at, updated_at FROM patients WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(kw) = &keyword {
        if !kw.is_empty() {
            sql.push_str(" AND (name LIKE ? OR phone LIKE ?)");
            let pat = format!("%{kw}%");
            pv.push(SqlValue::Text(pat.clone()));
            pv.push(SqlValue::Text(pat));
        }
    }
    sql.push_str(" ORDER BY id DESC");

    let patients: Vec<Patient> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), map_patient_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(patients)
}

/// 获取单条患者档案
#[tauri::command]
pub fn get_patient(id: i64, state: State<'_, DbState>) -> Result<Patient, String> {
    let conn = state.lock()?;
    conn.query_row(
        "SELECT id, name, gender, age, phone, address, allergy, medical_history, notes, created_at, updated_at FROM patients WHERE id=?1",
        params![id],
        map_patient_row,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("患者 id={id} 不存在"))
}

/// 新增患者档案
#[tauri::command]
pub fn create_patient(patient: Patient, state: State<'_, DbState>) -> Result<i64, String> {
    if patient.name.trim().is_empty() {
        return Err("患者姓名不能为空".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO patients (name, gender, age, phone, address, allergy, medical_history, notes) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            &patient.name,
            &patient.gender,
            patient.age,
            &patient.phone,
            &patient.address,
            &patient.allergy,
            &patient.medical_history,
            &patient.notes,
        ],
    )
    .map_err(|e| format!("创建患者失败: {e}"))?;
    let id = tx.last_insert_rowid();
    log_operation(
        &tx,
        "CREATE",
        "patient",
        id,
        &format!("创建患者: {}", patient.name),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(id)
}

/// 更新患者档案
#[tauri::command]
pub fn update_patient(patient: Patient, state: State<'_, DbState>) -> Result<(), String> {
    let id = patient.id.ok_or("患者ID不能为空".to_string())?;
    if patient.name.trim().is_empty() {
        return Err("患者姓名不能为空".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE patients SET name=?1, gender=?2, age=?3, phone=?4, address=?5, allergy=?6, medical_history=?7, notes=?8, updated_at=CURRENT_TIMESTAMP WHERE id=?9",
        params![
            &patient.name,
            &patient.gender,
            patient.age,
            &patient.phone,
            &patient.address,
            &patient.allergy,
            &patient.medical_history,
            &patient.notes,
            id,
        ],
    )
    .map_err(|e| format!("更新患者失败: {e}"))?;
    // 客户改名时同步其名下已关联处方（patient_id 匹配）的姓名快照，保持归档展示一致；
    // 未关联的历史处方保持原姓名（就诊时点的准确快照）
    let renamed = tx
        .execute(
            "UPDATE prescriptions SET patient_name=?1 WHERE patient_id=?2 AND patient_name<>?1",
            params![&patient.name, id],
        )
        .map_err(|e| format!("同步处方患者姓名失败: {e}"))?;
    log_operation(
        &tx,
        "UPDATE",
        "patient",
        id,
        &format!("更新患者: {}（同步处方姓名 {renamed} 条）", patient.name),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(())
}

/// 删除患者档案
///
/// 安全检查：若患者有关联处方记录，禁止删除（保留审计轨迹）
#[tauri::command]
pub fn delete_patient(id: i64, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let name: Option<String> = tx
        .query_row(
            "SELECT name FROM patients WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    let name = name.ok_or_else(|| format!("患者 id={id} 不存在"))?;

    // 检查是否有关联处方记录（patient_id 强关联，或历史数据按姓名匹配）
    let prescription_count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM prescriptions WHERE patient_name=?1 OR patient_id=?2",
            params![&name, id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    if prescription_count > 0 {
        return Err(format!(
            "该患者有 {prescription_count} 张处方记录，无法删除。建议保留患者档案以维持审计轨迹"
        ));
    }

    tx.execute("DELETE FROM patients WHERE id=?1", params![id])
        .map_err(|e| format!("删除患者失败: {e}"))?;
    log_operation(&tx, "DELETE", "patient", id, &format!("删除患者: {}", name))?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    Ok(())
}

/// 查询某患者的处方历史（patient_id 强关联，姓名兜底匹配未关联的历史数据）
#[tauri::command]
pub fn get_patient_prescriptions(
    id: i64,
    name: String,
    state: State<'_, DbState>,
) -> Result<Vec<Prescription>, String> {
    let conn = state.lock()?;
    let prescriptions: Vec<Prescription> = {
        let mut stmt = conn.prepare(
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount, created_by, created_at, patient_id, dosage_count, usage_method
             FROM prescriptions
             WHERE patient_id = ?1 OR (patient_id IS NULL AND patient_name = ?2)
             ORDER BY id DESC",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![id, &name], map_prescription_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(prescriptions)
}

/// 患者统计数据：处方数、总金额、首诊/末诊日期（patient_id 强关联，姓名兜底）
#[tauri::command]
pub fn get_patient_statistics(
    id: i64,
    name: String,
    state: State<'_, DbState>,
) -> Result<PatientStatistics, String> {
    let conn = state.lock()?;
    let (prescription_count, total_amount, first_visit, last_visit): (
        i64,
        f64,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_amount),0), MIN(created_at), MAX(created_at)
             FROM prescriptions
             WHERE patient_id = ?1 OR (patient_id IS NULL AND patient_name = ?2)",
            params![id, &name],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| format!("查询患者统计失败: {e}"))?;
    Ok(PatientStatistics {
        prescription_count,
        total_amount,
        first_visit,
        last_visit,
    })
}

// ==================== 应用设置与我的方剂 ====================

/// 读取全部应用设置（诊所抬头等，键值对）
#[tauri::command]
pub fn get_app_settings(state: State<'_, DbState>) -> Result<Vec<AppSetting>, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare("SELECT key, value FROM app_settings ORDER BY key")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(AppSetting {
                key: row.get(0)?,
                value: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 写入单个应用设置（clinic_name / clinic_address / clinic_phone 等）
#[tauri::command]
pub fn set_app_setting(
    key: String,
    value: String,
    state: State<'_, DbState>,
) -> Result<(), String> {
    if key.trim().is_empty() {
        return Err("设置键不能为空".to_string());
    }
    let conn = state.lock()?;
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![&key, &value],
    )
    .map_err(|e| format!("写入设置失败: {e}"))?;
    Ok(())
}

/// 我的方剂列表（医生个人习惯方，按更新时间倒序）
#[tauri::command]
pub fn list_my_templates(state: State<'_, DbState>) -> Result<Vec<MyTemplate>, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare("SELECT id, name, description, indication, items FROM my_templates ORDER BY updated_at DESC, id DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<i64>>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        let (id, name, description, indication, items_str) = r.map_err(|e| e.to_string())?;
        let items: serde_json::Value =
            serde_json::from_str(&items_str).unwrap_or(serde_json::Value::Array(vec![]));
        out.push(MyTemplate {
            id,
            name,
            description,
            indication,
            items,
        });
    }
    Ok(out)
}

/// 保存我的方剂（同名覆盖更新），返回模板 id
#[tauri::command]
pub fn save_my_template(
    name: String,
    description: String,
    indication: String,
    items_json: String,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("方剂名称不能为空".to_string());
    }
    let items: serde_json::Value =
        serde_json::from_str(&items_json).map_err(|e| format!("明细数据格式错误: {e}"))?;
    if items.as_array().map(|a| a.is_empty()).unwrap_or(true) {
        return Err("至少需要一味药材".to_string());
    }
    let conn = state.lock()?;
    conn.execute(
        "INSERT INTO my_templates (name, description, indication, items) VALUES (?1,?2,?3,?4)
         ON CONFLICT(name) DO UPDATE SET
           description=excluded.description,
           indication=excluded.indication,
           items=excluded.items,
           updated_at=CURRENT_TIMESTAMP",
        params![&name, &description, &indication, &items_json],
    )
    .map_err(|e| format!("保存我的方剂失败: {e}"))?;
    let id = conn.last_insert_rowid();
    log_operation(
        &conn,
        "CREATE",
        "my_template",
        id,
        &format!("保存我的方剂: {name}"),
    )?;
    Ok(id)
}

/// 删除我的方剂
#[tauri::command]
pub fn delete_my_template(id: i64, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    let changed = conn
        .execute("DELETE FROM my_templates WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err(format!("我的方剂 id={id} 不存在"));
    }
    log_operation(
        &conn,
        "DELETE",
        "my_template",
        id,
        &format!("删除我的方剂 id={id}"),
    )?;
    Ok(())
}

// ==================== 收款与日结 ====================

/// 收款方式白名单（前端展示映射：现金/微信/支付宝/转账/其他）
const PAYMENT_METHODS: &[&str] = &["cash", "wechat", "alipay", "transfer", "other"];

/// 记录收款（一个处方一条收款记录；重复调用为修改金额/方式，保留首次 paid_at）
#[tauri::command]
pub fn record_payment(
    prescription_id: i64,
    amount: f64,
    method: String,
    operator: Option<String>,
    notes: Option<String>,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    let conn = state.lock()?;
    record_payment_impl(&conn, prescription_id, amount, method, operator, notes)
}

/// record_payment 的可测核心
fn record_payment_impl(
    conn: &Connection,
    prescription_id: i64,
    amount: f64,
    method: String,
    operator: Option<String>,
    notes: Option<String>,
) -> Result<i64, String> {
    if !PAYMENT_METHODS.contains(&method.as_str()) {
        return Err(format!("未知收款方式: {method}"));
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let (patient, receivable): (String, f64) = tx
        .query_row(
            "SELECT patient_name, total_amount FROM prescriptions WHERE id=?1",
            params![prescription_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("处方 id={prescription_id} 不存在"))?;

    // 实收金额校验（P1 修复）：
    // - 0 元收款会让「待收」判定（NOT EXISTS payments）误认为已结清，必须在入口拒绝；
    // - 超过应收金额说明录入有误（抹零只允许向下），宁可报错也不写脏账。
    // 0.01 容差用于兼容浮点显示与四舍五入。
    if amount <= 0.0 {
        return Err("收款金额必须大于 0（0 元收款会被误判为已结清）".to_string());
    }
    if amount > receivable + 0.01 {
        return Err(format!(
            "收款金额不能超过应收金额 ¥{receivable:.2}（实收 ¥{amount:.2}）"
        ));
    }

    // 一个处方一条收款记录：重复录入视为修改金额/方式；
    // paid_at 保留首次收款时间，避免「修改金额」把收入挪到别的日结日。
    tx.execute(
        "INSERT INTO payments (prescription_id, amount, method, operator, notes) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(prescription_id) DO UPDATE SET
           amount=excluded.amount, method=excluded.method,
           operator=excluded.operator, notes=excluded.notes",
        params![prescription_id, amount, &method, operator, notes],
    )
    .map_err(|e| format!("记录收款失败: {e}"))?;

    // UPDATE 分支下 last_insert_rowid() 返回的是旧 rowid（可能是别处插入的值），
    // 必须按 prescription_id 回查真实主键（016 迁移已保证 UNIQUE）
    let id: i64 = tx
        .query_row(
            "SELECT id FROM payments WHERE prescription_id=?1",
            params![prescription_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("读取收款记录失败: {e}"))?;
    let op = operator.as_deref().unwrap_or("");
    log_operation(
        &tx,
        "CREATE",
        "payment",
        id,
        &format!(
            "收款: 患者 {patient} 处方#{prescription_id}（应收 ¥{receivable:.2}）实收 ¥{amount:.2} [{method}]{}",
            if op.is_empty() { String::new() } else { format!(" 操作人 {op}") }
        ),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// 收款日结：指定日期（本地日期 YYYY-MM-DD）的收款汇总与明细
#[tauri::command]
pub fn get_daily_settlement(
    date: String,
    state: State<'_, DbState>,
) -> Result<DailySettlement, String> {
    let conn = state.lock()?;
    get_daily_settlement_impl(&conn, date)
}

/// get_daily_settlement 的可测核心
fn get_daily_settlement_impl(conn: &Connection, date: String) -> Result<DailySettlement, String> {
    validate_ymd(&date, "日期")?;
    let end = format!("{date} 23:59:59");

    // 已收明细：paid_at 是 **UTC 审计时间戳**，而用户传入的是本地日期，
    // 因此用 datetime(?, 'utc') 把本地日期换算成 UTC 边界，再做半开区间比较
    let mut items: Vec<SettlementItem> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT pay.id, pay.prescription_id, p.patient_name, pay.amount, pay.method, pay.paid_at, pay.operator
                 FROM payments pay JOIN prescriptions p ON p.id = pay.prescription_id
                 WHERE pay.paid_at >= datetime(?1, 'utc') AND pay.paid_at <= datetime(?2, 'utc')
                 ORDER BY pay.id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&date, &end], |row| {
                Ok(SettlementItem {
                    payment_id: row.get(0)?,
                    prescription_id: row.get(1)?,
                    patient_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    amount: row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                    method: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    paid_at: row.get(5)?,
                    operator: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                })
            })
            .map_err(|e| e.to_string())?;
        for r in rows {
            items.push(r.map_err(|e| e.to_string())?);
        }
    }

    // 按方式小计（基于已查明细汇总，避免二次查询）
    let received_total = round_amount(items.iter().map(|i| i.amount).sum());
    let received_count = items.len() as i64;
    let mut by_method: Vec<PaymentMethodSummary> = Vec::new();
    for i in &items {
        if let Some(m) = by_method.iter_mut().find(|m| m.method == i.method) {
            m.count += 1;
            m.total_amount = round_amount(m.total_amount + i.amount);
        } else {
            by_method.push(PaymentMethodSummary {
                method: i.method.clone(),
                count: 1,
                total_amount: round_amount(i.amount),
            });
        }
    }
    by_method.sort_by(|a, b| {
        b.total_amount
            .partial_cmp(&a.total_amount)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // 当日开方未收款（挂账/待收）：created_at 为本地业务日期，直接按本地日期比较；
    // 判定条件是「没有收款记录」，因此 0 元收款会被视为已结清（见 P1 遗留问题清单）
    let (pending_count, pending_total): (i64, f64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_amount),0)
             FROM prescriptions p
             WHERE date(p.created_at) = date(?1)
               AND NOT EXISTS (SELECT 1 FROM payments pay WHERE pay.prescription_id = p.id)",
            params![&date],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("查询待收汇总失败: {e}"))?;

    Ok(DailySettlement {
        date,
        received_count,
        received_total,
        pending_count,
        pending_total: round_amount(pending_total),
        by_method,
        items,
    })
}

/// 是否全新安装（无患者且无处方）：用于首次使用向导
#[tauri::command]
pub fn is_fresh_install(state: State<'_, DbState>) -> Result<bool, String> {
    let conn = state.lock()?;
    let patients: i64 = conn
        .query_row("SELECT COUNT(*) FROM patients", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let prescriptions: i64 = conn
        .query_row("SELECT COUNT(*) FROM prescriptions", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(patients == 0 && prescriptions == 0)
}

// ==================== 看板与统计 ====================

/// 首页看板数据
#[tauri::command]
pub fn get_dashboard_data(state: State<'_, DbState>) -> Result<DashboardData, String> {
    let conn = state.lock()?;

    let medicine_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM medicines", (), |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let prescription_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM prescriptions", (), |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let total_stock_value: f64 = conn
        .query_row(
            "SELECT COALESCE(SUM(quantity*price),0) FROM inventory",
            (),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let low_stock_count: i64 = conn
        .query_row(
            // 与 low_stock_list 使用同一聚合键（medicine_id+name+unit），
            // 否则同一药材批次单位不同时两处行数对不上
            "SELECT COUNT(*) FROM (
                SELECT i.medicine_id, m.name, i.unit,
                       SUM(i.quantity) as total_qty, MIN(i.min_stock) as min_threshold
                FROM inventory i JOIN medicines m ON i.medicine_id=m.id
                GROUP BY i.medicine_id, m.name, i.unit
                HAVING total_qty <= min_threshold
            )",
            (),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    let low_stock_list: Vec<LowStockItem> = {
        let mut stmt = conn.prepare(
            "SELECT i.medicine_id, m.name, SUM(i.quantity) as total_qty, MIN(i.min_stock) as min_threshold, i.unit
             FROM inventory i JOIN medicines m ON i.medicine_id=m.id
             GROUP BY i.medicine_id, m.name, i.unit
             HAVING total_qty <= min_threshold
             ORDER BY (total_qty - min_threshold) ASC LIMIT 20",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(LowStockItem {
                    medicine_id: row.get(0)?,
                    medicine_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    quantity: row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    min_stock: row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                    unit: row
                        .get::<_, Option<String>>(4)?
                        .unwrap_or_else(|| "g".to_string()),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    let recent_prescriptions: Vec<Prescription> = {
        let mut stmt = conn.prepare(
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount, created_by, created_at, patient_id, dosage_count, usage_method
             FROM prescriptions ORDER BY id DESC LIMIT 10",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), map_prescription_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    // 今日开方数与销售收入。created_at 是**本地业务日期**（见 create_prescription），
    // 直接与本地「今天」的日期比较即可；不能再套 'localtime'（本地时间再转本地会二次偏移）
    let (today_prescription_count, today_revenue): (i64, f64) = {
        let mut stmt = conn
            .prepare(
                "SELECT COUNT(*), COALESCE(SUM(total_amount), 0)
             FROM prescriptions
             WHERE date(created_at) = date('now', 'localtime')",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_row((), |row| Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?)))
            .map_err(|e| e.to_string())?
    };

    // 近 7 天每日营收与处方数趋势（供前端趋势图使用；分组日期同为本地口径）
    let daily_trend: Vec<DashboardDailyTrend> = {
        let mut stmt = conn.prepare(
            "SELECT date(created_at) as d, COALESCE(SUM(total_amount),0), COUNT(*)
             FROM prescriptions
             WHERE date(created_at) BETWEEN date('now', 'localtime', '-6 days') AND date('now', 'localtime')
             GROUP BY d ORDER BY d ASC",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(DashboardDailyTrend {
                    date: row.get(0)?,
                    revenue: row.get(1)?,
                    prescription_count: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    Ok(DashboardData {
        medicine_count,
        prescription_count,
        total_stock_value,
        low_stock_count,
        low_stock_list,
        recent_prescriptions,
        today_prescription_count,
        today_revenue,
        daily_trend,
    })
}

/// 销售统计（按时间范围）
#[tauri::command]
pub fn get_statistics(
    start_date: String,
    end_date: String,
    state: State<'_, DbState>,
) -> Result<StatisticsData, String> {
    let conn = state.lock()?;

    let (prescription_count, total_amount): (i64, f64) = conn
        .query_row(
            // created_at 为本地业务日期，前端传入的也是本地日期区间，直接按日期比较
            "SELECT COUNT(*), COALESCE(SUM(total_amount),0) FROM prescriptions WHERE date(created_at) BETWEEN date(?1) AND date(?2)",
            params![&start_date, &end_date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;

    let medicine_kinds: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT pi.medicine_id)
             FROM prescription_items pi JOIN prescriptions p ON pi.prescription_id=p.id
             WHERE date(p.created_at) BETWEEN date(?1) AND date(?2)",
            params![&start_date, &end_date],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    let avg_amount = if prescription_count > 0 {
        total_amount / prescription_count as f64
    } else {
        0.0
    };
    let summary = StatisticsSummary {
        prescription_count,
        total_amount,
        medicine_kinds,
        avg_amount,
    };

    let top_medicines: Vec<TopMedicine> = {
        let mut stmt = conn
            .prepare(
                "SELECT pi.medicine_name, SUM(pi.quantity) AS q, SUM(pi.amount) AS amt
             FROM prescription_items pi JOIN prescriptions p ON pi.prescription_id=p.id
             WHERE date(p.created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY pi.medicine_name ORDER BY amt DESC LIMIT 10",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&start_date, &end_date], |row| {
                Ok(TopMedicine {
                    medicine_name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    total_quantity: row.get::<_, Option<f64>>(1)?.unwrap_or(0.0),
                    total_amount: row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    let daily_trend: Vec<DailyTrend> = {
        let mut stmt = conn
            .prepare(
                "SELECT date(created_at) AS d, COUNT(*) AS c, COALESCE(SUM(total_amount),0) AS a
             FROM prescriptions
             WHERE date(created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY d ORDER BY d ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&start_date, &end_date], |row| {
                Ok(DailyTrend {
                    date: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    prescription_count: row.get(1)?,
                    total_amount: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    Ok(StatisticsData {
        summary,
        top_medicines,
        daily_trend,
    })
}

/// 医师开方量统计：按开方人聚合的处方数与金额（指定日期区间，最多 20 名）
#[tauri::command]
pub fn get_doctor_stats(
    start_date: String,
    end_date: String,
    state: State<'_, DbState>,
) -> Result<Vec<DoctorStat>, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare(
            "SELECT COALESCE(NULLIF(created_by,''),'未署名') AS doctor,
                    COUNT(*) AS cnt,
                    COALESCE(SUM(total_amount),0) AS amt
             FROM prescriptions
             WHERE date(created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY doctor ORDER BY cnt DESC LIMIT 20",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![&start_date, &end_date], |row| {
            Ok(DoctorStat {
                created_by: row.get(0)?,
                prescription_count: row.get(1)?,
                total_amount: row.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ==================== 配伍禁忌 ====================

/// 检查处方药材列表的配伍禁忌（十八反、十九畏）
#[tauri::command]
pub fn check_compatibility(
    medicine_names: Vec<String>,
) -> Result<Vec<CompatibilityConflict>, String> {
    Ok(compatibility::check_compatibility(&medicine_names))
}

// ==================== 批量导入 / 导出 ====================

/// 把字符串安全解析为 f64，失败时返回默认值 0.0
///
/// 非有限值（inf/NaN）按解析失败处理：Rust 的 f64::from_str 接受 "inf"/"NaN"，
/// 直接入库会污染 SUM 统计或被绑定为 NULL，属于脏数据。
fn parse_f64_or(s: &Option<String>, default: f64) -> Result<f64, String> {
    match s {
        Some(v) if !v.trim().is_empty() => v
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("无法解析数值: '{v}'")),
        _ => Ok(default),
    }
}

/// 批量导入药材：事务内 UPSERT（已存在名称则更新药材与库存，否则新建）
#[tauri::command]
pub fn batch_import_medicines(
    records: Vec<MedicineImportRecord>,
    state: State<'_, DbState>,
) -> Result<BatchImportResult, String> {
    if records.is_empty() {
        return Err("导入数据不能为空".to_string());
    }
    let conn = state.lock()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let mut inserted: u32 = 0;
    let mut updated: u32 = 0;
    let mut errors: Vec<String> = Vec::new();

    // 本次导入的唯一标识（毫秒级时间戳），用于批次号前缀，避免同秒多次导入冲突
    let import_ts = chrono::Local::now().format("%Y%m%d%H%M%S%3f").to_string();

    // 批量预查：一次性获取所有已存在的同名药材 ID，消除 N+1 查询
    let names: Vec<String> = records
        .iter()
        .map(|r| r.name.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    let mut existing_map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if !names.is_empty() {
        let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
        let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
        let mut stmt = tx.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(name_params.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for r in rows {
            let (id, name) = r.map_err(|e| e.to_string())?;
            existing_map.insert(name, id);
        }
    }

    for (idx, rec) in records.iter().enumerate() {
        let row_no = idx + 1;
        let name = rec.name.trim().to_string();
        if name.is_empty() {
            errors.push(format!("第{row_no}行: 药材名称不能为空"));
            continue;
        }

        // 数值字段做类型转换保护
        let quantity = match parse_f64_or(&rec.quantity, 0.0) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): quantity {e}"));
                continue;
            }
        };
        let price = match parse_f64_or(&rec.price, 0.0) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): price {e}"));
                continue;
            }
        };
        let min_stock = match parse_f64_or(&rec.min_stock, 0.0) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): min_stock {e}"));
                continue;
            }
        };
        let unit = if rec.unit.trim().is_empty() {
            "g".to_string()
        } else {
            rec.unit.trim().to_string()
        };

        // 从预查 HashMap 中查找（消除 N+1 查询）
        let existing_id: Option<i64> = existing_map.get(&name).copied();

        let result = if let Some(id) = existing_id {
            // UPSERT：更新药材信息
            tx.execute(
                "UPDATE medicines SET alias=?1, category=?2, nature=?3, taste=?4, meridian=?5, efficacy=?6, indications=?7, usage=?8, dosage=?9, contraindication=?10, notes=?11, updated_at=CURRENT_TIMESTAMP WHERE id=?12",
                params![
                    &rec.alias, &rec.category, &rec.nature, &rec.taste, &rec.meridian,
                    &rec.efficacy, &rec.indications, &rec.usage, &rec.dosage,
                    &rec.contraindication, &rec.notes, id,
                ],
            )
            .map_err(|e| format!("更新药材 '{name}' 失败: {e}"))
            .and_then(|_| {
                // 批次改造：已有药材的新库存作为新批次入库（不再覆盖旧库存）
                // 用"导入批次-{导入时间戳}-{行号}"作为批次号，毫秒级时间戳避免跨导入冲突
                // 数量为 0/负时不建批次不写历史，避免多次导入后零数量批次污染库存列表
                if quantity <= 0.0 {
                    return Ok(());
                }
                let batch_no = format!("导入批次-{import_ts}-{row_no}");
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price, min_stock) VALUES (?1,?2,NULL,NULL,?3,?4,?5,?6)",
                    params![id, &batch_no, quantity, &unit, price, min_stock],
                ).map_err(|e| format!("创建库存批次失败: {e}"))?;
                let inv_id = tx.last_insert_rowid();
                // 写入库历史，保持审计轨迹完整
                tx.execute(
                    "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![id, &name, "入库", quantity, price, quantity * price, "批量导入", &batch_no, inv_id],
                ).map_err(|e| format!("写入导入历史失败: {e}"))?;
                Ok(())
            })
        } else {
            // 新建药材 + 库存（初始批次）
            tx.execute(
                "INSERT INTO medicines (name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    &name, &rec.alias, &rec.category, &rec.nature, &rec.taste, &rec.meridian,
                    &rec.efficacy, &rec.indications, &rec.usage, &rec.dosage,
                    &rec.contraindication, &rec.notes,
                ],
            )
            .map_err(|e| format!("创建药材 '{name}' 失败: {e}"))
            .and_then(|_| {
                let new_id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price, min_stock) VALUES (?1,'初始库存',NULL,NULL,?2,?3,?4,?5)",
                    params![new_id, quantity, &unit, price, min_stock],
                ).map_err(|e| format!("创建库存失败: {e}"))?;
                let inv_id = tx.last_insert_rowid();
                // 写入库历史，保持审计轨迹完整
                tx.execute(
                    "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![new_id, &name, "入库", quantity, price, quantity * price, "批量导入", "初始库存", inv_id],
                ).map_err(|e| format!("写入导入历史失败: {e}"))?;
                // 更新 HashMap，使同批次内重复名称走 UPDATE 而非重复 INSERT
                existing_map.insert(name.clone(), new_id);
                Ok(())
            })
        };

        match result {
            Ok(()) => {
                if existing_id.is_some() {
                    updated += 1;
                } else {
                    inserted += 1;
                }
            }
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): {e}"));
            }
        }
    }

    log_operation(
        &tx,
        "IMPORT",
        "medicine",
        0,
        &format!(
            "批量导入: 新增 {inserted} 条, 更新 {updated} 条, 错误 {} 条",
            errors.len()
        ),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;

    Ok(BatchImportResult {
        inserted,
        updated,
        errors,
    })
}

/// CSV 公式注入防护：Excel/WPS 会把以 = + - @ 开头的单元格当公式执行，
/// 对这类字段前置单引号使其按文本处理。"-3" 之类的负数不前置，避免误伤数字。
fn sanitize_csv_formula(s: &str) -> String {
    let is_dangerous = match s.chars().next() {
        Some('=' | '+' | '@' | '\t') => true,
        Some('-') => !s[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.'),
        _ => false,
    };
    if is_dangerous {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

/// 导出全量药材为 CSV 字符串（UTF-8 with BOM，前端可直接写入文件）
#[tauri::command]
pub fn export_medicines_csv(state: State<'_, DbState>) -> Result<String, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare(
            "SELECT name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes
             FROM medicines ORDER BY id ASC",
        )
        .map_err(|e| format!("准备查询失败: {e}"))?;

    let rows = stmt
        .query_map((), |row| {
            Ok([
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                row.get::<_, Option<String>>(11)?.unwrap_or_default(),
            ])
        })
        .map_err(|e| format!("查询药材失败: {e}"))?;

    let headers = [
        "name",
        "alias",
        "category",
        "nature",
        "taste",
        "meridian",
        "efficacy",
        "indications",
        "usage",
        "dosage",
        "contraindication",
        "notes",
    ];

    // UTF-8 BOM，便于 Excel 正确识别中文
    let mut csv = String::from("\u{FEFF}");
    csv.push_str(&headers.join(","));
    csv.push('\n');

    for row in rows {
        let r = row.map_err(|e| format!("读取行失败: {e}"))?;
        let fields: Vec<String> = r
            .iter()
            .map(|s| {
                // 完善 CSV 转义：处理逗号、双引号、换行符、回车符、首尾空格
                let s = sanitize_csv_formula(s);
                let needs_quote = s.contains(',')
                    || s.contains('"')
                    || s.contains('\n')
                    || s.contains('\r')
                    || s.starts_with(' ')
                    || s.ends_with(' ');
                if needs_quote {
                    let escaped = s.replace('"', "\"\"");
                    format!("\"{escaped}\"")
                } else {
                    s
                }
            })
            .collect();
        csv.push_str(&fields.join(","));
        csv.push('\n');
    }

    Ok(csv)
}

/// 返回含 2 条样本数据（人参/黄芪）的 CSV 模板字符串
#[tauri::command]
pub fn download_import_template() -> Result<String, String> {
    let headers = [
        "name",
        "alias",
        "category",
        "nature",
        "taste",
        "meridian",
        "efficacy",
        "indications",
        "usage",
        "dosage",
        "contraindication",
        "notes",
        "quantity",
        "unit",
        "price",
        "min_stock",
    ];

    let samples: Vec<Vec<&str>> = vec![
        vec![
            "人参",
            "黄参",
            "补虚药",
            "温",
            "甘、微苦",
            "脾、肺、心经",
            "大补元气",
            "体虚欲脱",
            "煎服",
            "3-9g",
            "实证忌服",
            "",
            "500",
            "g",
            "85",
            "50",
        ],
        vec![
            "黄芪",
            "黄耆",
            "补虚药",
            "微温",
            "甘",
            "脾、肺经",
            "补气升阳",
            "气虚乏力",
            "煎服",
            "9-30g",
            "实证禁服",
            "",
            "600",
            "g",
            "42",
            "60",
        ],
    ];

    // UTF-8 BOM
    let mut csv = String::from("\u{FEFF}");
    csv.push_str(&headers.join(","));
    csv.push('\n');
    for row in &samples {
        csv.push_str(&row.join(","));
        csv.push('\n');
    }
    Ok(csv)
}

/// 把字符串内容写入下载目录并返回绝对路径（用于 CSV 模板/导出等）
///
/// 安全：filename 经过路径遍历校验，禁止包含 `/`、`\`、`..` 等危险字符
#[tauri::command]
pub fn save_text_to_downloads(
    filename: String,
    content: String,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    // 路径遍历防护：禁止目录分隔符与父目录引用
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.contains('\0')
    {
        return Err("文件名非法：不能为空或包含路径分隔符".to_string());
    }
    let dir = app_handle
        .path()
        .download_dir()
        .map_err(|e| format!("无法获取下载目录: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建下载目录失败: {e}"))?;
    let path = dir.join(&filename);
    std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入文件失败: {e}"))?;
    Ok(path.to_string_lossy().to_string())
}

// ==================== 操作日志 ====================

/// 操作日志查询（支持按操作类型、目标类型、日期范围筛选）
#[tauri::command]
pub fn list_operation_logs(
    operation_type: Option<String>,
    target_type: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<OperationLog>, String> {
    let conn = state.lock()?;
    let limit = limit.unwrap_or(200).clamp(1, 2000);

    let mut sql = String::from(
        "SELECT id, operation_type, target_type, target_id, operator, details, created_at FROM operation_logs WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(ot) = &operation_type {
        if !ot.is_empty() {
            sql.push_str(" AND operation_type = ?");
            pv.push(SqlValue::Text(ot.clone()));
        }
    }
    if let Some(tt) = &target_type {
        if !tt.is_empty() {
            sql.push_str(" AND target_type = ?");
            pv.push(SqlValue::Text(tt.clone()));
        }
    }
    // 半开区间过滤：该表 created_at 是 UTC 审计时间戳（列默认 CURRENT_TIMESTAMP），
    // 用户传入的是本地日期，需用 'utc' 转成 UTC 边界再比较
    // （注意：prescriptions.created_at 是本地业务日期，不能套用此逻辑）
    if let Some(sd) = &start_date {
        if !sd.is_empty() {
            sql.push_str(" AND created_at >= datetime(?, 'utc')");
            pv.push(SqlValue::Text(sd.clone()));
        }
    }
    if let Some(ed) = &end_date {
        if !ed.is_empty() {
            sql.push_str(" AND created_at < datetime(?, '+1 day', 'utc')");
            pv.push(SqlValue::Text(ed.clone()));
        }
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    pv.push(SqlValue::Integer(limit));

    let list: Vec<OperationLog> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok(OperationLog {
                    id: row.get(0)?,
                    operation_type: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    target_type: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    target_id: row.get(3)?,
                    operator: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    details: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    created_at: row.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };
    Ok(list)
}

// ==================== 打印处方 ====================

/// 转义 HTML 特殊字符，防止 XSS
fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// 生成处方 HTML（含患者信息、药材表格、总金额、日期）
#[tauri::command]
pub fn generate_prescription_html(
    prescription_id: i64,
    state: State<'_, DbState>,
) -> Result<String, String> {
    let conn = state.lock()?;

    // 诊所抬头（app_settings；未配置时使用默认标题）
    let read_setting = |key: &str| -> String {
        conn.query_row(
            "SELECT value FROM app_settings WHERE key=?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .unwrap_or_default()
    };
    let clinic_name = read_setting("clinic_name");
    let clinic_address = read_setting("clinic_address");
    let clinic_phone = read_setting("clinic_phone");

    let p: Prescription = conn
        .query_row(
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount, created_by, created_at, patient_id, dosage_count, usage_method
             FROM prescriptions WHERE id=?1",
            params![prescription_id],
            map_prescription_row,
        )
        .optional()
        .map_err(|e| format!("查询处方失败: {e}"))?
        .ok_or_else(|| format!("处方 id={prescription_id} 不存在"))?;

    let items: Vec<PrescriptionItem> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id
                 FROM prescription_items WHERE prescription_id=?1 ORDER BY id ASC",
            )
            .map_err(|e| format!("准备明细查询失败: {e}"))?;
        let rows = stmt
            .query_map(params![prescription_id], map_prescription_item_row)
            .map_err(|e| format!("查询明细失败: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    let patient_name = html_escape(&p.patient_name);
    let gender = html_escape(&p.patient_gender);
    let diagnosis = html_escape(&p.diagnosis);
    let created_by = html_escape(&p.created_by);
    let age = p.patient_age.map(|a| a.to_string()).unwrap_or_default();
    let created_at = html_escape(p.created_at.as_deref().unwrap_or(""));
    let usage_method = html_escape(&p.usage_method);
    let clinic_title = if clinic_name.is_empty() {
        "中药处方笺".to_string()
    } else {
        html_escape(&clinic_name)
    };
    let clinic_subtitle = if clinic_name.is_empty() {
        format!("处方笺 #{prescription_id}")
    } else {
        format!("中药处方笺 #{prescription_id}")
    };
    let clinic_contact = {
        let parts: Vec<String> = [
            (!clinic_address.is_empty()).then(|| html_escape(&clinic_address)),
            (!clinic_phone.is_empty()).then(|| format!("电话：{}", html_escape(&clinic_phone))),
        ]
        .into_iter()
        .flatten()
        .collect();
        parts.join(" &nbsp;·&nbsp; ")
    };
    let clinic_contact_html = if clinic_contact.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="clinic-contact">{clinic_contact}</div>"#)
    };
    let usage_display = if usage_method.is_empty() {
        "水煎服".to_string()
    } else {
        usage_method
    };

    let mut rows_html = String::new();
    for (i, item) in items.iter().enumerate() {
        let price = format!("¥{:.2}", item.price);
        let amount = format!("¥{:.2}", item.amount);
        rows_html.push_str(&format!(
            "<tr><td style='text-align:center'>{}</td>\
             <td>{}</td>\
             <td style='text-align:right'>{}</td>\
             <td style='text-align:center'>{}</td>\
             <td style='text-align:right'>{price}</td>\
             <td style='text-align:right'>{amount}</td></tr>",
            i + 1,
            html_escape(&item.medicine_name),
            item.quantity,
            html_escape(&item.unit),
        ));
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<title>中药处方笺 #{id}</title>
<style>
  * {{ font-family: "Microsoft YaHei", "PingFang SC", sans-serif; }}
  body {{ padding: 32px; color: #1f2937; }}
  h1 {{ text-align: center; font-size: 24px; letter-spacing: 8px; margin: 0 0 4px; }}
  .subtitle {{ text-align: center; color: #6b7280; font-size: 12px; margin-bottom: 18px; }}
  .meta {{ display: flex; justify-content: space-between; border-bottom: 2px solid #1f2937; padding-bottom: 8px; margin-bottom: 12px; font-size: 14px; }}
  .meta div {{ line-height: 1.8; }}
  .clinic-contact {{ text-align: center; color: #6b7280; font-size: 12px; margin-bottom: 10px; }}
  .usage {{ font-size: 14px; margin: 2px 0 10px; }}
  table {{ width: 100%; border-collapse: collapse; margin: 12px 0; font-size: 14px; }}
  th, td {{ border: 1px solid #d1d5db; padding: 6px 10px; }}
  th {{ background: #f3f4f6; font-weight: 600; }}
  .total {{ text-align: right; font-size: 16px; font-weight: 700; margin: 12px 0; }}
  .total span {{ color: #dc2626; }}
  .footer {{ margin-top: 28px; display: flex; justify-content: space-between; font-size: 13px; color: #6b7280; }}
  @media print {{ body {{ padding: 0; }} }}
</style>
</head>
<body>
  <h1>{clinic_title}</h1>
  <div class="subtitle"> {clinic_subtitle} </div>
  {clinic_contact_html}
  <div class="meta">
    <div>
      <div>患者姓名：<b>{patient_name}</b></div>
      <div>性别：{gender} &nbsp; 年龄：{age}</div>
      <div>诊断：{diagnosis}</div>
    </div>
    <div style="text-align:right">
      <div>开方人：{created_by}</div>
      <div>日期：{created_at}</div>
    </div>
  </div>
  <div class="usage"><b>剂数：</b>{dosage_count} 剂 &nbsp;&nbsp;&nbsp; <b>用法：</b>{usage_display}</div>
  <table>
    <thead>
      <tr>
        <th style="width:40px">序号</th>
        <th>药材</th>
        <th style="width:80px">数量</th>
        <th style="width:60px">单位</th>
        <th style="width:90px">单价</th>
        <th style="width:110px">金额</th>
      </tr>
    </thead>
    <tbody>
      {rows_html}
    </tbody>
  </table>
  <div class="total">合计（{dosage_count} 剂）：<span>¥{total:.2}</span></div>
  <div class="footer">
    <div>审核：__________</div>
    <div>调配：__________</div>
    <div>取药人签字：__________</div>
  </div>
</body>
</html>"#,
        id = prescription_id,
        patient_name = patient_name,
        gender = gender,
        age = age,
        diagnosis = diagnosis,
        created_by = created_by,
        created_at = created_at,
        clinic_title = clinic_title,
        clinic_subtitle = clinic_subtitle,
        clinic_contact_html = clinic_contact_html,
        dosage_count = p.dosage_count,
        usage_display = usage_display,
        rows_html = rows_html,
        total = p.total_amount,
    );

    Ok(html)
}

// ==================== 数据备份与恢复 ====================

/// 计算文件 SHA256（十六进制小写，每个字节零填充到 2 位）
///
/// 分块流式读取，避免大文件一次性载入内存。
/// updater 模块复用此函数做更新包完整性校验。
pub(crate) fn compute_file_sha256(path: &PathBuf) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("读取文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    Ok(hex)
}

/// 创建数据库备份
///
/// 备份文件：%APPDATA%/com.medicine.system/backups/medicine_system_YYYYMMDD_HHMMSS.db
/// 清单文件：%APPDATA%/com.medicine.system/backups/medicine_system_YYYYMMDD_HHMMSS.json
/// 是否加密由应用设置 backup_encrypted 决定（默认开启，DPAPI 绑定当前 Windows 账户）
#[tauri::command]
pub fn create_backup(
    app_handle: tauri::AppHandle,
    state: State<'_, DbState>,
) -> Result<BackupInfo, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录: {e}"))?;

    let info;
    let backup_filename;
    {
        let conn = state.lock()?;
        let stem = format!(
            "medicine_system_{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S")
        );
        let encrypt = crate::security::backup_encryption_enabled(&conn)?;
        info = crate::backup::create_backup_file(&conn, &app_data_dir, &stem, encrypt)?;
        backup_filename = format!("{stem}.db");
    }

    let conn = state.lock()?;
    let detail = if info.encrypted {
        format!("创建加密备份: {backup_filename}")
    } else {
        format!("创建备份: {backup_filename}")
    };
    log_operation(&conn, "BACKUP", "database", 0, &detail)?;

    Ok(info)
}

/// 列出所有备份（按时间倒序）
#[tauri::command]
pub fn list_backups(app_handle: tauri::AppHandle) -> Result<Vec<BackupEntry>, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录: {e}"))?;
    let backup_dir = app_data_dir.join("backups");
    if !backup_dir.exists() {
        return Ok(Vec::new());
    }

    let mut entries: Vec<BackupEntry> = Vec::new();
    let read = std::fs::read_dir(&backup_dir).map_err(|e| format!("读取备份目录失败: {e}"))?;

    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        // 仅处理形如 medicine_system_YYYYMMDD_HHMMSS.json 的清单
        let _name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) if n.starts_with("medicine_system_") && n.ends_with(".json") => n,
            _ => continue,
        };
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let value: serde_json::Value = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let backup_path = value["backup_path"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let file_size = value["file_size"].as_u64().unwrap_or(0);
        // 兼容旧版备份（md5 字段）和新版（checksum 字段）
        let checksum = value["checksum"]
            .as_str()
            .or_else(|| value["md5"].as_str())
            .unwrap_or("")
            .to_string();
        let created_at = value["created_at"].as_str().unwrap_or("").to_string();
        let encrypted = value["encrypted"].as_bool().unwrap_or(false);
        if backup_path.is_empty() {
            continue;
        }
        entries.push(BackupEntry {
            backup_path,
            file_size,
            checksum,
            created_at,
            encrypted,
        });
    }

    // 按创建时间倒序排列
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(entries)
}

/// 基于备份还原数据库
///
/// 还原流程（顺序不可调换）：
/// 1. 验证备份路径合法性（必须在 backups 目录下）
/// 2. checkpoint 落盘 → **还原前自动备份当前库**（失败则中止，保证有退路）
/// 3. `restore_backup_impl`：**强制**读取清单并校验完整性（v1.14.0 起无清单拒绝还原，
///    不再"清单存在才校验"），加密备份先 DPAPI 解密为明文再校验
/// 4. 持锁完成「关闭旧连接 → 清理 -wal/-shm → 原子替换 → 重开连接」
///    （v1.13.0 修复：旧实现先 rename 后 reopen，Windows 下旧连接仍持有 db 文件句柄，
///     rename 必然报 os error 5（拒绝访问），还原功能实际完全不可用）
/// 5. 补跑迁移，把旧备份的 schema 升到当前版本
#[tauri::command]
pub fn restore_backup(
    backup_path: String,
    app_handle: tauri::AppHandle,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let src = PathBuf::from(&backup_path);
    if !src.exists() {
        return Err(format!("备份文件不存在: {backup_path}"));
    }

    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录: {e}"))?;
    let backup_dir = app_data_dir.join("backups");
    let db_path = app_data_dir.join("medicine_system.db");

    // 路径遍历防护：验证备份文件必须在 backups 目录下
    if let (Ok(canonical_src), Ok(canonical_backup_dir)) =
        (src.canonicalize(), backup_dir.canonicalize())
    {
        if !canonical_src.starts_with(&canonical_backup_dir) {
            return Err("备份文件必须位于 backups 目录下".to_string());
        }
    } else {
        return Err("无效的备份路径".to_string());
    }

    // 还原前自动备份当前库：还原是破坏性操作，必须留一份可回退的副本。
    // 备份失败则中止还原（宁可不还原，也不能没有退路）。
    // create_backup_file 内部会先 checkpoint(FULL)，因此不再单独 checkpoint。
    {
        let stem = format!(
            "medicine_system_pre_restore_{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S")
        );
        let conn = state.lock()?;
        let encrypt = crate::security::backup_encryption_enabled(&conn)?;
        crate::backup::create_backup_file(&conn, &app_data_dir, &stem, encrypt)
            .map_err(|e| format!("还原前自动备份失败，已中止还原: {e}"))?;
    }

    restore_backup_impl(&src, &db_path, &state)?;

    let conn = state.lock()?;
    log_operation(
        &conn,
        "RESTORE",
        "database",
        0,
        &format!("从备份还原: {}", src.display()),
    )?;

    Ok(())
}

/// 还原核心（供命令与单测共用）：强制清单校验 → 加密备份解密 → 原子替换 → 补跑迁移
///
/// 校验规则（v1.14.0 收紧）：
/// - 备份**必须**携带清单文件，缺清单直接拒绝（旧版"清单存在才校验"会放过被篡改的备份）；
/// - 清单**必须**包含校验值，缺校验值直接拒绝；
/// - `encrypted: true` 的备份先经 DPAPI 解密为明文写入临时文件，再按清单 checksum
///   （明文 SHA256）校验——换电脑/换 Windows 账户时解密失败并给出明确提示。
pub(crate) fn restore_backup_impl(
    src: &Path,
    db_path: &Path,
    state: &DbState,
) -> Result<(), String> {
    let manifest_path = src.with_extension("json");
    if !manifest_path.exists() {
        return Err(format!(
            "备份缺少完整性清单（{}），无法验证备份来源，已拒绝还原。\
             该备份可能不完整或来自极旧版本，请重新创建备份后再试。",
            manifest_path.display()
        ));
    }
    let manifest_str =
        std::fs::read_to_string(&manifest_path).map_err(|e| format!("读取备份清单失败: {e}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest_str).map_err(|e| format!("解析备份清单失败: {e}"))?;
    // 兼容旧版 md5 字段名；但校验值本身不可缺失
    let expected = manifest["checksum"]
        .as_str()
        .or_else(|| manifest["md5"].as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "备份清单缺少校验值，无法验证完整性，已拒绝还原".to_string())?;
    let encrypted = manifest["encrypted"].as_bool().unwrap_or(false);

    // 先生成待还原内容到临时文件，再原子替换，避免还原失败导致数据丢失
    let tmp_path = db_path.with_extension("db.restoring");
    let stage_result = if encrypted {
        std::fs::read(src)
            .map_err(|e| format!("读取备份文件失败: {e}"))
            .and_then(|blob| crate::security::dpapi_unprotect(&blob))
            .and_then(|plain| {
                std::fs::write(&tmp_path, &plain).map_err(|e| format!("写入临时文件失败: {e}"))
            })
    } else {
        std::fs::copy(src, &tmp_path)
            .map(|_| ())
            .map_err(|e| format!("还原备份失败: {e}"))
    };
    if let Err(e) = stage_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // 强制完整性校验：校验对象是临时文件（加密备份已在此前解密为明文）
    let actual = compute_file_sha256(&tmp_path.to_path_buf())?;
    if actual != expected {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "备份文件完整性校验失败，期望 {expected}，实际 {actual}"
        ));
    }

    // 关键顺序：必须先关闭旧连接，再覆盖数据库文件。
    // Windows 下 SQLite 持有 db 文件句柄，旧连接未关闭时 rename 覆盖会失败（os error 5）。
    // replace_with_file 持锁完成 关闭→清理 WAL→替换→重开，避免替换间隙其它命令拿到断开的连接。
    if let Err(e) = state.replace_with_file(&tmp_path, db_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("还原失败（当前数据未受影响）: {e}"));
    }

    // 恢复的备份 schema 可能落后于当前代码（如 008/009 迁移前的备份），
    // 必须立即补跑迁移（幂等），否则后续 SQL 会因缺表/缺列全部失败
    state.run_migrations().map_err(|e| {
        format!("还原成功但升级数据库结构失败，请用 backups 目录中的 pre_restore 备份回退: {e}")
    })?;

    Ok(())
}

/// 删除指定备份文件及其清单
///
/// 安全检查：禁止删除当前数据库文件（medicine_system.db），
/// 且文件必须位于应用数据目录的 backups 目录下（canonicalize 校验，与 restore_backup 一致）
#[tauri::command]
pub fn delete_backup(
    backup_path: String,
    app_handle: tauri::AppHandle,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let src = PathBuf::from(&backup_path);
    if !src.exists() {
        return Err(format!("备份文件不存在: {backup_path}"));
    }
    // 禁止删除当前数据库文件
    let file_name = src.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if file_name == "medicine_system.db" {
        return Err("不能删除当前数据库文件".to_string());
    }
    // 路径遍历防护：仅允许删除应用数据目录 backups 下的文件（直接比较父目录名
    // 可被 C:\任意\backups\x.db 绕过，必须 canonicalize 后校验真实归属）
    let backup_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录: {e}"))?
        .join("backups");
    if let (Ok(canonical_src), Ok(canonical_backup_dir)) =
        (src.canonicalize(), backup_dir.canonicalize())
    {
        if !canonical_src.starts_with(&canonical_backup_dir) {
            return Err("仅允许删除 backups 目录下的备份文件".to_string());
        }
    } else {
        return Err("无效的备份路径".to_string());
    }

    // 删除备份文件
    std::fs::remove_file(&src).map_err(|e| format!("删除备份文件失败: {e}"))?;
    // 删除对应清单文件（如果存在）
    let manifest_path = src.with_extension("json");
    if manifest_path.exists() {
        let _ = std::fs::remove_file(&manifest_path);
    }

    let conn = state.lock()?;
    log_operation(
        &conn,
        "DELETE",
        "backup",
        0,
        &format!("删除备份: {}", src.display()),
    )?;

    Ok(())
}

// ==================== 行映射辅助函数 ====================

fn map_medicine_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Medicine> {
    Ok(Medicine {
        id: row.get(0)?,
        name: row.get(1)?,
        alias: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        category: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        nature: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        taste: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        meridian: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        efficacy: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        indications: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        usage: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        dosage: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        contraindication: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        notes: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn map_prescription_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Prescription> {
    Ok(Prescription {
        id: row.get(0)?,
        patient_id: row.get(8)?,
        patient_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        patient_age: row.get(2)?,
        patient_gender: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        diagnosis: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        total_amount: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
        created_by: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        created_at: row.get(7)?,
        dosage_count: row.get::<_, Option<i64>>(9)?.unwrap_or(1),
        usage_method: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
    })
}

fn map_prescription_item_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PrescriptionItem> {
    Ok(PrescriptionItem {
        id: row.get(0)?,
        prescription_id: row.get(1)?,
        medicine_id: row.get(2)?,
        medicine_name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        quantity: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
        unit: row
            .get::<_, Option<String>>(5)?
            .unwrap_or_else(|| "g".to_string()),
        price: row.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
        amount: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
        batch_id: row.get(8)?,
    })
}

fn map_patient_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Patient> {
    Ok(Patient {
        id: row.get(0)?,
        name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        gender: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        age: row.get(3)?,
        phone: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        address: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        allergy: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        medical_history: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        created_at: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        updated_at: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
    })
}

// ==================== 单元测试 ====================

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- HTML 转义函数 ----------
    // 验证 5 个特殊字符是否被正确转义为 HTML 实体

    #[test]
    fn test_html_escape_special_chars() {
        // 验证 5 个特殊字符的转义规则
        assert_eq!(html_escape("<"), "&lt;");
        assert_eq!(html_escape(">"), "&gt;");
        assert_eq!(html_escape("&"), "&amp;");
        assert_eq!(html_escape("\""), "&quot;");
        assert_eq!(html_escape("'"), "&#x27;");
    }

    #[test]
    fn test_html_escape_mixed_string() {
        // 混合字符串应按规则逐一转义
        let input = "<script>alert('XSS');&</script>";
        let escaped = html_escape(input);
        assert_eq!(
            escaped,
            "&lt;script&gt;alert(&#x27;XSS&#x27;);&amp;&lt;/script&gt;"
        );
        // 中文字符不受影响
        assert_eq!(html_escape("甘草"), "甘草");
        // 普通字符不受影响
        assert_eq!(html_escape("人参 100g"), "人参 100g");
        // 空字符串保持为空
        assert_eq!(html_escape(""), "");
    }

    // ---------- CSV 模板生成 ----------
    // download_import_template() 应返回包含 "人参" 和 "黄芪" 的 CSV 字符串

    #[test]
    fn test_download_import_template_contains_renshen_huangqi() {
        let csv = download_import_template().expect("生成模板失败");
        // 必须包含 "人参" 和 "黄芪" 两条样本
        assert!(csv.contains("人参"), "模板应包含 '人参' 样本");
        assert!(csv.contains("黄芪"), "模板应包含 '黄芪' 样本");
        // 包含 UTF-8 BOM，便于 Excel 正确识别中文
        assert!(csv.starts_with('\u{FEFF}'));
        // 包含表头字段
        assert!(csv.contains("name,alias,category,nature,taste,meridian"));
    }

    // ---------- MedicineImportRecord 序列化/反序列化（用 serde_json） ----------

    #[test]
    fn test_medicine_import_record_serde_roundtrip() {
        let record = MedicineImportRecord {
            name: "人参".to_string(),
            alias: "黄参".to_string(),
            category: "补虚药".to_string(),
            nature: "温".to_string(),
            taste: "甘、微苦".to_string(),
            meridian: "脾、肺、心经".to_string(),
            efficacy: "大补元气".to_string(),
            indications: "体虚欲脱".to_string(),
            usage: "煎服".to_string(),
            dosage: "3-9g".to_string(),
            contraindication: "实证忌服".to_string(),
            notes: "".to_string(),
            quantity: Some("500".to_string()),
            unit: "g".to_string(),
            price: Some("85".to_string()),
            min_stock: Some("50".to_string()),
        };
        // 序列化为 JSON 字符串
        let json = serde_json::to_string(&record).expect("序列化失败");
        // 反序列化回来应得到等价对象
        let parsed: MedicineImportRecord = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(parsed.name, "人参");
        assert_eq!(parsed.alias, "黄参");
        assert_eq!(parsed.category, "补虚药");
        assert_eq!(parsed.nature, "温");
        assert_eq!(parsed.taste, "甘、微苦");
        assert_eq!(parsed.meridian, "脾、肺、心经");
        assert_eq!(parsed.efficacy, "大补元气");
        assert_eq!(parsed.indications, "体虚欲脱");
        assert_eq!(parsed.usage, "煎服");
        assert_eq!(parsed.dosage, "3-9g");
        assert_eq!(parsed.contraindication, "实证忌服");
        assert_eq!(parsed.quantity, Some("500".to_string()));
        assert_eq!(parsed.unit, "g");
        assert_eq!(parsed.price, Some("85".to_string()));
        assert_eq!(parsed.min_stock, Some("50".to_string()));
    }

    #[test]
    fn test_medicine_import_record_serde_with_defaults() {
        // 仅传必填字段 name，其余字段缺失时应使用 #[serde(default)] 提供的默认值
        let json = r#"{"name":"甘草"}"#;
        let parsed: MedicineImportRecord = serde_json::from_str(json).expect("反序列化失败");
        assert_eq!(parsed.name, "甘草");
        // 缺失的字符串字段应为空字符串
        assert_eq!(parsed.alias, "");
        assert_eq!(parsed.category, "");
        assert_eq!(parsed.unit, "");
        // 缺失的 Option 字段应为 None
        assert_eq!(parsed.quantity, None);
        assert_eq!(parsed.price, None);
        assert_eq!(parsed.min_stock, None);
    }

    // ---------- 库存出入库 + 处方创建/删除 全流程测试 ----------
    // 这些测试通过内存数据库验证核心业务事务逻辑

    use crate::db::DbState;
    use std::path::Path;
    use std::sync::Arc;

    /// 构建测试用 DbState（内存数据库 + 全部迁移），并用 Arc 包裹以模拟 State
    fn setup_db() -> DbState {
        let db = DbState::new(Path::new(":memory:")).expect("打开内存数据库失败");
        db.run_migrations().expect("执行迁移失败");
        db
    }

    /// 在指定连接中插入一味测试药材并返回其 id
    fn insert_test_medicine(conn: &Connection, name: &str) -> i64 {
        conn.execute(
            "INSERT INTO medicines (name, category) VALUES (?1, '补虚药')",
            params![name],
        )
        .expect("插入药材失败");
        conn.last_insert_rowid()
    }

    /// 查询某药材当前库存总量（跨批次聚合）
    ///
    /// 008 迁移后一药多批，需用 SUM 聚合避免 query_row 返回多行报错
    fn get_quantity(conn: &Connection, medicine_id: i64) -> f64 {
        conn.query_row(
            "SELECT COALESCE(SUM(quantity), 0) FROM inventory WHERE medicine_id=?1",
            params![medicine_id],
            |row| row.get::<_, f64>(0),
        )
        .unwrap_or(0.0)
    }

    /// 插入一条测试批次库存（指定批次号、效期）
    fn insert_test_batch(
        conn: &Connection,
        medicine_id: i64,
        batch_no: &str,
        expiry_date: Option<&str>,
        quantity: f64,
        price: f64,
    ) -> i64 {
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price, min_stock) VALUES (?1,?2,?3,?4,'g',?5,0)",
            params![medicine_id, batch_no, expiry_date, quantity, price],
        )
        .expect("插入批次库存失败");
        conn.last_insert_rowid()
    }

    #[test]
    fn test_update_stock_in_creates_inventory_if_absent() {
        // 入库时若库存记录不存在，应自动创建
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "入库测试药材");

        // 入库 100
        let pid = insert_test_medicine(&conn, "占位"); // 仅为避免 warning
        let _ = pid;
        // 模拟 update_stock 的内部逻辑（无法直接调用 command 因需 State）
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 0, 'g', 0, 0)",
            params![mid],
        )
        .unwrap();
        tx.execute(
            "UPDATE inventory SET quantity = quantity + ?1 WHERE medicine_id=?2",
            params![100.0, mid],
        )
        .unwrap();
        tx.commit().unwrap();

        assert_eq!(get_quantity(&conn, mid), 100.0);
    }

    #[test]
    fn test_update_stock_out_decrements_quantity() {
        // 出库应正确扣减库存
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "出库测试药材");
        // 先入库 200
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 200, 'g', 50, 10)",
            params![mid],
        )
        .unwrap();
        // 出库 80
        conn.execute(
            "UPDATE inventory SET quantity = quantity - ?1 WHERE medicine_id=?2 AND quantity >= ?1",
            params![80.0, mid],
        )
        .unwrap();
        assert_eq!(get_quantity(&conn, mid), 120.0);
    }

    #[test]
    fn test_update_stock_rejects_negative() {
        // 库存不足时应阻止出库（affected rows = 0）
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "负库存测试药材");
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 50, 'g', 10, 5)",
            params![mid],
        )
        .unwrap();
        // 尝试出库 100（超过库存 50），WHERE quantity >= 100 不满足
        let affected = conn
            .execute(
                "UPDATE inventory SET quantity = quantity - ?1 WHERE medicine_id=?2 AND quantity >= ?1",
                params![100.0, mid],
            )
            .unwrap();
        assert_eq!(affected, 0, "库存不足时不应更新");
        assert_eq!(get_quantity(&conn, mid), 50.0, "库存应保持不变");
    }

    #[test]
    fn test_delete_medicine_rejected_when_history_exists() {
        // 有库存变更历史的药材应禁止删除（保留审计轨迹，避免外键约束失败）
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "有历史药材");
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, quantity, unit, price, min_stock) VALUES (?1, '初始库存', 50, 'g', 10, 5)",
            params![mid],
        )
        .unwrap();
        let inv_id = conn.last_insert_rowid();
        // 写一条入库历史
        conn.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, batch_id) VALUES (?1, '有历史药材', '入库', 50, 10, 500, ?2)",
            params![mid, inv_id],
        )
        .unwrap();
        // 此时删除药材应被拒绝（inventory_history 有引用）
        let hist_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert!(hist_count > 0, "应有历史记录");
        // 尝试直接 DELETE 会触发外键约束失败（验证 bug 复现路径）
        let result = conn.execute("DELETE FROM medicines WHERE id=?1", params![mid]);
        assert!(result.is_err(), "删除有历史引用的药材应失败");
    }

    #[test]
    fn test_create_prescription_transaction_deducts_stock() {
        // 创建处方应原子扣减库存（模拟 create_prescription 的库存扣减逻辑）
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "处方测试药材");
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 100, 'g', 20, 10)",
            params![mid],
        )
        .unwrap();

        // 模拟 create_prescription 的原子扣减
        let tx = conn.unchecked_transaction().unwrap();
        let affected = tx
            .execute(
                "UPDATE inventory SET quantity = quantity - ?1, updated_at=CURRENT_TIMESTAMP WHERE medicine_id=?2 AND quantity >= ?1",
                params![30.0, mid],
            )
            .unwrap();
        assert_eq!(affected, 1, "库存充足时应成功扣减");
        tx.commit().unwrap();
        assert_eq!(get_quantity(&conn, mid), 70.0);
    }

    #[test]
    fn test_create_prescription_insufficient_stock_aborts() {
        // 库存不足时扣减失败，事务回滚，库存不变
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "不足库存处方测试");
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 10, 'g', 20, 5)",
            params![mid],
        )
        .unwrap();

        let tx = conn.unchecked_transaction().unwrap();
        let affected = tx
            .execute(
                "UPDATE inventory SET quantity = quantity - ?1, updated_at=CURRENT_TIMESTAMP WHERE medicine_id=?2 AND quantity >= ?1",
                params![50.0, mid],
            )
            .unwrap();
        assert_eq!(affected, 0, "库存不足时不应扣减");
        // 模拟 create_prescription 的错误返回 + 事务自动回滚
        drop(tx); // Drop 时不 commit 即回滚
        assert_eq!(get_quantity(&conn, mid), 10.0, "回滚后库存应不变");
    }

    #[test]
    fn test_payment_settlement_and_delete_cascade() {
        // 收款 → 日结汇总 → 删除处方级联作废收款
        let db = setup_db();
        let mid;
        {
            let conn = db.lock().unwrap();
            mid = insert_test_medicine(&conn, "收款测试药材");
            conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 100, 'g', 10, 5)",
                params![mid],
            )
            .unwrap();
        }
        let pid;
        {
            let conn = db.lock().unwrap();
            let input = CreatePrescriptionInput {
                prescription: Prescription {
                    id: None,
                    patient_id: None,
                    patient_name: "收款测试患者".to_string(),
                    patient_age: None,
                    patient_gender: "男".to_string(),
                    diagnosis: "测试".to_string(),
                    dosage_count: 1,
                    usage_method: String::new(),
                    total_amount: 0.0,
                    created_by: "测试医生".to_string(),
                    created_at: None,
                },
                items: vec![PrescriptionItem {
                    id: None,
                    prescription_id: None,
                    medicine_id: mid,
                    medicine_name: "收款测试药材".to_string(),
                    quantity: 5.0,
                    unit: "g".to_string(),
                    price: 10.0,
                    amount: 50.0,
                    batch_id: None,
                }],
            };
            pid = create_prescription_impl(&conn, input).unwrap();
        }

        {
            let conn = db.lock().unwrap();
            // 实收 48（应收 50，抹零），现金
            record_payment_impl(
                &conn,
                pid,
                48.0,
                "cash".to_string(),
                Some("王药师".to_string()),
                Some("抹零".to_string()),
            )
            .unwrap();
            // 非法方式应被拒绝
            assert!(
                record_payment_impl(&conn, pid, 48.0, "bitcoin".to_string(), None, None).is_err()
            );

            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let settlement = get_daily_settlement_impl(&conn, today).unwrap();
            assert_eq!(settlement.received_count, 1);
            assert_eq!(settlement.received_total, 48.0);
            assert_eq!(settlement.pending_count, 0);
            assert_eq!(settlement.items.len(), 1);
            assert_eq!(settlement.items[0].prescription_id, pid);
            assert_eq!(settlement.by_method.len(), 1);
            assert_eq!(settlement.by_method[0].method, "cash");
            assert_eq!(settlement.by_method[0].total_amount, 48.0);
        }

        {
            let conn = db.lock().unwrap();
            delete_prescription_impl(&conn, pid).unwrap();
            let cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM payments", [], |r| r.get(0))
                .unwrap();
            assert_eq!(cnt, 0, "删除处方应级联作废收款记录");
        }
    }

    #[test]
    fn test_create_prescription_dosage_count_scales_total_and_deduction() {
        // 帖数语义（014 迁移）：total = Σ(单帖用量×单价)×帖数；库存出库按 单帖用量×帖数
        let db = setup_db();
        {
            let conn = db.lock().unwrap();
            let mid = insert_test_medicine(&conn, "帖数测试药材");
            conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 100, 'g', 20, 10)",
                params![mid],
            )
            .unwrap();
        }

        let input = CreatePrescriptionInput {
            prescription: Prescription {
                id: None,
                patient_id: None,
                patient_name: "帖数测试患者".to_string(),
                patient_age: None,
                patient_gender: "男".to_string(),
                diagnosis: "测试".to_string(),
                dosage_count: 7,
                usage_method: "水煎服，每日一剂".to_string(),
                total_amount: 0.0,
                created_by: "测试医生".to_string(),
                created_at: None,
            },
            items: vec![PrescriptionItem {
                id: None,
                prescription_id: None,
                medicine_id: 0,
                medicine_name: "帖数测试药材".to_string(),
                quantity: 5.0,
                unit: "g".to_string(),
                price: 20.0,
                amount: 100.0,
                batch_id: None,
            }],
        };
        // medicine_id 需在构造后回填（insert_test_medicine 需先持锁）
        let mid = {
            let conn = db.lock().unwrap();
            conn.query_row(
                "SELECT id FROM medicines WHERE name='帖数测试药材'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        let mut input = input;
        input.items[0].medicine_id = mid;

        let pid;
        {
            let conn = db.lock().unwrap();
            pid = create_prescription_impl(&conn, input).unwrap();
            assert!(pid > 0);
        }
        {
            let conn = db.lock().unwrap();
            let (total, dosage, usage): (f64, i64, String) = conn
                .query_row(
                    "SELECT total_amount, dosage_count, usage_method FROM prescriptions WHERE id=?1",
                    params![pid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(total, 700.0, "总金额应为 5g × 20元/g × 7帖 = 700");
            assert_eq!(dosage, 7);
            assert_eq!(usage, "水煎服，每日一剂");
            assert_eq!(get_quantity(&conn, mid), 65.0, "库存应扣减 5g × 7帖 = 35g");
        }
    }

    #[test]
    fn test_delete_prescription_restores_stock() {
        // 删除处方应回扣库存（通过调用真实 helper 验证，而非复制粘贴 SQL）
        // 本用例覆盖"老数据"路径：prescription_item_batches 无记录，走 restore_old_data_stock
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "删除处方回扣测试");

        // 初始库存 70（处方扣减 30 后的余量），处方明细记录数量 30
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, quantity, unit, price, min_stock) VALUES (?1, '初始库存', 70, 'g', 20, 10)",
            params![mid],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO prescriptions (patient_name, patient_gender, diagnosis, total_amount, created_by) VALUES ('测试患者', '男', '测试诊断', 600, '测试医生')",
            [],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount) VALUES (?1, ?2, '删除处方回扣测试', 30, 'g', 20, 600)",
            params![pid, mid],
        )
        .unwrap();

        // 调用真实 helper：fetch_prescription_items + restore_old_data_stock
        let tx = conn.unchecked_transaction().unwrap();
        let items = fetch_prescription_items(&tx, pid).expect("查询处方明细应成功");
        assert_eq!(items.len(), 1, "应有 1 条明细");
        for (medicine_id, medicine_name, total_qty) in &items {
            let pib_rows =
                fetch_batch_deductions(&tx, pid, *medicine_id).expect("查询批次扣减应成功");
            assert!(pib_rows.is_empty(), "老数据无批次扣减明细");
            restore_old_data_stock(&tx, *medicine_id, medicine_name, *total_qty)
                .expect("老数据回扣应成功");
        }
        tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
        tx.execute(
            "DELETE FROM prescription_items WHERE prescription_id=?1",
            params![pid],
        )
        .unwrap();
        tx.execute("DELETE FROM prescriptions WHERE id=?1", params![pid])
            .unwrap();
        tx.commit().unwrap();

        // 库存应恢复为 100（70 + 30）
        assert_eq!(
            get_quantity(&conn, mid),
            100.0,
            "删除处方后库存应回扣到原值"
        );
        // 处方与明细应已删除
        let pcount: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM prescriptions WHERE id=?1",
                params![pid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pcount, 0, "处方应已删除");
        let icount: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM prescription_items WHERE prescription_id=?1",
                params![pid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(icount, 0, "处方明细应已删除");
        // 老数据回扣应写入一条退库历史（notes 标记"老数据"）
        let hist_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣(老数据)'",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hist_count, 1, "应写入 1 条老数据退库历史");
    }

    #[test]
    fn test_list_prescriptions_batch_query_no_n1() {
        // 验证 list_prescriptions 的批量查询逻辑（IN + HashMap 分组）
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "批量查询测试药材");
        conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 1000, 'g', 10, 50)",
            params![mid],
        )
        .unwrap();

        // 插入 5 个处方，每个 2 味药（其中一味共用 mid）
        for i in 1..=5 {
            conn.execute(
                "INSERT INTO prescriptions (patient_name, patient_gender, diagnosis, total_amount, created_by) VALUES (?1, '男', '测试', 100, '医生')",
                params![format!("患者{i}")],
            )
            .unwrap();
            let pid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount) VALUES (?1, ?2, '批量查询测试药材', 10, 'g', 10, 100)",
                params![pid, mid],
            )
            .unwrap();
        }

        // 模拟批量查询：一次 IN 查询所有明细
        let ids: Vec<i64> = (1..=5).collect();
        let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        let sql = format!(
            "SELECT prescription_id FROM prescription_items WHERE prescription_id IN ({placeholders})"
        );
        let id_params: Vec<SqlValue> = ids.iter().map(|id| SqlValue::Integer(*id)).collect();
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(id_params.iter()), |row| {
                row.get::<_, i64>(0)
            })
            .unwrap();
        let collected: Vec<i64> = rows.map(|r| r.unwrap()).collect();
        // 5 个处方各 1 条明细，共 5 条
        assert_eq!(collected.len(), 5);
    }

    // ---------- 库存变更历史查询测试 ----------
    // 验证 list_inventory_history 的动态 SQL 筛选逻辑

    /// 辅助：插入一条 inventory_history 记录
    fn insert_history(
        conn: &Connection,
        medicine_id: i64,
        name: &str,
        htype: &str,
        qty: f64,
        price: f64,
    ) {
        conn.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes) VALUES (?1,?2,?3,?4,?5,?6,'测试员','')",
            params![medicine_id, name, htype, qty, price, qty * price],
        )
        .expect("插入库存历史失败");
    }

    #[test]
    fn test_list_inventory_history_filter_by_medicine() {
        // 按 medicine_id 筛选应只返回该药材的历史记录
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid1 = insert_test_medicine(&conn, "历史药材A");
        let mid2 = insert_test_medicine(&conn, "历史药材B");
        insert_history(&conn, mid1, "历史药材A", "入库", 100.0, 10.0);
        insert_history(&conn, mid1, "历史药材A", "出库", 30.0, 10.0);
        insert_history(&conn, mid2, "历史药材B", "入库", 50.0, 20.0);

        // 模拟 list_inventory_history 的 medicine_id 筛选
        let mut sql = String::from(
            "SELECT id, medicine_id, medicine_name, type, quantity, price, total_amount, operator, notes, created_at FROM inventory_history WHERE 1=1",
        );
        let mut pv: Vec<SqlValue> = Vec::new();
        sql.push_str(" AND medicine_id = ?");
        pv.push(SqlValue::Integer(mid1));
        sql.push_str(" ORDER BY id DESC");
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .unwrap();
        let results: Vec<(i64, i64, String, String)> = rows.map(|r| r.unwrap()).collect();
        assert_eq!(results.len(), 2, "药材A 应有 2 条历史");
        assert!(results.iter().all(|r| r.1 == mid1));
    }

    #[test]
    fn test_list_inventory_history_filter_by_type() {
        // 按 type 筛选应只返回匹配类型的记录
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "类型筛选药材");
        insert_history(&conn, mid, "类型筛选药材", "入库", 100.0, 10.0);
        insert_history(&conn, mid, "类型筛选药材", "出库", 30.0, 10.0);
        insert_history(&conn, mid, "类型筛选药材", "入库", 50.0, 10.0);

        // 模拟 list_inventory_history 的 type 筛选
        let sql = String::from(
            "SELECT id, type FROM inventory_history WHERE 1=1 AND medicine_id = ? AND type = ? ORDER BY id DESC",
        );
        let pv: Vec<SqlValue> = vec![SqlValue::Integer(mid), SqlValue::Text("入库".to_string())];
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap();
        let results: Vec<(i64, String)> = rows.map(|r| r.unwrap()).collect();
        assert_eq!(results.len(), 2, "应有 2 条入库记录");
        assert!(results.iter().all(|r| r.1 == "入库"));
    }

    // ---------- 操作日志查询测试 ----------
    // 验证 list_operation_logs 的动态 SQL 筛选逻辑

    /// 辅助：插入一条 operation_log 记录
    fn insert_log(conn: &Connection, op_type: &str, target: &str, target_id: i64, details: &str) {
        conn.execute(
            "INSERT INTO operation_logs (operation_type, target_type, target_id, operator, details) VALUES (?1,?2,?3,'系统',?4)",
            params![op_type, target, target_id, details],
        )
        .expect("插入操作日志失败");
    }

    #[test]
    fn test_list_operation_logs_filter_by_type() {
        // 按 operation_type 筛选应只返回匹配类型的日志
        let db = setup_db();
        let conn = db.lock().unwrap();
        insert_log(&conn, "CREATE", "medicine", 1, "创建药材: 人参");
        insert_log(&conn, "UPDATE", "medicine", 1, "更新药材: 人参");
        insert_log(&conn, "DELETE", "medicine", 2, "删除药材: 甘草");
        insert_log(&conn, "CREATE", "patient", 1, "创建患者: 张三");

        // 模拟 list_operation_logs 的 operation_type 筛选
        let sql = String::from(
            "SELECT id, operation_type, target_type, target_id, details FROM operation_logs WHERE 1=1 AND operation_type = ? ORDER BY id DESC",
        );
        let pv: Vec<SqlValue> = vec![SqlValue::Text("CREATE".to_string())];
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .unwrap();
        let results: Vec<(i64, String, String, i64, String)> = rows.map(|r| r.unwrap()).collect();
        assert_eq!(results.len(), 2, "应有 2 条 CREATE 日志");
        assert!(results.iter().all(|r| r.1 == "CREATE"));
    }

    #[test]
    fn test_list_operation_logs_filter_by_target_type() {
        // 按 target_type 筛选应只返回匹配目标的日志
        let db = setup_db();
        let conn = db.lock().unwrap();
        insert_log(&conn, "CREATE", "medicine", 1, "创建药材");
        insert_log(&conn, "CREATE", "patient", 1, "创建患者");
        insert_log(&conn, "UPDATE", "patient", 1, "更新患者");

        let sql = "SELECT id, target_type FROM operation_logs WHERE target_type = ? ORDER BY id";
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt
            .query_map(["patient"], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap();
        let results: Vec<(i64, String)> = rows.map(|r| r.unwrap()).collect();
        assert_eq!(results.len(), 2, "应有 2 条 patient 日志");
        assert!(results.iter().all(|r| r.1 == "patient"));
    }

    // ---------- batch_import N+1 优化验证测试 ----------
    // 验证批量预查 IN + HashMap 模式正确识别已存在药材

    #[test]
    fn test_batch_import_pre_query_hashmap_pattern() {
        // 模拟 batch_import 的批量预查逻辑：IN 查询 + HashMap 查找
        let db = setup_db();
        let conn = db.lock().unwrap();
        // 预置 2 味已存在药材
        let id1 = insert_test_medicine(&conn, "已存在药材A");
        let id2 = insert_test_medicine(&conn, "已存在药材B");

        // 模拟导入记录：3 条（2 条已存在 + 1 条新建）
        let names: Vec<String> = vec![
            "已存在药材A".to_string(),
            "已存在药材B".to_string(),
            "新药材C".to_string(),
        ];

        // 批量预查：IN + HashMap（与 batch_import_medicines 逻辑一致）
        let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
        let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
        let mut existing_map: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        {
            let mut stmt = conn.prepare(&sql).unwrap();
            let rows = stmt
                .query_map(params_from_iter(name_params.iter()), |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })
                .unwrap();
            for r in rows {
                let (id, name) = r.unwrap();
                existing_map.insert(name, id);
            }
        }

        // 验证：已存在的 2 味应被识别，新药材不在 HashMap 中
        assert_eq!(existing_map.get("已存在药材A"), Some(&id1));
        assert_eq!(existing_map.get("已存在药材B"), Some(&id2));
        assert!(!existing_map.contains_key("新药材C"));

        // 模拟新建后更新 HashMap（处理同批次重复名称）
        let new_id = id2 + 1; // 模拟 last_insert_rowid
        existing_map.insert("新药材C".to_string(), new_id);
        assert_eq!(existing_map.get("新药材C"), Some(&new_id));
    }

    #[test]
    fn test_batch_import_duplicate_name_in_same_batch_uses_update() {
        // 同批次内重复名称：第一条 INSERT 后更新 HashMap，第二条应走 UPDATE
        let db = setup_db();
        let conn = db.lock().unwrap();

        // 模拟两条同名记录导入
        let names = ["重复药材".to_string(), "重复药材".to_string()];
        let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
        let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
        let mut existing_map: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        {
            let mut stmt = conn.prepare(&sql).unwrap();
            let rows = stmt
                .query_map(params_from_iter(name_params.iter()), |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })
                .unwrap();
            for r in rows {
                let (id, name) = r.unwrap();
                existing_map.insert(name, id);
            }
        }

        // 第一条：existing_map 为空 → 模拟 INSERT + 更新 HashMap
        assert!(!existing_map.contains_key("重复药材"), "首条应判定为新建");
        let new_id = insert_test_medicine(&conn, "重复药材");
        existing_map.insert("重复药材".to_string(), new_id);

        // 第二条：existing_map 已有 → 应走 UPDATE 路径
        assert_eq!(
            existing_map.get("重复药材"),
            Some(&new_id),
            "第二条应判定为更新"
        );
    }

    // 避免未使用警告
    #[test]
    fn test_sanitize_csv_formula() {
        // 公式注入字符需前置单引号
        assert_eq!(sanitize_csv_formula("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(sanitize_csv_formula("+1+1"), "'+1+1");
        assert_eq!(sanitize_csv_formula("@cmd"), "'@cmd");
        assert_eq!(sanitize_csv_formula("\tx"), "'\tx");
        // 负数不误伤
        assert_eq!(sanitize_csv_formula("-3"), "-3");
        assert_eq!(sanitize_csv_formula("-3.5"), "-3.5");
        // 非数字开头的 '-' 仍视为危险
        assert_eq!(sanitize_csv_formula("-cmd"), "'-cmd");
        // 普通文本不动
        assert_eq!(sanitize_csv_formula("甘草"), "甘草");
        assert_eq!(sanitize_csv_formula("3-9g"), "3-9g");
    }

    #[test]
    fn test_validate_ymd() {
        assert!(validate_ymd("2026-09-22", "效期").is_ok());
        // 斜杠格式会被 date()/字符串排序错误处理，必须拒绝
        assert!(validate_ymd("2026/9/1", "效期").is_err());
        assert!(validate_ymd("20260901", "效期").is_err());
        assert!(validate_ymd("不是日期", "效期").is_err());
        // 非法日历日（2 月 30 日）应拒绝
        assert!(validate_ymd("2026-02-30", "效期").is_err());
    }

    fn _ensure_arc_used() {
        let _ = Arc::new(1);
    }

    // ---------- 009 关联表精确回扣测试 ----------
    // 验证跨批次扣减的处方，删除时按 prescription_item_batches 精确回扣到各批次

    #[test]
    fn test_cross_batch_prescription_delete_restores_each_batch() {
        // 场景：药材有 B1(30,效期近) 和 B2(50,效期远)，处方扣 40（B1全扣30 + B2扣10）
        // 删除处方后，B1 应回到 30，B2 应回到 50（精确回扣，不是整量回扣到首批次）
        // 通过调用真实 helper restore_new_data_stock 验证，而非复制粘贴 SQL
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "跨批回扣测试");
        let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 10.0);
        let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-06-01"), 50.0, 12.0);

        // 模拟 create_prescription：FEFO 扣减 40
        let tx = conn.unchecked_transaction().unwrap();
        let batches = select_batches_fefo(&tx, mid, 40.0).expect("FEFO 应成功");
        assert_eq!(batches.len(), 2, "应跨 2 批次");
        // 写处方 + 明细
        tx.execute(
            "INSERT INTO prescriptions (patient_name, total_amount, created_by) VALUES ('测试', 440, '医生')",
            [],
        )
        .unwrap();
        let pid = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id) VALUES (?1,?2,'跨批回扣测试',40,'g',11,440,?3)",
            params![pid, mid, batches[0].batch_id],
        )
        .unwrap();
        let item_id = tx.last_insert_rowid();
        // 扣库存 + 写关联表
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1 WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price) VALUES (?1,?2,?3,?4)",
                params![item_id, b.batch_id, b.deduct, b.price],
            )
            .unwrap();
        }
        tx.commit().unwrap();

        // 验证扣减后：B1=0, B2=40
        let b1_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b1],
                |r| r.get(0),
            )
            .unwrap();
        let b2_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b2],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b1_qty, 0.0, "B1 扣减后应为 0");
        assert_eq!(b2_qty, 40.0, "B2 扣减后应为 40");

        // 调用真实 helper：fetch_prescription_items + fetch_batch_deductions + restore_new_data_stock
        let tx = conn.unchecked_transaction().unwrap();
        let items = fetch_prescription_items(&tx, pid).expect("查询处方明细应成功");
        assert_eq!(items.len(), 1, "应有 1 条明细");
        for (medicine_id, medicine_name, _total_qty) in &items {
            let pib_rows =
                fetch_batch_deductions(&tx, pid, *medicine_id).expect("查询批次扣减应成功");
            assert_eq!(pib_rows.len(), 2, "关联表应有 2 条扣减明细");
            restore_new_data_stock(&tx, *medicine_id, medicine_name, &pib_rows)
                .expect("新数据精确回扣应成功");
        }
        tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
        tx.execute(
            "DELETE FROM prescription_items WHERE prescription_id=?1",
            params![pid],
        )
        .unwrap();
        tx.execute("DELETE FROM prescriptions WHERE id=?1", params![pid])
            .unwrap();
        tx.commit().unwrap();

        // 验证回扣后：B1=30, B2=50（精确回扣到原批次，不是整量回扣到 B1）
        let b1_after: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b1],
                |r| r.get(0),
            )
            .unwrap();
        let b2_after: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b2],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b1_after, 30.0, "B1 精确回扣后应恢复为 30");
        assert_eq!(b2_after, 50.0, "B2 精确回扣后应恢复为 50");
        // 新数据回扣应写入 2 条退库历史（每个批次一条）
        let hist_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hist_count, 2, "应写入 2 条新数据退库历史（每批次一条）");
    }

    #[test]
    fn test_delete_prescription_duplicate_medicine_restores_once() {
        // 回归：同一药材在同一处方出现多行时，删除处方只应回扣一次。
        // 批次扣减明细按 (处方, 药材) 聚合，若逐明细行循环调用会重复回扣导致库存虚增。
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "同药多行回扣测试");
        let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 10.0);
        let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-06-01"), 50.0, 12.0);

        // 模拟 create_prescription：两条明细同一药材（20 + 10），FEFO 全扣在 B1
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute(
            "INSERT INTO prescriptions (patient_name, total_amount, created_by) VALUES ('多行测试', 330, '医生')",
            [],
        )
        .unwrap();
        let pid = tx.last_insert_rowid();
        let mut pib_data: Vec<(i64, f64)> = Vec::new();
        for qty in [20.0, 10.0] {
            tx.execute(
                "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id) VALUES (?1,?2,'同药多行回扣测试',?3,'g',11,?4,NULL)",
                params![pid, mid, qty, qty * 11.0],
            )
            .unwrap();
            let item_id = tx.last_insert_rowid();
            let batches = select_batches_fefo(&tx, mid, qty).expect("FEFO 应成功");
            for b in &batches {
                tx.execute(
                    "UPDATE inventory SET quantity=?1 WHERE id=?2",
                    params![b.batch_qty - b.deduct, b.batch_id],
                )
                .unwrap();
                tx.execute(
                    "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price) VALUES (?1,?2,?3,?4)",
                    params![item_id, b.batch_id, b.deduct, b.price],
                )
                .unwrap();
                pib_data.push((b.batch_id, b.deduct));
            }
        }
        tx.commit().unwrap();

        // 扣减后：B1 = 0（30 全扣），B2 = 50
        let b1_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b1],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b1_qty, 0.0, "B1 应被两条明细合计扣完");

        // 删除处方：走与命令一致的回扣 helper
        let tx = conn.unchecked_transaction().unwrap();
        restore_prescription_stock(&tx, pid).expect("回扣应成功");
        tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
        tx.execute(
            "DELETE FROM prescription_items WHERE prescription_id=?1",
            params![pid],
        )
        .unwrap();
        tx.commit().unwrap();

        // 修复前：两条明细各回扣一次合计 30 → B1 变 60（库存虚增）
        // 修复后：按药材去重只回扣一次 30 → B1 恢复 30
        let b1_after: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b1],
                |r| r.get(0),
            )
            .unwrap();
        let b2_after: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b2],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b1_after, 30.0, "B1 应回扣 30（去重后只回扣一次）");
        assert_eq!(b2_after, 50.0, "B2 不应被误回扣");
        // 退库历史每条批次明细一条（共 2 条），而非每明细行 × 每明细行（4 条）
        let hist_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            hist_count,
            pib_data.len() as i64,
            "退库历史应与批次扣减明细一一对应"
        );
    }

    #[test]
    fn test_restore_new_data_stock_falls_back_when_batch_deleted() {
        // 边界场景：处方记录的扣减批次已被单独删除，restore_new_data_stock 应回退到
        // "初始库存"或第一个批次，而非报错或丢失回扣量。
        // 通过调用真实 helper 验证 fallback 分支（batch_exists=false → find_fallback_batch_id）。
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "回退回扣测试");
        // 一个"初始库存"批次（80）作为 fallback 目标，一个 B1（30）作为原扣减批次
        let fallback_id = insert_test_batch(&conn, mid, "初始库存", None, 80.0, 5.0);
        let original_batch = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 10.0);

        // 写处方 + 明细 + 关联表（指向 B1）
        conn.execute(
            "INSERT INTO prescriptions (patient_name, total_amount, created_by) VALUES ('回退测试', 300, '医生')",
            [],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price, amount, batch_id) VALUES (?1,?2,'回退回扣测试',30,'g',10,300,?3)",
            params![pid, mid, original_batch],
        )
        .unwrap();
        let item_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price) VALUES (?1,?2,30,10)",
            params![item_id, original_batch],
        )
        .unwrap();

        // 模拟原批次 B1 已被单独删除（如批次清理）
        // 注意：pib.batch_id 有 FK 约束（ON DELETE NO ACTION），正常无法删除被引用的批次。
        // 此处关闭 FK 模拟"FK 关闭时产生的 legacy 不一致状态"，验证 restore_new_data_stock
        // 能优雅处理而非报错或丢失回扣量。
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        conn.execute("DELETE FROM inventory WHERE id=?1", params![original_batch])
            .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();

        // 调用 restore_new_data_stock：应检测到 B1 不存在，回退到"初始库存"
        let tx = conn.unchecked_transaction().unwrap();
        let pib_rows = fetch_batch_deductions(&tx, pid, mid).expect("查询批次扣减应成功");
        assert_eq!(pib_rows.len(), 1, "关联表应有 1 条扣减明细");
        restore_new_data_stock(&tx, mid, "回退回扣测试", &pib_rows)
            .expect("原批次已删时应回退成功");
        tx.commit().unwrap();

        // 回扣量 30 应加到 fallback 批次（初始库存 80 → 110）
        let fallback_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![fallback_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fallback_qty, 110.0, "回扣量应回退到初始库存批次");
        // 退库历史应记录原批次 id（保持可追溯），即使实际回扣到 fallback
        let hist: Option<i64> = conn
            .query_row(
                "SELECT batch_id FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
                params![mid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hist, Some(original_batch), "历史应记录原扣减批次 id");
    }

    // ---------- 批次 + 效期 + FEFO 出库测试 ----------
    // 008 迁移后的核心新逻辑：一药多批、近效期优先、跨批次扣减

    #[test]
    fn test_fefo_selects_nearest_expiry_first() {
        // 三批次效期不同，select_batches_fefo 应按近效期优先顺序返回
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "FEFO顺序测试");
        insert_test_batch(&conn, mid, "B1", Some("2026-12-01"), 50.0, 10.0);
        insert_test_batch(&conn, mid, "B2", Some("2026-08-01"), 30.0, 12.0);
        insert_test_batch(&conn, mid, "B3", Some("2027-01-01"), 40.0, 11.0);

        // 需要扣减 60，应先扣 B2（近效期 30）全部 30，再扣 B1 30
        let tx = conn.unchecked_transaction().unwrap();
        let batches = select_batches_fefo(&tx, mid, 60.0).expect("FEFO 应成功");
        tx.commit().unwrap();

        assert_eq!(batches.len(), 2, "应跨 2 个批次扣减");
        // 第一扣减项应为 B2（效期最近）
        assert_eq!(batches[0].batch_no, "B2", "近效期批次应优先");
        assert_eq!(batches[0].deduct, 30.0, "B2 应全部扣减");
        // 第二扣减项应为 B1
        assert_eq!(batches[1].batch_no, "B1");
        assert_eq!(batches[1].deduct, 30.0, "B1 应扣减剩余 30");
    }

    #[test]
    fn test_fefo_null_expiry_goes_last() {
        // 无效期的批次应排在最后出库
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "无效期排后测试");
        insert_test_batch(&conn, mid, "无期", None, 100.0, 5.0);
        insert_test_batch(&conn, mid, "有期", Some("2026-09-01"), 20.0, 8.0);

        // 需要扣减 30，应优先扣"有期"批次 20，再扣"无期"批次 10
        let tx = conn.unchecked_transaction().unwrap();
        let batches = select_batches_fefo(&tx, mid, 30.0).expect("FEFO 应成功");
        tx.commit().unwrap();

        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].batch_no, "有期", "有效期批次应优先于无效期");
        assert_eq!(batches[0].deduct, 20.0);
        assert_eq!(batches[1].batch_no, "无期", "无效期批次应最后扣减");
        assert_eq!(batches[1].deduct, 10.0);
    }

    #[test]
    fn test_fefo_insufficient_stock_returns_error() {
        // 总库存不足时 select_batches_fefo 应返回错误
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "FEFO不足测试");
        insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 10.0);
        insert_test_batch(&conn, mid, "B2", Some("2027-01-01"), 20.0, 11.0);

        let tx = conn.unchecked_transaction().unwrap();
        let result = select_batches_fefo(&tx, mid, 100.0);
        drop(tx); // 不 commit 即回滚
        assert!(result.is_err(), "总库存 50 < 需求 100 应返回错误");
    }

    #[test]
    fn test_batch_inbound_merges_same_batch() {
        // 模拟 update_stock 入库逻辑：同批次已存在应合并数量
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "同批合并测试");
        // 已存在批次 BATCH-A，库存 50
        insert_test_batch(&conn, mid, "BATCH-A", Some("2027-06-01"), 50.0, 10.0);

        // 模拟 update_stock 的入库合并路径（同 medicine_id + batch_no）
        let tx = conn.unchecked_transaction().unwrap();
        let change = 30.0_f64;
        let existing: Option<(i64, f64)> = tx
            .query_row(
                "SELECT id, quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
                params![mid, "BATCH-A"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .unwrap();
        let (inv_id, old_qty) = existing.expect("应找到同批次");
        tx.execute(
            "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![old_qty + change, inv_id],
        )
        .unwrap();
        tx.commit().unwrap();

        // 该批次库存应为 80
        let qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
                params![mid, "BATCH-A"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(qty, 80.0, "同批次入库应合并累加");
        // inventory 表对该药材应只有 1 行
        let cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory WHERE medicine_id=?1",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(cnt, 1, "同批次合并后应仅 1 行");
    }

    #[test]
    fn test_batch_inbound_new_batch_creates_new_row() {
        // 模拟 update_stock 入库逻辑：新批次应新建 inventory 行
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "新批新建测试");
        insert_test_batch(&conn, mid, "BATCH-A", Some("2027-06-01"), 50.0, 10.0);

        // 入库新批次 BATCH-B 30
        let tx = conn.unchecked_transaction().unwrap();
        let existing: Option<(i64, f64)> = tx
            .query_row(
                "SELECT id, quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
                params![mid, "BATCH-B"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .unwrap();
        assert!(existing.is_none(), "BATCH-B 应不存在");
        tx.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price, min_stock) VALUES (?1,?2,?3,?4,'g',?5,0)",
            params![mid, "BATCH-B", "2028-01-01", 30.0, 10.0],
        )
        .unwrap();
        tx.commit().unwrap();

        // 总库存应为 80（50 + 30）
        assert_eq!(get_quantity(&conn, mid), 80.0);
        let cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory WHERE medicine_id=?1",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(cnt, 2, "新批次入库后应有 2 行");
    }

    #[test]
    fn test_cross_batch_deduction_applies_correctly() {
        // 模拟 update_stock 出库：select_batches_fefo 返回后逐批次扣减
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "跨批扣减测试");
        let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 10.0);
        let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-01-01"), 50.0, 12.0);

        // 出库 40：应扣 B1 全部 30 + B2 10
        let tx = conn.unchecked_transaction().unwrap();
        let batches = select_batches_fefo(&tx, mid, 40.0).expect("FEFO 应成功");
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .unwrap();
        }
        tx.commit().unwrap();

        let b1_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b1],
                |row| row.get(0),
            )
            .unwrap();
        let b2_qty: f64 = conn
            .query_row(
                "SELECT quantity FROM inventory WHERE id=?1",
                params![b2],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(b1_qty, 0.0, "B1 应被扣完");
        assert_eq!(b2_qty, 40.0, "B2 应剩 40");
        assert_eq!(get_quantity(&conn, mid), 40.0);
    }

    #[test]
    fn test_list_expiring_batches_query() {
        // 验证 list_expiring_batches 的 SQL 筛选逻辑：
        // 仅返回有效期、quantity>0 且在 N 天内到期的批次，按效期升序
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "效期预警测试");
        // 近效期（30天内）— 应命中
        insert_test_batch(&conn, mid, "近效期", Some("2026-08-15"), 20.0, 10.0);
        // 远效期（>30天）— 不应命中
        insert_test_batch(&conn, mid, "远效期", Some("2027-12-31"), 50.0, 10.0);
        // 已过期 — 应命中（date <= now+N 包含过去日期）
        insert_test_batch(&conn, mid, "已过期", Some("2025-01-01"), 10.0, 10.0);
        // 无效期 — 不应命中
        insert_test_batch(&conn, mid, "无期", None, 100.0, 10.0);
        // 效期在窗口内但库存为 0 — 不应命中
        insert_test_batch(&conn, mid, "零库存", Some("2026-08-10"), 0.0, 10.0);

        // 模拟 list_expiring_batches 的查询（30 天窗口）
        let mut stmt = conn
            .prepare(
                "SELECT i.id, i.batch_no, i.expiry_date, i.quantity
                 FROM inventory i
                 JOIN medicines m ON i.medicine_id = m.id
                 WHERE i.expiry_date IS NOT NULL
                   AND i.expiry_date != ''
                   AND date(i.expiry_date) <= date('now', ?1)
                   AND i.quantity > 0
                 ORDER BY i.expiry_date ASC",
            )
            .unwrap();
        let rows = stmt
            .query_map(params!["+30 days"], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                ))
            })
            .unwrap();
        let results: Vec<(i64, String, String, f64)> = rows.map(|r| r.unwrap()).collect();

        // 应返回 2 条：已过期 + 近效期
        assert_eq!(results.len(), 2, "应命中近效期和已过期 2 条");
        // 按效期升序：已过期 < 近效期
        assert_eq!(results[0].1, "已过期", "效期最早应排第一");
        assert_eq!(results[1].1, "近效期");
    }

    #[test]
    fn test_dashboard_low_stock_aggregates_across_batches() {
        // 验证 get_dashboard_data 的低库存聚合：按 medicine_id SUM(quantity) 后比较 min_stock
        // 注意：种子迁移 001/007 会插入约 400 味药材库存，本测试只验证聚合 SQL 语义
        let db = setup_db();
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "多批低库存测试");
        // 两批次合计 80，min_stock 均为 100 → 聚合 MIN=100，80<=100 判为低库存
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price, min_stock) VALUES (?1,'B1','2026-12-01',30,'g',10,100)",
            params![mid],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price, min_stock) VALUES (?1,'B2','2027-06-01',50,'g',10,100)",
            params![mid],
        )
        .unwrap();

        // 模拟 get_dashboard_data 的低库存聚合 SQL，仅对测试药材统计
        let is_low: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (
                    SELECT medicine_id, SUM(quantity) as total_qty, MIN(min_stock) as min_threshold
                    FROM inventory
                    WHERE medicine_id = ?1
                    GROUP BY medicine_id
                    HAVING total_qty <= min_threshold
                )",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(is_low, 1, "合计 80 <= min_stock 100 应判为低库存");

        // 验证非低库存场景：插入库存充足的药材（合计 500 > min_stock 100）
        let mid2 = insert_test_medicine(&conn, "充足药材");
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price, min_stock) VALUES (?1,'B1','2027-06-01',500,'g',10,100)",
            params![mid2],
        )
        .unwrap();
        let is_low2: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (
                    SELECT medicine_id, SUM(quantity) as total_qty, MIN(min_stock) as min_threshold
                    FROM inventory
                    WHERE medicine_id = ?1
                    GROUP BY medicine_id
                    HAVING total_qty <= min_threshold
                )",
                params![mid2],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(is_low2, 0, "合计 500 > 100 不应判为低库存");
    }

    // ==================== v1.13.0 时间口径回归测试 ====================

    #[test]
    fn test_normalize_local_datetime() {
        // 日期串补全为本地时间；非法格式必须在入口拒绝，否则会破坏字符串排序与日期筛选
        assert_eq!(
            normalize_local_datetime("2026-10-27").unwrap(),
            "2026-10-27 00:00:00"
        );
        assert_eq!(
            normalize_local_datetime(" 2026-10-27 20:05:09 ").unwrap(),
            "2026-10-27 20:05:09"
        );
        assert!(normalize_local_datetime("2026/10/27").is_err());
        assert!(normalize_local_datetime("2026-13-01").is_err());
        assert!(normalize_local_datetime("").is_err());
    }

    /// 回归测试：处方 created_at 存本地墙上时间，统计/日结不得再叠加时区换算。
    ///
    /// 历史 bug：写入本地时间、查询时又用 `date(created_at, 'localtime')` 转一次，
    /// 中国时区（+8h）下本地 16:00 之后开的处方会被算到次日，日结/营业额/日期筛选全错。
    /// 本测试固定 20:00 的本地时间串：若再次引入 'localtime'/'utc' 换算会立即失败。
    #[test]
    fn test_business_date_is_local_wall_clock() {
        let db = setup_db();
        let mid;
        {
            let conn = db.lock().unwrap();
            mid = insert_test_medicine(&conn, "时区测试药材");
            conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 100, 'g', 10, 5)",
                params![mid],
            )
            .unwrap();
        }
        let pid;
        {
            let conn = db.lock().unwrap();
            let input = CreatePrescriptionInput {
                prescription: Prescription {
                    id: None,
                    patient_id: None,
                    patient_name: "时区测试患者".to_string(),
                    patient_age: None,
                    patient_gender: "女".to_string(),
                    diagnosis: "测试".to_string(),
                    dosage_count: 1,
                    usage_method: String::new(),
                    total_amount: 0.0,
                    created_by: "测试医生".to_string(),
                    created_at: Some("2026-10-27 20:00:00".to_string()),
                },
                items: vec![PrescriptionItem {
                    id: None,
                    prescription_id: None,
                    medicine_id: mid,
                    medicine_name: "时区测试药材".to_string(),
                    quantity: 5.0,
                    unit: "g".to_string(),
                    price: 10.0,
                    amount: 50.0,
                    batch_id: None,
                }],
            };
            pid = create_prescription_impl(&conn, input).unwrap();
        }

        let conn = db.lock().unwrap();
        // 1) 存储原样保留，不做任何时区换算
        let (stored, stored_date): (String, String) = conn
            .query_row(
                "SELECT created_at, date(created_at) FROM prescriptions WHERE id=?1",
                params![pid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, "2026-10-27 20:00:00");
        assert_eq!(
            stored_date, "2026-10-27",
            "业务日期必须是本地日历日，不能被时区换算推后一天"
        );

        // 2) 当日日结应把该处方算作「待收」
        let settlement = get_daily_settlement_impl(&conn, "2026-10-27".to_string()).unwrap();
        assert_eq!(settlement.pending_count, 1, "当日待收处方数应为 1");
        assert_eq!(settlement.pending_total, 50.0);

        // 3) 次日不应再出现（旧实现会把它算到 10-28）
        let next_day = get_daily_settlement_impl(&conn, "2026-10-28".to_string()).unwrap();
        assert_eq!(next_day.pending_count, 0, "次日不应包含前一晚的处方");
    }

    /// 回归测试（P1）：收款金额校验与 paid_at 语义。
    ///
    /// - 0 元收款必须拒绝：否则「待收」判定（NOT EXISTS payments）会把处方误判为已结清；
    /// - 超过应收金额必须拒绝：抹零只允许向下；
    /// - 重复收款视为修改金额，paid_at 保留首次收款时间（否则修改金额会把收入挪到别的日结日）。
    #[test]
    fn test_record_payment_validation_and_paid_at_preserved() {
        let db = setup_db();
        let mid;
        {
            let conn = db.lock().unwrap();
            mid = insert_test_medicine(&conn, "收款校验药材");
            conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price, min_stock) VALUES (?1, 100, 'g', 10, 5)",
                params![mid],
            )
            .unwrap();
        }
        let pid;
        {
            let conn = db.lock().unwrap();
            let input = CreatePrescriptionInput {
                prescription: Prescription {
                    id: None,
                    patient_id: None,
                    patient_name: "收款校验患者".to_string(),
                    patient_age: None,
                    patient_gender: "男".to_string(),
                    diagnosis: "测试".to_string(),
                    dosage_count: 1,
                    usage_method: String::new(),
                    total_amount: 0.0,
                    created_by: "测试医生".to_string(),
                    created_at: Some("2026-10-27 09:00:00".to_string()),
                },
                items: vec![PrescriptionItem {
                    id: None,
                    prescription_id: None,
                    medicine_id: mid,
                    medicine_name: "收款校验药材".to_string(),
                    quantity: 5.0,
                    unit: "g".to_string(),
                    price: 10.0,
                    amount: 50.0,
                    batch_id: None,
                }],
            };
            pid = create_prescription_impl(&conn, input).unwrap();
        }

        let conn = db.lock().unwrap();
        // 应收 50：0 元 / 超额必须拒绝，应收或抹零允许
        assert!(
            record_payment_impl(&conn, pid, 0.0, "cash".to_string(), None, None).is_err(),
            "0 元收款必须被拒绝"
        );
        assert!(
            record_payment_impl(&conn, pid, 50.02, "cash".to_string(), None, None).is_err(),
            "超过应收金额必须被拒绝"
        );
        assert!(record_payment_impl(&conn, pid, 50.0, "cash".to_string(), None, None).is_ok());

        // 人为改旧的 paid_at，再修改金额：paid_at 应保持不变
        conn.execute(
            "UPDATE payments SET paid_at='2026-01-01 00:00:00' WHERE prescription_id=?1",
            params![pid],
        )
        .unwrap();
        let id2 = record_payment_impl(&conn, pid, 45.0, "wechat".to_string(), None, None).unwrap();
        let (paid_at, amount, method, count): (String, f64, String, i64) = conn
            .query_row(
                "SELECT paid_at, amount, method, (SELECT COUNT(*) FROM payments WHERE prescription_id=?1) FROM payments WHERE id=?2",
                params![pid, id2],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(paid_at, "2026-01-01 00:00:00", "修改收款不应刷新 paid_at");
        assert_eq!(amount, 45.0);
        assert_eq!(method, "wechat");
        assert_eq!(count, 1, "一个处方只应有一条收款记录");
    }

    // ---------- 备份还原：强制清单校验 + 加密备份解密（v1.14.0） ----------

    /// 还原测试的独立临时目录（含进程/纳秒后缀，避免并行用例互踩）
    fn restore_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "restore_impl_test_{}_{}_{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 用独立连接生成一份带标记表的源库文件，返回其路径
    fn write_source_db(dir: &Path, name: &str) -> PathBuf {
        let src = dir.join(name);
        let conn = Connection::open(&src).unwrap();
        conn.execute_batch(
            "CREATE TABLE restore_marker (id INTEGER PRIMARY KEY);
             INSERT INTO restore_marker (id) VALUES (42);",
        )
        .unwrap();
        drop(conn);
        src
    }

    /// 写清单文件；checksum 为该文件的 SHA256
    fn write_manifest(src: &Path, checksum: &str, encrypted: bool) {
        let manifest = serde_json::json!({
            "backup_path": src.to_string_lossy(),
            "checksum": checksum,
            "created_at": "2026-10-30 08:00:00",
            "encrypted": encrypted,
        });
        std::fs::write(
            src.with_extension("json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn test_restore_requires_manifest() {
        let dir = restore_test_dir("no_manifest");
        let db_path = dir.join("medicine_system.db");
        let state = DbState::new(&db_path).unwrap();
        state.run_migrations().unwrap();

        // 无清单的备份必须被拒绝（v1.14.0 收紧：旧实现清单缺失时跳过校验直接还原）
        let src = write_source_db(&dir, "backup_no_manifest.db");
        let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
        assert!(err.contains("清单"), "错误信息应提到清单: {err}");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_restore_rejects_manifest_without_checksum() {
        let dir = restore_test_dir("no_checksum");
        let db_path = dir.join("medicine_system.db");
        let state = DbState::new(&db_path).unwrap();
        state.run_migrations().unwrap();

        let src = write_source_db(&dir, "backup_no_checksum.db");
        let manifest = serde_json::json!({ "checksum": "", "encrypted": false });
        std::fs::write(
            src.with_extension("json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
        assert!(err.contains("校验值"), "缺校验值应被拒绝: {err}");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_restore_rejects_checksum_mismatch() {
        let dir = restore_test_dir("bad_checksum");
        let db_path = dir.join("medicine_system.db");
        let state = DbState::new(&db_path).unwrap();
        state.run_migrations().unwrap();

        let src = write_source_db(&dir, "backup_bad.db");
        write_manifest(&src, "deadbeef", false);
        let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
        assert!(err.contains("完整性校验失败"), "校验不匹配应报错: {err}");
        // 当前库必须未被替换：业务表仍可查询
        {
            let conn = state.lock().unwrap();
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM medicines", [], |r| r.get(0))
                .unwrap();
            assert!(count > 0, "校验失败后当前库不应被破坏");
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_restore_plaintext_roundtrip() {
        let dir = restore_test_dir("plain_roundtrip");
        let db_path = dir.join("medicine_system.db");
        let state = DbState::new(&db_path).unwrap();
        state.run_migrations().unwrap();

        let src = write_source_db(&dir, "backup_plain.db");
        let expected = compute_file_sha256(&src.to_path_buf()).unwrap();
        write_manifest(&src, &expected, false);

        restore_backup_impl(&src, &db_path, &state).expect("明文备份还原应成功");

        {
            let conn = state.lock().unwrap();
            let marker: i64 = conn
                .query_row("SELECT id FROM restore_marker", [], |r| r.get(0))
                .unwrap();
            assert_eq!(marker, 42, "还原后应能读到备份中的数据");
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 加密备份还原：先 DPAPI 解密，再按明文 SHA256 校验后替换（仅 Windows）
    #[cfg(windows)]
    #[test]
    fn test_restore_encrypted_roundtrip() {
        let dir = restore_test_dir("encrypted_roundtrip");
        let db_path = dir.join("medicine_system.db");
        let state = DbState::new(&db_path).unwrap();
        state.run_migrations().unwrap();

        // 源库明文 → 加密为备份
        let plain_src = write_source_db(&dir, "plain_src.db");
        let plain = std::fs::read(&plain_src).unwrap();
        let plain_sha = {
            use sha2::Digest;
            let mut h = sha2::Sha256::new();
            h.update(&plain);
            h.finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let src = dir.join("backup_encrypted.db");
        std::fs::write(&src, crate::security::dpapi_protect(&plain).unwrap()).unwrap();
        write_manifest(&src, &plain_sha, true);

        restore_backup_impl(&src, &db_path, &state).expect("加密备份还原应成功");

        {
            let conn = state.lock().unwrap();
            let marker: i64 = conn
                .query_row("SELECT id FROM restore_marker", [], |r| r.get(0))
                .unwrap();
            assert_eq!(marker, 42);
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
