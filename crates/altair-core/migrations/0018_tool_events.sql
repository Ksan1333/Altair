-- 会話の道具の使用（2026-12-04）。どの道具をどれだけ使ったかを、あとで集計できるようにする。
-- 本文・引数・結果の中身は残さない（名前・会話・開始・所要・結果の大きさ・成否だけ）
CREATE TABLE tool_events (
  id INTEGER PRIMARY KEY,
  conversation_id TEXT NOT NULL,
  name TEXT NOT NULL,
  started_ms INTEGER NOT NULL,
  elapsed_ms INTEGER NOT NULL,
  result_len INTEGER NOT NULL,
  ok INTEGER NOT NULL
);
CREATE INDEX tool_events_started ON tool_events (started_ms);
CREATE INDEX tool_events_name ON tool_events (name, started_ms);
