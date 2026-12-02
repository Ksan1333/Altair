//! 会話（仕様書 5・10 章）。文字だけを残し、音声は残さない。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    /// pc・vega・voice
    pub origin: String,
    pub repo_id: Option<String>,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// ピン止めした時刻（外していれば None）。一覧ではピン止めしたものを先に並べる
    pub pinned_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: i64,
    pub conversation_id: String,
    /// user・assistant
    pub role: String,
    pub text: String,
    pub created_ms: i64,
    /// 返事のモデル（「プロバイダー/モデル」）
    pub model: Option<String>,
    /// 返事に使った額（ドル）
    pub usd: Option<f64>,
    /// ok・error（返事を作れなかった。text は理由）・stopped（途中で止めた）
    pub status: String,
}

const CONV_COLS: &str = "id, title, origin, repo_id, created_ms, updated_ms, pinned_ms";
const MSG_COLS: &str = "id, conversation_id, role, text, created_ms, model, usd, status";

fn conv_row(r: &rusqlite::Row) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: r.get(0)?,
        title: r.get(1)?,
        origin: r.get(2)?,
        repo_id: r.get(3)?,
        created_ms: r.get(4)?,
        updated_ms: r.get(5)?,
        pinned_ms: r.get(6)?,
    })
}

fn msg_row(r: &rusqlite::Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        role: r.get(2)?,
        text: r.get(3)?,
        created_ms: r.get(4)?,
        model: r.get(5)?,
        usd: r.get(6)?,
        status: r.get(7)?,
    })
}

impl Store {
    pub fn add_conversation(&self, title: &str, origin: &str) -> Result<Conversation> {
        let now = crate::now_ms();
        let c = Conversation {
            id: crate::new_id(),
            title: title.into(),
            origin: origin.into(),
            repo_id: None,
            created_ms: now,
            updated_ms: now,
            pinned_ms: None,
        };
        self.conn().execute(
            &format!("INSERT INTO conversations ({CONV_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"),
            params![
                c.id,
                c.title,
                c.origin,
                c.repo_id,
                c.created_ms,
                c.updated_ms,
                c.pinned_ms
            ],
        )?;
        Ok(c)
    }

    pub fn conversation(&self, id: &str) -> Result<Option<Conversation>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {CONV_COLS} FROM conversations WHERE id = ?1"),
                [id],
                conv_row,
            )
            .optional()?)
    }

    /// ピン止めしたものを先に（どちらも新しく話した順）。ピン止めしていないものは limit 件まで（ピン止めしたものは全部）
    pub fn conversations(&self, limit: i64) -> Result<Vec<Conversation>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {CONV_COLS} FROM (\
               SELECT {CONV_COLS} FROM conversations WHERE pinned_ms IS NOT NULL \
               UNION ALL SELECT * FROM (SELECT {CONV_COLS} FROM conversations WHERE pinned_ms IS NULL ORDER BY updated_ms DESC, id LIMIT ?1)\
             ) ORDER BY pinned_ms IS NULL, updated_ms DESC, id"
        ))?;
        Ok(st
            .query_map([limit], conv_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// ピン止めする・外す。あれば true（もうピン止めしていれば時刻は変えない）
    pub fn pin_conversation(&self, id: &str, pinned: bool) -> Result<bool> {
        let c = self.conn();
        let n = if pinned {
            c.execute(
                "UPDATE conversations SET pinned_ms = COALESCE(pinned_ms, ?2) WHERE id = ?1",
                params![id, crate::now_ms()],
            )?
        } else {
            c.execute(
                "UPDATE conversations SET pinned_ms = NULL WHERE id = ?1",
                [id],
            )?
        };
        Ok(n > 0)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE conversations SET title = ?2 WHERE id = ?1",
            params![id, title],
        )? > 0)
    }

    /// 消す（中身も消える）。あれば true
    pub fn remove_conversation(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM conversations WHERE id = ?1", [id])?
            > 0)
    }

    /// 会話に 1 つ足し、会話の updated_ms を進める
    pub fn add_message(
        &self,
        conversation_id: &str,
        role: &str,
        text: &str,
        model: Option<&str>,
        usd: Option<f64>,
        status: &str,
    ) -> Result<Message> {
        let now = crate::now_ms();
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO messages (conversation_id, role, text, created_ms, model, usd, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![conversation_id, role, text, now, model, usd, status],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE conversations SET updated_ms = ?2 WHERE id = ?1",
            params![conversation_id, now],
        )?;
        tx.commit()?;
        Ok(Message {
            id,
            conversation_id: conversation_id.into(),
            role: role.into(),
            text: text.into(),
            created_ms: now,
            model: model.map(Into::into),
            usd,
            status: status.into(),
        })
    }

    /// ひとことの文字を書き換える（声の会話で、作業の提案の印を抜いて残すため）
    pub fn set_message_text(&self, id: i64, text: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE messages SET text = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        Ok(())
    }

    /// 行の状態を変える（作業の知らせとそれへの答えを "notice" にして、モデルに渡す履歴から外す）
    pub fn set_message_status(&self, id: i64, status: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE messages SET status = ?2 WHERE id = ?1",
            params![id, status],
        )?;
        Ok(())
    }

    pub fn messages(&self, conversation_id: &str) -> Result<Vec<Message>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {MSG_COLS} FROM messages WHERE conversation_id = ?1 ORDER BY id"
        ))?;
        Ok(st
            .query_map([conversation_id], msg_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 会話の中で、そのひとことより後ろを消す（直して送り直す・作り直すとき。2026-12-02）。消した数
    /// Altair の返事のどれかにその文があるか（検索で見つけた画像だけを中継するため。2026-12-03）
    pub fn assistant_mentions(&self, needle: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT 1 FROM messages WHERE role = 'assistant' AND instr(text, ?1) > 0 LIMIT 1",
                [needle],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn remove_messages_after(&self, conversation_id: &str, message_id: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM messages WHERE conversation_id = ?1 AND id > ?2",
            params![conversation_id, message_id],
        )?)
    }

    /// 会話を探す（題名とひとことの文字。新しい順）。戻り値は（会話、当たったひとこと（題名だけに当たったら None））
    pub fn search_conversations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(Conversation, Option<Message>)>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        // LIKE の特別な字を消す
        let pat = format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {CONV_COLS}, (SELECT id FROM messages m WHERE m.conversation_id = conversations.id AND m.text LIKE ?1 ESCAPE '\\' ORDER BY m.id DESC LIMIT 1) AS hit \
             FROM conversations WHERE title LIKE ?1 ESCAPE '\\' OR EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = conversations.id AND m.text LIKE ?1 ESCAPE '\\') \
             ORDER BY updated_ms DESC LIMIT ?2"
        ))?;
        let rows: Vec<(Conversation, Option<i64>)> = st
            .query_map(params![pat, limit as i64], |r| {
                Ok((
                    conv_row(r)?,
                    r.get::<_, Option<i64>>(CONV_COLS.split(',').count())?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        drop(st);
        let mut out = Vec::new();
        for (conv, hit) in rows {
            let msg = match hit {
                Some(id) => c
                    .query_row(
                        &format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"),
                        [id],
                        msg_row,
                    )
                    .optional()?,
                None => None,
            };
            out.push((conv, msg));
        }
        Ok(out)
    }

    /// 会話の最後のひとこと（一覧に出す）
    pub fn last_message(&self, conversation_id: &str) -> Result<Option<Message>> {
        Ok(self
            .conn()
            .query_row(&format!("SELECT {MSG_COLS} FROM messages WHERE conversation_id = ?1 ORDER BY id DESC LIMIT 1"), [conversation_id], msg_row)
            .optional()?)
    }

    /// 会話のうち、at_ms 以後に中継が記録した額（ドル）の合計と、記録の数
    pub fn conversation_usd_since(&self, conversation_id: &str, at_ms: i64) -> Result<(f64, i64)> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(usd), 0), COUNT(*) FROM usage WHERE conversation_id = ?1 AND at_ms >= ?2",
            params![conversation_id, at_ms],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 会話に足すと順に並び_消すと中身も消える() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_conversation("一つ目", "pc").unwrap();
        let b = s.add_conversation("二つ目", "vega").unwrap();
        s.add_message(&a.id, "user", "こんにちは", None, None, "ok")
            .unwrap();
        let m = s
            .add_message(
                &a.id,
                "assistant",
                "はい",
                Some("deepseek/deepseek-flash"),
                Some(0.001),
                "ok",
            )
            .unwrap();
        // 話した会話が先に来る
        s.conn()
            .execute(
                "UPDATE conversations SET updated_ms = 1 WHERE id = ?1",
                [&b.id],
            )
            .unwrap();
        assert_eq!(s.conversations(10).unwrap()[0].id, a.id);
        let msgs = s.messages(&a.id).unwrap();
        assert_eq!(
            msgs.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(),
            ["user", "assistant"]
        );
        assert_eq!(s.last_message(&a.id).unwrap().unwrap(), m);
        assert!(s.rename_conversation(&a.id, "名前").unwrap());
        assert_eq!(s.conversation(&a.id).unwrap().unwrap().title, "名前");
        assert!(s.remove_conversation(&a.id).unwrap());
        assert!(s.messages(&a.id).unwrap().is_empty());
        assert!(s.conversation(&a.id).unwrap().is_none());
        assert!(
            !s.pin_conversation(&a.id, true).unwrap(),
            "ない会話は false"
        );
    }

    #[test]
    fn ピン止めした会話は先に並び_外すと話した順に戻る() {
        let s = Store::open_in_memory().unwrap();
        let old = s.add_conversation("古い", "pc").unwrap();
        let mid = s.add_conversation("中", "pc").unwrap();
        let new = s.add_conversation("新しい", "pc").unwrap();
        for (c, t) in [(&old, 1), (&mid, 2), (&new, 3)] {
            s.conn()
                .execute(
                    "UPDATE conversations SET updated_ms = ?2 WHERE id = ?1",
                    params![c.id, t],
                )
                .unwrap();
        }
        let titles = |v: Vec<Conversation>| v.into_iter().map(|c| c.title).collect::<Vec<_>>();
        assert!(s.pin_conversation(&old.id, true).unwrap());
        let list = s.conversations(10).unwrap();
        assert!(list[0].pinned_ms.is_some());
        assert_eq!(titles(list), ["古い", "新しい", "中"]);
        // 件数を絞っても、ピン止めしたものは落とさない
        assert_eq!(titles(s.conversations(1).unwrap()), ["古い", "新しい"]);
        // 2 回ピン止めしても時刻は変えない
        let at = s.conversation(&old.id).unwrap().unwrap().pinned_ms;
        s.pin_conversation(&old.id, true).unwrap();
        assert_eq!(s.conversation(&old.id).unwrap().unwrap().pinned_ms, at);
        assert!(s.pin_conversation(&old.id, false).unwrap());
        assert_eq!(
            titles(s.conversations(10).unwrap()),
            ["新しい", "中", "古い"]
        );
    }
}
