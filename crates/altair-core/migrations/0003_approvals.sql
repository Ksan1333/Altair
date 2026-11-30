-- 版 3（M1-3）：OpenCode の承認の要求 ID は 1 つの要求に 1 つなので、同じ要求を 2 度記録しない。
-- 承認を出したセッション（作業に結びつかない会話の承認も記録する）
ALTER TABLE approvals ADD COLUMN oc_session TEXT;
CREATE UNIQUE INDEX approvals_request ON approvals(request_id);
