-- 覚えている（仕様書 9 章。M4-1）
-- kind：preference（好み）・decision（決めたこと）・fact（自分についての事実）・project（プロジェクトの事情）
-- source：auto（会話のあとに候補から覚えた）・manual（「覚えて」・画面で足した）
CREATE TABLE memories (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  pinned INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL,
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  used_ms INTEGER,
  use_count INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX memories_message ON memories(message_id);

-- 全文検索（trigram：日本語でも形態素解析なしで探せる）
CREATE VIRTUAL TABLE memories_fts USING fts5(text, content='memories', content_rowid='id', tokenize='trigram');
CREATE TRIGGER memories_ai AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER memories_ad AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER memories_au AFTER UPDATE OF text ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, text) VALUES ('delete', old.id, old.text);
  INSERT INTO memories_fts(rowid, text) VALUES (new.id, new.text);
END;

-- 返事に使った記憶
CREATE TABLE message_memories (
  message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  memory_id INTEGER NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  PRIMARY KEY (message_id, memory_id)
);

-- 取り消した候補（同じことを何度も覚えないように）
CREATE TABLE memory_rejects (
  text TEXT PRIMARY KEY,
  at_ms INTEGER NOT NULL
);

-- 会話から覚える候補を最後に作った時刻
ALTER TABLE conversations ADD COLUMN remembered_ms INTEGER;
