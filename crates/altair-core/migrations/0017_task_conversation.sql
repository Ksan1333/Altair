-- 会話から頼んだ作業を、その会話の流れでも追えるようにする（2026-12-04）。
-- 会話を消したら作業は残し、元の会話への結び付きだけを外す
ALTER TABLE tasks ADD COLUMN conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL;
CREATE INDEX tasks_conversation ON tasks (conversation_id, created_ms);
