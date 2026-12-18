// 数据备份与还原（命令层；核心逻辑在 crate::backup，加密在 crate::security）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
    let pre_restore_path = {
        let stem = format!(
            "medicine_system_pre_restore_{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S")
        );
        let conn = state.lock()?;
        let encrypt = crate::security::backup_encryption_enabled(&conn)?;
        crate::backup::create_backup_file(&conn, &app_data_dir, &stem, encrypt)
            .map_err(|e| format!("还原前自动备份失败，已中止还原: {e}"))?;
        // 校验退路真的可用（.db 非空 + 清单合法）后才允许覆盖当前库
        validate_pre_restore_pair(&app_data_dir, &stem)?
    };

    restore_backup_impl_with_rollback(&src, &db_path, &state, Some(&pre_restore_path))?;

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

/// 校验还原前安全副本确实可用：.db 非空且配套清单合法，否则中止还原
fn validate_pre_restore_pair(
    app_data_dir: &std::path::Path,
    stem: &str,
) -> Result<PathBuf, String> {
    let dir = app_data_dir.join("backups");
    let db = dir.join(format!("{stem}.db"));
    let manifest = dir.join(format!("{stem}.json"));
    let size = std::fs::metadata(&db)
        .map(|m| m.len())
        .map_err(|e| format!("还原前备份文件不可读（{}）: {e}", db.display()))?;
    if size == 0 {
        return Err(format!(
            "还原前备份文件为空（{}），已中止还原",
            db.display()
        ));
    }
    let text = std::fs::read_to_string(&manifest)
        .map_err(|e| format!("还原前备份清单不可读（{}）: {e}", manifest.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("还原前备份清单解析失败: {e}"))?;
    value["checksum"]
        .as_str()
        .or_else(|| value["md5"].as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "还原前备份清单缺少校验值，已中止还原".to_string())?;
    Ok(db)
}

/// 还原核心（供命令与单测共用）：强制清单校验 → 加密备份解密 → 原子替换 → 补跑迁移
///
/// 校验规则（v1.14.0 收紧）：
/// - 备份**必须**携带清单文件，缺清单直接拒绝（旧版"清单存在才校验"会放过被篡改的备份）；
/// - 清单**必须**包含校验值，缺校验值直接拒绝；
/// - `encrypted: true` 的备份先经 DPAPI 解密为明文写入临时文件，再按清单 checksum
///   （明文 SHA256）校验——换电脑/换 Windows 账户时解密失败并给出明确提示。
///
/// 仅测试使用：生产命令 `restore_backup` 走带 pre_restore 回滚的
/// `restore_backup_impl_with_rollback`，此处保留无回滚包装供单测直接验证核心校验。
#[cfg(test)]
pub(crate) fn restore_backup_impl(
    src: &Path,
    db_path: &Path,
    state: &DbState,
) -> Result<(), String> {
    restore_backup_impl_with_rollback(src, db_path, state, None)
}

/// 带 pre_restore 回退路径的还原核心：
/// 校验清单 → 解密 → 校验 → 原子替换 → 补跑迁移；
/// 若迁移失败，自动用 pre_restore 再还原一次，避免数据库停在"文件已替换但 schema 未升级"的不可用状态。
pub(crate) fn restore_backup_impl_with_rollback(
    src: &Path,
    db_path: &Path,
    state: &DbState,
    pre_restore: Option<&Path>,
) -> Result<(), String> {
    stage_and_replace_backup(src, db_path, state)?;

    if let Err(mig_err) = state.run_migrations() {
        if let Some(pre) = pre_restore.filter(|p| p.exists()) {
            eprintln!(
                "[backup] 还原后迁移失败，尝试回退到 pre_restore: {}",
                pre.display()
            );
            return match stage_and_replace_backup(pre, db_path, state)
                .and_then(|_| state.run_migrations())
            {
                Ok(()) => Err(format!(
                    "还原后升级数据库结构失败，已自动回退到还原前状态（{}）：{mig_err}",
                    pre.display()
                )),
                Err(back_err) => Err(format!(
                    "还原后升级失败：{mig_err}；自动回退到 pre_restore（{}）也失败：{back_err}。请手动用该备份文件还原。",
                    pre.display()
                )),
            };
        }
        return Err(format!(
            "还原成功但升级数据库结构失败，请用 backups 目录中的 pre_restore 备份回退: {mig_err}"
        ));
    }
    Ok(())
}

/// 校验 + 原子替换（不含迁移），供正常还原与迁移失败回退共用
fn stage_and_replace_backup(src: &Path, db_path: &Path, state: &DbState) -> Result<(), String> {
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
