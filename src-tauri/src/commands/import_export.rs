// 批量导入与导出（CSV/XLSX UPSERT / 模板 / 下载保存）
//
// 本文件由 commands.rs 按业务域机械拆分而来（v1.16.0），函数体未改动。

use super::*;

/// 把字符串安全解析为 f64，失败时返回默认值 0.0
///
/// 非有限值（inf/NaN）按解析失败处理：Rust 的 f64::from_str 接受 "inf"/"NaN"，
/// 直接入库会污染 SUM 统计或被绑定为 NULL，属于脏数据。
pub(crate) fn parse_f64_or(s: &Option<String>, default: f64) -> Result<f64, String> {
    match s {
        Some(v) if !v.trim().is_empty() => v
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("无法解析数值: '{v}'")),
        _ => Ok(default),
    }
}

/// 把「元」字符串严格解析为整数分（1 元 = 100 分）
///
/// 规则：可选正号；最多两位小数；拒绝负数、非数字、科学计数法与超范围值。
/// 空值/缺省返回 0（对可选列保持「缺失即默认」的既有行为）。
/// 仅在 CSV 导入边界调用，入账后全程使用整数分。
pub(crate) fn parse_yuan_to_cents(s: &Option<String>) -> Result<Cents, String> {
    let Some(raw) = s.as_deref().map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(0);
    };
    if raw.starts_with('-') {
        return Err(format!("金额不能为负: '{raw}'"));
    }
    let v = raw.strip_prefix('+').unwrap_or(raw);
    let (int_part, frac_part) = v.split_once('.').unwrap_or((v, ""));
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(format!("无法解析金额: '{raw}'"));
    }
    if frac_part.len() > 2 {
        return Err(format!("金额最多两位小数: '{raw}'"));
    }
    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(format!("无法解析金额: '{raw}'"));
    }
    let yuan: i64 = if int_part.is_empty() {
        0
    } else {
        int_part.parse().map_err(|_| format!("金额过大: '{raw}'"))?
    };
    let frac_cents: i64 = match frac_part.len() {
        0 => 0,
        1 => {
            frac_part
                .parse::<i64>()
                .map_err(|_| format!("无法解析金额: '{raw}'"))?
                * 10
        }
        _ => frac_part
            .parse::<i64>()
            .map_err(|_| format!("无法解析金额: '{raw}'"))?,
    };
    yuan.checked_mul(100)
        .and_then(|c| c.checked_add(frac_cents))
        .ok_or_else(|| format!("金额过大: '{raw}'"))
}

/// 批量导入药材：事务内 UPSERT（已存在名称则更新药材与库存，否则新建）
#[tauri::command]
pub fn batch_import_medicines(
    records: Vec<MedicineImportRecord>,
    state: State<'_, DbState>,
) -> Result<BatchImportResult, String> {
    let conn = state.lock()?;
    batch_import_medicines_impl(&conn, records)
}

/// batch_import_medicines 的可测核心（同上事务语义），供单元测试直接调用
pub(crate) fn batch_import_medicines_impl(
    conn: &Connection,
    records: Vec<MedicineImportRecord>,
) -> Result<BatchImportResult, String> {
    // 默认语义：任一行出错则整批回滚（无部分成功）
    batch_import_medicines_impl_with_options(conn, records, false)
}

/// 计算导入批次的确定性键：内容哈希（含行号与全部字段）。
/// 同一份文件重复导入会命中同一键而跳过，避免库存被二次累加；
/// 内容不同的文件（即使药材同名）键不同，"同名药材视为更新"的合法场景不受影响。
fn compute_import_batch_key(records: &[MedicineImportRecord]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for (idx, r) in records.iter().enumerate() {
        hasher.update(
            format!(
                "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}\n",
                idx + 1,
                r.name,
                r.alias,
                r.category,
                r.nature,
                r.taste,
                r.meridian,
                r.efficacy,
                r.indications,
                r.usage,
                r.dosage,
                r.contraindication,
                r.notes,
                r.quantity.as_deref().unwrap_or(""),
                r.unit,
                r.price.as_deref().unwrap_or(""),
                r.min_stock.as_deref().unwrap_or(""),
            )
            .as_bytes(),
        );
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 还原导出时加的前导单引号：仅当首个 `'` 后紧跟公式特征字符时才去掉，
/// 避免把合法别名（如 `'人参`）永久改写。
fn restore_csv_formula(s: &str) -> String {
    if let Some(rest) = s.strip_prefix('\'') {
        if matches!(rest.chars().next(), Some('=' | '+' | '-' | '@' | '\t')) {
            return rest.to_string();
        }
    }
    s.to_string()
}

/// 对导入行的文本字段做前导引号还原（数值列由 parse_* 处理）
fn normalize_import_record(r: &MedicineImportRecord) -> MedicineImportRecord {
    let mut n = r.clone();
    n.name = restore_csv_formula(&n.name);
    n.alias = restore_csv_formula(&n.alias);
    n.category = restore_csv_formula(&n.category);
    n.nature = restore_csv_formula(&n.nature);
    n.taste = restore_csv_formula(&n.taste);
    n.meridian = restore_csv_formula(&n.meridian);
    n.efficacy = restore_csv_formula(&n.efficacy);
    n.indications = restore_csv_formula(&n.indications);
    n.usage = restore_csv_formula(&n.usage);
    n.dosage = restore_csv_formula(&n.dosage);
    n.contraindication = restore_csv_formula(&n.contraindication);
    n.notes = restore_csv_formula(&n.notes);
    n
}

/// 批次登记表（无新增迁移，惰性建表；幂等）。
/// 只记录已成功提交的批次键，失败回滚的批次不会登记，下次可重试。
fn ensure_import_batches_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS import_batches (
            batch_key TEXT PRIMARY KEY,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
         );",
    )
    .map_err(|e| format!("创建导入批次登记表失败: {e}"))
}

/// batch_import_medicines 的可配置核心
///
/// `allow_partial=false`（默认）：任一行失败即整批回滚，inserted/updated 归零；
/// `allow_partial=true`：保留旧的部分成功语义（仅供明确需要时使用）。
pub(crate) fn batch_import_medicines_impl_with_options(
    conn: &Connection,
    records: Vec<MedicineImportRecord>,
    allow_partial: bool,
) -> Result<BatchImportResult, String> {
    if records.is_empty() {
        return Err("导入数据不能为空".to_string());
    }
    // 导出时可能被加了前导单引号，导入时还原，避免合法别名被永久改写
    let records: Vec<MedicineImportRecord> = records.iter().map(normalize_import_record).collect();
    let batch_key = compute_import_batch_key(&records);

    ensure_import_batches_table(conn)?;
    // 幂等检查必须在事务外：已成功导入过的同一内容直接跳过，库存不再累加
    let already: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM import_batches WHERE batch_key=?1",
            params![&batch_key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("查询导入批次失败: {e}"))?;
    if already.is_some() {
        return Ok(BatchImportResult {
            inserted: 0,
            updated: 0,
            errors: vec!["该导入内容已成功导入过，已跳过（避免库存重复累加）".to_string()],
        });
    }

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    let mut inserted: u32 = 0;
    let mut updated: u32 = 0;
    let mut errors: Vec<String> = Vec::new();

    // 批次号基于内容哈希（确定性），同一批次重复导入即使没有登记表也不会生成新批次号
    let batch_prefix = &batch_key[..12];

    // 批量预查：一次性获取所有已存在的同名药材 ID，消除 N+1 查询
    let names: Vec<String> = records
        .iter()
        .map(|r| r.name.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    let mut existing_map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if !names.is_empty() {
        let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
        let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
        let mut stmt = tx.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(name_params.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for r in rows {
            let (id, name) = r.map_err(|e| e.to_string())?;
            existing_map.insert(name, id);
        }
    }

    for (idx, rec) in records.iter().enumerate() {
        let row_no = idx + 1;
        let name = rec.name.trim().to_string();
        if name.is_empty() {
            errors.push(format!("第{row_no}行: 药材名称不能为空"));
            continue;
        }

        // 数值字段做类型转换保护
        let quantity = match parse_f64_or(&rec.quantity, 0.0) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): quantity {e}"));
                continue;
            }
        };
        let price_cents = match parse_yuan_to_cents(&rec.price) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): price(元) {e}"));
                continue;
            }
        };
        let min_stock = match parse_f64_or(&rec.min_stock, 0.0) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): min_stock {e}"));
                continue;
            }
        };
        let unit = if rec.unit.trim().is_empty() {
            "g".to_string()
        } else {
            rec.unit.trim().to_string()
        };

        // 从预查 HashMap 中查找（消除 N+1 查询）
        let existing_id: Option<i64> = existing_map.get(&name).copied();

        let result = if let Some(id) = existing_id {
            // UPSERT：更新药材信息
            tx.execute(
                "UPDATE medicines SET alias=?1, category=?2, nature=?3, taste=?4, meridian=?5, efficacy=?6, indications=?7, usage=?8, dosage=?9, contraindication=?10, notes=?11, updated_at=CURRENT_TIMESTAMP WHERE id=?12",
                params![
                    &rec.alias, &rec.category, &rec.nature, &rec.taste, &rec.meridian,
                    &rec.efficacy, &rec.indications, &rec.usage, &rec.dosage,
                    &rec.contraindication, &rec.notes, id,
                ],
            )
            .map_err(|e| format!("更新药材 '{name}' 失败: {e}"))
            .and_then(|_| {
                // 批次改造：已有药材的新库存作为新批次入库（不再覆盖旧库存）
                // 用"导入批次-{导入时间戳}-{行号}"作为批次号，毫秒级时间戳避免跨导入冲突
                // 数量为 0/负时不建批次不写历史，避免多次导入后零数量批次污染库存列表
                if quantity <= 0.0 {
                    return Ok(());
                }
                let batch_no = format!("导入批次-{batch_prefix}-{row_no}");
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,?2,NULL,NULL,?3,?4,?5,?6)",
                    params![id, &batch_no, quantity, &unit, price_cents, min_stock],
                ).map_err(|e| format!("创建库存批次失败: {e}"))?;
                let inv_id = tx.last_insert_rowid();
                // 写入库历史，保持审计轨迹完整（走库存账本唯一入口）
                record_stock_change(
                    &tx,
                    &StockChangeRecord {
                        medicine_id: id,
                        medicine_name: &name,
                        history_type: "入库",
                        quantity,
                        price_cents,
                        total_amount_cents: cents_mul(quantity, price_cents),
                        operator: "批量导入",
                        notes: &batch_no,
                        batch_id: Some(inv_id),
                    },
                )
                .map_err(|e| format!("写入导入历史失败: {e}"))?;
                Ok(())
            })
        } else {
            // 新建药材 + 库存（初始批次）
            tx.execute(
                "INSERT INTO medicines (name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    &name, &rec.alias, &rec.category, &rec.nature, &rec.taste, &rec.meridian,
                    &rec.efficacy, &rec.indications, &rec.usage, &rec.dosage,
                    &rec.contraindication, &rec.notes,
                ],
            )
            .map_err(|e| format!("创建药材 '{name}' 失败: {e}"))
            .and_then(|_| {
                let new_id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO inventory (medicine_id, batch_no, production_date, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,'初始库存',NULL,NULL,?2,?3,?4,?5)",
                    params![new_id, quantity, &unit, price_cents, min_stock],
                ).map_err(|e| format!("创建库存失败: {e}"))?;
                let inv_id = tx.last_insert_rowid();
                // 写入库历史，保持审计轨迹完整（走库存账本唯一入口）
                record_stock_change(
                    &tx,
                    &StockChangeRecord {
                        medicine_id: new_id,
                        medicine_name: &name,
                        history_type: "入库",
                        quantity,
                        price_cents,
                        total_amount_cents: cents_mul(quantity, price_cents),
                        operator: "批量导入",
                        notes: "初始库存",
                        batch_id: Some(inv_id),
                    },
                )
                .map_err(|e| format!("写入导入历史失败: {e}"))?;
                // 更新 HashMap，使同批次内重复名称走 UPDATE 而非重复 INSERT
                existing_map.insert(name.clone(), new_id);
                Ok(())
            })
        };

        match result {
            Ok(()) => {
                if existing_id.is_some() {
                    updated += 1;
                } else {
                    inserted += 1;
                }
            }
            Err(e) => {
                errors.push(format!("第{row_no}行 ({name}): {e}"));
            }
        }
    }

    // 默认"全成功才提交"：有错误行则回滚整个事务（drop tx 自动 rollback），
    // 不写批次登记、不写日志，后续修正后可重新导入。
    if !allow_partial && !errors.is_empty() {
        let failed_rows = errors.len();
        errors.push(format!(
            "整批回滚：{failed_rows} 行失败，已撤销本批全部新增/更新与库存变动"
        ));
        return Ok(BatchImportResult {
            inserted: 0,
            updated: 0,
            errors,
        });
    }

    // 登记批次键：只在成功提交的路径写入，与业务数据同一事务
    tx.execute(
        "INSERT INTO import_batches (batch_key, created_at) VALUES (?1, datetime('now'))",
        params![&batch_key],
    )
    .map_err(|e| format!("登记导入批次失败: {e}"))?;
    log_operation(
        &tx,
        "IMPORT",
        "medicine",
        0,
        &format!(
            "批量导入: 新增 {inserted} 条, 更新 {updated} 条, 错误 {} 条, 批次 {batch_prefix}",
            errors.len()
        ),
    )?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;

    Ok(BatchImportResult {
        inserted,
        updated,
        errors,
    })
}

/// CSV 公式注入防护：Excel/WPS 会把以 = + - @ 开头的单元格当公式执行，
/// 对这类字段前置单引号使其按文本处理。"-3" 之类的负数不前置，避免误伤数字。
pub(crate) fn sanitize_csv_formula(s: &str) -> String {
    let is_dangerous = match s.chars().next() {
        Some('=' | '+' | '@' | '\t') => true,
        Some('-') => !s[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.'),
        _ => false,
    };
    if is_dangerous {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

/// 导出全量药材为 CSV 字符串（UTF-8 with BOM，前端可直接写入文件）
#[tauri::command]
pub fn export_medicines_csv(state: State<'_, DbState>) -> Result<String, String> {
    let conn = state.lock()?;
    let mut stmt = conn
        .prepare(
            "SELECT name, alias, category, nature, taste, meridian, efficacy, indications, usage, dosage, contraindication, notes
             FROM medicines ORDER BY id ASC",
        )
        .map_err(|e| format!("准备查询失败: {e}"))?;

    let rows = stmt
        .query_map((), |row| {
            Ok([
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                row.get::<_, Option<String>>(11)?.unwrap_or_default(),
            ])
        })
        .map_err(|e| format!("查询药材失败: {e}"))?;

    let headers = [
        "name",
        "alias",
        "category",
        "nature",
        "taste",
        "meridian",
        "efficacy",
        "indications",
        "usage",
        "dosage",
        "contraindication",
        "notes",
    ];

    // UTF-8 BOM，便于 Excel 正确识别中文
    let mut csv = String::from("\u{FEFF}");
    csv.push_str(&headers.join(","));
    csv.push('\n');

    for row in rows {
        let r = row.map_err(|e| format!("读取行失败: {e}"))?;
        let fields: Vec<String> = r
            .iter()
            .map(|s| {
                // 完善 CSV 转义：处理逗号、双引号、换行符、回车符、首尾空格
                let s = sanitize_csv_formula(s);
                let needs_quote = s.contains(',')
                    || s.contains('"')
                    || s.contains('\n')
                    || s.contains('\r')
                    || s.starts_with(' ')
                    || s.ends_with(' ');
                if needs_quote {
                    let escaped = s.replace('"', "\"\"");
                    format!("\"{escaped}\"")
                } else {
                    s
                }
            })
            .collect();
        csv.push_str(&fields.join(","));
        csv.push('\n');
    }

    Ok(csv)
}

/// 返回含 2 条样本数据（人参/黄芪）的 CSV 模板字符串
#[tauri::command]
pub fn download_import_template() -> Result<String, String> {
    let headers = [
        "name",
        "alias",
        "category",
        "nature",
        "taste",
        "meridian",
        "efficacy",
        "indications",
        "usage",
        "dosage",
        "contraindication",
        "notes",
        "quantity",
        "unit",
        "price",
        "min_stock",
    ];

    let samples: Vec<Vec<&str>> = vec![
        vec![
            "人参",
            "黄参",
            "补虚药",
            "温",
            "甘、微苦",
            "脾、肺、心经",
            "大补元气",
            "体虚欲脱",
            "煎服",
            "3-9g",
            "实证忌服",
            "",
            "500",
            "g",
            "85",
            "50",
        ],
        vec![
            "黄芪",
            "黄耆",
            "补虚药",
            "微温",
            "甘",
            "脾、肺经",
            "补气升阳",
            "气虚乏力",
            "煎服",
            "9-30g",
            "实证禁服",
            "",
            "600",
            "g",
            "42",
            "60",
        ],
    ];

    // UTF-8 BOM
    let mut csv = String::from("\u{FEFF}");
    csv.push_str(&headers.join(","));
    csv.push('\n');
    for row in &samples {
        csv.push_str(&row.join(","));
        csv.push('\n');
    }
    Ok(csv)
}

/// 把字符串内容写入下载目录并返回绝对路径（用于 CSV 模板/导出等）
///
/// 安全：filename 经过路径遍历校验，禁止包含 `/`、`\`、`..` 等危险字符
#[tauri::command]
pub fn save_text_to_downloads(
    filename: String,
    content: String,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    // 路径遍历防护：禁止目录分隔符与父目录引用
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.contains('\0')
    {
        return Err("文件名非法：不能为空或包含路径分隔符".to_string());
    }
    let dir = app_handle
        .path()
        .download_dir()
        .map_err(|e| format!("无法获取下载目录: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建下载目录失败: {e}"))?;
    let path = dir.join(&filename);
    std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入文件失败: {e}"))?;
    Ok(path.to_string_lossy().to_string())
}

// ==================== 操作日志 ====================

#[cfg(test)]
mod import_tests {
    use super::*;

    fn setup() -> crate::db::DbState {
        let db =
            crate::db::DbState::new(std::path::Path::new(":memory:")).expect("打开内存数据库失败");
        db.run_migrations().expect("执行迁移失败");
        db
    }

    fn rec(name: &str, qty: &str, price: &str) -> MedicineImportRecord {
        MedicineImportRecord {
            name: name.to_string(),
            alias: String::new(),
            category: String::new(),
            nature: String::new(),
            taste: String::new(),
            meridian: String::new(),
            efficacy: String::new(),
            indications: String::new(),
            usage: String::new(),
            dosage: String::new(),
            contraindication: String::new(),
            notes: String::new(),
            quantity: Some(qty.to_string()),
            unit: "g".to_string(),
            price: Some(price.to_string()),
            min_stock: None,
        }
    }

    fn total_qty(conn: &Connection, name: &str) -> f64 {
        conn.query_row(
            "SELECT COALESCE(SUM(i.quantity),0) FROM inventory i
             JOIN medicines m ON m.id=i.medicine_id WHERE m.name=?1",
            params![name],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// 任一行失败：整批回滚，药材与库存都不留痕，批次也不登记
    #[test]
    fn test_batch_import_rolls_back_all_on_single_error() {
        let db = setup();
        let conn = db.lock().unwrap();
        let records = vec![
            rec("回滚药材A", "10", "5"),
            rec("回滚药材B", "不是数字", "5"),
        ];
        let result = batch_import_medicines_impl(&conn, records).unwrap();
        assert!(!result.errors.is_empty(), "坏行应产生错误");
        assert_eq!(result.inserted, 0, "回滚后新增数应归零");
        assert_eq!(result.updated, 0, "回滚后更新数应归零");

        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM medicines WHERE name IN ('回滚药材A','回滚药材B')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "失败批次不应留下任何药材");
        let batches: i64 = conn
            .query_row("SELECT COUNT(*) FROM import_batches", [], |r| r.get(0))
            .unwrap();
        assert_eq!(batches, 0, "失败批次不应登记，修正后可重试");
    }

    /// 同一内容重复导入：库存不翻倍；内容不同（价格变）仍按同名更新追加新批次
    #[test]
    fn test_batch_import_idempotent_no_double_stock() {
        let db = setup();
        let conn = db.lock().unwrap();
        batch_import_medicines_impl(&conn, vec![rec("幂等药材", "100", "5")]).unwrap();
        assert_eq!(total_qty(&conn, "幂等药材"), 100.0);

        let second = batch_import_medicines_impl(&conn, vec![rec("幂等药材", "100", "5")]).unwrap();
        assert!(
            second.errors.iter().any(|e| e.contains("已成功导入过")),
            "重复导入应提示已跳过: {:?}",
            second.errors
        );
        assert_eq!(total_qty(&conn, "幂等药材"), 100.0, "重复导入库存不得翻倍");

        // 合法场景：内容不同（调价后重新进货）仍可追加批次
        let third = batch_import_medicines_impl(&conn, vec![rec("幂等药材", "50", "6")]).unwrap();
        assert!(third.errors.is_empty());
        assert_eq!(third.updated, 1);
        assert_eq!(total_qty(&conn, "幂等药材"), 150.0);
    }

    /// 导出时加的前导单引号在导入时还原，不污染合法别名
    #[test]
    fn test_restore_csv_formula_prefix() {
        assert_eq!(restore_csv_formula("'=1+1"), "=1+1");
        assert_eq!(restore_csv_formula("'+SUM(A1)"), "+SUM(A1)");
        assert_eq!(
            restore_csv_formula("'人参"),
            "'人参",
            "合法前导单引号不得误删"
        );
        assert_eq!(restore_csv_formula("普通别名"), "普通别名");
    }
}
