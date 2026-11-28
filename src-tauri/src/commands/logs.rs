// 操作日志查询
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
    list_operation_logs_impl(
        &conn,
        operation_type,
        target_type,
        start_date,
        end_date,
        limit,
    )
}

/// list_operation_logs 的可测核心，供单元测试直接调用
pub(crate) fn list_operation_logs_impl(
    conn: &Connection,
    operation_type: Option<String>,
    target_type: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<OperationLog>, String> {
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
