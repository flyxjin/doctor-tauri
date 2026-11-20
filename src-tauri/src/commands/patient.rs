// 患者档案（CRUD / 历史处方 / 消费统计）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount_cents, created_by, created_at, patient_id, dosage_count, usage_method, follow_up_days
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
    let (prescription_count, total_amount_cents, first_visit, last_visit): (
        i64,
        Cents,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_amount_cents),0), MIN(created_at), MAX(created_at)
             FROM prescriptions
             WHERE patient_id = ?1 OR (patient_id IS NULL AND patient_name = ?2)",
            params![id, &name],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| format!("查询患者统计失败: {e}"))?;
    Ok(PatientStatistics {
        prescription_count,
        total_amount_cents,
        first_visit,
        last_visit,
    })
}

// ==================== 应用设置与我的方剂 ====================
