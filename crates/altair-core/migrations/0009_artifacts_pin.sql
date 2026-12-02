-- 会話のピン止め（2026-12-02 ユーザーの希望）。ピン止めした時刻。外すと NULL
ALTER TABLE conversations ADD COLUMN pinned_ms INTEGER;

-- アーティファクト（仕様書 5 章「アーティファクト」。2026-12-02 ユーザーの希望）
-- 会話の返事の中で作った「見て触るもの」（操作できる画面の試作・アイコン・画面の案）。同じ会話で同じ題名なら版を重ねる
-- kind：html（1 つで完結した HTML）・svg（SVG 1 つ）
CREATE TABLE artifacts (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  kind TEXT NOT NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);
CREATE INDEX artifacts_conversation ON artifacts(conversation_id, updated_ms);

-- 版ごとの中身。complete：0 なら返事が途中で切れて、閉じの印がなかった
CREATE TABLE artifact_versions (
  artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
  body TEXT NOT NULL,
  complete INTEGER NOT NULL DEFAULT 1,
  created_ms INTEGER NOT NULL,
  PRIMARY KEY (artifact_id, version)
);
