// 药材管理（CRUD / 详情 / 删除引用校验）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
