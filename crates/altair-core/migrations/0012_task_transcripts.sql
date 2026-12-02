-- 作業のやりとり（2026-12-02 ユーザーの希望「作業も会話みたいにログが流れるように」）。
-- OpenCode のセッションの発言を、画面に出す形にまとめて写しておく（worktree を消したあと・Altair を起動し直したあとも読めるように）。
-- 1 つの作業に、やり直しで新しいセッションができることがあるので、セッションごとに 1 行
CREATE TABLE task_transcripts (
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  body TEXT NOT NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  PRIMARY KEY (task_id, session_id)
);
