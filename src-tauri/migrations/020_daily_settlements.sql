-- 020: 日结快照（财务对账）
--
-- 日结单一经打印/固化，历史金额不得被后续收款作废、重收等行为追溯改写。
-- 本表按本地业务日期（YYYY-MM-DD）为主键保存不可变快照：
-- - received_cents / voided_cents / pending_cents：对账核心数字（整数分）
-- - extra：JSON，保存 by_method / items / 各笔数等前端展示所需的完整明细
-- - created_at：快照固化时间（UTC）
--
-- 生成方式：显式调用 finalize_daily_settlement(date)。未固化的日期仍实时计算。

CREATE TABLE IF NOT EXISTS daily_settlements (
    date TEXT PRIMARY KEY,
    received_cents INTEGER NOT NULL DEFAULT 0,
    voided_cents INTEGER NOT NULL DEFAULT 0,
    pending_cents INTEGER NOT NULL DEFAULT 0,
    extra TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
