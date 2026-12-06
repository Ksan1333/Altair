-- messages の rowid を明示の列にする。
-- FTS は rowid で messages を指す。SQLite の文書では、暗黙の rowid は VACUUM で変わりうるとされている。
-- 現行の実装では変わらないが、KsanHub のバックアップ（VACUUM INTO）は OS 付属の winsqlite3 で動き、版を選べない。
-- INTEGER PRIMARY KEY なら文書の上でも変わらないので、実装の詳細に頼らずに済む。
-- 同じ rowid のまま写すので、FTS の索引は作り直さなくてよい。
CREATE TABLE messages_new (
  seq             INTEGER PRIMARY KEY,
  id              TEXT NOT NULL UNIQUE,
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
  created_at      INTEGER NOT NULL,
  thinking        TEXT
);
INSERT INTO messages_new (seq, id, conversation_id, parent_id, role, content, model, params_json,
                          prompt_tokens, completion_tokens, tokens_per_sec, duration_ms, stopped, created_at, thinking)
SELECT rowid, id, conversation_id, parent_id, role, content, model, params_json,
       prompt_tokens, completion_tokens, tokens_per_sec, duration_ms, stopped, created_at, thinking
FROM messages;
DROP TABLE messages;
ALTER TABLE messages_new RENAME TO messages;

CREATE INDEX idx_messages_conv ON messages(conversation_id, created_at);
CREATE INDEX idx_messages_parent ON messages(parent_id);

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
