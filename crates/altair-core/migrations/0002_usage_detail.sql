-- 版 2（M1-2）：呼び出しの記録に、OpenCode のセッション・かかった時間・理由を足す。
-- status は ok・uncounted（使った量が返らなかった）・refused（上限で断った）・unpriced（料金表にない）・error（上流の失敗・つながらない）
ALTER TABLE usage ADD COLUMN oc_session TEXT;
ALTER TABLE usage ADD COLUMN ms INTEGER NOT NULL DEFAULT 0;
-- 理由。断った（task_cap・month_cap・bad_rate）、頼みの本文が読めない（unreadable）、鍵がない（nokey）、
-- 上流の失敗（balance・auth・daily_limit・http_<状態の番号>・network）、使った量が返らない（no_usage・aborted）。
-- 頼みと答えの中身・上流の失敗の文は書かない
ALTER TABLE usage ADD COLUMN note TEXT;
CREATE INDEX tasks_oc_session ON tasks(oc_session);
