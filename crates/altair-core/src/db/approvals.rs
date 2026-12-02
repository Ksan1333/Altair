//! 承認待ちとその結果（仕様書 11 章）。OpenCode が聞いてきたもの（`permission.asked`）を記録し、PC か Vega の画面で答える。
//! 作業の記録（`task_events`）もここに置く。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: i64,
    pub task_id: Option<String>,
    pub oc_session: Option<String>,
    /// OpenCode の要求 ID
    pub request_id: String,
    /// 道具の種類（bash・edit・webfetch・external_directory など）
    pub kind: String,
    /// 中身（作業のフォルダー・コマンド・パターン）
    pub body: Value,
    /// pending・once・rejected・dropped（OpenCode が起動し直して、もう答えられない）
    pub status: String,
    pub created_ms: i64,
    pub decided_ms: Option<i64>,
    /// 答えた端末の名前（PC の窓は「この PC」。OpenCode に直接答えられたら "opencode"）
    pub decided_by: Option<String>,
    /// 「今後も許す」を出してよいか（コマンドで、覚えてよいものだけ）
    pub rememberable: bool,
}

const COLS: &str =
    "id, task_id, oc_session, request_id, kind, body, status, created_ms, decided_ms, decided_by";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Approval> {
    let body: String = r.get(5)?;
    Ok(Approval {
        id: r.get(0)?,
        task_id: r.get(1)?,
        oc_session: r.get(2)?,
        request_id: r.get(3)?,
        kind: r.get(4)?,
        body: serde_json::from_str(&body).unwrap_or(Value::Null),
        status: r.get(6)?,
        created_ms: r.get(7)?,
        decided_ms: r.get(8)?,
        decided_by: r.get(9)?,
        rememberable: false,
    })
    .map(|mut a| {
        a.rememberable =
            a.kind == "bash" && crate::opencode::command_to_remember(&a.body).is_some();
        a
    })
}

impl Store {
    /// 聞かれたことを記録する。同じ要求がもうあれば何もせず None
    pub fn add_approval(
        &self,
        task_id: Option<&str>,
        oc_session: Option<&str>,
        request_id: &str,
        kind: &str,
        body: &Value,
    ) -> Result<Option<i64>> {
        let c = self.conn();
        let n = c.execute(
            "INSERT OR IGNORE INTO approvals (task_id, oc_session, request_id, kind, body, status, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
            params![task_id, oc_session, request_id, kind, body.to_string(), crate::now_ms()],
        )?;
        Ok((n > 0).then(|| c.last_insert_rowid()))
    }

    pub fn approval(&self, id: i64) -> Result<Option<Approval>> {
        let c = self.conn();
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM approvals WHERE id = ?1"),
            [id],
            row,
        )
        .optional()?)
    }

    /// その作業の承認（古い順。答えたものも含む。作業のやりとりに並べる）
    pub fn task_approvals(&self, task_id: &str) -> Result<Vec<Approval>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM approvals WHERE task_id = ?1 ORDER BY created_ms, id"
        ))?;
        Ok(st
            .query_map([task_id], row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 答えを待っているもの（古い順）
    pub fn pending_approvals(&self) -> Result<Vec<Approval>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM approvals WHERE status = 'pending' ORDER BY id"
        ))?;
        Ok(st.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// 待っているものに答えを書く。もう答えてあれば false（2 つの端末から同時に答えたときは先のほうだけ）
    pub fn decide_approval(&self, id: i64, status: &str, by: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE approvals SET status = ?1, decided_ms = ?2, decided_by = ?3 WHERE id = ?4 AND status = 'pending'",
            params![status, crate::now_ms(), by, id],
        )? > 0)
    }

    /// 答えを OpenCode に伝えられなかった（つながらない）ので、待っている形に戻す
    pub fn reopen_approval(&self, id: i64) -> Result<bool> {
        Ok(self.conn().execute("UPDATE approvals SET status = 'pending', decided_ms = NULL, decided_by = NULL WHERE id = ?1", [id])? > 0)
    }

    /// OpenCode が起動し直して、この要求にはもう答えられない
    pub fn drop_approval(&self, id: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE approvals SET status = 'dropped', decided_ms = ?1 WHERE id = ?2",
            params![crate::now_ms(), id],
        )? > 0)
    }

    /// OpenCode から答えが届いた（`permission.replied`）。Altair が答えたものはもう書いてあるので、待っているものだけ
    pub fn approval_replied(&self, request_id: &str, status: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE approvals SET status = ?1, decided_ms = ?2, decided_by = 'opencode' WHERE request_id = ?3 AND status = 'pending'",
            params![status, crate::now_ms(), request_id],
        )? > 0)
    }

    /// OpenCode が起動し直したので、待っているものをもう答えられないものにする。数を返す
    pub fn drop_pending_approvals(&self) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE approvals SET status = 'dropped', decided_ms = ?1 WHERE status = 'pending'",
            [crate::now_ms()],
        )?)
    }

    /// 作業の記録を足す（計画・実行・確認・承認・失敗など）
    pub fn add_task_event(&self, task_id: &str, kind: &str, body: &Value) -> Result<()> {
        self.conn().execute(
            "INSERT INTO task_events (task_id, at_ms, kind, body) VALUES (?1, ?2, ?3, ?4)",
            params![task_id, crate::now_ms(), kind, body.to_string()],
        )?;
        Ok(())
    }

    /// 作業の記録（古い順）。(日時, 種類, 中身)
    pub fn task_events(&self, task_id: &str) -> Result<Vec<(i64, String, Value)>> {
        let c = self.conn();
        let mut st =
            c.prepare("SELECT at_ms, kind, body FROM task_events WHERE task_id = ?1 ORDER BY id")?;
        let rows = st.query_map([task_id], |r| {
            let body: String = r.get(2)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                serde_json::from_str(&body).unwrap_or(Value::Null),
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::add_task;
    use serde_json::json;

    #[test]
    fn 承認は同じ要求を2度記録せず_先に答えたほうだけが残る() {
        let s = Store::open_in_memory().unwrap();
        add_task(&s, "t1", "[作業]", Some("ses_1"), None);
        let body = json!({ "directory": "/w", "command": "node -e 1" });
        let id = s
            .add_approval(Some("t1"), Some("ses_1"), "per_1", "bash", &body)
            .unwrap()
            .unwrap();
        assert_eq!(
            s.add_approval(Some("t1"), Some("ses_1"), "per_1", "bash", &body)
                .unwrap(),
            None
        );
        assert_eq!(s.pending_approvals().unwrap().len(), 1);
        assert!(s.decide_approval(id, "once", "pc").unwrap());
        assert!(!s.decide_approval(id, "rejected", "[端末名]").unwrap());
        assert!(!s.approval_replied("per_1", "rejected").unwrap());
        let a = s.approval(id).unwrap().unwrap();
        assert_eq!(
            (
                a.status.as_str(),
                a.decided_by.as_deref(),
                a.body["command"].as_str()
            ),
            ("once", Some("pc"), Some("node -e 1"))
        );

        s.add_approval(None, Some("ses_2"), "per_2", "webfetch", &json!({}))
            .unwrap();
        s.add_approval(None, Some("ses_2"), "per_3", "bash", &json!({}))
            .unwrap();
        assert!(s.approval_replied("per_2", "rejected").unwrap());
        assert_eq!(s.drop_pending_approvals().unwrap(), 1);
        assert!(s.pending_approvals().unwrap().is_empty());

        s.add_task_event("t1", "session.error", &json!({ "name": "APIError" }))
            .unwrap();
        assert_eq!(s.task_events("t1").unwrap()[0].1, "session.error");
    }
}
