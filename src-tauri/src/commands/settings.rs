// 应用设置与我的方剂（app_settings KV / 个人模板 / 全新安装检测）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
