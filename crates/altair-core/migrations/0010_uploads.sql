-- 会話に付けた画像（2026-12-03 ユーザーの希望「画像・PDF を読む」）。ひとことの文には <image id="…" name="…"/> の印だけを残し、
-- 中身はここに置く。PDF は文字を取り出して文字のファイルとして付けるので、ここには置かない
CREATE TABLE uploads (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  mime TEXT NOT NULL,
  data BLOB NOT NULL,
  created_ms INTEGER NOT NULL
);
CREATE INDEX uploads_conversation ON uploads(conversation_id);
