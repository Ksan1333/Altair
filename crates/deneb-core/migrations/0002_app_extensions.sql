-- 仕様書のスキーマに対する追加（README の「仕様書との差分」を参照）
-- 比較用の会話を一覧・検索に出さないための区別
ALTER TABLE conversations ADD COLUMN kind TEXT NOT NULL DEFAULT 'chat' CHECK (kind IN ('chat','compare'));
-- Ollama が content とは別に流す思考（thinking）
ALTER TABLE messages ADD COLUMN thinking TEXT;
-- ベンチマークの問題ごとの速度
ALTER TABLE bench_results ADD COLUMN tokens_per_sec REAL;
CREATE INDEX idx_conversations_list ON conversations(kind, deleted_at, archived, pinned, updated_at);

INSERT INTO presets (id, name, system_prompt, params_json, created_at, updated_at)
VALUES ('default', '標準', '', '{"temperature":0.7,"top_p":0.9,"top_k":40,"repeat_penalty":1.1}',
        CAST(strftime('%s','now') AS INTEGER) * 1000, CAST(strftime('%s','now') AS INTEGER) * 1000);
