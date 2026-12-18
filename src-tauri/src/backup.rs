// 数据备份核心逻辑：供 create_backup 命令与启动时自动每日备份共用
//
// 自动备份策略：
// - 每日首次启动时，若当天尚无任何备份（手动或自动），静默创建一份
//   `medicine_system_auto_YYYYMMDD_HHMMSS.db`；
// - 仅自动备份参与保留策略（默认保留最近 14 份），手动备份永不清理。
//
// 备份加密（v1.14.0）：按应用设置 backup_encrypted（默认开启）对备份文件做
// Windows DPAPI 加密；清单中 checksum 仍为**明文**内容的 SHA256，还原时先
// 解密再校验。加密失败时中止备份（宁可不备份，也不能静默留下明文副本）。

use crate::commands::compute_file_sha256;
use crate::models::BackupInfo;
use rusqlite::Connection;
use std::path::Path;
use tauri::Manager;

/// 自动备份保留份数（超出后删除最旧的自动备份）
pub const AUTO_BACKUP_KEEP: usize = 14;

/// 创建数据库备份文件：checkpoint 落盘 → 复制 → SHA256 → （加密）→ 写清单
///
/// `filename_stem` 为不含扩展名的文件名（如 `medicine_system_20260927_120000`
/// 或 `medicine_system_auto_20260927_120000`），生成 `<stem>.db` 与 `<stem>.json`。
/// `encrypt=true` 时备份文件为 DPAPI 密文，清单追加 `"encrypted": true`。
pub fn create_backup_file(
    conn: &Connection,
    app_data_dir: &Path,
    filename_stem: &str,
    encrypt: bool,
) -> Result<BackupInfo, String> {
    let db_path = app_data_dir.join("medicine_system.db");
    if !db_path.exists() {
        return Err(format!("数据库文件不存在: {}", db_path.display()));
    }
    let backup_dir = app_data_dir.join("backups");
    std::fs::create_dir_all(&backup_dir).map_err(|e| format!("创建备份目录失败: {e}"))?;

    let now = chrono::Local::now();
    let timestamp = now.format("%Y%m%d_%H%M%S").to_string();
    let created_at = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let backup_filename = format!("{filename_stem}.db");
    let backup_path = backup_dir.join(&backup_filename);

    // WAL 数据先落盘；busy=1 时重试，避免备份缺事务（原实现丢弃 checkpoint 结果）
    checkpoint_wal(conn)?;

    // 任一环节失败都清理半成品，避免留下无清单的孤儿 .db
    let result = (|| -> Result<BackupInfo, String> {
        std::fs::copy(&db_path, &backup_path).map_err(|e| format!("复制数据库失败: {e}"))?;

        // checksum 口径：加密前的明文内容 SHA256（还原时解密后按此校验）
        let checksum = compute_file_sha256(&backup_path)?;

        // DPAPI 加密：以密文覆盖备份文件；失败则中止（外层统一清理半成品）
        if encrypt {
            let plain =
                std::fs::read(&backup_path).map_err(|e| format!("读取备份文件失败: {e}"))?;
            let encrypted = crate::security::dpapi_protect(&plain)
                .map_err(|e| format!("备份加密失败（已中止，未生成明文备份）: {e}"))?;
            std::fs::write(&backup_path, &encrypted)
                .map_err(|e| format!("写入加密备份失败: {e}"))?;
        }

        let file_size = std::fs::metadata(&backup_path)
            .map(|m| m.len())
            .unwrap_or(0);

        let manifest = serde_json::json!({
            "backup_path": backup_path.to_string_lossy(),
            "file_size": file_size,
            "checksum": checksum,
            "created_at": created_at,
            "timestamp": timestamp,
            "filename": backup_filename,
            "encrypted": encrypt,
        });
        let manifest_path = backup_dir.join(format!("{filename_stem}.json"));
        // 原子写清单：先写 .json.tmp 再 rename，断电不会留下"有 db 无清单"的孤儿备份
        write_manifest_atomic(
            &manifest_path,
            &serde_json::to_string_pretty(&manifest).map_err(|e| format!("序列化清单失败: {e}"))?,
        )?;

        Ok(BackupInfo {
            backup_path: backup_path.to_string_lossy().to_string(),
            file_size,
            checksum,
            created_at,
            encrypted: encrypt,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(backup_dir.join(format!("{filename_stem}.json.tmp")));
    }
    result
}

/// WAL checkpoint(FULL)：读取 (busy, log, checkpointed) 三元组。
/// busy=1 说明仍有读写事务未结束，此时复制可能缺事务，重试 3 次后返回错误。
fn checkpoint_wal(conn: &Connection) -> Result<(), String> {
    for attempt in 1..=3 {
        let (busy, log, checkpointed): (i64, i64, i64) = conn
            .query_row("PRAGMA wal_checkpoint(FULL);", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| format!("数据库 checkpoint 失败: {e}"))?;
        if busy == 0 {
            return Ok(());
        }
        eprintln!(
            "[backup] WAL checkpoint 忙（第 {attempt}/3 次）: log={log}, checkpointed={checkpointed}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100 * attempt as u64));
    }
    Err("数据库 WAL checkpoint 连续 3 次忙（busy=1），已中止备份，避免备份缺少事务".to_string())
}

/// 原子写清单：临时文件 + rename，避免断电留下半截 JSON 与孤儿 .db
fn write_manifest_atomic(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, content).map_err(|e| format!("写入临时清单失败: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("原子替换备份清单失败: {e}"));
    }
    Ok(())
}

/// 当天是否已有**有效**备份：必须同时存在 .db 与可解析且含校验值的 .json 清单。
/// `pre_restore_*`（还原前安全副本）与无清单的孤儿 .db 均不计入，避免跳过真正的每日备份。
pub fn has_backup_today(backup_dir: &Path, today: &str) -> bool {
    let marker = format!("_{today}");
    let Ok(entries) = std::fs::read_dir(backup_dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("medicine_system_")
            || name.starts_with("medicine_system_pre_restore_")
            || !name.contains(&marker)
            || !name.ends_with(".db")
        {
            return false;
        }
        let Ok(text) = std::fs::read_to_string(e.path().with_extension("json")) else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return false;
        };
        value["checksum"]
            .as_str()
            .or_else(|| value["md5"].as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    })
}

/// 自动备份检查的可测核心：当天无有效备份则创建一份并清理过期自动备份。
/// `Ok(Some(info))` 表示本次创建了备份，`Ok(None)` 表示当天已有有效备份。
/// 失败返回 Err，不再静默吞掉（周期性任务据此记录日志）。
pub fn auto_backup_if_needed_checked(
    app_data_dir: &Path,
    conn: &Connection,
) -> Result<Option<BackupInfo>, String> {
    let backup_dir = app_data_dir.join("backups");
    let today = chrono::Local::now().format("%Y%m%d").to_string();
    if has_backup_today(&backup_dir, &today) {
        return Ok(None);
    }
    let stem = format!(
        "medicine_system_auto_{}",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    );
    let encrypt = crate::security::backup_encryption_enabled(conn)?;
    let info = create_backup_file(conn, app_data_dir, &stem, encrypt)?;
    let removed = prune_auto_backups(&backup_dir, AUTO_BACKUP_KEEP)?;
    let flag = if info.encrypted {
        "已加密"
    } else {
        "未加密"
    };
    println!(
        "[backup] 已自动创建每日备份（{flag}）{}（清理过期自动备份 {removed} 份）",
        info.backup_path
    );
    Ok(Some(info))
}

/// 启动时自动备份入口（兼容旧调用点）：失败只输出 stderr，绝不阻塞应用启动。
/// 新代码应调用 `auto_backup_if_needed_checked` 以获取错误信息。
pub fn auto_backup_if_needed(app_data_dir: &Path, conn: &Connection) {
    if let Err(e) = auto_backup_if_needed_checked(app_data_dir, conn) {
        eprintln!("[backup] 自动备份失败（不影响启动）: {e}");
    }
}

/// 自动备份默认检查周期（小时）
pub const AUTO_BACKUP_INTERVAL_HOURS: u64 = 6;

/// 启动周期性自动备份任务（默认每 6 小时）。
///
/// 注意：需要在 `app.manage(db_state)` **之后**调用；任务内通过 AppHandle 取回
/// DbState 并持锁检查，避免把非 Send 的 MutexGuard / Connection 跨 await 持有。
/// 首次 tick 立即返回并跳过（启动阶段已检查过一次），之后每隔 N 小时检查。
pub fn start_auto_backup_scheduler(app_handle: tauri::AppHandle) {
    start_auto_backup_scheduler_with_interval(app_handle, AUTO_BACKUP_INTERVAL_HOURS);
}

/// 同 `start_auto_backup_scheduler`，可自定义检查周期（小时，最小 1 小时）
pub fn start_auto_backup_scheduler_with_interval(
    app_handle: tauri::AppHandle,
    interval_hours: u64,
) {
    tauri::async_runtime::spawn(async move {
        let secs = interval_hours.saturating_mul(3600).max(3600);
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(secs));
        ticker.tick().await; // 首次 tick 立即触发，跳过以免与启动检查重复
        loop {
            ticker.tick().await;
            let app_data_dir = match app_handle.path().app_data_dir() {
                Ok(dir) => dir,
                Err(e) => {
                    eprintln!("[backup] 定时备份无法获取数据目录: {e}");
                    continue;
                }
            };
            let Some(state) = app_handle.try_state::<crate::db::DbState>() else {
                eprintln!("[backup] 定时备份跳过：DbState 尚未注册");
                continue;
            };
            let checked = match state.lock() {
                Ok(conn) => auto_backup_if_needed_checked(&app_data_dir, &conn),
                Err(e) => Err(e),
            };
            match checked {
                Ok(Some(info)) => println!("[backup] 定时自动备份完成: {}", info.backup_path),
                Ok(None) => {}
                Err(e) => eprintln!("[backup] 定时自动备份失败: {e}"),
            }
        }
    });
}

/// 清理最旧的自动备份（`medicine_system_auto_*`），保留最近 `keep` 份；
/// 手动备份不受影响。返回删除的份数。
pub fn prune_auto_backups(backup_dir: &Path, keep: usize) -> Result<usize, String> {
    let mut autos: Vec<std::path::PathBuf> = match std::fs::read_dir(backup_dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("medicine_system_auto_") && n.ends_with(".db"))
                    .unwrap_or(false)
            })
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("读取备份目录失败: {e}")),
    };
    // 文件名内嵌时间戳，按名称排序即按时间排序
    autos.sort();
    if autos.len() <= keep {
        return Ok(0);
    }
    let to_remove = autos.len() - keep;
    for path in &autos[..to_remove] {
        std::fs::remove_file(path)
            .map_err(|e| format!("清理旧备份失败 ({}): {e}", path.display()))?;
        let manifest = path.with_extension("json");
        if manifest.exists() {
            let _ = std::fs::remove_file(manifest);
        }
    }
    Ok(to_remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "backup_test_{}_{}_{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_create_backup_file_roundtrip() {
        let dir = temp_dir("roundtrip");
        let db_path = dir.join("medicine_system.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE t(v TEXT); INSERT INTO t VALUES('药');")
            .unwrap();

        let info = create_backup_file(&conn, &dir, "medicine_system_20260927_120000", false)
            .expect("备份应成功");
        let backup_path = std::path::PathBuf::from(&info.backup_path);
        assert!(backup_path.exists(), "备份文件应存在");
        assert!(backup_path.with_extension("json").exists(), "清单应存在");
        assert!(!info.encrypted, "未开加密时清单不应标记加密");
        assert_eq!(
            info.checksum,
            compute_file_sha256(&backup_path).expect("重新计算校验和应成功"),
            "清单校验和应与文件一致"
        );

        // 备份副本应可独立打开并查询（验证复制完整性）
        {
            let copied = Connection::open(&backup_path).unwrap();
            let v: String = copied
                .query_row("SELECT v FROM t LIMIT 1", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v, "药");
        } // copied 在此 drop，释放文件句柄后再清理临时目录

        drop(conn); // 释放主库句柄（Windows 下先关句柄再删目录）
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 加密备份：文件为 DPAPI 密文（明文库可独立打开、密文不能）、
    /// 清单标记 encrypted=true 且 checksum 为解密后明文的 SHA256
    #[cfg(windows)]
    #[test]
    fn test_create_backup_file_encrypted() {
        let dir = temp_dir("encrypted");
        let db_path = dir.join("medicine_system.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE t(v TEXT); INSERT INTO t VALUES('保密药方');")
            .unwrap();

        let info = create_backup_file(&conn, &dir, "medicine_system_20261030_080000", true)
            .expect("加密备份应成功");
        assert!(info.encrypted, "清单结果应标记加密");
        let backup_path = std::path::PathBuf::from(&info.backup_path);
        let blob = std::fs::read(&backup_path).unwrap();
        assert!(
            crate::security::is_dpapi_blob(&blob),
            "备份文件应为 DPAPI 密文"
        );
        // 密文不再能作为 SQLite 读取（内容已整体加密；Connection::open 是懒校验，
        // 必须实际查询才会报 "file is not a database"）
        {
            let probe = Connection::open(&backup_path).unwrap();
            assert!(
                probe
                    .query_row("SELECT COUNT(*) FROM t", [], |r| r.get::<_, i64>(0))
                    .is_err(),
                "密文不应能当 SQLite 查询"
            );
        }

        // 解密后内容校验和应与清单一致（与还原路径的校验口径相同）
        let plain = crate::security::dpapi_unprotect(&blob).expect("解密应成功");
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        hasher.update(&plain);
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, info.checksum, "清单 checksum 应为明文的 SHA256");

        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_has_backup_today() {
        let dir = temp_dir("today");
        let today = "20260927";
        assert!(!has_backup_today(&dir, today), "空目录应视为无备份");

        std::fs::write(dir.join("medicine_system_20260926_100000.db"), b"x").unwrap();
        assert!(!has_backup_today(&dir, today), "仅昨日备份不算今日已备份");

        std::fs::write(dir.join("medicine_system_20260927_120000.db"), b"x").unwrap();
        assert!(
            !has_backup_today(&dir, today),
            "无清单的孤儿 .db 不应算作今日备份"
        );
        write_test_manifest(&dir, "medicine_system_20260927_120000");
        assert!(
            has_backup_today(&dir, today),
            "今日手动备份（含清单）应命中"
        );

        std::fs::write(dir.join("medicine_system_auto_20260927_130000.db"), b"x").unwrap();
        write_test_manifest(&dir, "medicine_system_auto_20260927_130000");
        assert!(has_backup_today(&dir, today), "今日自动备份应命中");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 写一份最小合法清单（供 has_backup_today 测试使用）
    fn write_test_manifest(dir: &std::path::Path, stem: &str) {
        let manifest = serde_json::json!({
            "backup_path": dir.join(format!("{stem}.db")).to_string_lossy(),
            "checksum": "a1b2c3",
            "created_at": "2026-09-27 12:00:00",
        });
        std::fs::write(
            dir.join(format!("{stem}.json")),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    /// pre_restore 安全副本与孤儿 db 都不得算作当日备份
    #[test]
    fn test_has_backup_today_excludes_pre_restore_and_orphans() {
        let dir = temp_dir("exclude");
        let today = "20260927";
        std::fs::write(
            dir.join("medicine_system_pre_restore_20260927_080000.db"),
            b"x",
        )
        .unwrap();
        write_test_manifest(&dir, "medicine_system_pre_restore_20260927_080000");
        assert!(
            !has_backup_today(&dir, today),
            "pre_restore 副本即使有清单也不算当日备份"
        );

        // 清单损坏同样不算
        std::fs::write(dir.join("medicine_system_20260927_090000.db"), b"x").unwrap();
        std::fs::write(
            dir.join("medicine_system_20260927_090000.json"),
            b"{ broken",
        )
        .unwrap();
        assert!(!has_backup_today(&dir, today), "清单 JSON 非法不算有效备份");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 清单写入是原子的：完成后 .tmp 不残留，最终 JSON 可解析
    #[test]
    fn test_write_manifest_atomic() {
        let dir = temp_dir("manifest_atomic");
        let path = dir.join("medicine_system_20260927_120000.json");
        write_manifest_atomic(&path, "{\"checksum\": \"abc\"}").unwrap();
        assert!(path.exists(), "最终清单应存在");
        assert!(
            !path.with_extension("json.tmp").exists(),
            "临时清单不应残留"
        );
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["checksum"], "abc");

        // 覆盖写同样原子
        write_manifest_atomic(&path, "{\"checksum\": \"def\"}").unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["checksum"], "def");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// checkpoint 结果被真正读取（不再被 execute_batch 丢弃）
    #[test]
    fn test_checkpoint_wal_reads_result() {
        let dir = temp_dir("checkpoint");
        let conn = Connection::open(dir.join("medicine_system.db")).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(v TEXT);")
            .unwrap();
        checkpoint_wal(&conn).expect("无并发事务时 checkpoint 应成功");
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_prune_auto_backups_keeps_manual() {
        let dir = temp_dir("prune");
        // 5 份自动备份 + 2 份手动备份
        for d in ["20260921", "20260922", "20260923", "20260924", "20260925"] {
            std::fs::write(
                dir.join(format!("medicine_system_auto_{d}_090000.db")),
                b"x",
            )
            .unwrap();
            std::fs::write(
                dir.join(format!("medicine_system_auto_{d}_090000.json")),
                b"{}",
            )
            .unwrap();
        }
        for d in ["20260920", "20260926"] {
            std::fs::write(dir.join(format!("medicine_system_{d}_100000.db")), b"x").unwrap();
        }

        let removed = prune_auto_backups(&dir, 3).unwrap();
        assert_eq!(removed, 2, "5 份保留 3 份应删除最旧 2 份");
        assert!(!dir.join("medicine_system_auto_20260921_090000.db").exists());
        assert!(!dir.join("medicine_system_auto_20260922_090000.db").exists());
        assert!(dir.join("medicine_system_auto_20260923_090000.db").exists());
        assert!(
            !dir.join("medicine_system_auto_20260921_090000.json")
                .exists(),
            "被删备份的清单应一并删除"
        );
        // 手动备份不受保留策略影响
        assert!(dir.join("medicine_system_20260920_100000.db").exists());
        assert!(dir.join("medicine_system_20260926_100000.db").exists());

        // 已不超限时再次调用应无动作
        assert_eq!(prune_auto_backups(&dir, 3).unwrap(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
