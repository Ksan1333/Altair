-- モデルの能力の記録（docs/AI_SYSTEM.md 1 章）。提供元の API（Ollama の /api/show）と Altair の試しの結果を、
-- モデルと出どころごとに 1 行持つ（新しい結果で置き換える）。本文・鍵は入れない
CREATE TABLE model_capabilities (
  model TEXT NOT NULL,
  source TEXT NOT NULL,
  caps TEXT NOT NULL,
  checked_ms INTEGER NOT NULL,
  PRIMARY KEY (model, source)
);
