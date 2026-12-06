-- エージェントモード（会話ごとに選んだフォルダの中で、AI がファイルを読み書きし、コマンドを動かす）

-- 作業フォルダ。NULL は普通のチャット
ALTER TABLE conversations ADD COLUMN workspace TEXT;
-- 書き換えとコマンドを、許可を求めずに行うか（0 = 毎回聞く、1 = すべて自動）
ALTER TABLE conversations ADD COLUMN agent_auto INTEGER NOT NULL DEFAULT 0;

-- 応答 1 件の中で AI が使った道具。round は何回目のやり取りか、position はその中の順番。
-- preface はその回に道具を呼ぶ前に AI が書いた文、preview は許可を求めたときに見せた差分やコマンド
CREATE TABLE agent_steps (
  id         TEXT PRIMARY KEY,
  message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  round      INTEGER NOT NULL,
  position   INTEGER NOT NULL,
  preface    TEXT NOT NULL DEFAULT '',
  tool       TEXT NOT NULL,
  args_json  TEXT NOT NULL,
  preview    TEXT,
  result     TEXT NOT NULL,
  status     TEXT NOT NULL CHECK (status IN ('done','denied','error','cancelled')),
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_agent_steps_message ON agent_steps(message_id, round, position);
