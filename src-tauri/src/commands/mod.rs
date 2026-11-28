// Tauri commands：前端通过 invoke 调用的后端接口（按业务域拆分，v1.16.0 执行原拆分预案）
//
// 约定：
// - 所有命令返回 Result<T, String>，错误信息以中文返回前端
// - 所有 SQL 均使用参数化查询，杜绝 SQL 注入
// - 数据库连接由 Tauri State<DbState> 管理，通过 Mutex 串行访问
//
// 模块布局（按业务域，文件内条目统一 pub(crate) 经此处 re-export 给 lib.rs 与兄弟模块）：
// ------------------------------------------------------------
// [共享]   log_operation / yuan_to_cents / cents_mul / format_cents / validate_ymd /
//          html_escape / compute_file_sha256 / normalize_local_datetime / map_*_row 行映射
// [药材]   medicine.rs          药材 CRUD 与引用校验
// [库存]   inventory.rs         批次出入库 / 盘点 / 调价 / 效期（FEFO 与流水在 stock_ledger）
// [处方]   prescription.rs      创建-扣减 / 删除-回扣 / 处方笺 HTML / 配伍检查
// [患者]   patient.rs           档案 CRUD / 历史处方 / 消费统计
// [设置]   settings.rs          app_settings KV / 我的方剂 / 全新安装检测
// [账本]   stock_ledger.rs      库存流水唯一写入（record_stock_change）+ FEFO 扣减唯一应用（deduct_stock_fefo）
// [收款]   payment.rs           收款 / 作废冲正 / 日结
// [统计]   stats.rs             看板（含今日应复诊）/ 销售统计 / 医师统计
// [导入]   import_export.rs     批量导入 / CSV 导出 / 模板下载 / 下载保存
// [日志]   logs.rs              操作日志查询
// [备份]   backup.rs            备份/还原/删除命令（核心在 crate::backup，加密在 crate::security）
// [测试]   tests.rs             跨域集成式单测（v1.19.0 起直接调用 *_impl 真身，不再复写 SQL 模拟）
// ============================================================

use crate::compatibility;
use crate::db::DbState;
use crate::models::*;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

// ==================== 共享辅助与行映射 ====================

/// 记录操作日志
pub(crate) fn log_operation(
    conn: &Connection,
    op_type: &str,
    target_type: &str,
    target_id: i64,
    details: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO operation_logs (operation_type, target_type, target_id, details) VALUES (?1,?2,?3,?4)",
        params![op_type, target_type, target_id, details],
    )
    .map_err(|e| format!("记录操作日志失败: {e}"))?;
    Ok(())
}

// ==================== 金额整数分工具 ====================

/// 金额的整数分表示（1 元 = 100 分）
///
/// 数据库列与 IPC 统一使用该单位；业务计算全程使用整数分。
pub(crate) type Cents = i64;

/// 元 → 分：四舍五入到整分（半值远离零，与 `f64::round` 一致）
///
/// 仅用于边界转换（CSV 导入、结构化入参）。业务计算应全程使用整数分，
/// 不要在元上做加减乘除。
pub(crate) fn yuan_to_cents(yuan: f64) -> Cents {
    (yuan * 100.0).round() as Cents
}

/// 数量 × 单价（分）= 金额（分），四舍五入到整分
///
/// 数量保留 f64（克数可含小数），单价与结果均为整数分；
/// 取整只发生在这唯一一次乘法上，避免分步舍入累积误差。
pub(crate) fn cents_mul(quantity: f64, price_cents: Cents) -> Cents {
    (quantity * price_cents as f64).round() as Cents
}

/// 分 → 元字符串（两位小数），仅用于日志与打印展示
pub(crate) fn format_cents(cents: Cents) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

#[cfg(test)]
mod money_tests {
    use super::{cents_mul, format_cents, yuan_to_cents};

    #[test]
    fn test_yuan_to_cents_basic() {
        assert_eq!(yuan_to_cents(0.0), 0);
        assert_eq!(yuan_to_cents(0.07), 7);
        assert_eq!(yuan_to_cents(12.34), 1234);
        assert_eq!(yuan_to_cents(19.99), 1999);
        assert_eq!(yuan_to_cents(1234.56), 123_456);
    }

    #[test]
    fn test_yuan_to_cents_rounds_to_nearest_cent() {
        // 0.1 + 0.2 的二进制误差不应漏到分位
        assert_eq!(yuan_to_cents(0.1 + 0.2), 30);
        // 半值远离零
        assert_eq!(yuan_to_cents(0.005), 1);
        assert_eq!(yuan_to_cents(-0.005), -1);
        assert_eq!(yuan_to_cents(2.5), 250);
    }

    #[test]
    fn test_cents_mul_rounds_half_away_from_zero() {
        assert_eq!(cents_mul(10.0, 1234), 12_340);
        assert_eq!(cents_mul(0.5, 5), 3); // 2.5 分 → 3 分
        assert_eq!(cents_mul(0.0, 999), 0);
        assert_eq!(cents_mul(-0.5, 5), -3);
    }

    #[test]
    fn test_cents_mul_keeps_fractional_quantity_precision() {
        // 3.333 克 × 0.01 元/克 = 3.333 分 → 3 分（只舍入一次）
        assert_eq!(cents_mul(3.333, 1), 3);
        // 单价本身即分，数量为 1 时金额应与单价完全相等（无精度损失）
        assert_eq!(cents_mul(1.0, 1999), 1999);
        assert_eq!(cents_mul(1.0, 123_456_789), 123_456_789);
    }

    #[test]
    fn test_format_cents_two_decimals() {
        assert_eq!(format_cents(0), "0.00");
        assert_eq!(format_cents(7), "0.07");
        assert_eq!(format_cents(1234), "12.34");
        assert_eq!(format_cents(-1234), "-12.34");
    }
}

/// 归一化业务日期（开方日期）为 `YYYY-MM-DD HH:MM:SS` 的本地时间串
///
/// 接受 `YYYY-MM-DD`（补 00:00:00）或 `YYYY-MM-DD HH:MM:SS`，其余格式直接拒绝：
/// 脏格式会破坏 `created_at` 的字符串排序与按日期筛选（SQLite 按字符串比较）。
/// 注意：返回的是**本地墙上时间**，与 `prescriptions.created_at` 的存储口径一致。
pub(crate) fn normalize_local_datetime(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Ok(dt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(format!("{} 00:00:00", d.format("%Y-%m-%d")));
    }
    Err(format!(
        "开方日期格式必须为 YYYY-MM-DD 或 YYYY-MM-DD HH:MM:SS：'{raw}'"
    ))
}

/// 追加 UTC 审计时间戳的"本地日"半开区间过滤（[start, end+1d)）到动态 WHERE。
///
/// 仅用于 created_at 存 **UTC** 的表（inventory_history / operation_logs 等）：
/// 用户传入的是本地日期，SQL 侧用 `datetime(?, 'utc')` 换算成 UTC 边界再比较；
/// start/end 为 None 或空串时跳过对应边界。
///
/// **禁用于 prescriptions.created_at**——那是本地业务日期，直接与本地日期字符串
/// 比较即可；混用两种口径会二次偏移时区差（v1.13.0 错账事故根因，
/// 见 docs/ARCHITECTURE.md「时间口径」）。日期筛选片段统一经本函数，勿手写。
pub(crate) fn push_audit_day_range(
    sql: &mut String,
    pv: &mut Vec<SqlValue>,
    start_date: Option<&str>,
    end_date: Option<&str>,
) {
    if let Some(sd) = start_date.filter(|s| !s.is_empty()) {
        sql.push_str(" AND created_at >= datetime(?, 'utc')");
        pv.push(SqlValue::Text(sd.to_string()));
    }
    if let Some(ed) = end_date.filter(|s| !s.is_empty()) {
        sql.push_str(" AND created_at < datetime(?, '+1 day', 'utc')");
        pv.push(SqlValue::Text(ed.to_string()));
    }
}

// ==================== 药材管理 ====================

/// 校验日期字符串为严格的 YYYY-MM-DD
///
/// 效期/生产日期直接参与 FEFO 字符串排序与 date() 效期预警计算，
/// 录入 "2026/9/1" 之类格式会静默导致排序错乱、预警漏报，必须在入口拒绝。
pub(crate) fn validate_ymd(s: &str, label: &str) -> Result<(), String> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| format!("{label} 格式必须为 YYYY-MM-DD：'{s}'"))
}

/// 转义 HTML 特殊字符，防止 XSS
pub(crate) fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// 计算文件 SHA256（十六进制小写，每个字节零填充到 2 位）
///
/// 分块流式读取，避免大文件一次性载入内存。
/// updater 模块复用此函数做更新包完整性校验。
pub(crate) fn compute_file_sha256(path: &PathBuf) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("读取文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    Ok(hex)
}

pub(crate) fn map_medicine_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Medicine> {
    Ok(Medicine {
        id: row.get(0)?,
        name: row.get(1)?,
        alias: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        category: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        nature: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        taste: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        meridian: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        efficacy: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        indications: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        usage: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        dosage: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        contraindication: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        notes: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

pub(crate) fn map_prescription_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Prescription> {
    Ok(Prescription {
        id: row.get(0)?,
        patient_id: row.get(8)?,
        patient_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        patient_age: row.get(2)?,
        patient_gender: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        diagnosis: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        total_amount_cents: row.get::<_, Option<i64>>(5)?.unwrap_or(0),
        created_by: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        created_at: row.get(7)?,
        dosage_count: row.get::<_, Option<i64>>(9)?.unwrap_or(1),
        usage_method: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        follow_up_days: row.get::<_, Option<i64>>(11)?,
    })
}

pub(crate) fn map_prescription_item_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<PrescriptionItem> {
    Ok(PrescriptionItem {
        id: row.get(0)?,
        prescription_id: row.get(1)?,
        medicine_id: row.get(2)?,
        medicine_name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        quantity: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
        unit: row
            .get::<_, Option<String>>(5)?
            .unwrap_or_else(|| "g".to_string()),
        price_cents: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
        amount_cents: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
        batch_id: row.get(8)?,
    })
}

pub(crate) fn map_patient_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Patient> {
    Ok(Patient {
        id: row.get(0)?,
        name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        gender: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        age: row.get(3)?,
        phone: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        address: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        allergy: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        medical_history: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        created_at: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        updated_at: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
    })
}

// ==================== 单元测试 ====================

// ==================== 业务域模块 ====================
pub(crate) mod backup;
pub(crate) mod import_export;
pub(crate) mod inventory;
pub(crate) mod logs;
pub(crate) mod medicine;
pub(crate) mod patient;
pub(crate) mod payment;
pub(crate) mod prescription;
pub(crate) mod settings;
pub(crate) mod stats;
pub(crate) mod stock_ledger;

// 统一经 mod.rs re-export：兄弟模块的 `use super::*` 借此获得全部跨域符号，
// 外部（security.rs/updater.rs 等）的 crate::commands::xxx 路径也保持稳定。
// lib.rs 的 generate_handler 使用域全路径（commands::domain::cmd，tauri 命令宏
// 按定义模块解析），因此部分 glob 在 crate 内暂无消费者——显式 allow。
#[allow(unused_imports)]
pub(crate) use backup::*;
#[allow(unused_imports)]
pub(crate) use import_export::*;
#[allow(unused_imports)]
pub(crate) use inventory::*;
#[allow(unused_imports)]
pub(crate) use logs::*;
#[allow(unused_imports)]
pub(crate) use medicine::*;
#[allow(unused_imports)]
pub(crate) use patient::*;
#[allow(unused_imports)]
pub(crate) use payment::*;
#[allow(unused_imports)]
pub(crate) use prescription::*;
#[allow(unused_imports)]
pub(crate) use settings::*;
#[allow(unused_imports)]
pub(crate) use stats::*;
#[allow(unused_imports)]
pub(crate) use stock_ledger::*;

#[cfg(test)]
mod tests;
