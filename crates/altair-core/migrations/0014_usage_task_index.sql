-- 版 14：作業ごとの使用量（/api/tasks の規模）を索引で引く。
-- 索引が無いと、作業 1 件ごとに usage 全体を走査するので、使った量がたまるほど一覧が遅くなる。
CREATE INDEX usage_task ON usage(task_id, status);
