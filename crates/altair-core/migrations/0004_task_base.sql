-- 版 4（M1-4）：作業の worktree を作ったときの元のコミット（変えたファイルと差分はここから出す）
ALTER TABLE tasks ADD COLUMN base_commit TEXT;
