-- Model Router の判断（docs/AI_SYSTEM.md 5 章）。なぜそのモデルか・候補ごとに通した・外したわけを残す。
-- 頼みと答えの中身は持たない（モデルの名前とわけだけ）
CREATE TABLE routing_decisions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at_ms INTEGER NOT NULL,
  kind TEXT NOT NULL,
  task_id TEXT,
  conversation_id TEXT,
  chosen TEXT,
  why TEXT NOT NULL,
  candidates TEXT NOT NULL
);
CREATE INDEX routing_decisions_at ON routing_decisions (at_ms);
CREATE INDEX routing_decisions_task ON routing_decisions (task_id);
