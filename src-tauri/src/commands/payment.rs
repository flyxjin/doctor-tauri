// 收款与日结（收款 / 作废冲正 / 日结汇总）
//
// 本文件由 commands.rs 按业务域拆分而来（v1.16.0），拆分时仅做等价搬移；
// v1.15.0 的冲正/作废语义与 v1.16.0 的日结半开区间边界在此文件内演进。

use super::*;

/// 收款方式白名单（前端展示映射：现金/微信/支付宝/转账/其他）
pub(crate) const PAYMENT_METHODS: &[&str] = &["cash", "wechat", "alipay", "transfer", "other"];

/// 记录收款（一个处方一条收款记录；重复调用为修改金额/方式，保留首次 paid_at）
#[tauri::command]
pub fn record_payment(
    prescription_id: i64,
    amount_cents: Cents,
    method: String,
    operator: Option<String>,
    notes: Option<String>,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    let conn = state.lock()?;
    record_payment_impl(
        &conn,
        prescription_id,
        amount_cents,
        method,
        operator,
        notes,
    )
}

/// record_payment 的可测核心
pub(crate) fn record_payment_impl(
    conn: &Connection,
    prescription_id: i64,
    amount_cents: Cents,
    method: String,
    operator: Option<String>,
    notes: Option<String>,
) -> Result<i64, String> {
    if !PAYMENT_METHODS.contains(&method.as_str()) {
        return Err(format!("未知收款方式: {method}"));
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let (patient, receivable_cents): (String, Cents) = tx
        .query_row(
            "SELECT patient_name, total_amount_cents FROM prescriptions WHERE id=?1",
            params![prescription_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("处方 id={prescription_id} 不存在"))?;

    // 实收金额校验（P1 修复）：
    // - 0 元收款会让「待收」判定（NOT EXISTS payments）误认为已结清，必须在入口拒绝；
    // - 超过应收金额说明录入有误（抹零只允许向下），宁可报错也不写脏账。
    // 金额为整数分，使用精确整数比较，不再保留浮点容差。
    if amount_cents <= 0 {
        return Err("收款金额必须大于 0（0 元收款会被误判为已结清）".to_string());
    }
    if amount_cents > receivable_cents {
        return Err(format!(
            "收款金额不能超过应收金额 ¥{}（实收 ¥{}）",
            format_cents(receivable_cents),
            format_cents(amount_cents)
        ));
    }

    // 一个处方一条收款记录：重复录入视为修改金额/方式；
    // paid_at 保留首次收款时间，避免「修改金额」把收入挪到别的日结日；
    // 例外：对已作废收款重新录入视为**重新收款（冲正）**——恢复 status='ok' 并把
    // paid_at 刷新为本次时间（重新收款是新的收入事实）。作废留痕（voided_at/
    // voided_by/void_reason）**刻意保留**：作废是对账事实，日结按作废日长期可见。
    tx.execute(
        "INSERT INTO payments (prescription_id, amount_cents, method, operator, notes) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(prescription_id) DO UPDATE SET
           amount_cents=excluded.amount_cents, method=excluded.method,
           operator=excluded.operator, notes=excluded.notes,
           status='ok',
           paid_at=CASE WHEN payments.status='void' THEN datetime('now') ELSE payments.paid_at END",
        params![prescription_id, amount_cents, &method, operator, notes],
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
            "收款: 患者 {patient} 处方#{prescription_id}（应收 ¥{}）实收 ¥{} [{method}]{}",
            format_cents(receivable_cents),
            format_cents(amount_cents),
            if op.is_empty() {
                String::new()
            } else {
                format!(" 操作人 {op}")
            }
        ),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// 作废收款（账务冲正）：保留原记录并标记 status='void'，不物理删除
///
/// - 作废后该处方回到「待收」状态，可通过 record_payment 重新收款（视为冲正后新收入）；
/// - 必须填写作废原因（强制留痕）；作废时间记 UTC 审计口径（与 paid_at 一致）；
/// - 仅 status='ok' 的记录可作废，重复作废返回明确错误。
#[tauri::command]
pub fn void_payment(
    prescription_id: i64,
    reason: String,
    operator: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let conn = state.lock()?;
    void_payment_impl(&conn, prescription_id, reason, operator)
}

/// void_payment 的可测核心
pub(crate) fn void_payment_impl(
    conn: &Connection,
    prescription_id: i64,
    reason: String,
    operator: Option<String>,
) -> Result<(), String> {
    let reason_trimmed = reason.trim();
    if reason_trimmed.is_empty() {
        return Err("作废原因不能为空（作废属于账务冲正，必须留痕）".to_string());
    }

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let existing: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, status FROM payments WHERE prescription_id=?1",
            params![prescription_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let (payment_id, status) = existing
        .ok_or_else(|| format!("该处方没有收款记录（处方 id={prescription_id}），无需作废"))?;
    if status == "void" {
        return Err("该处方收款已是作废状态，无需重复操作".to_string());
    }

    let patient: String = tx
        .query_row(
            "SELECT patient_name FROM prescriptions WHERE id=?1",
            params![prescription_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .map_err(|e| e.to_string())?
        .unwrap_or_default();

    tx.execute(
        "UPDATE payments SET status='void', voided_at=datetime('now'), voided_by=?2, void_reason=?3
         WHERE id=?1 AND status='ok'",
        params![payment_id, operator, reason_trimmed],
    )
    .map_err(|e| format!("作废收款失败: {e}"))?;

    let op = operator.as_deref().unwrap_or("");
    log_operation(
        &tx,
        "DELETE",
        "payment",
        payment_id,
        &format!(
            "作废收款: 患者 {patient} 处方#{prescription_id}，原因: {reason_trimmed}{}",
            if op.is_empty() {
                String::new()
            } else {
                format!(" 操作人 {op}")
            }
        ),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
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
pub(crate) fn get_daily_settlement_impl(
    conn: &Connection,
    date: String,
) -> Result<DailySettlement, String> {
    validate_ymd(&date, "日期")?;
    // 半开区间 [date 00:00, next 00:00)：与其他时间筛选口径统一（v1.16.0）。
    // 旧实现用 `<= '23:59:59'` 闭区间，23:59:59.5 收的款会被漏进次日。
    let next_day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d")
        .map_err(|e| format!("日期解析失败: {e}"))?
        .succ_opt()
        .ok_or_else(|| "日期超出范围".to_string())?
        .format("%Y-%m-%d")
        .to_string();

    // 已收明细：paid_at 是 **UTC 审计时间戳**，而用户传入的是本地日期，
    // 因此用 datetime(?, 'utc') 把本地日期边界换算成 UTC，再做半开区间比较；
    // 已作废（status='void'）的收款不算收入（017 迁移）
    let mut items: Vec<SettlementItem> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT pay.id, pay.prescription_id, p.patient_name, pay.amount_cents, pay.method, pay.paid_at, pay.operator
                 FROM payments pay JOIN prescriptions p ON p.id = pay.prescription_id
                 WHERE pay.status = 'ok'
                   AND pay.paid_at >= datetime(?1, 'utc') AND pay.paid_at < datetime(?2, 'utc')
                 ORDER BY pay.id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&date, &next_day], |row| {
                Ok(SettlementItem {
                    payment_id: row.get(0)?,
                    prescription_id: row.get(1)?,
                    patient_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    amount_cents: row.get::<_, Option<i64>>(3)?.unwrap_or(0),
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
    let received_total_cents: Cents = items.iter().map(|i| i.amount_cents).sum();
    let received_count = items.len() as i64;
    let mut by_method: Vec<PaymentMethodSummary> = Vec::new();
    for i in &items {
        if let Some(m) = by_method.iter_mut().find(|m| m.method == i.method) {
            m.count += 1;
            m.total_amount_cents += i.amount_cents;
        } else {
            by_method.push(PaymentMethodSummary {
                method: i.method.clone(),
                count: 1,
                total_amount_cents: i.amount_cents,
            });
        }
    }
    by_method.sort_by_key(|m| std::cmp::Reverse(m.total_amount_cents));

    // 当日开方未收款（挂账/待收）：created_at 为本地业务日期，直接按本地日期比较；
    // 判定条件是「没有**有效**收款记录」——已作废的收款同样视为待收（017 迁移）
    let (pending_count, pending_total_cents): (i64, Cents) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_amount_cents),0)
             FROM prescriptions p
             WHERE date(p.created_at) = date(?1)
               AND NOT EXISTS (SELECT 1 FROM payments pay WHERE pay.prescription_id = p.id AND pay.status = 'ok')",
            params![&date],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("查询待收汇总失败: {e}"))?;

    // 当日作废的收款（按作废时间 voided_at 归日，UTC 口径换算同上，半开区间）：
    // 单独汇总供对账——日结时若与收银实收对不上，先看是否有作废。
    // 不筛 status：冲正后（status 回 'ok'）该笔作废历史仍归属其作废当日。
    let (voided_count, voided_total_cents): (i64, Cents) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(amount_cents),0)
             FROM payments
             WHERE voided_at >= datetime(?1, 'utc') AND voided_at < datetime(?2, 'utc')",
            params![&date, &next_day],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("查询作废收款汇总失败: {e}"))?;

    Ok(DailySettlement {
        date,
        received_count,
        received_total_cents,
        pending_count,
        pending_total_cents,
        voided_count,
        voided_total_cents,
        by_method,
        items,
    })
}
