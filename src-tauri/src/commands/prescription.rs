// 处方管理（创建-FEFO 扣减 / 删除-精确回扣 / 打印 HTML / 配伍检查）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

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
    list_prescriptions_impl(&conn, keyword, start_date, end_date, limit)
}

/// list_prescriptions 的可测核心，供单元测试直接调用
pub(crate) fn list_prescriptions_impl(
    conn: &Connection,
    keyword: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<PrescriptionWithItems>, String> {
    let limit = limit.unwrap_or(100).clamp(1, 1000);

    let mut sql = String::from(
        "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount_cents, created_by, created_at, patient_id, dosage_count, usage_method, follow_up_days FROM prescriptions WHERE 1=1",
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
        "SELECT id, prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id FROM prescription_items WHERE prescription_id IN ({placeholders}) ORDER BY id ASC"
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

    // 一次性查询收款状态（IN 批量查询）：
    // payment_status='void' 表示收款已作废——处方回到「待收」，可重新收款冲正
    let mut payment_map: std::collections::HashMap<i64, (i64, String, String)> =
        std::collections::HashMap::new();
    if !ids.is_empty() {
        let pay_sql = format!(
            "SELECT prescription_id, id, method, status FROM payments WHERE prescription_id IN ({placeholders})"
        );
        let mut pay_stmt = conn.prepare(&pay_sql).map_err(|e| e.to_string())?;
        let pay_rows = pay_stmt
            .query_map(params_from_iter(ids.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for r in pay_rows {
            let (pid, pay_id, method, status) = r.map_err(|e| e.to_string())?;
            payment_map.insert(pid, (pay_id, method, status));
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
                payment_id: payment.map(|(id, _, _)| *id),
                payment_method: payment.map(|(_, m, _)| m.clone()),
                payment_status: payment.map(|(_, _, s)| s.clone()),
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
pub(crate) fn create_prescription_impl(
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
        if item.price_cents < 0 {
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
    // 复诊提醒天数：None=不提醒，有值时限制 1..=365
    let follow_up_days = p.follow_up_days.map(|d| d.clamp(1, 365));

    // 服务端强制重新计算总金额，防止前端传入不一致数据
    // 全程整数分：单味金额 = cents_mul(数量, 单价分)，再按帖数累加
    let total_cents: Cents = input
        .items
        .iter()
        .map(|i| cents_mul(i.quantity, i.price_cents))
        .sum();
    // 总金额 = 单帖合计 × 帖数（明细 quantity 为单帖用量）
    let total_cents = total_cents * dosage_count as Cents;
    // 开方日期：一律写入**本地墙上时间**（业务日期口径）。
    // 前端 DatePicker 传入本地时间串；未提供时由后端取当前本地时间补全，
    // 不再依赖列默认值 CURRENT_TIMESTAMP —— 那是 UTC，会与业务日期口径混存
    // （v1.13.0 修复：历史版本中空值分支写入 UTC，导致日结/统计整体偏移时区差）。
    let created_at = match p.created_at.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => normalize_local_datetime(raw)?,
        None => chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };

    tx.execute(
        "INSERT INTO prescriptions (patient_id, patient_name, patient_age, patient_gender, diagnosis, total_amount_cents, created_by, created_at, dosage_count, usage_method, follow_up_days) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            p.patient_id,
            &p.patient_name,
            p.patient_age,
            &p.patient_gender,
            &p.diagnosis,
            total_cents,
            &p.created_by,
            &created_at,
            dosage_count,
            &p.usage_method,
            follow_up_days,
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

        // 服务端重算 amount = quantity * price_cents，防止前端传入不一致数据
        let server_amount_cents = cents_mul(item.quantity, item.price_cents);

        tx.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                prescription_id,
                item.medicine_id,
                &item.medicine_name,
                item.quantity,
                &item.unit,
                item.price_cents,
                server_amount_cents,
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
                "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    item.medicine_id,
                    &item.medicine_name,
                    "出库",
                    b.deduct,
                    b.price_cents,
                    cents_mul(b.deduct, b.price_cents),
                    &p.created_by,
                    "处方出库",
                    b.batch_id,
                ],
            )
            .map_err(|e| e.to_string())?;

            // 记录批次扣减明细，删除处方时按此精确回扣
            tx.execute(
                "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents) VALUES (?1,?2,?3,?4)",
                params![item_id, b.batch_id, b.deduct, b.price_cents],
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
pub(crate) fn fetch_prescription_items(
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

/// 查询某处方明细的批次扣减明细：(batch_id, quantity, price_cents)
pub(crate) fn fetch_batch_deductions(
    tx: &Connection,
    prescription_id: i64,
    medicine_id: i64,
) -> Result<Vec<(i64, f64, Cents)>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT pib.batch_id, pib.quantity, pib.price_cents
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
pub(crate) fn find_fallback_batch_id(
    tx: &Connection,
    medicine_id: i64,
) -> Result<Option<i64>, String> {
    tx.query_row(
        "SELECT id FROM inventory WHERE medicine_id=?1 ORDER BY CASE WHEN batch_no='初始库存' THEN 0 ELSE 1 END, id ASC LIMIT 1",
        params![medicine_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 检查指定批次是否仍存在
pub(crate) fn batch_exists(tx: &Connection, batch_id: i64) -> Result<bool, String> {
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
pub(crate) fn restore_stock_to_batch(
    tx: &Connection,
    batch_id: i64,
    qty: f64,
) -> Result<(), String> {
    tx.execute(
        "UPDATE inventory SET quantity = quantity + ?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
        params![qty, batch_id],
    )
    .map_err(|e| format!("回扣库存失败: {e}"))?;
    Ok(())
}

/// 写入一条退库历史（total_amount_cents = cents_mul(qty, price_cents)）
pub(crate) fn insert_refund_history(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    qty: f64,
    price_cents: Cents,
    notes: &str,
    batch_id: Option<i64>,
) -> Result<(), String> {
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, medicine_name, "退库", qty, price_cents, cents_mul(qty, price_cents), "", notes, batch_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 老数据回扣（009 迁移前无批次扣减明细）：整量回扣到"初始库存"或第一个批次
///
/// 退库历史 price_cents/total_amount_cents 记为 0（无原始价格信息），batch_id 记实际回扣目标。
/// 若该药材所有批次均已删除（find_fallback_batch_id 返回 None），自动创建一个
/// "退库恢复"批次接收回扣库存，避免库存数据静默丢失。
pub(crate) fn restore_old_data_stock(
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
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, medicine_name, "退库", total_qty, 0_i64, 0_i64, "", "删除处方回扣(老数据)", actual_batch_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 创建"退库恢复"批次接收回扣量（该药材所有批次均已删除时的兜底，避免库存静默丢失）
pub(crate) fn create_recovery_batch(
    tx: &Connection,
    medicine_id: i64,
    qty: f64,
) -> Result<i64, String> {
    tx.execute(
        "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1, '退库恢复', NULL, NULL, ?2, 'g', 0, 0)",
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
pub(crate) fn restore_new_data_stock(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    pib_rows: &[(i64, f64, Cents)],
) -> Result<(), String> {
    let mut recovery_batch: Option<i64> = None;
    for (batch_id, qty, price_cents) in pib_rows {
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
            *price_cents,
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
pub(crate) fn restore_prescription_stock(
    tx: &Connection,
    prescription_id: i64,
) -> Result<(), String> {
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
pub(crate) fn delete_prescription_impl(conn: &Connection, id: i64) -> Result<(), String> {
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
    let paid_amount_cents: Option<Cents> = tx
        .query_row(
            "SELECT amount_cents FROM payments WHERE prescription_id=?1",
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
    let paid_note = match paid_amount_cents {
        Some(a) => format!(
            "，已同时作废收款 ¥{}（如已收现金请线下退款）",
            format_cents(a)
        ),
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

/// 检查处方药材列表的配伍禁忌（十八反、十九畏）
#[tauri::command]
pub fn check_compatibility(
    medicine_names: Vec<String>,
) -> Result<Vec<CompatibilityConflict>, String> {
    Ok(compatibility::check_compatibility(&medicine_names))
}

// ==================== 批量导入 / 导出 ====================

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
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount_cents, created_by, created_at, patient_id, dosage_count, usage_method, follow_up_days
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
                "SELECT id, prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id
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
        let price = format!("¥{}", format_cents(item.price_cents));
        let amount = format!("¥{}", format_cents(item.amount_cents));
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
  <div class="total">合计（{dosage_count} 剂）：<span>¥{total}</span></div>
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
        total = format_cents(p.total_amount_cents),
    );

    Ok(html)
}

// ==================== 数据备份与恢复 ====================
