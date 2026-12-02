-- 分けた作業の順番（2026-12-03 ユーザーの希望「大きな頼みを分けて順に進める」）。
-- 1 つの頼みを分けた作業は同じ batch_id を持ち、after_id の作業が終わって（done）から始める
CREATE TABLE task_chain (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
  after_id TEXT,
  batch_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  total INTEGER NOT NULL
);
CREATE INDEX task_chain_batch ON task_chain(batch_id, seq);
