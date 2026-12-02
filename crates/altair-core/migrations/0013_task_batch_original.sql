-- 分けた作業の元の文章（分ける前の頼み。2026-12-03 ユーザーの希望「割り振った作業の元の文章をどこからか見れるように」）
-- 1 つの頼みを分けた作業は同じ batch_id を持ち、その頼みの文をここに 1 つだけ残す
CREATE TABLE task_batches (
  batch_id TEXT PRIMARY KEY,
  original TEXT NOT NULL,
  created_ms INTEGER NOT NULL
);
