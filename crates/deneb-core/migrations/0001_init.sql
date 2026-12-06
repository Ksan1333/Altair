-- SPEC §6.2 のスキーマ。FTS の同期トリガーのみ、仕様書の定義に足している。
CREATE TABLE conversations (
  id            TEXT PRIMARY KEY,
  title         TEXT NOT NULL DEFAULT '新しい会話',
  model         TEXT NOT NULL,
  preset_id     TEXT REFERENCES presets(id),
  active_leaf_id TEXT,
  pinned        INTEGER NOT NULL DEFAULT 0,
  archived      INTEGER NOT NULL DEFAULT 0,
  deleted_at    INTEGER,
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
);

CREATE TABLE messages (
  id              TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  parent_id       TEXT REFERENCES messages(id),
  role            TEXT NOT NULL CHECK (role IN ('system','user','assistant')),
  content         TEXT NOT NULL,
  model           TEXT,
  params_json     TEXT,
  prompt_tokens   INTEGER,
  completion_tokens INTEGER,
  tokens_per_sec  REAL,
  duration_ms     INTEGER,
  stopped         INTEGER NOT NULL DEFAULT 0,
  created_at      INTEGER NOT NULL
);
CREATE INDEX idx_messages_conv ON messages(conversation_id, created_at);
CREATE INDEX idx_messages_parent ON messages(parent_id);

-- 日本語対応のため trigram。rowid を外部参照する（VACUUM で変わらないよう 0003 で明示の列にした）
CREATE VIRTUAL TABLE messages_fts USING fts5(
  content, content='messages', content_rowid='rowid', tokenize='trigram'
);
CREATE TRIGGER messages_ai AFTER INSERT ON messages BEGIN
  INSERT INTO messages_fts(rowid, content) VALUES (new.rowid, new.content);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
  INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
END;
CREATE TRIGGER messages_au AFTER UPDATE OF content ON messages BEGIN
  INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
  INSERT INTO messages_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TABLE tags (
  id   TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);
CREATE TABLE conversation_tags (
  conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE,
  tag_id          TEXT REFERENCES tags(id) ON DELETE CASCADE,
  PRIMARY KEY (conversation_id, tag_id)
);

CREATE TABLE presets (
  id            TEXT PRIMARY KEY,
  name          TEXT NOT NULL,
  system_prompt TEXT NOT NULL DEFAULT '',
  params_json   TEXT NOT NULL,
  default_for_model TEXT,
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
);

CREATE TABLE compare_runs (
  id            TEXT PRIMARY KEY,
  prompt        TEXT NOT NULL,
  left_message_id  TEXT REFERENCES messages(id),
  right_message_id TEXT REFERENCES messages(id),
  verdict       TEXT CHECK (verdict IN ('left','right','tie')),
  note          TEXT,
  created_at    INTEGER NOT NULL
);

CREATE TABLE bench_runs (
  id         TEXT PRIMARY KEY,
  model      TEXT NOT NULL,
  suite      TEXT NOT NULL,
  avg_tps    REAL,
  score      REAL,
  created_at INTEGER NOT NULL
);
CREATE TABLE bench_results (
  id          TEXT PRIMARY KEY,
  run_id      TEXT NOT NULL REFERENCES bench_runs(id) ON DELETE CASCADE,
  question_id TEXT NOT NULL,
  answer      TEXT NOT NULL,
  auto_score  REAL,
  manual_score INTEGER CHECK (manual_score BETWEEN 1 AND 5)
);

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
