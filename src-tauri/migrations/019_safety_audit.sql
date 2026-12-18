-- 019: 用药安全与账目追溯补强（V1.24.0）
--
-- 1) medicines 增加档案基准价 list_price_cents：从库存首批次价回填，
--    开方时服务端据此比对客户端价格，行内改价保留但必须留审计日志。
-- 2) payments 解除对 prescriptions 的强外键：删除处方时改为把关联收款
--    置 status='void' 保留原记录（日结作废汇总/审计链需要），因此不能
--    再让 DELETE FROM prescriptions 级联或阻止保留。用触发器保证新写入
--    的收款仍必须指向存在的处方，避免产生悬挂收款。
-- @foreign_keys=off

-- ---- 1. 药材档案价（首批次价回填，与前端开方默认价一致） ----
ALTER TABLE medicines ADD COLUMN list_price_cents INTEGER NOT NULL DEFAULT 0;

UPDATE medicines
SET list_price_cents = COALESCE((
    SELECT i.price_cents FROM inventory i
    WHERE i.medicine_id = medicines.id
    ORDER BY i.id ASC LIMIT 1
), 0);

-- ---- 2. payments 重建：保留全部列/数据/索引/唯一约束，去掉处方外键 ----
CREATE TABLE payments_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    prescription_id INTEGER NOT NULL UNIQUE,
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
SELECT id, prescription_id, amount_cents, method, operator, notes, paid_at,
       status, voided_at, voided_by, void_reason
FROM payments;
DROP TABLE payments;
ALTER TABLE payments_new RENAME TO payments;
CREATE INDEX IF NOT EXISTS idx_payments_paid_at ON payments (paid_at);

-- 触发器补回写入侧的处方存在性校验（删除处方后历史 void 收款得以保留）
CREATE TRIGGER IF NOT EXISTS trg_payments_prescription_exists_insert
BEFORE INSERT ON payments
WHEN NEW.prescription_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM prescriptions p WHERE p.id = NEW.prescription_id)
BEGIN
    SELECT RAISE(ABORT, '收款关联的处方不存在');
END;

CREATE TRIGGER IF NOT EXISTS trg_payments_prescription_exists_update
BEFORE UPDATE OF prescription_id ON payments
WHEN NEW.prescription_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM prescriptions p WHERE p.id = NEW.prescription_id)
BEGIN
    SELECT RAISE(ABORT, '收款关联的处方不存在');
END;
