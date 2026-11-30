-- 知らせ（仕様書 8 章。M2-4）
-- state：sent（出した）・night（夜なので朝にまとめる）・over（1 日の数を超えたので履歴だけ）・summarized（朝のまとめで出した）
CREATE TABLE notifications (
  id INTEGER PRIMARY KEY,
  at_ms INTEGER NOT NULL,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  key TEXT NOT NULL,
  urgent INTEGER NOT NULL DEFAULT 0,
  link TEXT NOT NULL DEFAULT '',
  state TEXT NOT NULL,
  read_ms INTEGER
);
CREATE INDEX notifications_key ON notifications(key, at_ms);
CREATE INDEX notifications_at ON notifications(at_ms);

-- Web Push の宛先（端末ごと。端末を解除したら消える）
CREATE TABLE push_subscriptions (
  id INTEGER PRIMARY KEY,
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  endpoint TEXT NOT NULL UNIQUE,
  p256dh TEXT NOT NULL,
  auth TEXT NOT NULL,
  created_ms INTEGER NOT NULL
);
