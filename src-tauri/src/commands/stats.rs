// 统计与看板（今日概览 / 应复诊 / 销售统计 / 医师统计）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

/// 热销药材金额口径：pi.amount_cents 是"单帖"金额，必须与营收总额同口径（×帖数）。
/// p 已在 JOIN 中，直接乘 p.dosage_count。
pub(crate) const TOP_MEDICINES_SQL: &str =
    "SELECT pi.medicine_name, SUM(pi.quantity) AS q, SUM(pi.amount_cents * p.dosage_count) AS amt
             FROM prescription_items pi JOIN prescriptions p ON pi.prescription_id=p.id
             WHERE date(p.created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY pi.medicine_name ORDER BY amt DESC LIMIT 10";

/// 首页看板数据
#[tauri::command]
pub fn get_dashboard_data(state: State<'_, DbState>) -> Result<DashboardData, String> {
    let conn = state.lock()?;
    get_dashboard_data_impl(&conn)
}

/// get_dashboard_data 的可测核心，供单元测试直接调用
pub(crate) fn get_dashboard_data_impl(conn: &Connection) -> Result<DashboardData, String> {
    let medicine_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM medicines", (), |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let prescription_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM prescriptions", (), |row| row.get(0))
        .map_err(|e| e.to_string())?;
    // 库存总值 = Σ(克数 × 单价分)，聚合后统一四舍五入到整分
    let total_stock_value_cents: Cents = conn
        .query_row(
            "SELECT CAST(ROUND(COALESCE(SUM(quantity*price_cents),0)) AS INTEGER) FROM inventory",
            (),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let low_stock_count: i64 = conn
        .query_row(
            // 与 low_stock_list 使用同一聚合键（medicine_id+name+unit），
            // 否则同一药材批次单位不同时两处行数对不上
            "SELECT COUNT(*) FROM (
                SELECT i.medicine_id, m.name, i.unit,
                       SUM(i.quantity) as total_qty, MIN(i.min_stock) as min_threshold
                FROM inventory i JOIN medicines m ON i.medicine_id=m.id
                GROUP BY i.medicine_id, m.name, i.unit
                HAVING total_qty <= min_threshold
            )",
            (),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    let low_stock_list: Vec<LowStockItem> = {
        let mut stmt = conn.prepare(
            "SELECT i.medicine_id, m.name, SUM(i.quantity) as total_qty, MIN(i.min_stock) as min_threshold, i.unit
             FROM inventory i JOIN medicines m ON i.medicine_id=m.id
             GROUP BY i.medicine_id, m.name, i.unit
             HAVING total_qty <= min_threshold
             ORDER BY (total_qty - min_threshold) ASC LIMIT 20",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(LowStockItem {
                    medicine_id: row.get(0)?,
                    medicine_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    quantity: row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    min_stock: row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                    unit: row
                        .get::<_, Option<String>>(4)?
                        .unwrap_or_else(|| "g".to_string()),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    let recent_prescriptions: Vec<Prescription> = {
        let mut stmt = conn.prepare(
            "SELECT id, patient_name, patient_age, patient_gender, diagnosis, total_amount_cents, created_by, created_at, patient_id, dosage_count, usage_method, follow_up_days
             FROM prescriptions ORDER BY id DESC LIMIT 10",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), map_prescription_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    // 今日开方数与销售收入。created_at 是**本地业务日期**（见 create_prescription），
    // 直接与本地「今天」的日期比较即可；不能再套 'localtime'（本地时间再转本地会二次偏移）
    let (today_prescription_count, today_revenue_cents): (i64, Cents) = {
        let mut stmt = conn
            .prepare(
                "SELECT COUNT(*), COALESCE(SUM(total_amount_cents), 0)
             FROM prescriptions
             WHERE date(created_at) = date('now', 'localtime')",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_row((), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Cents>(1)?))
        })
        .map_err(|e| e.to_string())?
    };

    // 近 7 天每日营收与处方数趋势（供前端趋势图使用；分组日期同为本地口径）
    let daily_trend: Vec<DashboardDailyTrend> = {
        let mut stmt = conn.prepare(
            "SELECT date(created_at) as d, COALESCE(SUM(total_amount_cents),0), COUNT(*)
             FROM prescriptions
             WHERE date(created_at) BETWEEN date('now', 'localtime', '-6 days') AND date('now', 'localtime')
             GROUP BY d ORDER BY d ASC",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map((), |row| {
                Ok(DashboardDailyTrend {
                    date: row.get(0)?,
                    revenue_cents: row.get(1)?,
                    prescription_count: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    // 今日应复诊（含逾期）：按患者**最新一张处方**的 follow_up_days 口径——
    // 患者复诊后若新方未设提醒（或设了新天数），旧提醒自然被替换/清除，无需手动"标记完成"。
    // created_at 为本地业务日期，due_date = date(created_at, '+N day') 全程本地口径。
    let follow_ups = fetch_follow_ups(conn)?;

    Ok(DashboardData {
        medicine_count,
        prescription_count,
        total_stock_value_cents,
        low_stock_count,
        low_stock_list,
        recent_prescriptions,
        today_prescription_count,
        today_revenue_cents,
        daily_trend,
        follow_ups,
    })
}

/// 查询「今日应复诊（含逾期）」列表（get_dashboard_data 的可测核心）。
///
/// 口径：仅取每位患者**最新一张**处方（按姓名聚合，与患者档案/复诊动线一致）；
/// 该处方设置了 follow_up_days 且 开方日 + N 天 <= 今天（本地）才提醒；
/// 复诊后开新方会自动替换或清除旧提醒，无需"标记已完成"。
pub(crate) fn fetch_follow_ups(conn: &Connection) -> Result<Vec<FollowUpItem>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT p.id, p.patient_id, p.patient_name, p.diagnosis, p.follow_up_days,
                    date(p.created_at, '+' || p.follow_up_days || ' day') AS due_date,
                    CAST(julianday(date('now', 'localtime')) - julianday(date(p.created_at, '+' || p.follow_up_days || ' day')) AS INTEGER) AS overdue
             FROM prescriptions p
             WHERE p.follow_up_days IS NOT NULL
               AND p.id = (SELECT MAX(p2.id) FROM prescriptions p2 WHERE p2.patient_name = p.patient_name)
               AND date(p.created_at, '+' || p.follow_up_days || ' day') <= date('now', 'localtime')
             ORDER BY due_date ASC LIMIT 20",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map((), |row| {
            Ok(FollowUpItem {
                prescription_id: row.get(0)?,
                patient_id: row.get(1)?,
                patient_name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                diagnosis: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                follow_up_days: row.get(4)?,
                due_date: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                overdue_days: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 销售统计（按时间范围）
#[tauri::command]
pub fn get_statistics(
    start_date: String,
    end_date: String,
    state: State<'_, DbState>,
) -> Result<StatisticsData, String> {
    let conn = state.lock()?;

    let (prescription_count, total_amount_cents): (i64, Cents) = conn
        .query_row(
            // created_at 为本地业务日期，前端传入的也是本地日期区间，直接按日期比较
            "SELECT COUNT(*), COALESCE(SUM(total_amount_cents),0) FROM prescriptions WHERE date(created_at) BETWEEN date(?1) AND date(?2)",
            params![&start_date, &end_date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;

    let medicine_kinds: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT pi.medicine_id)
             FROM prescription_items pi JOIN prescriptions p ON pi.prescription_id=p.id
             WHERE date(p.created_at) BETWEEN date(?1) AND date(?2)",
            params![&start_date, &end_date],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    // 客单价 = 总额 / 单数，整数分按「四舍五入到分」处理
    let avg_amount_cents = if prescription_count > 0 {
        (total_amount_cents + prescription_count / 2) / prescription_count
    } else {
        0
    };
    let summary = StatisticsSummary {
        prescription_count,
        total_amount_cents,
        medicine_kinds,
        avg_amount_cents,
    };

    let top_medicines: Vec<TopMedicine> = {
        let mut stmt = conn.prepare(TOP_MEDICINES_SQL).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&start_date, &end_date], |row| {
                Ok(TopMedicine {
                    medicine_name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    total_quantity: row.get::<_, Option<f64>>(1)?.unwrap_or(0.0),
                    total_amount_cents: row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    let daily_trend: Vec<DailyTrend> = {
        let mut stmt = conn
            .prepare(
                "SELECT date(created_at) AS d, COUNT(*) AS c, COALESCE(SUM(total_amount_cents),0) AS a
             FROM prescriptions
             WHERE date(created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY d ORDER BY d ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![&start_date, &end_date], |row| {
                Ok(DailyTrend {
                    date: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    prescription_count: row.get(1)?,
                    total_amount_cents: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        out
    };

    Ok(StatisticsData {
        summary,
        top_medicines,
        daily_trend,
    })
}

/// 医师开方量统计：按开方人聚合的处方数与金额（指定日期区间，最多 20 名）
#[tauri::command]
pub fn get_doctor_stats(
    start_date: String,
    end_date: String,
    state: State<'_, DbState>,
) -> Result<Vec<DoctorStat>, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare(
            "SELECT COALESCE(NULLIF(created_by,''),'未署名') AS doctor,
                    COUNT(*) AS cnt,
                    COALESCE(SUM(total_amount_cents),0) AS amt
             FROM prescriptions
             WHERE date(created_at) BETWEEN date(?1) AND date(?2)
             GROUP BY doctor ORDER BY cnt DESC LIMIT 20",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![&start_date, &end_date], |row| {
            Ok(DoctorStat {
                created_by: row.get(0)?,
                prescription_count: row.get(1)?,
                total_amount_cents: row.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ==================== 配伍禁忌 ====================

#[cfg(test)]
mod stats_tests {
    use super::*;

    #[test]
    fn test_top_medicines_amount_uses_dosage_count() {
        // 单帖金额 × 帖数，才是与营收总额一致的口径
        assert!(
            TOP_MEDICINES_SQL.contains("SUM(pi.amount_cents * p.dosage_count)"),
            "热销药材 SQL 必须按帖数放大金额，实际: {TOP_MEDICINES_SQL}"
        );
    }
}
