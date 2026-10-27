-- 016: 收款记录
--
-- 一个处方一条收款记录（prescription_id UNIQUE）：基层诊所一手交钱一手开方，
-- 重复调用收款即修改方式/金额。金额为实收（可与处方应收不同，如抹零/优惠）。
-- paid_at 使用 UTC（与 prescriptions 同口径），日结按 localtime 半开区间过滤。

CREATE TABLE IF NOT EXISTS payments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    prescription_id INTEGER NOT NULL UNIQUE REFERENCES prescriptions(id),
    amount REAL NOT NULL DEFAULT 0,
    method TEXT NOT NULL DEFAULT 'cash',
    operator TEXT DEFAULT '',
    notes TEXT DEFAULT '',
    paid_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_payments_paid_at ON payments(paid_at);
