-- 版 5（M1-7）：会話の返事のモデル・使った額（ドル）・状態（ok・error・stopped）
ALTER TABLE messages ADD COLUMN model TEXT;
ALTER TABLE messages ADD COLUMN usd REAL;
ALTER TABLE messages ADD COLUMN status TEXT NOT NULL DEFAULT 'ok';
