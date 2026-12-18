// 库存账本（stock_ledger）：库存流水与扣减的唯一入口（v1.20.0 收敛）
//
// 职责边界：
// - **流水写入**：`record_stock_change` 是 `inventory_history` 的唯一 INSERT——
//   入库/出库/调账/批量导入/处方出库/退库全部经此写流水。schema 再变（金额列、
//   新增审计列）只改这一处，018 迁移被迫横扫 8 份字面量的历史不再重演。
// - **扣减应用**：`deduct_stock_fefo` 拥有 FEFO 选批 + 逐批 UPDATE + 逐批写流水的
//   完整流程，并执行库存不变量：**总量不足报缺口、不做部分扣减、流水必写**。
//   调用方（开方/出库）只拿返回的扣减计划做各自的外延（pib 明细、操作日志）。
// - `select_batches_fefo` / `BatchDeduction` 自 inventory.rs 原样迁入（纯查询，无副作用）。
// - **不收纳**处方删除的回扣 helper（prescription.rs）：那是"删除处方"的业务语义
//   （pib 明细、fallback 批次策略），属于处方域；它们通过 `record_stock_change`
//   共享流水写入，账本不关心回扣策略。
//
// 测试约定：本模块全部函数走 `*_impl` 直调风格（&Connection），供 tests.rs 直接验证。

use super::*;

/// 一条库存流水的描述（`record_stock_change` 的入参）
///
/// `total_amount_cents` 由调用方用 `cents_mul` 预先算好（取整只发生一次的约定不变）；
/// `batch_id` 为关联批次（入库/出库/调账/退库均记实际批次，历史数据可能为 NULL）。
pub(crate) struct StockChangeRecord<'a> {
    pub medicine_id: i64,
    pub medicine_name: &'a str,
    /// 流水类型：入库 / 出库 / 退库
    pub history_type: &'a str,
    pub quantity: f64,
    pub price_cents: Cents,
    pub total_amount_cents: Cents,
    pub operator: &'a str,
    pub notes: &'a str,
    pub batch_id: Option<i64>,
}

/// 库存流水唯一写入入口（inventory_history 仅此一处 INSERT）
pub(crate) fn record_stock_change(tx: &Connection, c: &StockChangeRecord) -> Result<(), String> {
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            c.medicine_id,
            c.medicine_name,
            c.history_type,
            c.quantity,
            c.price_cents,
            c.total_amount_cents,
            c.operator,
            c.notes,
            c.batch_id,
        ],
    )
    .map_err(|e| format!("写入库存流水失败: {e}"))?;
    Ok(())
}

/// FEFO 单批次的扣减计划（`select_batches_fefo` 的返回行）
#[derive(Debug)]
pub(crate) struct BatchDeduction {
    pub(crate) batch_id: i64,
    /// 扣减前该批次的当前库存
    pub(crate) batch_qty: f64,
    /// 本次实际扣减量
    pub(crate) deduct: f64,
    /// 该批次单价（整数分）
    pub(crate) price_cents: Cents,
    pub(crate) unit: String,
    pub(crate) batch_no: String,
}

/// FEFO 批次选择：近效期优先出库，无效期的最后出库；已过期批次排除（应走报损）
pub(crate) fn select_batches_fefo(
    tx: &Connection,
    medicine_id: i64,
    needed: f64,
) -> Result<Vec<BatchDeduction>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT id, batch_no, quantity, price_cents, unit FROM inventory
             WHERE medicine_id=?1 AND quantity > 0
               AND (expiry_date IS NULL OR expiry_date = '' OR date(expiry_date) >= date('now','localtime'))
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
                row.get::<_, Cents>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut result = Vec::new();
    let mut remaining = needed;
    let mut has_usable_batch = false;
    for r in rows {
        let (batch_id, batch_no, qty, price_cents, unit) = r.map_err(|e| e.to_string())?;
        if remaining <= 0.0 {
            break;
        }
        has_usable_batch = true;
        let deduct = if qty >= remaining { remaining } else { qty };
        result.push(BatchDeduction {
            batch_id,
            batch_qty: qty,
            deduct,
            price_cents,
            unit,
            batch_no,
        });
        remaining -= deduct;
    }
    // 浮点容差：1e-6 足过克/个单位的最小精度，避免浮点累加残值误判库存不足
    const STOCK_EPSILON: f64 = 1e-6;
    if remaining > STOCK_EPSILON {
        if !has_usable_batch {
            // 没有任何可用批次（典型场景：库存全已过期），不得静默少扣
            return Err(format!(
                "无可用批次（库存可能已过期或不足）：需要 {needed}，可用 0"
            ));
        }
        let available = needed - remaining;
        return Err(format!(
            "库存不足：需要 {needed}，可用 {available}，缺口 {remaining}"
        ));
    }
    Ok(result)
}

/// FEFO 扣减唯一应用入口：选批 → 逐批扣库存 → 逐批写"出库"流水
///
/// 不变量（tests.rs 有真身回归）：
/// - 库存不足时整体报错（含缺口数字），**不做部分扣减、不留半截流水**（调用方事务回滚）；
/// - 每个扣减批次必有一条流水，`batch_id` 记实际扣减批次；
/// - 取整只在 `cents_mul` 发生一次。
///
/// 返回扣减计划供调用方做外延记录（开方写 pib 扣减明细、出库逐批记操作日志）。
pub(crate) fn deduct_stock_fefo(
    tx: &Connection,
    medicine_id: i64,
    medicine_name: &str,
    demand: f64,
    operator: &str,
    notes: &str,
) -> Result<Vec<BatchDeduction>, String> {
    // select_batches_fefo 内部已校验库存充足，不足时直接返回错误
    let batches = select_batches_fefo(tx, medicine_id, demand)?;
    for b in &batches {
        tx.execute(
            "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![b.batch_qty - b.deduct, b.batch_id],
        )
        .map_err(|e| format!("扣减库存失败: {e}"))?;
        record_stock_change(
            tx,
            &StockChangeRecord {
                medicine_id,
                medicine_name,
                history_type: "出库",
                quantity: b.deduct,
                price_cents: b.price_cents,
                total_amount_cents: cents_mul(b.deduct, b.price_cents),
                operator,
                notes,
                batch_id: Some(b.batch_id),
            },
        )?;
    }
    Ok(batches)
}

#[cfg(test)]
mod ledger_guards {
    /// 防漏守卫：inventory_history 的生产 INSERT 字面量只允许出现在 stock_ledger.rs。
    ///
    /// 历史教训：流水 INSERT 曾有 8 份字面量拷贝散布 4 个文件，018 金额迁移被迫
    /// 横扫全部拷贝，漏改一处即流水缺列静默丢审计。收敛后由本测试防止复贴回潮。
    /// （测试 fixture 的 INSERT 列清单与本守卫匹配的生产字面量不同，不受影响。）
    #[test]
    fn test_history_insert_is_centralized() {
        const PRODUCTION_INSERT: &str = "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)";
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders: Vec<String> = Vec::new();
        let mut stack = vec![src_dir];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("读取 src 目录失败") {
                let path = entry.expect("遍历目录失败").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).expect("读取源码失败");
                    let file = path.file_name().and_then(|e| e.to_str()).unwrap_or("");
                    if content.contains(PRODUCTION_INSERT) && file != "stock_ledger.rs" {
                        offenders.push(file.to_string());
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "库存流水 INSERT 只允许经 stock_ledger::record_stock_change，越界文件: {offenders:?}"
        );
    }
}

#[cfg(test)]
mod fefo_safety_tests {
    use super::*;
    use crate::db::DbState;
    use std::path::Path;

    fn seed_batch(
        conn: &Connection,
        mid: i64,
        batch_no: &str,
        expiry: Option<&str>,
        qty: f64,
    ) -> i64 {
        conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,?2,?3,?4,'g',100,0)",
            params![mid, batch_no, expiry, qty],
        )
        .expect("插入测试批次失败");
        conn.last_insert_rowid()
    }

    #[test]
    fn test_fefo_excludes_expired_batch_and_reports_empty() {
        let db = DbState::new(Path::new(":memory:")).expect("打开内存库失败");
        db.run_migrations().expect("执行迁移失败");
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO medicines (name) VALUES ('FEFO安全测试')", [])
            .expect("插入药材失败");
        let mid = conn.last_insert_rowid();
        let expired = seed_batch(&conn, mid, "过期批", Some("2020-01-01"), 100.0);
        let valid = seed_batch(&conn, mid, "有效批", Some("2099-01-01"), 10.0);

        let plan = select_batches_fefo(&conn, mid, 10.0).expect("FEFO 应成功");
        assert_eq!(plan.len(), 1, "只应扣有效批次");
        assert_eq!(plan[0].batch_id, valid);
        assert_ne!(plan[0].batch_id, expired, "过期批次不得发药");

        // 全部批次过期 / 无可用批次时必须明确报错，不能静默少扣
        conn.execute("DELETE FROM inventory WHERE id=?1", params![valid])
            .expect("删除测试批次失败");
        let err = select_batches_fefo(&conn, mid, 1.0).unwrap_err();
        assert!(err.contains("无可用批次"), "错误信息: {err}");
    }
}
