-- 017: 收款作废（冲正）+ 处方复诊提醒
--
-- payments 追加作废审计字段：作废是账务冲正动作，保留原记录并标记状态，
-- 而非物理删除——日结/对账需要看到"作废了多少"，操作日志也需要据实追溯。
--   status: 'ok' 正常 | 'void' 已作废（作废后处方回到"待收"，可重新收款冲正）
--   voided_at: 作废时间（UTC 审计口径，与 paid_at 一致）
--   voided_by / void_reason: 作废人与原因（必填原因，强制留痕）
-- prescriptions 追加 follow_up_days：开方时可选"N 天后复诊提醒"（NULL = 不提醒），
-- 看板据此生成"今日应复诊"列表（按患者最新一张处方的口径计算）。

ALTER TABLE payments ADD COLUMN status TEXT NOT NULL DEFAULT 'ok';
ALTER TABLE payments ADD COLUMN voided_at TEXT NOT NULL DEFAULT '';
ALTER TABLE payments ADD COLUMN voided_by TEXT NOT NULL DEFAULT '';
ALTER TABLE payments ADD COLUMN void_reason TEXT NOT NULL DEFAULT '';

ALTER TABLE prescriptions ADD COLUMN follow_up_days INTEGER DEFAULT NULL;
