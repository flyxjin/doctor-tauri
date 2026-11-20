-- @foreign_keys=off
-- =====================================================================
-- 018_money_to_cents.sql
-- 金额 f64 → 整数分（1 元 = 100 分）
--
-- 范围：6 张表 8 个金额列重建为 INTEGER 分；
--       quantity / min_stock 属于克数与库存阈值，保持 REAL 不变。
-- 写法：SQLite 无法直接修改列类型，按官方 12 步重建表；
--       DROP TABLE 会触发外键级联删除，必须由 run_migrations 在事务外关闭外键。
-- =====================================================================

-- ==================== 1. inventory：price → price_cents ====================
CREATE TABLE inventory_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    medicine_id INTEGER NOT NULL,
    batch_no TEXT NOT NULL DEFAULT '',
    production_date TEXT,
    expiry_date TEXT,
    quantity REAL NOT NULL DEFAULT 0,
    unit TEXT NOT NULL DEFAULT 'g',
    price_cents INTEGER NOT NULL DEFAULT 0,
    min_stock REAL NOT NULL DEFAULT 0,
    notes TEXT DEFAULT '',
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (medicine_id) REFERENCES medicines(id) ON DELETE CASCADE
);
INSERT INTO inventory_new (id, medicine_id, batch_no, production_date, expiry_date,
                           quantity, unit, price_cents, min_stock, notes, created_at, updated_at)
SELECT id, medicine_id, batch_no, production_date, expiry_date,
       quantity, unit, CAST(ROUND(price * 100) AS INTEGER), min_stock, notes, created_at, updated_at
FROM inventory;
DROP TABLE inventory;
ALTER TABLE inventory_new RENAME TO inventory;
CREATE INDEX IF NOT EXISTS idx_inventory_medicine_id ON inventory (medicine_id);
CREATE INDEX IF NOT EXISTS idx_inventory_expiry_date ON inventory (expiry_date);
CREATE INDEX IF NOT EXISTS idx_inventory_batch_no ON inventory (batch_no);
CREATE UNIQUE INDEX IF NOT EXISTS idx_inventory_medicine_batch ON inventory (medicine_id, batch_no);

-- ==================== 2. prescriptions：total_amount → total_amount_cents ====================
CREATE TABLE prescriptions_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    patient_name TEXT DEFAULT '',
    patient_age INTEGER,
    patient_gender TEXT DEFAULT '',
    diagnosis TEXT DEFAULT '',
    total_amount_cents INTEGER DEFAULT 0,
    created_by TEXT DEFAULT '',
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    patient_id INTEGER REFERENCES patients(id),
    dosage_count INTEGER NOT NULL DEFAULT 1,
    usage_method TEXT DEFAULT '',
    follow_up_days INTEGER DEFAULT NULL
);
INSERT INTO prescriptions_new (id, patient_name, patient_age, patient_gender, diagnosis,
                               total_amount_cents, created_by, created_at, patient_id,
                               dosage_count, usage_method, follow_up_days)
SELECT id, patient_name, patient_age, patient_gender, diagnosis,
       CAST(ROUND(total_amount * 100) AS INTEGER), created_by, created_at, patient_id,
       dosage_count, usage_method, follow_up_days
FROM prescriptions;
DROP TABLE prescriptions;
ALTER TABLE prescriptions_new RENAME TO prescriptions;
CREATE INDEX IF NOT EXISTS idx_prescriptions_created_at ON prescriptions (created_at);
CREATE INDEX IF NOT EXISTS idx_prescriptions_patient_name ON prescriptions (patient_name);

-- ==================== 3. prescription_items：price/amount → *_cents ====================
CREATE TABLE prescription_items_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    prescription_id INTEGER NOT NULL,
    medicine_id INTEGER NOT NULL,
    medicine_name TEXT NOT NULL,
    quantity REAL NOT NULL DEFAULT 0,
    unit TEXT NOT NULL DEFAULT 'g',
    price_cents INTEGER NOT NULL DEFAULT 0,
    amount_cents INTEGER NOT NULL DEFAULT 0,
    batch_id INTEGER,
    FOREIGN KEY (prescription_id) REFERENCES prescriptions(id) ON DELETE CASCADE,
    FOREIGN KEY (medicine_id) REFERENCES medicines(id)
);
INSERT INTO prescription_items_new (id, prescription_id, medicine_id, medicine_name,
                                    quantity, unit, price_cents, amount_cents, batch_id)
SELECT id, prescription_id, medicine_id, medicine_name,
       quantity, unit, CAST(ROUND(price * 100) AS INTEGER), CAST(ROUND(amount * 100) AS INTEGER), batch_id
FROM prescription_items;
DROP TABLE prescription_items;
ALTER TABLE prescription_items_new RENAME TO prescription_items;
CREATE INDEX IF NOT EXISTS idx_prescription_items_prescription_id ON prescription_items (prescription_id);
CREATE INDEX IF NOT EXISTS idx_prescription_items_medicine_id ON prescription_items (medicine_id);

-- ==================== 4. inventory_history：price/total_amount → *_cents（保留 NULL） ====================
CREATE TABLE inventory_history_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    medicine_id INTEGER NOT NULL,
    medicine_name TEXT NOT NULL,
    type TEXT NOT NULL,
    quantity REAL NOT NULL DEFAULT 0,
    price_cents INTEGER,
    total_amount_cents INTEGER,
    operator TEXT DEFAULT '',
    notes TEXT DEFAULT '',
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    batch_id INTEGER,
    FOREIGN KEY (medicine_id) REFERENCES medicines(id)
);
INSERT INTO inventory_history_new (id, medicine_id, medicine_name, type, quantity,
                                   price_cents, total_amount_cents, operator, notes, created_at, batch_id)
SELECT id, medicine_id, medicine_name, type, quantity,
       CAST(ROUND(price * 100) AS INTEGER), CAST(ROUND(total_amount * 100) AS INTEGER),
       operator, notes, created_at, batch_id
FROM inventory_history;
DROP TABLE inventory_history;
ALTER TABLE inventory_history_new RENAME TO inventory_history;
CREATE INDEX IF NOT EXISTS idx_inventory_history_medicine_id ON inventory_history (medicine_id);
CREATE INDEX IF NOT EXISTS idx_inventory_history_created_at ON inventory_history (created_at);

-- ==================== 5. payments：amount → amount_cents ====================
CREATE TABLE payments_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    prescription_id INTEGER NOT NULL UNIQUE REFERENCES prescriptions(id),
    amount_cents INTEGER NOT NULL DEFAULT 0,
    method TEXT NOT NULL DEFAULT 'cash',
    operator TEXT DEFAULT '',
    notes TEXT DEFAULT '',
    paid_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    status TEXT NOT NULL DEFAULT 'ok',
    voided_at TEXT NOT NULL DEFAULT '',
    voided_by TEXT NOT NULL DEFAULT '',
    void_reason TEXT NOT NULL DEFAULT ''
);
INSERT INTO payments_new (id, prescription_id, amount_cents, method, operator, notes, paid_at,
                          status, voided_at, voided_by, void_reason)
SELECT id, prescription_id, CAST(ROUND(amount * 100) AS INTEGER), method, operator, notes, paid_at,
       status, voided_at, voided_by, void_reason
FROM payments;
DROP TABLE payments;
ALTER TABLE payments_new RENAME TO payments;
CREATE INDEX IF NOT EXISTS idx_payments_paid_at ON payments (paid_at);

-- ==================== 6. prescription_item_batches：price → price_cents ====================
CREATE TABLE prescription_item_batches_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    prescription_item_id INTEGER NOT NULL,
    batch_id INTEGER NOT NULL,
    quantity REAL NOT NULL,
    price_cents INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (prescription_item_id) REFERENCES prescription_items(id) ON DELETE CASCADE,
    FOREIGN KEY (batch_id) REFERENCES inventory(id)
);
INSERT INTO prescription_item_batches_new (id, prescription_item_id, batch_id, quantity, price_cents)
SELECT id, prescription_item_id, batch_id, quantity, CAST(ROUND(price * 100) AS INTEGER)
FROM prescription_item_batches;
DROP TABLE prescription_item_batches;
ALTER TABLE prescription_item_batches_new RENAME TO prescription_item_batches;
CREATE INDEX IF NOT EXISTS idx_pib_item_id ON prescription_item_batches (prescription_item_id);
CREATE INDEX IF NOT EXISTS idx_pib_batch_id ON prescription_item_batches (batch_id);
