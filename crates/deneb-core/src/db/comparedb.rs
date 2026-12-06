//! 比較の記録（F-CMP）。左右それぞれの応答は、一覧に出ない会話（kind = 'compare'）に入れる。

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Message, NewAssistant, Store};
use crate::{Error, Result, new_id, now_ms};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareRun {
    pub id: String,
    pub prompt: String,
    pub left: Option<Message>,
    pub right: Option<Message>,
    pub verdict: Option<String>,
    pub note: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareStart {
    pub run_id: String,
    pub left_message_id: String,
    pub right_message_id: String,
}

impl Store {
    /// 比較を始める。左右の会話と応答の入れ物を用意する
    pub fn start_compare(&self, prompt: &str, left_model: &str, right_model: &str, preset_id: Option<&str>) -> Result<CompareStart> {
        let side = |model: &str| -> Result<String> {
            let conv = self.create_conversation_kind(model, preset_id, "compare")?;
            let user = self.add_user_message(&conv.id, None, prompt)?;
            let (_, params_json) = self.generation_params(preset_id)?;
            self.add_assistant_placeholder(&NewAssistant {
                conversation_id: &conv.id,
                parent_id: &user,
                model,
                params_json: &params_json,
            })
        };
        let left = side(left_model)?;
        let right = side(right_model)?;
        let id = new_id();
        self.conn.execute(
            "INSERT INTO compare_runs (id, prompt, left_message_id, right_message_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, prompt, left, right, now_ms()],
        )?;
        Ok(CompareStart { run_id: id, left_message_id: left, right_message_id: right })
    }

    /// 評価を記録する（F-CMP-03）
    pub fn set_compare_verdict(&self, run_id: &str, verdict: Option<&str>, note: Option<&str>) -> Result<()> {
        if let Some(v) = verdict
            && !matches!(v, "left" | "right" | "tie")
        {
            return Err(Error::Invalid(format!("評価の値が正しくありません: {v}")));
        }
        self.conn.execute(
            "UPDATE compare_runs SET verdict = ?2, note = ?3 WHERE id = ?1",
            params![run_id, verdict, note],
        )?;
        Ok(())
    }

    pub fn list_compare_runs(&self, limit: i64) -> Result<Vec<CompareRun>> {
        type Row = (String, String, Option<String>, Option<String>, Option<String>, Option<String>, i64);
        let rows: Vec<Row> = {
            let mut st = self.conn.prepare(
                "SELECT id, prompt, left_message_id, right_message_id, verdict, note, created_at
                 FROM compare_runs ORDER BY created_at DESC, id DESC LIMIT ?1",
            )?;
            st.query_map(params![limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        rows.into_iter()
            .map(|(id, prompt, l, r, verdict, note, created_at)| {
                Ok(CompareRun {
                    id,
                    prompt,
                    left: l.map(|m| self.message(&m)).transpose()?,
                    right: r.map(|m| self.message(&m)).transpose()?,
                    verdict,
                    note,
                    created_at,
                })
            })
            .collect()
    }

    /// 比較の記録を、左右の会話ごと消す
    pub fn delete_compare_run(&mut self, run_id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let convs: Vec<String> = {
            let mut st = tx.prepare(
                "SELECT m.conversation_id FROM messages m JOIN compare_runs r
                 ON m.id = r.left_message_id OR m.id = r.right_message_id WHERE r.id = ?1",
            )?;
            st.query_map(params![run_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        tx.execute("DELETE FROM compare_runs WHERE id = ?1", params![run_id])?;
        for c in convs {
            tx.execute("DELETE FROM conversations WHERE id = ?1", params![c])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ConvFilter;

    #[test]
    fn 片方が失敗しても入れ物を消せて記録は残る() {
        let s = Store::open_in_memory().unwrap();
        let r = s.start_compare("質問", "左", "右", None).unwrap();
        s.discard_empty_assistant(&r.left_message_id).unwrap();
        let list = s.list_compare_runs(10).unwrap();
        assert!(list[0].left.is_none());
        assert_eq!(list[0].right.as_ref().unwrap().model.as_deref(), Some("右"));
        let hidden: i64 = s.conn.query_row("SELECT count(*) FROM conversations WHERE kind = 'compare'", [], |r| r.get(0)).unwrap();
        assert_eq!(hidden, 1, "失敗した側の会話は残さない");
    }

    #[test]
    fn 比較の開始から評価と削除まで() {
        let mut s = Store::open_in_memory().unwrap();
        let r = s.start_compare("同じ質問です", "左モデル", "右モデル", Some("default")).unwrap();
        assert_eq!(s.message(&r.left_message_id).unwrap().model.as_deref(), Some("左モデル"));
        assert_eq!(s.message(&r.right_message_id).unwrap().model.as_deref(), Some("右モデル"));
        // 通常の一覧と検索には出ない
        assert!(s.list_conversations(&ConvFilter::default()).unwrap().is_empty());
        assert!(s.search("同じ質問").unwrap().is_empty());

        s.set_compare_verdict(&r.run_id, Some("left"), Some("左が自然")).unwrap();
        assert!(s.set_compare_verdict(&r.run_id, Some("上"), None).is_err());
        let list = s.list_compare_runs(10).unwrap();
        assert_eq!(list[0].verdict.as_deref(), Some("left"));
        assert_eq!(list[0].note.as_deref(), Some("左が自然"));
        assert_eq!(list[0].right.as_ref().unwrap().model.as_deref(), Some("右モデル"));

        s.delete_compare_run(&r.run_id).unwrap();
        assert!(s.list_compare_runs(10).unwrap().is_empty());
        assert!(s.message(&r.left_message_id).is_err(), "左右の会話も消える");
    }
}
