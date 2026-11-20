use super::*;

// ---------- HTML 转义函数 ----------
// 验证 5 个特殊字符是否被正确转义为 HTML 实体

#[test]
fn test_html_escape_special_chars() {
    // 验证 5 个特殊字符的转义规则
    assert_eq!(html_escape("<"), "&lt;");
    assert_eq!(html_escape(">"), "&gt;");
    assert_eq!(html_escape("&"), "&amp;");
    assert_eq!(html_escape("\""), "&quot;");
    assert_eq!(html_escape("'"), "&#x27;");
}

#[test]
fn test_html_escape_mixed_string() {
    // 混合字符串应按规则逐一转义
    let input = "<script>alert('XSS');&</script>";
    let escaped = html_escape(input);
    assert_eq!(
        escaped,
        "&lt;script&gt;alert(&#x27;XSS&#x27;);&amp;&lt;/script&gt;"
    );
    // 中文字符不受影响
    assert_eq!(html_escape("甘草"), "甘草");
    // 普通字符不受影响
    assert_eq!(html_escape("人参 100g"), "人参 100g");
    // 空字符串保持为空
    assert_eq!(html_escape(""), "");
}

// ---------- CSV 模板生成 ----------
// download_import_template() 应返回包含 "人参" 和 "黄芪" 的 CSV 字符串

#[test]
fn test_download_import_template_contains_renshen_huangqi() {
    let csv = download_import_template().expect("生成模板失败");
    // 必须包含 "人参" 和 "黄芪" 两条样本
    assert!(csv.contains("人参"), "模板应包含 '人参' 样本");
    assert!(csv.contains("黄芪"), "模板应包含 '黄芪' 样本");
    // 包含 UTF-8 BOM，便于 Excel 正确识别中文
    assert!(csv.starts_with('\u{FEFF}'));
    // 包含表头字段
    assert!(csv.contains("name,alias,category,nature,taste,meridian"));
}

// ---------- CSV 金额列：元 → 整数分严格解析 ----------

#[test]
fn test_parse_yuan_to_cents_strict() {
    // 缺省/空值保持可选列默认值 0
    assert_eq!(parse_yuan_to_cents(&None).unwrap(), 0);
    assert_eq!(parse_yuan_to_cents(&Some("  ".to_string())).unwrap(), 0);
    // 整数元 / 一位小数 / 两位小数
    assert_eq!(parse_yuan_to_cents(&Some("85".to_string())).unwrap(), 8500);
    assert_eq!(parse_yuan_to_cents(&Some("12.3".to_string())).unwrap(), 1230);
    assert_eq!(parse_yuan_to_cents(&Some("12.34".to_string())).unwrap(), 1234);
    assert_eq!(parse_yuan_to_cents(&Some("+0.05".to_string())).unwrap(), 5);
    // 非法值必须报错，而不是静默归零
    assert!(parse_yuan_to_cents(&Some("12.345".to_string())).is_err());
    assert!(parse_yuan_to_cents(&Some("-1".to_string())).is_err());
    assert!(parse_yuan_to_cents(&Some("abc".to_string())).is_err());
    assert!(parse_yuan_to_cents(&Some("1e3".to_string())).is_err());
}

// ---------- MedicineImportRecord 序列化/反序列化（用 serde_json） ----------

#[test]
fn test_medicine_import_record_serde_roundtrip() {
    let record = MedicineImportRecord {
        name: "人参".to_string(),
        alias: "黄参".to_string(),
        category: "补虚药".to_string(),
        nature: "温".to_string(),
        taste: "甘、微苦".to_string(),
        meridian: "脾、肺、心经".to_string(),
        efficacy: "大补元气".to_string(),
        indications: "体虚欲脱".to_string(),
        usage: "煎服".to_string(),
        dosage: "3-9g".to_string(),
        contraindication: "实证忌服".to_string(),
        notes: "".to_string(),
        quantity: Some("500".to_string()),
        unit: "g".to_string(),
        price: Some("85".to_string()),
        min_stock: Some("50".to_string()),
    };
    // 序列化为 JSON 字符串
    let json = serde_json::to_string(&record).expect("序列化失败");
    // 反序列化回来应得到等价对象
    let parsed: MedicineImportRecord = serde_json::from_str(&json).expect("反序列化失败");
    assert_eq!(parsed.name, "人参");
    assert_eq!(parsed.alias, "黄参");
    assert_eq!(parsed.category, "补虚药");
    assert_eq!(parsed.nature, "温");
    assert_eq!(parsed.taste, "甘、微苦");
    assert_eq!(parsed.meridian, "脾、肺、心经");
    assert_eq!(parsed.efficacy, "大补元气");
    assert_eq!(parsed.indications, "体虚欲脱");
    assert_eq!(parsed.usage, "煎服");
    assert_eq!(parsed.dosage, "3-9g");
    assert_eq!(parsed.contraindication, "实证忌服");
    assert_eq!(parsed.quantity, Some("500".to_string()));
    assert_eq!(parsed.unit, "g");
    assert_eq!(parsed.price, Some("85".to_string()));
    assert_eq!(parsed.min_stock, Some("50".to_string()));
}

#[test]
fn test_medicine_import_record_serde_with_defaults() {
    // 仅传必填字段 name，其余字段缺失时应使用 #[serde(default)] 提供的默认值
    let json = r#"{"name":"甘草"}"#;
    let parsed: MedicineImportRecord = serde_json::from_str(json).expect("反序列化失败");
    assert_eq!(parsed.name, "甘草");
    // 缺失的字符串字段应为空字符串
    assert_eq!(parsed.alias, "");
    assert_eq!(parsed.category, "");
    assert_eq!(parsed.unit, "");
    // 缺失的 Option 字段应为 None
    assert_eq!(parsed.quantity, None);
    assert_eq!(parsed.price, None);
    assert_eq!(parsed.min_stock, None);
}

// ---------- 库存出入库 + 处方创建/删除 全流程测试 ----------
// 这些测试通过内存数据库验证核心业务事务逻辑

use crate::db::DbState;
use std::path::Path;
use std::sync::Arc;

/// 构建测试用 DbState（内存数据库 + 全部迁移），并用 Arc 包裹以模拟 State
fn setup_db() -> DbState {
    let db = DbState::new(Path::new(":memory:")).expect("打开内存数据库失败");
    db.run_migrations().expect("执行迁移失败");
    db
}

/// 在指定连接中插入一味测试药材并返回其 id
fn insert_test_medicine(conn: &Connection, name: &str) -> i64 {
    conn.execute(
        "INSERT INTO medicines (name, category) VALUES (?1, '补虚药')",
        params![name],
    )
    .expect("插入药材失败");
    conn.last_insert_rowid()
}

/// 查询某药材当前库存总量（跨批次聚合）
///
/// 008 迁移后一药多批，需用 SUM 聚合避免 query_row 返回多行报错
fn get_quantity(conn: &Connection, medicine_id: i64) -> f64 {
    conn.query_row(
        "SELECT COALESCE(SUM(quantity), 0) FROM inventory WHERE medicine_id=?1",
        params![medicine_id],
        |row| row.get::<_, f64>(0),
    )
    .unwrap_or(0.0)
}

/// 插入一条测试批次库存（指定批次号、效期）
fn insert_test_batch(
    conn: &Connection,
    medicine_id: i64,
    batch_no: &str,
    expiry_date: Option<&str>,
    quantity: f64,
    price_cents: Cents,
) -> i64 {
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,?2,?3,?4,'g',?5,0)",
            params![medicine_id, batch_no, expiry_date, quantity, price_cents],
        )
        .expect("插入批次库存失败");
    conn.last_insert_rowid()
}

#[test]
fn test_update_stock_in_creates_inventory_if_absent() {
    // 入库时若库存记录不存在，应自动创建
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "入库测试药材");

    // 入库 100
    let pid = insert_test_medicine(&conn, "占位"); // 仅为避免 warning
    let _ = pid;
    // 模拟 update_stock 的内部逻辑（无法直接调用 command 因需 State）
    let tx = conn.unchecked_transaction().unwrap();
    tx.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 0, 'g', 0, 0)",
            params![mid],
        )
        .unwrap();
    tx.execute(
        "UPDATE inventory SET quantity = quantity + ?1 WHERE medicine_id=?2",
        params![100.0, mid],
    )
    .unwrap();
    tx.commit().unwrap();

    assert_eq!(get_quantity(&conn, mid), 100.0);
}

#[test]
fn test_update_stock_out_decrements_quantity() {
    // 出库应正确扣减库存
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "出库测试药材");
    // 先入库 200
    conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 200, 'g', 5000, 10)",
            params![mid],
        )
        .unwrap();
    // 出库 80
    conn.execute(
        "UPDATE inventory SET quantity = quantity - ?1 WHERE medicine_id=?2 AND quantity >= ?1",
        params![80.0, mid],
    )
    .unwrap();
    assert_eq!(get_quantity(&conn, mid), 120.0);
}

#[test]
fn test_update_stock_rejects_negative() {
    // 库存不足时应阻止出库（affected rows = 0）
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "负库存测试药材");
    conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 50, 'g', 1000, 5)",
            params![mid],
        )
        .unwrap();
    // 尝试出库 100（超过库存 50），WHERE quantity >= 100 不满足
    let affected = conn
        .execute(
            "UPDATE inventory SET quantity = quantity - ?1 WHERE medicine_id=?2 AND quantity >= ?1",
            params![100.0, mid],
        )
        .unwrap();
    assert_eq!(affected, 0, "库存不足时不应更新");
    assert_eq!(get_quantity(&conn, mid), 50.0, "库存应保持不变");
}

#[test]
fn test_delete_medicine_rejected_when_history_exists() {
    // 有库存变更历史的药材应禁止删除（保留审计轨迹，避免外键约束失败）
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "有历史药材");
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, quantity, unit, price_cents, min_stock) VALUES (?1, '初始库存', 50, 'g', 1000, 5)",
            params![mid],
        )
        .unwrap();
    let inv_id = conn.last_insert_rowid();
    // 写一条入库历史
    conn.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, batch_id) VALUES (?1, '有历史药材', '入库', 50, 1000, 50000, ?2)",
            params![mid, inv_id],
        )
        .unwrap();
    // 此时删除药材应被拒绝（inventory_history 有引用）
    let hist_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert!(hist_count > 0, "应有历史记录");
    // 尝试直接 DELETE 会触发外键约束失败（验证 bug 复现路径）
    let result = conn.execute("DELETE FROM medicines WHERE id=?1", params![mid]);
    assert!(result.is_err(), "删除有历史引用的药材应失败");
}

#[test]
fn test_create_prescription_transaction_deducts_stock() {
    // 创建处方应原子扣减库存（模拟 create_prescription 的库存扣减逻辑）
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "处方测试药材");
    conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 2000, 10)",
            params![mid],
        )
        .unwrap();

    // 模拟 create_prescription 的原子扣减
    let tx = conn.unchecked_transaction().unwrap();
    let affected = tx
            .execute(
                "UPDATE inventory SET quantity = quantity - ?1, updated_at=CURRENT_TIMESTAMP WHERE medicine_id=?2 AND quantity >= ?1",
                params![30.0, mid],
            )
            .unwrap();
    assert_eq!(affected, 1, "库存充足时应成功扣减");
    tx.commit().unwrap();
    assert_eq!(get_quantity(&conn, mid), 70.0);
}

#[test]
fn test_create_prescription_insufficient_stock_aborts() {
    // 库存不足时扣减失败，事务回滚，库存不变
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "不足库存处方测试");
    conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 10, 'g', 2000, 5)",
            params![mid],
        )
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let affected = tx
            .execute(
                "UPDATE inventory SET quantity = quantity - ?1, updated_at=CURRENT_TIMESTAMP WHERE medicine_id=?2 AND quantity >= ?1",
                params![50.0, mid],
            )
            .unwrap();
    assert_eq!(affected, 0, "库存不足时不应扣减");
    // 模拟 create_prescription 的错误返回 + 事务自动回滚
    drop(tx); // Drop 时不 commit 即回滚
    assert_eq!(get_quantity(&conn, mid), 10.0, "回滚后库存应不变");
}

#[test]
fn test_payment_settlement_and_delete_cascade() {
    // 收款 → 日结汇总 → 删除处方级联作废收款
    let db = setup_db();
    let mid;
    {
        let conn = db.lock().unwrap();
        mid = insert_test_medicine(&conn, "收款测试药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 1000, 5)",
                params![mid],
            )
            .unwrap();
    }
    let pid;
    {
        let conn = db.lock().unwrap();
        let input = CreatePrescriptionInput {
            prescription: Prescription {
                id: None,
                patient_id: None,
                patient_name: "收款测试患者".to_string(),
                patient_age: None,
                patient_gender: "男".to_string(),
                diagnosis: "测试".to_string(),
                dosage_count: 1,
                usage_method: String::new(),
                follow_up_days: None,
                total_amount_cents: 0,
                created_by: "测试医生".to_string(),
                created_at: None,
            },
            items: vec![PrescriptionItem {
                id: None,
                prescription_id: None,
                medicine_id: mid,
                medicine_name: "收款测试药材".to_string(),
                quantity: 5.0,
                unit: "g".to_string(),
                price_cents: 1000,
                amount_cents: 5000,
                batch_id: None,
            }],
        };
        pid = create_prescription_impl(&conn, input).unwrap();
    }

    {
        let conn = db.lock().unwrap();
        // 实收 48（应收 50，抹零），现金
        record_payment_impl(
            &conn,
            pid,
            4800,
            "cash".to_string(),
            Some("王药师".to_string()),
            Some("抹零".to_string()),
        )
        .unwrap();
        // 非法方式应被拒绝
        assert!(record_payment_impl(&conn, pid, 4800, "bitcoin".to_string(), None, None).is_err());

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let settlement = get_daily_settlement_impl(&conn, today).unwrap();
        assert_eq!(settlement.received_count, 1);
        assert_eq!(settlement.received_total_cents, 4800);
        assert_eq!(settlement.pending_count, 0);
        assert_eq!(settlement.items.len(), 1);
        assert_eq!(settlement.items[0].prescription_id, pid);
        assert_eq!(settlement.by_method.len(), 1);
        assert_eq!(settlement.by_method[0].method, "cash");
        assert_eq!(settlement.by_method[0].total_amount_cents, 4800);
    }

    {
        let conn = db.lock().unwrap();
        delete_prescription_impl(&conn, pid).unwrap();
        let cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM payments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, 0, "删除处方应级联作废收款记录");
    }
}

#[test]
fn test_create_prescription_dosage_count_scales_total_and_deduction() {
    // 帖数语义（014 迁移）：total = Σ(单帖用量×单价)×帖数；库存出库按 单帖用量×帖数
    let db = setup_db();
    {
        let conn = db.lock().unwrap();
        let mid = insert_test_medicine(&conn, "帖数测试药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 2000, 10)",
                params![mid],
            )
            .unwrap();
    }

    let input = CreatePrescriptionInput {
        prescription: Prescription {
            id: None,
            patient_id: None,
            patient_name: "帖数测试患者".to_string(),
            patient_age: None,
            patient_gender: "男".to_string(),
            diagnosis: "测试".to_string(),
            dosage_count: 7,
            usage_method: "水煎服，每日一剂".to_string(),
            follow_up_days: None,
            total_amount_cents: 0,
            created_by: "测试医生".to_string(),
            created_at: None,
        },
        items: vec![PrescriptionItem {
            id: None,
            prescription_id: None,
            medicine_id: 0,
            medicine_name: "帖数测试药材".to_string(),
            quantity: 5.0,
            unit: "g".to_string(),
            price_cents: 2000,
            amount_cents: 10000,
            batch_id: None,
        }],
    };
    // medicine_id 需在构造后回填（insert_test_medicine 需先持锁）
    let mid = {
        let conn = db.lock().unwrap();
        conn.query_row(
            "SELECT id FROM medicines WHERE name='帖数测试药材'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    let mut input = input;
    input.items[0].medicine_id = mid;

    let pid;
    {
        let conn = db.lock().unwrap();
        pid = create_prescription_impl(&conn, input).unwrap();
        assert!(pid > 0);
    }
    {
        let conn = db.lock().unwrap();
        let (total, dosage, usage): (Cents, i64, String) = conn
            .query_row(
                "SELECT total_amount_cents, dosage_count, usage_method FROM prescriptions WHERE id=?1",
                params![pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(total, 70000, "总金额应为 5g × 20元/g × 7帖 = 700 元 = 70000 分");
        assert_eq!(dosage, 7);
        assert_eq!(usage, "水煎服，每日一剂");
        assert_eq!(get_quantity(&conn, mid), 65.0, "库存应扣减 5g × 7帖 = 35g");
    }
}

#[test]
fn test_delete_prescription_restores_stock() {
    // 删除处方应回扣库存（通过调用真实 helper 验证，而非复制粘贴 SQL）
    // 本用例覆盖"老数据"路径：prescription_item_batches 无记录，走 restore_old_data_stock
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "删除处方回扣测试");

    // 初始库存 70（处方扣减 30 后的余量），处方明细记录数量 30
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, quantity, unit, price_cents, min_stock) VALUES (?1, '初始库存', 70, 'g', 2000, 10)",
            params![mid],
        )
        .unwrap();
    conn.execute(
            "INSERT INTO prescriptions (patient_name, patient_gender, diagnosis, total_amount_cents, created_by) VALUES ('测试患者', '男', '测试诊断', 60000, '测试医生')",
            [],
        )
        .unwrap();
    let pid = conn.last_insert_rowid();
    conn.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents) VALUES (?1, ?2, '删除处方回扣测试', 30, 'g', 2000, 60000)",
            params![pid, mid],
        )
        .unwrap();

    // 调用真实 helper：fetch_prescription_items + restore_old_data_stock
    let tx = conn.unchecked_transaction().unwrap();
    let items = fetch_prescription_items(&tx, pid).expect("查询处方明细应成功");
    assert_eq!(items.len(), 1, "应有 1 条明细");
    for (medicine_id, medicine_name, total_qty) in &items {
        let pib_rows = fetch_batch_deductions(&tx, pid, *medicine_id).expect("查询批次扣减应成功");
        assert!(pib_rows.is_empty(), "老数据无批次扣减明细");
        restore_old_data_stock(&tx, *medicine_id, medicine_name, *total_qty)
            .expect("老数据回扣应成功");
    }
    tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
    tx.execute(
        "DELETE FROM prescription_items WHERE prescription_id=?1",
        params![pid],
    )
    .unwrap();
    tx.execute("DELETE FROM prescriptions WHERE id=?1", params![pid])
        .unwrap();
    tx.commit().unwrap();

    // 库存应恢复为 100（70 + 30）
    assert_eq!(
        get_quantity(&conn, mid),
        100.0,
        "删除处方后库存应回扣到原值"
    );
    // 处方与明细应已删除
    let pcount: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM prescriptions WHERE id=?1",
            params![pid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pcount, 0, "处方应已删除");
    let icount: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM prescription_items WHERE prescription_id=?1",
            params![pid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(icount, 0, "处方明细应已删除");
    // 老数据回扣应写入一条退库历史（notes 标记"老数据"）
    let hist_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣(老数据)'",
                params![mid],
                |row| row.get(0),
            )
            .unwrap();
    assert_eq!(hist_count, 1, "应写入 1 条老数据退库历史");
}

#[test]
fn test_list_prescriptions_batch_query_no_n1() {
    // 验证 list_prescriptions 的批量查询逻辑（IN + HashMap 分组）
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "批量查询测试药材");
    conn.execute(
            "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 1000, 'g', 1000, 50)",
            params![mid],
        )
        .unwrap();

    // 插入 5 个处方，每个 2 味药（其中一味共用 mid）
    for i in 1..=5 {
        conn.execute(
                "INSERT INTO prescriptions (patient_name, patient_gender, diagnosis, total_amount_cents, created_by) VALUES (?1, '男', '测试', 10000, '医生')",
                params![format!("患者{i}")],
            )
            .unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
                "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents) VALUES (?1, ?2, '批量查询测试药材', 10, 'g', 1000, 10000)",
                params![pid, mid],
            )
            .unwrap();
    }

    // 模拟批量查询：一次 IN 查询所有明细
    let ids: Vec<i64> = (1..=5).collect();
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!(
        "SELECT prescription_id FROM prescription_items WHERE prescription_id IN ({placeholders})"
    );
    let id_params: Vec<SqlValue> = ids.iter().map(|id| SqlValue::Integer(*id)).collect();
    let mut stmt = conn.prepare(&sql).unwrap();
    let rows = stmt
        .query_map(params_from_iter(id_params.iter()), |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    let collected: Vec<i64> = rows.map(|r| r.unwrap()).collect();
    // 5 个处方各 1 条明细，共 5 条
    assert_eq!(collected.len(), 5);
}

// ---------- 库存变更历史查询测试 ----------
// 验证 list_inventory_history 的动态 SQL 筛选逻辑

/// 辅助：插入一条 inventory_history 记录
fn insert_history(
    conn: &Connection,
    medicine_id: i64,
    name: &str,
    htype: &str,
    qty: f64,
    price_cents: Cents,
) {
    conn.execute(
            "INSERT INTO inventory_history (medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes) VALUES (?1,?2,?3,?4,?5,?6,'测试员','')",
            params![medicine_id, name, htype, qty, price_cents, cents_mul(qty, price_cents)],
        )
        .expect("插入库存历史失败");
}

#[test]
fn test_list_inventory_history_filter_by_medicine() {
    // 按 medicine_id 筛选应只返回该药材的历史记录
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid1 = insert_test_medicine(&conn, "历史药材A");
    let mid2 = insert_test_medicine(&conn, "历史药材B");
    insert_history(&conn, mid1, "历史药材A", "入库", 100.0, 1000);
    insert_history(&conn, mid1, "历史药材A", "出库", 30.0, 1000);
    insert_history(&conn, mid2, "历史药材B", "入库", 50.0, 2000);

    // 模拟 list_inventory_history 的 medicine_id 筛选
    let mut sql = String::from(
            "SELECT id, medicine_id, medicine_name, type, quantity, price_cents, total_amount_cents, operator, notes, created_at FROM inventory_history WHERE 1=1",
        );
    let mut pv: Vec<SqlValue> = Vec::new();
    sql.push_str(" AND medicine_id = ?");
    pv.push(SqlValue::Integer(mid1));
    sql.push_str(" ORDER BY id DESC");
    let mut stmt = conn.prepare(&sql).unwrap();
    let rows = stmt
        .query_map(params_from_iter(pv.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .unwrap();
    let results: Vec<(i64, i64, String, String)> = rows.map(|r| r.unwrap()).collect();
    assert_eq!(results.len(), 2, "药材A 应有 2 条历史");
    assert!(results.iter().all(|r| r.1 == mid1));
}

#[test]
fn test_list_inventory_history_filter_by_type() {
    // 按 type 筛选应只返回匹配类型的记录
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "类型筛选药材");
    insert_history(&conn, mid, "类型筛选药材", "入库", 100.0, 1000);
    insert_history(&conn, mid, "类型筛选药材", "出库", 30.0, 1000);
    insert_history(&conn, mid, "类型筛选药材", "入库", 50.0, 1000);

    // 模拟 list_inventory_history 的 type 筛选
    let sql = String::from(
            "SELECT id, type FROM inventory_history WHERE 1=1 AND medicine_id = ? AND type = ? ORDER BY id DESC",
        );
    let pv: Vec<SqlValue> = vec![SqlValue::Integer(mid), SqlValue::Text("入库".to_string())];
    let mut stmt = conn.prepare(&sql).unwrap();
    let rows = stmt
        .query_map(params_from_iter(pv.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap();
    let results: Vec<(i64, String)> = rows.map(|r| r.unwrap()).collect();
    assert_eq!(results.len(), 2, "应有 2 条入库记录");
    assert!(results.iter().all(|r| r.1 == "入库"));
}

// ---------- 操作日志查询测试 ----------
// 验证 list_operation_logs 的动态 SQL 筛选逻辑

/// 辅助：插入一条 operation_log 记录
fn insert_log(conn: &Connection, op_type: &str, target: &str, target_id: i64, details: &str) {
    conn.execute(
            "INSERT INTO operation_logs (operation_type, target_type, target_id, operator, details) VALUES (?1,?2,?3,'系统',?4)",
            params![op_type, target, target_id, details],
        )
        .expect("插入操作日志失败");
}

#[test]
fn test_list_operation_logs_filter_by_type() {
    // 按 operation_type 筛选应只返回匹配类型的日志
    let db = setup_db();
    let conn = db.lock().unwrap();
    insert_log(&conn, "CREATE", "medicine", 1, "创建药材: 人参");
    insert_log(&conn, "UPDATE", "medicine", 1, "更新药材: 人参");
    insert_log(&conn, "DELETE", "medicine", 2, "删除药材: 甘草");
    insert_log(&conn, "CREATE", "patient", 1, "创建患者: 张三");

    // 模拟 list_operation_logs 的 operation_type 筛选
    let sql = String::from(
            "SELECT id, operation_type, target_type, target_id, details FROM operation_logs WHERE 1=1 AND operation_type = ? ORDER BY id DESC",
        );
    let pv: Vec<SqlValue> = vec![SqlValue::Text("CREATE".to_string())];
    let mut stmt = conn.prepare(&sql).unwrap();
    let rows = stmt
        .query_map(params_from_iter(pv.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .unwrap();
    let results: Vec<(i64, String, String, i64, String)> = rows.map(|r| r.unwrap()).collect();
    assert_eq!(results.len(), 2, "应有 2 条 CREATE 日志");
    assert!(results.iter().all(|r| r.1 == "CREATE"));
}

#[test]
fn test_list_operation_logs_filter_by_target_type() {
    // 按 target_type 筛选应只返回匹配目标的日志
    let db = setup_db();
    let conn = db.lock().unwrap();
    insert_log(&conn, "CREATE", "medicine", 1, "创建药材");
    insert_log(&conn, "CREATE", "patient", 1, "创建患者");
    insert_log(&conn, "UPDATE", "patient", 1, "更新患者");

    let sql = "SELECT id, target_type FROM operation_logs WHERE target_type = ? ORDER BY id";
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt
        .query_map(["patient"], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap();
    let results: Vec<(i64, String)> = rows.map(|r| r.unwrap()).collect();
    assert_eq!(results.len(), 2, "应有 2 条 patient 日志");
    assert!(results.iter().all(|r| r.1 == "patient"));
}

// ---------- batch_import N+1 优化验证测试 ----------
// 验证批量预查 IN + HashMap 模式正确识别已存在药材

#[test]
fn test_batch_import_pre_query_hashmap_pattern() {
    // 模拟 batch_import 的批量预查逻辑：IN 查询 + HashMap 查找
    let db = setup_db();
    let conn = db.lock().unwrap();
    // 预置 2 味已存在药材
    let id1 = insert_test_medicine(&conn, "已存在药材A");
    let id2 = insert_test_medicine(&conn, "已存在药材B");

    // 模拟导入记录：3 条（2 条已存在 + 1 条新建）
    let names: Vec<String> = vec![
        "已存在药材A".to_string(),
        "已存在药材B".to_string(),
        "新药材C".to_string(),
    ];

    // 批量预查：IN + HashMap（与 batch_import_medicines 逻辑一致）
    let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
    let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
    let mut existing_map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(name_params.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap();
        for r in rows {
            let (id, name) = r.unwrap();
            existing_map.insert(name, id);
        }
    }

    // 验证：已存在的 2 味应被识别，新药材不在 HashMap 中
    assert_eq!(existing_map.get("已存在药材A"), Some(&id1));
    assert_eq!(existing_map.get("已存在药材B"), Some(&id2));
    assert!(!existing_map.contains_key("新药材C"));

    // 模拟新建后更新 HashMap（处理同批次重复名称）
    let new_id = id2 + 1; // 模拟 last_insert_rowid
    existing_map.insert("新药材C".to_string(), new_id);
    assert_eq!(existing_map.get("新药材C"), Some(&new_id));
}

#[test]
fn test_batch_import_duplicate_name_in_same_batch_uses_update() {
    // 同批次内重复名称：第一条 INSERT 后更新 HashMap，第二条应走 UPDATE
    let db = setup_db();
    let conn = db.lock().unwrap();

    // 模拟两条同名记录导入
    let names = ["重复药材".to_string(), "重复药材".to_string()];
    let placeholders = names.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT id, name FROM medicines WHERE name IN ({placeholders})");
    let name_params: Vec<SqlValue> = names.iter().map(|n| SqlValue::Text(n.clone())).collect();
    let mut existing_map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(params_from_iter(name_params.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap();
        for r in rows {
            let (id, name) = r.unwrap();
            existing_map.insert(name, id);
        }
    }

    // 第一条：existing_map 为空 → 模拟 INSERT + 更新 HashMap
    assert!(!existing_map.contains_key("重复药材"), "首条应判定为新建");
    let new_id = insert_test_medicine(&conn, "重复药材");
    existing_map.insert("重复药材".to_string(), new_id);

    // 第二条：existing_map 已有 → 应走 UPDATE 路径
    assert_eq!(
        existing_map.get("重复药材"),
        Some(&new_id),
        "第二条应判定为更新"
    );
}

// 避免未使用警告
#[test]
fn test_sanitize_csv_formula() {
    // 公式注入字符需前置单引号
    assert_eq!(sanitize_csv_formula("=SUM(A1)"), "'=SUM(A1)");
    assert_eq!(sanitize_csv_formula("+1+1"), "'+1+1");
    assert_eq!(sanitize_csv_formula("@cmd"), "'@cmd");
    assert_eq!(sanitize_csv_formula("\tx"), "'\tx");
    // 负数不误伤
    assert_eq!(sanitize_csv_formula("-3"), "-3");
    assert_eq!(sanitize_csv_formula("-3.5"), "-3.5");
    // 非数字开头的 '-' 仍视为危险
    assert_eq!(sanitize_csv_formula("-cmd"), "'-cmd");
    // 普通文本不动
    assert_eq!(sanitize_csv_formula("甘草"), "甘草");
    assert_eq!(sanitize_csv_formula("3-9g"), "3-9g");
}

#[test]
fn test_validate_ymd() {
    assert!(validate_ymd("2026-09-22", "效期").is_ok());
    // 斜杠格式会被 date()/字符串排序错误处理，必须拒绝
    assert!(validate_ymd("2026/9/1", "效期").is_err());
    assert!(validate_ymd("20260901", "效期").is_err());
    assert!(validate_ymd("不是日期", "效期").is_err());
    // 非法日历日（2 月 30 日）应拒绝
    assert!(validate_ymd("2026-02-30", "效期").is_err());
}

fn _ensure_arc_used() {
    let _ = Arc::new(1);
}

// ---------- 009 关联表精确回扣测试 ----------
// 验证跨批次扣减的处方，删除时按 prescription_item_batches 精确回扣到各批次

#[test]
fn test_cross_batch_prescription_delete_restores_each_batch() {
    // 场景：药材有 B1(30,效期近) 和 B2(50,效期远)，处方扣 40（B1全扣30 + B2扣10）
    // 删除处方后，B1 应回到 30，B2 应回到 50（精确回扣，不是整量回扣到首批次）
    // 通过调用真实 helper restore_new_data_stock 验证，而非复制粘贴 SQL
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "跨批回扣测试");
    let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 1000);
    let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-06-01"), 50.0, 1200);

    // 模拟 create_prescription：FEFO 扣减 40
    let tx = conn.unchecked_transaction().unwrap();
    let batches = select_batches_fefo(&tx, mid, 40.0).expect("FEFO 应成功");
    assert_eq!(batches.len(), 2, "应跨 2 批次");
    // 写处方 + 明细
    tx.execute(
            "INSERT INTO prescriptions (patient_name, total_amount_cents, created_by) VALUES ('测试', 44000, '医生')",
            [],
        )
        .unwrap();
    let pid = tx.last_insert_rowid();
    tx.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id) VALUES (?1,?2,'跨批回扣测试',40,'g',1100,44000,?3)",
            params![pid, mid, batches[0].batch_id],
        )
        .unwrap();
    let item_id = tx.last_insert_rowid();
    // 扣库存 + 写关联表
    for b in &batches {
        tx.execute(
            "UPDATE inventory SET quantity=?1 WHERE id=?2",
            params![b.batch_qty - b.deduct, b.batch_id],
        )
        .unwrap();
        tx.execute(
                "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents) VALUES (?1,?2,?3,?4)",
                params![item_id, b.batch_id, b.deduct, b.price_cents],
            )
            .unwrap();
    }
    tx.commit().unwrap();

    // 验证扣减后：B1=0, B2=40
    let b1_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b1],
            |r| r.get(0),
        )
        .unwrap();
    let b2_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b2],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(b1_qty, 0.0, "B1 扣减后应为 0");
    assert_eq!(b2_qty, 40.0, "B2 扣减后应为 40");

    // 调用真实 helper：fetch_prescription_items + fetch_batch_deductions + restore_new_data_stock
    let tx = conn.unchecked_transaction().unwrap();
    let items = fetch_prescription_items(&tx, pid).expect("查询处方明细应成功");
    assert_eq!(items.len(), 1, "应有 1 条明细");
    for (medicine_id, medicine_name, _total_qty) in &items {
        let pib_rows = fetch_batch_deductions(&tx, pid, *medicine_id).expect("查询批次扣减应成功");
        assert_eq!(pib_rows.len(), 2, "关联表应有 2 条扣减明细");
        restore_new_data_stock(&tx, *medicine_id, medicine_name, &pib_rows)
            .expect("新数据精确回扣应成功");
    }
    tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
    tx.execute(
        "DELETE FROM prescription_items WHERE prescription_id=?1",
        params![pid],
    )
    .unwrap();
    tx.execute("DELETE FROM prescriptions WHERE id=?1", params![pid])
        .unwrap();
    tx.commit().unwrap();

    // 验证回扣后：B1=30, B2=50（精确回扣到原批次，不是整量回扣到 B1）
    let b1_after: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b1],
            |r| r.get(0),
        )
        .unwrap();
    let b2_after: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b2],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(b1_after, 30.0, "B1 精确回扣后应恢复为 30");
    assert_eq!(b2_after, 50.0, "B2 精确回扣后应恢复为 50");
    // 新数据回扣应写入 2 条退库历史（每个批次一条）
    let hist_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hist_count, 2, "应写入 2 条新数据退库历史（每批次一条）");
}

#[test]
fn test_delete_prescription_duplicate_medicine_restores_once() {
    // 回归：同一药材在同一处方出现多行时，删除处方只应回扣一次。
    // 批次扣减明细按 (处方, 药材) 聚合，若逐明细行循环调用会重复回扣导致库存虚增。
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "同药多行回扣测试");
    let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 1000);
    let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-06-01"), 50.0, 1200);

    // 模拟 create_prescription：两条明细同一药材（20 + 10），FEFO 全扣在 B1
    let tx = conn.unchecked_transaction().unwrap();
    tx.execute(
            "INSERT INTO prescriptions (patient_name, total_amount_cents, created_by) VALUES ('多行测试', 33000, '医生')",
            [],
        )
        .unwrap();
    let pid = tx.last_insert_rowid();
    let mut pib_data: Vec<(i64, f64)> = Vec::new();
    for qty in [20.0, 10.0] {
        tx.execute(
                "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id) VALUES (?1,?2,'同药多行回扣测试',?3,'g',1100,?4,NULL)",
                params![pid, mid, qty, cents_mul(qty, 1100)],
            )
            .unwrap();
        let item_id = tx.last_insert_rowid();
        let batches = select_batches_fefo(&tx, mid, qty).expect("FEFO 应成功");
        for b in &batches {
            tx.execute(
                "UPDATE inventory SET quantity=?1 WHERE id=?2",
                params![b.batch_qty - b.deduct, b.batch_id],
            )
            .unwrap();
            tx.execute(
                    "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents) VALUES (?1,?2,?3,?4)",
                    params![item_id, b.batch_id, b.deduct, b.price_cents],
                )
                .unwrap();
            pib_data.push((b.batch_id, b.deduct));
        }
    }
    tx.commit().unwrap();

    // 扣减后：B1 = 0（30 全扣），B2 = 50
    let b1_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(b1_qty, 0.0, "B1 应被两条明细合计扣完");

    // 删除处方：走与命令一致的回扣 helper
    let tx = conn.unchecked_transaction().unwrap();
    restore_prescription_stock(&tx, pid).expect("回扣应成功");
    tx.execute(
            "DELETE FROM prescription_item_batches WHERE prescription_item_id IN (SELECT id FROM prescription_items WHERE prescription_id=?1)",
            params![pid],
        )
        .unwrap();
    tx.execute(
        "DELETE FROM prescription_items WHERE prescription_id=?1",
        params![pid],
    )
    .unwrap();
    tx.commit().unwrap();

    // 修复前：两条明细各回扣一次合计 30 → B1 变 60（库存虚增）
    // 修复后：按药材去重只回扣一次 30 → B1 恢复 30
    let b1_after: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b1],
            |r| r.get(0),
        )
        .unwrap();
    let b2_after: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b2],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(b1_after, 30.0, "B1 应回扣 30（去重后只回扣一次）");
    assert_eq!(b2_after, 50.0, "B2 不应被误回扣");
    // 退库历史每条批次明细一条（共 2 条），而非每明细行 × 每明细行（4 条）
    let hist_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        hist_count,
        pib_data.len() as i64,
        "退库历史应与批次扣减明细一一对应"
    );
}

#[test]
fn test_restore_new_data_stock_falls_back_when_batch_deleted() {
    // 边界场景：处方记录的扣减批次已被单独删除，restore_new_data_stock 应回退到
    // "初始库存"或第一个批次，而非报错或丢失回扣量。
    // 通过调用真实 helper 验证 fallback 分支（batch_exists=false → find_fallback_batch_id）。
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "回退回扣测试");
    // 一个"初始库存"批次（80）作为 fallback 目标，一个 B1（30）作为原扣减批次
    let fallback_id = insert_test_batch(&conn, mid, "初始库存", None, 80.0, 500);
    let original_batch = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 1000);

    // 写处方 + 明细 + 关联表（指向 B1）
    conn.execute(
            "INSERT INTO prescriptions (patient_name, total_amount_cents, created_by) VALUES ('回退测试', 30000, '医生')",
            [],
        )
        .unwrap();
    let pid = conn.last_insert_rowid();
    conn.execute(
            "INSERT INTO prescription_items (prescription_id, medicine_id, medicine_name, quantity, unit, price_cents, amount_cents, batch_id) VALUES (?1,?2,'回退回扣测试',30,'g',1000,30000,?3)",
            params![pid, mid, original_batch],
        )
        .unwrap();
    let item_id = conn.last_insert_rowid();
    conn.execute(
            "INSERT INTO prescription_item_batches (prescription_item_id, batch_id, quantity, price_cents) VALUES (?1,?2,30,1000)",
            params![item_id, original_batch],
        )
        .unwrap();

    // 模拟原批次 B1 已被单独删除（如批次清理）
    // 注意：pib.batch_id 有 FK 约束（ON DELETE NO ACTION），正常无法删除被引用的批次。
    // 此处关闭 FK 模拟"FK 关闭时产生的 legacy 不一致状态"，验证 restore_new_data_stock
    // 能优雅处理而非报错或丢失回扣量。
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute("DELETE FROM inventory WHERE id=?1", params![original_batch])
        .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();

    // 调用 restore_new_data_stock：应检测到 B1 不存在，回退到"初始库存"
    let tx = conn.unchecked_transaction().unwrap();
    let pib_rows = fetch_batch_deductions(&tx, pid, mid).expect("查询批次扣减应成功");
    assert_eq!(pib_rows.len(), 1, "关联表应有 1 条扣减明细");
    restore_new_data_stock(&tx, mid, "回退回扣测试", &pib_rows).expect("原批次已删时应回退成功");
    tx.commit().unwrap();

    // 回扣量 30 应加到 fallback 批次（初始库存 80 → 110）
    let fallback_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![fallback_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fallback_qty, 110.0, "回扣量应回退到初始库存批次");
    // 退库历史应记录原批次 id（保持可追溯），即使实际回扣到 fallback
    let hist: Option<i64> = conn
        .query_row(
            "SELECT batch_id FROM inventory_history WHERE medicine_id=?1 AND notes='删除处方回扣'",
            params![mid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hist, Some(original_batch), "历史应记录原扣减批次 id");
}

// ---------- 批次 + 效期 + FEFO 出库测试 ----------
// 008 迁移后的核心新逻辑：一药多批、近效期优先、跨批次扣减

#[test]
fn test_fefo_selects_nearest_expiry_first() {
    // 三批次效期不同，select_batches_fefo 应按近效期优先顺序返回
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "FEFO顺序测试");
    insert_test_batch(&conn, mid, "B1", Some("2026-12-01"), 50.0, 1000);
    insert_test_batch(&conn, mid, "B2", Some("2026-08-01"), 30.0, 1200);
    insert_test_batch(&conn, mid, "B3", Some("2027-01-01"), 40.0, 1100);

    // 需要扣减 60，应先扣 B2（近效期 30）全部 30，再扣 B1 30
    let tx = conn.unchecked_transaction().unwrap();
    let batches = select_batches_fefo(&tx, mid, 60.0).expect("FEFO 应成功");
    tx.commit().unwrap();

    assert_eq!(batches.len(), 2, "应跨 2 个批次扣减");
    // 第一扣减项应为 B2（效期最近）
    assert_eq!(batches[0].batch_no, "B2", "近效期批次应优先");
    assert_eq!(batches[0].deduct, 30.0, "B2 应全部扣减");
    // 第二扣减项应为 B1
    assert_eq!(batches[1].batch_no, "B1");
    assert_eq!(batches[1].deduct, 30.0, "B1 应扣减剩余 30");
}

#[test]
fn test_fefo_null_expiry_goes_last() {
    // 无效期的批次应排在最后出库
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "无效期排后测试");
    insert_test_batch(&conn, mid, "无期", None, 100.0, 500);
    insert_test_batch(&conn, mid, "有期", Some("2026-09-01"), 20.0, 800);

    // 需要扣减 30，应优先扣"有期"批次 20，再扣"无期"批次 10
    let tx = conn.unchecked_transaction().unwrap();
    let batches = select_batches_fefo(&tx, mid, 30.0).expect("FEFO 应成功");
    tx.commit().unwrap();

    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].batch_no, "有期", "有效期批次应优先于无效期");
    assert_eq!(batches[0].deduct, 20.0);
    assert_eq!(batches[1].batch_no, "无期", "无效期批次应最后扣减");
    assert_eq!(batches[1].deduct, 10.0);
}

#[test]
fn test_fefo_insufficient_stock_returns_error() {
    // 总库存不足时 select_batches_fefo 应返回错误
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "FEFO不足测试");
    insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 1000);
    insert_test_batch(&conn, mid, "B2", Some("2027-01-01"), 20.0, 1100);

    let tx = conn.unchecked_transaction().unwrap();
    let result = select_batches_fefo(&tx, mid, 100.0);
    drop(tx); // 不 commit 即回滚
    assert!(result.is_err(), "总库存 50 < 需求 100 应返回错误");
}

#[test]
fn test_batch_inbound_merges_same_batch() {
    // 模拟 update_stock 入库逻辑：同批次已存在应合并数量
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "同批合并测试");
    // 已存在批次 BATCH-A，库存 50
    insert_test_batch(&conn, mid, "BATCH-A", Some("2027-06-01"), 50.0, 1000);

    // 模拟 update_stock 的入库合并路径（同 medicine_id + batch_no）
    let tx = conn.unchecked_transaction().unwrap();
    let change = 30.0_f64;
    let existing: Option<(i64, f64)> = tx
        .query_row(
            "SELECT id, quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
            params![mid, "BATCH-A"],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .unwrap();
    let (inv_id, old_qty) = existing.expect("应找到同批次");
    tx.execute(
        "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
        params![old_qty + change, inv_id],
    )
    .unwrap();
    tx.commit().unwrap();

    // 该批次库存应为 80
    let qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
            params![mid, "BATCH-A"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(qty, 80.0, "同批次入库应合并累加");
    // inventory 表对该药材应只有 1 行
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory WHERE medicine_id=?1",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cnt, 1, "同批次合并后应仅 1 行");
}

#[test]
fn test_batch_inbound_new_batch_creates_new_row() {
    // 模拟 update_stock 入库逻辑：新批次应新建 inventory 行
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "新批新建测试");
    insert_test_batch(&conn, mid, "BATCH-A", Some("2027-06-01"), 50.0, 1000);

    // 入库新批次 BATCH-B 30
    let tx = conn.unchecked_transaction().unwrap();
    let existing: Option<(i64, f64)> = tx
        .query_row(
            "SELECT id, quantity FROM inventory WHERE medicine_id=?1 AND batch_no=?2",
            params![mid, "BATCH-B"],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .unwrap();
    assert!(existing.is_none(), "BATCH-B 应不存在");
    tx.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,?2,?3,?4,'g',?5,0)",
            params![mid, "BATCH-B", "2028-01-01", 30.0, 1000],
        )
        .unwrap();
    tx.commit().unwrap();

    // 总库存应为 80（50 + 30）
    assert_eq!(get_quantity(&conn, mid), 80.0);
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory WHERE medicine_id=?1",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cnt, 2, "新批次入库后应有 2 行");
}

#[test]
fn test_cross_batch_deduction_applies_correctly() {
    // 模拟 update_stock 出库：select_batches_fefo 返回后逐批次扣减
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "跨批扣减测试");
    let b1 = insert_test_batch(&conn, mid, "B1", Some("2026-09-01"), 30.0, 1000);
    let b2 = insert_test_batch(&conn, mid, "B2", Some("2027-01-01"), 50.0, 1200);

    // 出库 40：应扣 B1 全部 30 + B2 10
    let tx = conn.unchecked_transaction().unwrap();
    let batches = select_batches_fefo(&tx, mid, 40.0).expect("FEFO 应成功");
    for b in &batches {
        tx.execute(
            "UPDATE inventory SET quantity=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![b.batch_qty - b.deduct, b.batch_id],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    let b1_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b1],
            |row| row.get(0),
        )
        .unwrap();
    let b2_qty: f64 = conn
        .query_row(
            "SELECT quantity FROM inventory WHERE id=?1",
            params![b2],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(b1_qty, 0.0, "B1 应被扣完");
    assert_eq!(b2_qty, 40.0, "B2 应剩 40");
    assert_eq!(get_quantity(&conn, mid), 40.0);
}

#[test]
fn test_list_expiring_batches_query() {
    // 验证 list_expiring_batches 的 SQL 筛选逻辑：
    // 仅返回有效期、quantity>0 且在 N 天内到期的批次，按效期升序
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "效期预警测试");
    // 近效期（30天内）— 应命中
    insert_test_batch(&conn, mid, "近效期", Some("2026-08-15"), 20.0, 1000);
    // 远效期（>30天）— 不应命中
    insert_test_batch(&conn, mid, "远效期", Some("2027-12-31"), 50.0, 1000);
    // 已过期 — 应命中（date <= now+N 包含过去日期）
    insert_test_batch(&conn, mid, "已过期", Some("2025-01-01"), 10.0, 1000);
    // 无效期 — 不应命中
    insert_test_batch(&conn, mid, "无期", None, 100.0, 1000);
    // 效期在窗口内但库存为 0 — 不应命中
    insert_test_batch(&conn, mid, "零库存", Some("2026-08-10"), 0.0, 1000);

    // 模拟 list_expiring_batches 的查询（30 天窗口）
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.batch_no, i.expiry_date, i.quantity
                 FROM inventory i
                 JOIN medicines m ON i.medicine_id = m.id
                 WHERE i.expiry_date IS NOT NULL
                   AND i.expiry_date != ''
                   AND date(i.expiry_date) <= date('now', ?1)
                   AND i.quantity > 0
                 ORDER BY i.expiry_date ASC",
        )
        .unwrap();
    let rows = stmt
        .query_map(params!["+30 days"], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, f64>(3)?,
            ))
        })
        .unwrap();
    let results: Vec<(i64, String, String, f64)> = rows.map(|r| r.unwrap()).collect();

    // 应返回 2 条：已过期 + 近效期
    assert_eq!(results.len(), 2, "应命中近效期和已过期 2 条");
    // 按效期升序：已过期 < 近效期
    assert_eq!(results[0].1, "已过期", "效期最早应排第一");
    assert_eq!(results[1].1, "近效期");
}

#[test]
fn test_dashboard_low_stock_aggregates_across_batches() {
    // 验证 get_dashboard_data 的低库存聚合：按 medicine_id SUM(quantity) 后比较 min_stock
    // 注意：种子迁移 001/007 会插入约 400 味药材库存，本测试只验证聚合 SQL 语义
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "多批低库存测试");
    // 两批次合计 80，min_stock 均为 100 → 聚合 MIN=100，80<=100 判为低库存
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,'B1','2026-12-01',30,'g',1000,100)",
            params![mid],
        )
        .unwrap();
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,'B2','2027-06-01',50,'g',1000,100)",
            params![mid],
        )
        .unwrap();

    // 模拟 get_dashboard_data 的低库存聚合 SQL，仅对测试药材统计
    let is_low: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (
                    SELECT medicine_id, SUM(quantity) as total_qty, MIN(min_stock) as min_threshold
                    FROM inventory
                    WHERE medicine_id = ?1
                    GROUP BY medicine_id
                    HAVING total_qty <= min_threshold
                )",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(is_low, 1, "合计 80 <= min_stock 100 应判为低库存");

    // 验证非低库存场景：插入库存充足的药材（合计 500 > min_stock 100）
    let mid2 = insert_test_medicine(&conn, "充足药材");
    conn.execute(
            "INSERT INTO inventory (medicine_id, batch_no, expiry_date, quantity, unit, price_cents, min_stock) VALUES (?1,'B1','2027-06-01',500,'g',1000,100)",
            params![mid2],
        )
        .unwrap();
    let is_low2: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (
                    SELECT medicine_id, SUM(quantity) as total_qty, MIN(min_stock) as min_threshold
                    FROM inventory
                    WHERE medicine_id = ?1
                    GROUP BY medicine_id
                    HAVING total_qty <= min_threshold
                )",
            params![mid2],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(is_low2, 0, "合计 500 > 100 不应判为低库存");
}

#[test]
fn test_stock_value_and_stats_aggregate_in_cents() {
    // 库存总值：克数 × 单价分，聚合后 CAST 回整数分
    let db = setup_db();
    let conn = db.lock().unwrap();
    let mid = insert_test_medicine(&conn, "库存总值整数分测试");
    insert_test_batch(&conn, mid, "B1", Some("2026-12-01"), 30.0, 1000);
    insert_test_batch(&conn, mid, "B2", Some("2027-06-01"), 50.0, 1500);

    let value: Cents = conn
        .query_row(
            "SELECT CAST(ROUND(COALESCE(SUM(quantity*price_cents),0)) AS INTEGER) FROM inventory WHERE medicine_id=?1",
            params![mid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, 105_000, "30g×10元 + 50g×15元 = 1050 元 = 105000 分");

    // 统计汇总：处方金额直接按整数分求和，保留分位精度
    conn.execute(
        "INSERT INTO prescriptions (patient_name, total_amount_cents, created_by) VALUES ('统计甲', 1234, '医生')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO prescriptions (patient_name, total_amount_cents, created_by) VALUES ('统计乙', 876, '医生')",
        [],
    )
    .unwrap();
    let total: Cents = conn
        .query_row(
            "SELECT COALESCE(SUM(total_amount_cents),0) FROM prescriptions WHERE patient_name IN ('统计甲','统计乙')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(total, 2110, "1234 + 876 = 2110 分，不丢分位");
}

// ==================== v1.13.0 时间口径回归测试 ====================

#[test]
fn test_normalize_local_datetime() {
    // 日期串补全为本地时间；非法格式必须在入口拒绝，否则会破坏字符串排序与日期筛选
    assert_eq!(
        normalize_local_datetime("2026-10-27").unwrap(),
        "2026-10-27 00:00:00"
    );
    assert_eq!(
        normalize_local_datetime(" 2026-10-27 20:05:09 ").unwrap(),
        "2026-10-27 20:05:09"
    );
    assert!(normalize_local_datetime("2026/10/27").is_err());
    assert!(normalize_local_datetime("2026-13-01").is_err());
    assert!(normalize_local_datetime("").is_err());
}

/// 回归测试：处方 created_at 存本地墙上时间，统计/日结不得再叠加时区换算。
///
/// 历史 bug：写入本地时间、查询时又用 `date(created_at, 'localtime')` 转一次，
/// 中国时区（+8h）下本地 16:00 之后开的处方会被算到次日，日结/营业额/日期筛选全错。
/// 本测试固定 20:00 的本地时间串：若再次引入 'localtime'/'utc' 换算会立即失败。
#[test]
fn test_business_date_is_local_wall_clock() {
    let db = setup_db();
    let mid;
    {
        let conn = db.lock().unwrap();
        mid = insert_test_medicine(&conn, "时区测试药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 1000, 5)",
                params![mid],
            )
            .unwrap();
    }
    let pid;
    {
        let conn = db.lock().unwrap();
        let input = CreatePrescriptionInput {
            prescription: Prescription {
                id: None,
                patient_id: None,
                patient_name: "时区测试患者".to_string(),
                patient_age: None,
                patient_gender: "女".to_string(),
                diagnosis: "测试".to_string(),
                dosage_count: 1,
                usage_method: String::new(),
                follow_up_days: None,
                total_amount_cents: 0,
                created_by: "测试医生".to_string(),
                created_at: Some("2026-10-27 20:00:00".to_string()),
            },
            items: vec![PrescriptionItem {
                id: None,
                prescription_id: None,
                medicine_id: mid,
                medicine_name: "时区测试药材".to_string(),
                quantity: 5.0,
                unit: "g".to_string(),
                price_cents: 1000,
                amount_cents: 5000,
                batch_id: None,
            }],
        };
        pid = create_prescription_impl(&conn, input).unwrap();
    }

    let conn = db.lock().unwrap();
    // 1) 存储原样保留，不做任何时区换算
    let (stored, stored_date): (String, String) = conn
        .query_row(
            "SELECT created_at, date(created_at) FROM prescriptions WHERE id=?1",
            params![pid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, "2026-10-27 20:00:00");
    assert_eq!(
        stored_date, "2026-10-27",
        "业务日期必须是本地日历日，不能被时区换算推后一天"
    );

    // 2) 当日日结应把该处方算作「待收」
    let settlement = get_daily_settlement_impl(&conn, "2026-10-27".to_string()).unwrap();
    assert_eq!(settlement.pending_count, 1, "当日待收处方数应为 1");
    assert_eq!(settlement.pending_total_cents, 5000);

    // 3) 次日不应再出现（旧实现会把它算到 10-28）
    let next_day = get_daily_settlement_impl(&conn, "2026-10-28".to_string()).unwrap();
    assert_eq!(next_day.pending_count, 0, "次日不应包含前一晚的处方");
}

/// 回归测试（P1）：收款金额校验与 paid_at 语义。
///
/// - 0 元收款必须拒绝：否则「待收」判定（NOT EXISTS payments）会把处方误判为已结清；
/// - 超过应收金额必须拒绝：抹零只允许向下；
/// - 重复收款视为修改金额，paid_at 保留首次收款时间（否则修改金额会把收入挪到别的日结日）。
#[test]
fn test_record_payment_validation_and_paid_at_preserved() {
    let db = setup_db();
    let mid;
    {
        let conn = db.lock().unwrap();
        mid = insert_test_medicine(&conn, "收款校验药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 1000, 5)",
                params![mid],
            )
            .unwrap();
    }
    let pid;
    {
        let conn = db.lock().unwrap();
        let input = CreatePrescriptionInput {
            prescription: Prescription {
                id: None,
                patient_id: None,
                patient_name: "收款校验患者".to_string(),
                patient_age: None,
                patient_gender: "男".to_string(),
                diagnosis: "测试".to_string(),
                dosage_count: 1,
                usage_method: String::new(),
                follow_up_days: None,
                total_amount_cents: 0,
                created_by: "测试医生".to_string(),
                created_at: Some("2026-10-27 09:00:00".to_string()),
            },
            items: vec![PrescriptionItem {
                id: None,
                prescription_id: None,
                medicine_id: mid,
                medicine_name: "收款校验药材".to_string(),
                quantity: 5.0,
                unit: "g".to_string(),
                price_cents: 1000,
                amount_cents: 5000,
                batch_id: None,
            }],
        };
        pid = create_prescription_impl(&conn, input).unwrap();
    }

    let conn = db.lock().unwrap();
    // 应收 50：0 元 / 超额必须拒绝，应收或抹零允许
    assert!(
        record_payment_impl(&conn, pid, 0, "cash".to_string(), None, None).is_err(),
        "0 元收款必须被拒绝"
    );
    assert!(
        record_payment_impl(&conn, pid, 5002, "cash".to_string(), None, None).is_err(),
        "超过应收金额必须被拒绝"
    );
    assert!(record_payment_impl(&conn, pid, 5000, "cash".to_string(), None, None).is_ok());

    // 人为改旧的 paid_at，再修改金额：paid_at 应保持不变
    conn.execute(
        "UPDATE payments SET paid_at='2026-01-01 00:00:00' WHERE prescription_id=?1",
        params![pid],
    )
    .unwrap();
    let id2 = record_payment_impl(&conn, pid, 4500, "wechat".to_string(), None, None).unwrap();
    let (paid_at, amount, method, count): (String, Cents, String, i64) = conn
            .query_row(
                "SELECT paid_at, amount_cents, method, (SELECT COUNT(*) FROM payments WHERE prescription_id=?1) FROM payments WHERE id=?2",
                params![pid, id2],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
    assert_eq!(paid_at, "2026-01-01 00:00:00", "修改收款不应刷新 paid_at");
    assert_eq!(amount, 4500);
    assert_eq!(method, "wechat");
    assert_eq!(count, 1, "一个处方只应有一条收款记录");
}

// ---------- 备份还原：强制清单校验 + 加密备份解密（v1.14.0） ----------

/// 还原测试的独立临时目录（含进程/纳秒后缀，避免并行用例互踩）
fn restore_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "restore_impl_test_{}_{}_{tag}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 用独立连接生成一份带标记表的源库文件，返回其路径
fn write_source_db(dir: &Path, name: &str) -> PathBuf {
    let src = dir.join(name);
    let conn = Connection::open(&src).unwrap();
    conn.execute_batch(
        "CREATE TABLE restore_marker (id INTEGER PRIMARY KEY);
             INSERT INTO restore_marker (id) VALUES (42);",
    )
    .unwrap();
    drop(conn);
    src
}

/// 写清单文件；checksum 为该文件的 SHA256
fn write_manifest(src: &Path, checksum: &str, encrypted: bool) {
    let manifest = serde_json::json!({
        "backup_path": src.to_string_lossy(),
        "checksum": checksum,
        "created_at": "2026-10-30 08:00:00",
        "encrypted": encrypted,
    });
    std::fs::write(
        src.with_extension("json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}

#[test]
fn test_restore_requires_manifest() {
    let dir = restore_test_dir("no_manifest");
    let db_path = dir.join("medicine_system.db");
    let state = DbState::new(&db_path).unwrap();
    state.run_migrations().unwrap();

    // 无清单的备份必须被拒绝（v1.14.0 收紧：旧实现清单缺失时跳过校验直接还原）
    let src = write_source_db(&dir, "backup_no_manifest.db");
    let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
    assert!(err.contains("清单"), "错误信息应提到清单: {err}");
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_restore_rejects_manifest_without_checksum() {
    let dir = restore_test_dir("no_checksum");
    let db_path = dir.join("medicine_system.db");
    let state = DbState::new(&db_path).unwrap();
    state.run_migrations().unwrap();

    let src = write_source_db(&dir, "backup_no_checksum.db");
    let manifest = serde_json::json!({ "checksum": "", "encrypted": false });
    std::fs::write(
        src.with_extension("json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
    assert!(err.contains("校验值"), "缺校验值应被拒绝: {err}");
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_restore_rejects_checksum_mismatch() {
    let dir = restore_test_dir("bad_checksum");
    let db_path = dir.join("medicine_system.db");
    let state = DbState::new(&db_path).unwrap();
    state.run_migrations().unwrap();

    let src = write_source_db(&dir, "backup_bad.db");
    write_manifest(&src, "deadbeef", false);
    let err = restore_backup_impl(&src, &db_path, &state).unwrap_err();
    assert!(err.contains("完整性校验失败"), "校验不匹配应报错: {err}");
    // 当前库必须未被替换：业务表仍可查询
    {
        let conn = state.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM medicines", [], |r| r.get(0))
            .unwrap();
        assert!(count > 0, "校验失败后当前库不应被破坏");
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_restore_plaintext_roundtrip() {
    let dir = restore_test_dir("plain_roundtrip");
    let db_path = dir.join("medicine_system.db");
    let state = DbState::new(&db_path).unwrap();
    state.run_migrations().unwrap();

    let src = write_source_db(&dir, "backup_plain.db");
    let expected = compute_file_sha256(&src.to_path_buf()).unwrap();
    write_manifest(&src, &expected, false);

    restore_backup_impl(&src, &db_path, &state).expect("明文备份还原应成功");

    {
        let conn = state.lock().unwrap();
        let marker: i64 = conn
            .query_row("SELECT id FROM restore_marker", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marker, 42, "还原后应能读到备份中的数据");
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 加密备份还原：先 DPAPI 解密，再按明文 SHA256 校验后替换（仅 Windows）
#[cfg(windows)]
#[test]
fn test_restore_encrypted_roundtrip() {
    let dir = restore_test_dir("encrypted_roundtrip");
    let db_path = dir.join("medicine_system.db");
    let state = DbState::new(&db_path).unwrap();
    state.run_migrations().unwrap();

    // 源库明文 → 加密为备份
    let plain_src = write_source_db(&dir, "plain_src.db");
    let plain = std::fs::read(&plain_src).unwrap();
    let plain_sha = {
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        h.update(&plain);
        h.finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let src = dir.join("backup_encrypted.db");
    std::fs::write(&src, crate::security::dpapi_protect(&plain).unwrap()).unwrap();
    write_manifest(&src, &plain_sha, true);

    restore_backup_impl(&src, &db_path, &state).expect("加密备份还原应成功");

    {
        let conn = state.lock().unwrap();
        let marker: i64 = conn
            .query_row("SELECT id FROM restore_marker", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marker, 42);
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- 收款作废（冲正）与复诊提醒（017 迁移，v1.15.0） ----------

/// 作废收款全流程：作废后回到待收、日结排除且单列作废汇总、重复作废拒绝、
/// 重新收款（冲正）恢复 status='ok' 并保留作废留痕
#[test]
fn test_void_payment_and_recollect_flow() {
    let db = setup_db();
    let mid;
    {
        let conn = db.lock().unwrap();
        mid = insert_test_medicine(&conn, "作废测试药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 100, 'g', 1000, 5)",
                params![mid],
            )
            .unwrap();
    }
    let pid;
    {
        let conn = db.lock().unwrap();
        let input = CreatePrescriptionInput {
            prescription: Prescription {
                id: None,
                patient_id: None,
                patient_name: "作废测试患者".to_string(),
                patient_age: None,
                patient_gender: "女".to_string(),
                diagnosis: "测试".to_string(),
                dosage_count: 1,
                usage_method: String::new(),
                follow_up_days: None,
                total_amount_cents: 0,
                created_by: "测试医生".to_string(),
                created_at: None,
            },
            items: vec![PrescriptionItem {
                id: None,
                prescription_id: None,
                medicine_id: mid,
                medicine_name: "作废测试药材".to_string(),
                quantity: 5.0,
                unit: "g".to_string(),
                price_cents: 1000,
                amount_cents: 5000,
                batch_id: None,
            }],
        };
        pid = create_prescription_impl(&conn, input).unwrap();
        record_payment_impl(&conn, pid, 5000, "cash".to_string(), None, None).unwrap();
    }

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    {
        let conn = db.lock().unwrap();
        // 空原因必须拒绝（作废必须留痕）
        assert!(void_payment_impl(&conn, pid, "   ".to_string(), None).is_err());
        // 正常作废
        void_payment_impl(
            &conn,
            pid,
            "金额录错".to_string(),
            Some("王药师".to_string()),
        )
        .unwrap();

        // 日结：作废不算收入、单列作废汇总、处方回到待收
        let s = get_daily_settlement_impl(&conn, today.clone()).unwrap();
        assert_eq!(s.received_count, 0, "作废后不应计入已收");
        assert_eq!(s.received_total_cents, 0);
        assert_eq!(s.voided_count, 1, "当日作废应单列汇总");
        assert_eq!(s.voided_total_cents, 5000);
        assert_eq!(s.pending_count, 1, "作废后处方应回到待收");
        assert_eq!(s.pending_total_cents, 5000);
        assert_eq!(s.items.len(), 0);

        // 重复作废拒绝；无收款记录的处方作废拒绝
        assert!(void_payment_impl(&conn, pid, "重复".to_string(), None).is_err());
        assert!(void_payment_impl(&conn, 99999, "不存在".to_string(), None).is_err());

        // 数据库留痕核对
        let (status, voided_by, void_reason): (String, String, String) = conn
            .query_row(
                "SELECT status, voided_by, void_reason FROM payments WHERE prescription_id=?1",
                params![pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, "void");
        assert_eq!(voided_by, "王药师");
        assert_eq!(void_reason, "金额录错");
    }

    {
        let conn = db.lock().unwrap();
        // 重新收款（冲正）：status 恢复 ok、作废留痕保留、日结重新计入
        record_payment_impl(&conn, pid, 4500, "wechat".to_string(), None, None).unwrap();
        let (status, voided_at, amount): (String, String, Cents) = conn
            .query_row(
                "SELECT status, voided_at, amount_cents FROM payments WHERE prescription_id=?1",
                params![pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, "ok", "重新收款应恢复为有效收款");
        assert!(!voided_at.is_empty(), "作废留痕应保留（对账事实不可抹除）");
        assert_eq!(amount, 4500);
        let s = get_daily_settlement_impl(&conn, today).unwrap();
        assert_eq!(s.received_count, 1);
        assert_eq!(s.received_total_cents, 4500);
        assert_eq!(s.voided_count, 1, "作废历史仍按作废日单列");
        assert_eq!(s.pending_count, 0);
    }
}

/// 复诊提醒口径：只看每位患者最新一张处方；未到期不提醒；到期/逾期均提醒
#[test]
fn test_fetch_follow_ups_latest_prescription_wins() {
    let db = setup_db();
    let mid;
    {
        let conn = db.lock().unwrap();
        mid = insert_test_medicine(&conn, "复诊测试药材");
        conn.execute(
                "INSERT INTO inventory (medicine_id, quantity, unit, price_cents, min_stock) VALUES (?1, 500, 'g', 1000, 5)",
                params![mid],
            )
            .unwrap();
    }
    let mk = |name: &str, days_ago: i64, follow_up: Option<i64>| CreatePrescriptionInput {
        prescription: Prescription {
            id: None,
            patient_id: None,
            patient_name: name.to_string(),
            patient_age: None,
            patient_gender: "女".to_string(),
            diagnosis: "测试".to_string(),
            dosage_count: 1,
            usage_method: String::new(),
            follow_up_days: follow_up,
            total_amount_cents: 0,
            created_by: "测试医生".to_string(),
            created_at: Some(
                (chrono::Local::now() - chrono::Duration::days(days_ago))
                    .format("%Y-%m-%d 09:00:00")
                    .to_string(),
            ),
        },
        items: vec![PrescriptionItem {
            id: None,
            prescription_id: None,
            medicine_id: mid,
            medicine_name: "复诊测试药材".to_string(),
            quantity: 1.0,
            unit: "g".to_string(),
            price_cents: 1000,
            amount_cents: 1000,
            batch_id: None,
        }],
    };

    {
        let conn = db.lock().unwrap();
        // 甲：8 天前开方设 7 天复诊（已逾期）；随后今天复诊开新方（未设提醒）→ 提醒应被清除
        create_prescription_impl(&conn, mk("甲", 8, Some(7))).unwrap();
        create_prescription_impl(&conn, mk("甲", 0, None)).unwrap();
        // 乙：今天开方设 30 天复诊（未到期）→ 不提醒
        create_prescription_impl(&conn, mk("乙", 0, Some(30))).unwrap();
        // 丙：昨天开方设 1 天复诊（今天应诊，overdue=0）
        create_prescription_impl(&conn, mk("丙", 1, Some(1))).unwrap();
        // 丁：9 天前开方设 7 天复诊（逾期 2 天）
        create_prescription_impl(&conn, mk("丁", 9, Some(7))).unwrap();
    }

    let conn = db.lock().unwrap();
    let list = fetch_follow_ups(&conn).unwrap();
    let names: Vec<&str> = list.iter().map(|f| f.patient_name.as_str()).collect();
    // due_date 升序 = 最紧急（逾期最久）在前
    assert_eq!(
        names,
        vec!["丁", "丙"],
        "应只含应诊/逾期患者，按应诊日期升序（最紧急在前）"
    );
    assert_eq!(list[1].overdue_days, 0, "丙今天应诊");
    assert_eq!(list[0].overdue_days, 2, "丁已逾期 2 天");
    let expected_due = (chrono::Local::now() - chrono::Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(list[0].due_date, expected_due);
}

/// 迁移注册防漏：migrations/ 目录下的 .sql 文件必须全部注册进 MIGRATIONS 数组。
/// 新增迁移忘记在 db.rs 注册会静默不生效（用户库永远升不上来），此测试兜底；
/// 同时校验注册顺序与文件名升序一致（运行时按数组顺序执行）。
#[test]
fn test_all_migration_files_are_registered() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let dir = std::path::Path::new(manifest_dir).join("migrations");
    let entries = std::fs::read_dir(&dir).expect("读取 migrations 目录失败");
    let mut files: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("sql"))
        .map(|e| e.path().file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    files.sort();

    let registered: Vec<String> = crate::db::MIGRATIONS
        .iter()
        .map(|(v, _)| v.to_string())
        .collect();

    assert_eq!(
        files.len(),
        registered.len(),
        "migrations/ 目录文件数与 MIGRATIONS 注册数不一致：目录 {:?} vs 注册 {:?}",
        files,
        registered
    );
    for f in &files {
        assert!(
            registered.contains(f),
            "迁移 {f} 存在于目录但未在 db.rs 的 MIGRATIONS 数组注册"
        );
    }
    assert_eq!(files, registered, "MIGRATIONS 注册顺序必须与文件名升序一致");
}
