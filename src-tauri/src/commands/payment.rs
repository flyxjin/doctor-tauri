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

/// 日结快照表是否存在（020 迁移尚未注册时返回 false，避免旧库查询报错）
fn daily_snapshot_table_ready(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name='daily_settlements'",
        [],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map(|v| v.is_some())
    .unwrap_or(false)
}

/// 防御性建表：与 020 迁移共用同一份 DDL（CREATE TABLE IF NOT EXISTS，幂等）。
/// 主代理会在 db.rs 的 MIGRATIONS 注册 020；此处兜底保证命令在旧库上也不会崩。
fn ensure_daily_snapshot_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(include_str!("../../migrations/020_daily_settlements.sql"))
        .map_err(|e| format!("创建日结快照表失败: {e}"))
}

/// 计算指定日期的实时日结（未固化时的数据源）
fn compute_daily_settlement_impl(conn: &Connection, date: &str) -> Result<DailySettlement, String> {
    // 半开区间 [date 00:00, next 00:00)：与其他时间筛选口径统一（v1.16.0）。
    // 旧实现用 `<= '23:59:59'` 闭区间，23:59:59.5 收的款会被漏进次日。
    let next_day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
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
        date: date.to_string(),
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

/// 收款日结：指定日期（本地日期 YYYY-MM-DD）的收款汇总与明细
///
/// 若该日已通过 finalize_daily_settlement 固化快照，则**始终返回快照**，
/// 后续收款作废/重收均不会改写已打印的历史结果；未固化的日期仍实时计算。
#[tauri::command]
pub fn get_daily_settlement(
    date: String,
    state: State<'_, DbState>,
) -> Result<DailySettlement, String> {
    let conn = state.lock()?;
    get_daily_settlement_impl(&conn, date)
}

/// get_daily_settlement 的可测核心：优先读固化快照，无快照才实时算
pub(crate) fn get_daily_settlement_impl(
    conn: &Connection,
    date: String,
) -> Result<DailySettlement, String> {
    validate_ymd(&date, "日期")?;
    if daily_snapshot_table_ready(conn) {
        let snapshot: Option<String> = conn
            .query_row(
                "SELECT extra FROM daily_settlements WHERE date=?1",
                params![&date],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取日结快照失败: {e}"))?;
        if let Some(extra) = snapshot {
            // 快照 JSON 是固化当时的完整 DailySettlement；解析失败必须报错，
            // 绝不退化为实时计算，否则会悄悄改写已对账的历史结果。
            return serde_json::from_str::<DailySettlement>(&extra)
                .map_err(|e| format!("日结快照数据损坏（{date}），拒绝返回实时结果: {e}"));
        }
    }
    compute_daily_settlement_impl(conn, &date)
}

/// 固化指定日期的日结快照（打印/对账时调用，幂等：同日重复固化刷新为最新结果）
///
/// 一旦固化，get_daily_settlement 永久返回该快照，后续对 payments 的作废、
/// 重收、改额都不会追溯改写这一天的历史数字。
#[tauri::command]
pub fn finalize_daily_settlement(
    date: String,
    state: State<'_, DbState>,
) -> Result<DailySettlement, String> {
    let conn = state.lock()?;
    finalize_daily_settlement_impl(&conn, date)
}

/// finalize_daily_settlement 的可测核心
pub(crate) fn finalize_daily_settlement_impl(
    conn: &Connection,
    date: String,
) -> Result<DailySettlement, String> {
    validate_ymd(&date, "日期")?;
    let settlement = compute_daily_settlement_impl(conn, &date)?;
    // 完整结果（含明细/按方式小计/笔数）整体存进 extra，读取时原样反序列化
    let extra =
        serde_json::to_string(&settlement).map_err(|e| format!("序列化日结快照失败: {e}"))?;

    ensure_daily_snapshot_table(conn)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT OR REPLACE INTO daily_settlements
            (date, received_cents, voided_cents, pending_cents, extra, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
        params![
            &date,
            settlement.received_total_cents,
            settlement.voided_total_cents,
            settlement.pending_total_cents,
            extra,
        ],
    )
    .map_err(|e| format!("固化日结快照失败: {e}"))?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(settlement)
}

#[cfg(test)]
mod daily_snapshot_tests {
    use super::*;

    fn setup() -> crate::db::DbState {
        let db =
            crate::db::DbState::new(std::path::Path::new(":memory:")).expect("打开内存数据库失败");
        db.run_migrations().expect("执行迁移失败");
        // db.rs 注册 020 之前也能跑本测试：DDL 幂等
        let conn = db.lock().unwrap();
        conn.execute_batch(include_str!("../../migrations/020_daily_settlements.sql"))
            .unwrap();
        drop(conn);
        db
    }

    /// 固化后修改 payments（作废 + 重新收款），再查该日日结必须仍是快照值
    #[test]
    fn test_daily_settlement_snapshot_immutable() {
        let db = setup();
        let pid;
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO prescriptions (patient_name, total_amount_cents, created_at)
                 VALUES ('快照患者', 5000, '2026-10-27 09:00:00')",
                [],
            )
            .unwrap();
            pid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO payments (prescription_id, amount_cents, method, paid_at)
                 VALUES (?1, 5000, 'cash', '2026-10-27 10:00:00')",
                params![pid],
            )
            .unwrap();
        }

        let before = {
            let conn = db.lock().unwrap();
            finalize_daily_settlement_impl(&conn, "2026-10-27".to_string()).unwrap()
        };
        assert_eq!(before.received_total_cents, 5000);
        assert_eq!(before.received_count, 1);

        {
            let conn = db.lock().unwrap();
            // 固化后作废：实时口径会变成 0 收入 + 1 笔作废
            conn.execute(
                "UPDATE payments SET status='void', voided_at='2026-10-27 11:00:00'
                 WHERE prescription_id=?1",
                params![pid],
            )
            .unwrap();
            // 再重收并改额：实时口径会变成 4500
            conn.execute(
                "UPDATE payments SET status='ok', amount_cents=4500, method='wechat'
                 WHERE prescription_id=?1",
                params![pid],
            )
            .unwrap();

            let after = get_daily_settlement_impl(&conn, "2026-10-27".to_string()).unwrap();
            assert_eq!(
                after.received_total_cents, 5000,
                "已固化的日结不得被后续作废/重收改写"
            );
            assert_eq!(after.received_count, 1);
            assert_eq!(after.items[0].amount_cents, 5000);
            assert_eq!(after.items[0].method, "cash");

            // 固化前（无快照）的其它日期仍是实时计算
            let live = get_daily_settlement_impl(&conn, "2026-10-28".to_string()).unwrap();
            assert_eq!(live.received_total_cents, 0);
        }
    }
}
