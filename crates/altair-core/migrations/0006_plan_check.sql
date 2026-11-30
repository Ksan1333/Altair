-- 版 6（M2-1）：計画→実行→確認。モデルが書いた計画と、続けて確認に落ちた回数
ALTER TABLE tasks ADD COLUMN plan TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN check_fails INTEGER NOT NULL DEFAULT 0;
