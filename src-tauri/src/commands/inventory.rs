// 库存管理（批次出入库 / FEFO / 盘点 / 调价 / 效期预警）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

/// 库存列表（按批次行返回，联表药材名与分类）
#[tauri::command]
pub fn list_inventory(state: State<'_, DbState>) -> Result<Vec<Inventory>, String> {
    let conn = state.lock()?;
    let list: Vec<Inventory> = {
        let mut stmt = conn
            .prepare(
                "SELECT i.id, i.medicine_id, i.batch_no, i.production_date, i.expiry_date,
                    i.quantity, i.unit, i.price_cents, i.min_stock, i.notes, i.created_at, i.updated_at,
                    m.name, m.category
             FROM inventory i
             LEFT JOIN medicines m ON i.medicine_id = m.id
             ORDER BY i.medicine_id ASC, i.batch_no ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(Inventory {
                    id: row.get(0)?,
                    medicine_id: row.get(1)?,
                    batch_no: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    production_date: row.get(3)?,
                    expiry_date: row.get(4)?,
                    quantity: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                    unit: row
                        .get::<_, Option<String>>(6)?
                        .unwrap_or_else(|| "g".to_string()),
                    price_cents: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    min_stock: row.get::<_, Option<f64>>(8)?.unwrap_or(0.0),
                    notes: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    created_at: row.get(10)?,
                    updated_at: row.get(11)?,
                    medicine_name: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
                    category: row.get::<_, Option<String>>(13)?.unwrap_or_default(),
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

/// 入库 / 出库（批次版）
///
/// - `medicine_id`：药材 ID
/// - `change`：变更数量（正数）
/// - `is_in`：true=入库，false=出库
/// - `batch_no`：批次号（入库时指定，为空则自动生成；出库时忽略，按 FEFO 自动选批次）
/// - `production_date`：生产日期 YYYY-MM-DD（入库时录入，可选）
/// - `expiry_date`：效期 YYYY-MM-DD（入库时录入，可选）
// Tauri 命令的扁平参数即 IPC 契约，聚合为结构体反而破坏前端 invoke 调用形态
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn update_stock(
    medicine_id: i64,
    change: f64,
    is_in: bool,
    operator: Option<String>,
    notes: Option<String>,
    batch_no: Option<String>,
    production_date: Option<String>,
    expiry_date: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let conn = state.lock()?;
    update_stock_impl(
        &conn,
        medicine_id,
        change,
        is_in,
        operator,
        notes,
        batch_no,
        production_date,
        expiry_date,
    )
}

/// update_stock 的可测核心（同上事务语义），供单元测试直接调用
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_stock_impl(
    conn: &Connection,
    medicine_id: i64,
    change: f64,
    is_in: bool,
    operator: Option<String>,
    notes: Option<String>,
    batch_no: Option<String>,
    production_date: Option<String>,
    expiry_date: Option<String>,
) -> Result<(), String> {
    if change <= 0.0 {
        return Err("变更数量必须大于 0".to_string());
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let medicine_name: String = tx
        .query_row(
            "SELECT name FROM medicines WHERE id=?1",
            params![medicine_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("药材不存在: {e}"))?;

    let hist_type = if is_in { "入库" } else { "出库" };
    let operator_str = operator.unwrap_or_default();
    let notes_str = notes.unwrap_or_default();

    if is_in {
        // ========== 入库逻辑 ==========
        let batch = batch_no.unwrap_or_default();
        let batch = if batch.trim().is_empty() {
            // 自动生成批次号：时间戳
            format!("BATCH-{}", chrono::Local::now().format("%Y%m%d%H%M%S"))
        } else {
            batch.trim().to_string()
        };
        let prod = production_date.filter(|s| !s.is_empty());
        let exp = expiry_date.filter(|s| !s.is_empty());
        if let Some(p) = &prod {
            validate_ymd(p, "生产日期")?;
        }
        if let Some(e) = &exp {
            validate_ymd(e, "效期")?;
        }

        // 查是否已有同批次
        let row: Option<(i64, f64, Cents, String)> = tx
            .query_row(
                "SELECT id, quantity, price_cents, unit FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
                params![medicine_id, &batch],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let (inv_id, _old_qty, price_cents, unit) = match row {
            Some(r) => {
                // 同批次已存在 → 合并入库（累加数量）
                let (id, qty, price_cents, unit) = r;
                tx.execute(
                    "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                    params![qty + change, id],
                )
                .map_err(|e| e.to_string())?;
                // 用户重新填写了效期/生产日期时以新值覆盖（COALESCE 保留未填项），
                // 效期直接影响 FEFO 排序与效期预警，不能静默丢弃
                if prod.is_some() || exp.is_some() {
                    tx.execute(
                        "UPDATE inventory SET production_date=COALESCE(?1, production_date), expiry_date=COALESCE(?2, expiry_date), updated_at=CURRENT_TIMESTAMP WHERE id=?3",
                        params![prod, exp, id],
                    )
                    .map_err(|e| e.to_string())?;
                }
                (id, qty, price_cents, unit)
            }
            None => {
                // 新批次 → 新建 inventory 行
                // 默认单价/单位/最低库存取该药材已有任意批次，无则 0/'g'/0
                let (price_cents, unit, min_stock): (Cents, String, f64) = tx
                    .query_row(
                        "SELECT price_cents, unit, min_stock FROM inventory WHERE medicine_id=?1 LIMIT 1",
                        params![medicine_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .unwrap_or((0, "g".to_string(), 0.0));
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![medicine_id, &batch, &prod, &exp, change, &unit, price_cents, min_stock],
                )
                .map_err(|e| e.to_string())?;
                (tx.last_insert_rowid(), 0.0, price_cents, unit)
            }
        };

        let total_amount_cents = cents_mul(change, price_cents);
        tx.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![medicine_id, &medicine_name, hist_type, change, price_cents, total_amount_cents, &operator_str, &notes_str, inv_id],
        )
        .map_err(|e| e.to_string())?;

        log_operation(
            &tx,
            "STOCK",
            "inventory",
            inv_id,
            &format!(
                "{}: {} {}{} (批次:{})",
                hist_type, medicine_name, change, unit, batch
            ),
        )?;
    } else {
        // ========== 出库逻辑（FEFO 近效期优先） ==========
        // select_batches_fefo 内部已校验库存充足，不足时直接返回错误
        let batches = select_batches_fefo(&tx, medicine_id, change)?;
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .map_err(|e| e.to_string())?;
            let total_amount_cents = cents_mul(b.deduct, b.price_cents);
            tx.execute(
                "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![medicine_id, &medicine_name, hist_type, b.deduct, b.price_cents, total_amount_cents, &operator_str, &notes_str, b.batch_id],
            )
            .map_err(|e| e.to_string())?;
            log_operation(
                &tx,
                "STOCK",
                "inventory",
                b.batch_id,
                &format!(
                    "{}: {} {}{} (批次:{})",
                    hist_type, medicine_name, b.deduct, b.unit, b.batch_no
                ),
            )?;
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// FEFO 单批次的扣减计划（`select_batches_fefo` 的返回行）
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

/// FEFO 批次选择：近效期优先出库，无效期的最后出库
pub(crate) fn select_batches_fefo(
    tx: &Connection,
    medicine_id: i64,
    needed: f64,
) -> Result<Vec<BatchDeduction>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT id, batch_no, quantity, price_cents, unit FROM inventory
             WHERE medicine_id=?1 AND quantity > 0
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
    for r in rows {
        let (batch_id, batch_no, qty, price_cents, unit) = r.map_err(|e| e.to_string())?;
        if remaining <= 0.0 {
            break;
        }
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
        let available = needed - remaining;
        return Err(format!(
            "库存不足：需要 {needed}，可用 {available}，缺口 {remaining}"
        ));
    }
    Ok(result)
}

/// 库存变更历史查询（支持按药材、类型、日期范围筛选）
#[tauri::command]
pub fn list_inventory_history(
    medicine_id: Option<i64>,
    history_type: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<InventoryHistory>, String> {
    let conn = state.lock()?;
    list_inventory_history_impl(
        &conn,
        medicine_id,
        history_type,
        start_date,
        end_date,
        limit,
    )
}

/// list_inventory_history 的可测核心，供单元测试直接调用
pub(crate) fn list_inventory_history_impl(
    conn: &Connection,
    medicine_id: Option<i64>,
    history_type: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<InventoryHistory>, String> {
    let limit = limit.unwrap_or(200).clamp(1, 2000);

    let mut sql = String::from(
        "SELECT id, medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, created_at, batch_id FROM inventory_history WHERE 1=1",
    );
    let mut pv: Vec<SqlValue> = Vec::new();
    if let Some(mid) = medicine_id {
        sql.push_str(" AND medicine_id = ?");
        pv.push(SqlValue::Integer(mid));
    }
    if let Some(ht) = &history_type {
        if !ht.is_empty() {
            sql.push_str(" AND type = ?");
            pv.push(SqlValue::Text(ht.clone()));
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

    let list: Vec<InventoryHistory> = {
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(pv.iter()), |row| {
                Ok(InventoryHistory {
                    id: row.get(0)?,
                    medicine_id: row.get(1)?,
                    medicine_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    history_type: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    quantity: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
                    price_cents: row.get(5)?,
                    total_amount_cents: row.get(6)?,
                    operator: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    created_at: row.get(9)?,
                    batch_id: row.get(10)?,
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

/// 库存调整：将指定批次的库存设置为目标数量，差值记入变更历史
#[tauri::command]
pub fn adjust_stock(
    inventory_id: i64,
    target_quantity: f64,
    operator: Option<String>,
    notes: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let conn = state.lock()?;
    adjust_stock_impl(&conn, inventory_id, target_quantity, operator, notes)
}

/// adjust_stock 的可测核心（同上事务语义），供单元测试直接调用
pub(crate) fn adjust_stock_impl(
    conn: &Connection,
    inventory_id: i64,
    target_quantity: f64,
    operator: Option<String>,
    notes: Option<String>,
) -> Result<(), String> {
    if target_quantity < 0.0 {
        return Err("目标库存不能为负数".to_string());
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let (medicine_id, medicine_name, old_qty, price_cents, unit): (
        i64,
        String,
        f64,
        Cents,
        String,
    ) = tx
        .query_row(
            "SELECT i.medicine_id, m.name, i.quantity, i.price_cents, i.unit
             FROM inventory i JOIN medicines m ON i.medicine_id=m.id
             WHERE i.id=?1",
            params![inventory_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("库存记录 id={inventory_id} 不存在"))?;

    let diff = target_quantity - old_qty;
    if diff.abs() < 0.001 {
        return Ok(()); // 无变化，直接返回
    }

    let hist_type = if diff > 0.0 { "入库" } else { "出库" };
    let abs_diff = diff.abs();
    let operator_str = operator.unwrap_or_default();
    let notes_str = notes.unwrap_or_default();
    let detail = format!(
        "库存调整: {} {}{} → {}{} (差值:{}{})",
        medicine_name,
        old_qty,
        unit,
        target_quantity,
        unit,
        if diff > 0.0 { "+" } else { "" },
        diff
    );

    // 更新库存数量
    tx.execute(
        "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
        params![target_quantity, inventory_id],
    )
    .map_err(|e| e.to_string())?;

    // 写入变更历史
    let total_amount_cents = cents_mul(abs_diff, price_cents);
    tx.execute(
        "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, batch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![medicine_id, &medicine_name, hist_type, abs_diff, price_cents, total_amount_cents, &operator_str, &notes_str, inventory_id],
    )
    .map_err(|e| e.to_string())?;

    log_operation(&tx, "STOCK", "inventory", inventory_id, &detail)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// 更新单个库存批次单价（库存页行内改价）
#[tauri::command]
pub fn update_inventory_price(
    inventory_id: i64,
    price_cents: Cents,
    operator: Option<String>,
    state: State<'_, DbState>,
) -> Result<(), String> {
    // 上限 100 万元/g，即 100_000_000 分
    if !(0..=100_000_000).contains(&price_cents) {
        return Err("单价必须在 0 ~ 1000000 元/g 之间".to_string());
    }
    let conn = state.lock()?;
    let medicine_name: String = conn
        .query_row(
            "SELECT m.name FROM inventory i JOIN medicines m ON m.id = i.medicine_id WHERE i.id=?1",
            params![inventory_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten()
        .unwrap_or_default();
    let changed = conn
        .execute(
            "UPDATE inventory SET price_cents=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![price_cents, inventory_id],
        )
        .map_err(|e| format!("更新单价失败: {e}"))?;
    if changed == 0 {
        return Err(format!("库存批次 id={inventory_id} 不存在"));
    }
    log_operation(
        &conn,
        "UPDATE",
        "inventory",
        inventory_id,
        &format!(
            "修改批次单价: {} → {} 元/g{}",
            medicine_name,
            format_cents(price_cents),
            operator
                .as_deref()
                .map(|o| format!("（操作人 {o}）"))
                .unwrap_or_default()
        ),
    )?;
    Ok(())
}

/// 按药材分类批量调价
///
/// mode: "set"（设为固定单价）| "percent"（按现价上下浮动百分比，-100~500）
/// 返回受影响的批次数量。
#[tauri::command]
pub fn batch_update_price(
    category: String,
    mode: String,
    value: f64,
    operator: Option<String>,
    state: State<'_, DbState>,
) -> Result<i64, String> {
    if category.trim().is_empty() {
        return Err("分类不能为空".to_string());
    }
    let conn = state.lock()?;
    // "set" 的 value 是元（边界转换），"percent" 的 value 是百分比
    let set_price_cents = yuan_to_cents(value);
    let affected = match mode.as_str() {
        "set" => {
            if !(0.0..=1_000_000.0).contains(&value) {
                return Err("固定单价必须在 0 ~ 1000000 元/g 之间".to_string());
            }
            conn.execute(
                "UPDATE inventory SET price_cents=?1, updated_at=CURRENT_TIMESTAMP
                 WHERE medicine_id IN (SELECT id FROM medicines WHERE category=?2)",
                params![set_price_cents, &category],
            )
        }
        "percent" => {
            if !(-95.0..=500.0).contains(&value) {
                return Err("调价幅度必须在 -95% ~ 500% 之间".to_string());
            }
            conn.execute(
                "UPDATE inventory SET price_cents=CAST(ROUND(price_cents*(1.0+?1/100.0)) AS INTEGER), updated_at=CURRENT_TIMESTAMP
                 WHERE medicine_id IN (SELECT id FROM medicines WHERE category=?2) AND price_cents > 0",
                params![value, &category],
            )
        }
        _ => return Err(format!("未知调价模式: {mode}")),
    }
    .map_err(|e| format!("批量调价失败: {e}"))?;
    if affected == 0 {
        return Err(format!("分类「{category}」下没有可调价的库存批次"));
    }
    let value_desc = if mode == "set" {
        format!("{} 元", format_cents(set_price_cents))
    } else {
        format!("{value}%")
    };
    log_operation(
        &conn,
        "UPDATE",
        "inventory",
        0,
        &format!(
            "按分类「{category}」批量调价（{mode} {value_desc}），影响 {affected} 个批次{}",
            operator
                .as_deref()
                .map(|o| format!("，操作人 {o}"))
                .unwrap_or_default()
        ),
    )?;
    Ok(affected as i64)
}

/// 效期预警：查询指定天数内到期的批次（默认 30 天）
#[tauri::command]
pub fn list_expiring_batches(
    days: Option<i64>,
    state: State<'_, DbState>,
) -> Result<Vec<ExpiringBatch>, String> {
    let conn = state.lock()?;
    list_expiring_batches_impl(&conn, days)
}

/// list_expiring_batches 的可测核心，供单元测试直接调用
pub(crate) fn list_expiring_batches_impl(
    conn: &Connection,
    days: Option<i64>,
) -> Result<Vec<ExpiringBatch>, String> {
    let days = days.unwrap_or(30).clamp(1, 365);

    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.medicine_id, m.name, i.batch_no, i.expiry_date,
                    i.quantity, i.unit, i.price_cents
             FROM inventory i
             JOIN medicines m ON i.medicine_id = m.id
             WHERE i.expiry_date IS NOT NULL
               AND i.expiry_date != ''
               AND date(i.expiry_date) <= date('now', 'localtime', ?1)
               AND i.quantity > 0
             ORDER BY i.expiry_date ASC",
        )
        .map_err(|e| e.to_string())?;
    let days_str = format!("+{days} days");
    let rows = stmt
        .query_map(params![&days_str], |row| {
            Ok(ExpiringBatch {
                id: row.get(0)?,
                medicine_id: row.get(1)?,
                medicine_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                batch_no: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                expiry_date: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                quantity: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                unit: row
                    .get::<_, Option<String>>(6)?
                    .unwrap_or_else(|| "g".to_string()),
                price_cents: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ==================== 处方管理 ====================
