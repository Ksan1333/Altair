-- メモリ・添付・一時チャット・長い会話の引き継ぎ（README の「仕様書との差分」を参照）

-- メモリ（全体で 1 つ）。AI が会話から自動で覚え、メモリ画面で直したり消したりする。
-- 覚えたきっかけの会話や発言が消えても、メモリは残す
CREATE TABLE memories (
  id              TEXT PRIMARY KEY,
  content         TEXT NOT NULL,
  source          TEXT NOT NULL DEFAULT 'auto' CHECK (source IN ('auto','manual')),
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  message_id      TEXT REFERENCES messages(id) ON DELETE SET NULL,
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL
);
CREATE INDEX idx_memories_conversation ON memories(conversation_id);
CREATE INDEX idx_memories_message ON memories(message_id);

-- 発言に添えた画像とファイル。data は画像なら base64、ファイルなら取り出した文字。
-- thumb は一覧に出す縮小画像（data URL）で、ファイルにはない
CREATE TABLE attachments (
  id         TEXT PRIMARY KEY,
  message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('image','file')),
  name       TEXT NOT NULL,
  mime       TEXT NOT NULL DEFAULT '',
  data       TEXT NOT NULL,
  thumb      TEXT,
  size       INTEGER NOT NULL DEFAULT 0,
  position   INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_attachments_message ON attachments(message_id, position);

-- 会話ごとにメモリを使うか
ALTER TABLE conversations ADD COLUMN use_memory INTEGER NOT NULL DEFAULT 1;
-- 一時チャットの印。一時チャットはアプリの中の DB（ファイルに書かない）にだけ置くので、このファイルでは常に 0
ALTER TABLE conversations ADD COLUMN temporary INTEGER NOT NULL DEFAULT 0;
-- 長い会話の引き継ぎ: 元の会話と、引き継いだ要約（生成のたびにシステムプロンプトへ足す）
ALTER TABLE conversations ADD COLUMN continued_from TEXT REFERENCES conversations(id) ON DELETE SET NULL;
ALTER TABLE conversations ADD COLUMN handoff_summary TEXT;
