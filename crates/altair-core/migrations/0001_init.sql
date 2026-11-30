-- Altair の DB の最初の版（M1）。仕様書 12 章の表のうち、M1 で使うもの。
-- 時刻は UNIX ミリ秒。ID は UUID v7 の文字（端末・出来事・記録は整数）。

-- ペアリングした端末。鍵は SHA-256（16 進）だけを持つ
CREATE TABLE devices (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  created_ms INTEGER NOT NULL,
  last_used_ms INTEGER
);

-- 登録したリポジトリ
CREATE TABLE repos (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  default_branch TEXT NOT NULL,
  -- 確認のコマンド（例：npm run check）
  check_command TEXT NOT NULL DEFAULT '',
  -- 聞かずに使わせるコマンド（JSON の文字の配列。npm install など）
  allow_commands TEXT NOT NULL DEFAULT '[]',
  -- push のしかた：auto（自動）・review（見てから）
  push_mode TEXT NOT NULL DEFAULT 'auto',
  -- 送り先の段階：open（制限なし）・no_retention（記録を残さない経路だけ）・local（ローカルだけ）
  destination TEXT NOT NULL DEFAULT 'local',
  show_diff INTEGER NOT NULL DEFAULT 1,
  needs_release INTEGER NOT NULL DEFAULT 0,
  -- サーバーのパス（JSON の文字の配列。変えたら「配置はまだ」と知らせる）
  server_paths TEXT NOT NULL DEFAULT '[]',
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);

-- 会話
CREATE TABLE conversations (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  -- どこから：pc・vega・voice
  origin TEXT NOT NULL,
  repo_id TEXT REFERENCES repos(id) ON DELETE SET NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);

-- 会話の中身（音声は残さない）
CREATE TABLE messages (
  id INTEGER PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  -- user・assistant
  role TEXT NOT NULL,
  text TEXT NOT NULL,
  created_ms INTEGER NOT NULL
);
CREATE INDEX messages_conversation ON messages(conversation_id, id);

-- タスクと作業。担当が altair のものが作業
CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  -- altair・me
  assignee TEXT NOT NULL DEFAULT 'me',
  repo_id TEXT REFERENCES repos(id) ON DELETE SET NULL,
  goal TEXT NOT NULL DEFAULT '',
  done_when TEXT NOT NULL DEFAULT '',
  -- todo（未着手）・scheduled（待ち）・planning・running・approval（承認待ち）・checking・done・failed・canceled・interrupted（中断）
  status TEXT NOT NULL DEFAULT 'todo',
  priority INTEGER NOT NULL DEFAULT 0,
  due_ms INTEGER,
  start_at_ms INTEGER,
  model TEXT NOT NULL DEFAULT '',
  limit_yen INTEGER,
  limit_min INTEGER,
  worktree TEXT,
  branch TEXT,
  oc_session TEXT,
  spent_usd REAL NOT NULL DEFAULT 0,
  result TEXT NOT NULL DEFAULT '',
  -- 並べ替えの順（小さいほど上）
  sort_order REAL NOT NULL DEFAULT 0,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);
CREATE INDEX tasks_status ON tasks(status);

-- 作業の出来事（計画・実行・確認・承認・失敗など）。中身は JSON
CREATE TABLE task_events (
  id INTEGER PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  at_ms INTEGER NOT NULL,
  kind TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX task_events_task ON task_events(task_id, id);

-- 承認待ちとその結果
CREATE TABLE approvals (
  id INTEGER PRIMARY KEY,
  task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
  -- OpenCode の要求 ID
  request_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '{}',
  -- pending・once・always・rejected・dropped
  status TEXT NOT NULL DEFAULT 'pending',
  created_ms INTEGER NOT NULL,
  decided_ms INTEGER,
  decided_by TEXT
);
CREATE INDEX approvals_status ON approvals(status);

-- 呼び出しごとの費用（中継が数える）。中身（頼みと答え）は持たない
CREATE TABLE usage (
  id INTEGER PRIMARY KEY,
  at_ms INTEGER NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  task_id TEXT,
  conversation_id TEXT,
  input_hit INTEGER NOT NULL DEFAULT 0,
  input_miss INTEGER NOT NULL DEFAULT 0,
  output INTEGER NOT NULL DEFAULT 0,
  cache_write INTEGER NOT NULL DEFAULT 0,
  -- DeepSeek の混む時間帯の呼び出しか
  peak INTEGER NOT NULL DEFAULT 0,
  usd REAL NOT NULL DEFAULT 0,
  -- ok・uncounted（使った量が返らなかった）・refused（上限で断った）
  status TEXT NOT NULL DEFAULT 'ok'
);
CREATE INDEX usage_at ON usage(at_ms);

-- 月額の契約（手で入れる）
CREATE TABLE subscriptions (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  monthly_yen INTEGER NOT NULL,
  started_ms INTEGER NOT NULL,
  ended_ms INTEGER
);

-- 残高の記録
CREATE TABLE balances (
  id INTEGER PRIMARY KEY,
  provider TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  usd REAL NOT NULL
);
