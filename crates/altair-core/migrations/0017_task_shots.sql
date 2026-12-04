-- 取り込みの前に Altair が撮った画面（2026-12-04 ユーザーの希望「見た目も確認したい」）。
-- 画像はモデルに渡さず、取り込みの承認待ちで人に見せる。作業を消すと一緒に消える
CREATE TABLE task_shots (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  screen TEXT NOT NULL,
  surface TEXT NOT NULL,
  mime TEXT NOT NULL,
  data BLOB NOT NULL,
  created_ms INTEGER NOT NULL,
  UNIQUE(task_id, name)
);
CREATE INDEX task_shots_task ON task_shots(task_id);
