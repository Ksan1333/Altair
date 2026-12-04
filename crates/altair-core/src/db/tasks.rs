//! タスクと作業（仕様書 6 章「タスク管理」）。担当が altair のものが作業（OpenCode に頼んだもの）、me は自分の TODO。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    /// altair・me
    pub assignee: String,
    pub repo_id: Option<String>,
    /// 頼んだこと
    pub goal: String,
    /// todo・planning（計画中）・plan（計画の承認待ち）・running・approval・checking・done・failed・stuck（止めて聞く）・canceled など
    pub status: String,
    pub priority: i64,
    pub due_ms: Option<i64>,
    /// 「プロバイダー/モデル」
    pub model: String,
    pub limit_yen: Option<i64>,
    /// 時間の上限（分。M2-2）。None なら設定の既定
    pub limit_min: Option<i64>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub oc_session: Option<String>,
    /// worktree を作ったときの元のコミット（差分はここから）
    pub base_commit: Option<String>,
    pub spent_usd: f64,
    /// モデルが書いた計画（M2-1）
    pub plan: String,
    /// 続けて確認のコマンドに落ちた回数（2 回で止めて聞く）
    pub check_fails: i64,
    /// 終わったときの一言・失敗の理由
    pub result: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// 予約した開始の時刻（順番待ちのとき。M2-5）
    pub start_at_ms: Option<i64>,
    /// この作業を頼んだ会話（会話から頼んだとき。2026-12-04）
    pub conversation_id: Option<String>,
}

const COLS: &str = "id, title, assignee, repo_id, goal, status, priority, due_ms, model, limit_yen, worktree, branch, oc_session, base_commit, spent_usd, result, created_ms, updated_ms, plan, check_fails, limit_min, start_at_ms, conversation_id";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        title: r.get(1)?,
        assignee: r.get(2)?,
        repo_id: r.get(3)?,
        goal: r.get(4)?,
        status: r.get(5)?,
        priority: r.get(6)?,
        due_ms: r.get(7)?,
        model: r.get(8)?,
        limit_yen: r.get(9)?,
        worktree: r.get(10)?,
        branch: r.get(11)?,
        oc_session: r.get(12)?,
        base_commit: r.get(13)?,
        spent_usd: r.get(14)?,
        result: r.get(15)?,
        created_ms: r.get(16)?,
        updated_ms: r.get(17)?,
        plan: r.get(18)?,
        check_fails: r.get(19)?,
        limit_min: r.get(20)?,
        start_at_ms: r.get(21)?,
        conversation_id: r.get(22)?,
    })
}

/// 作業の使った量の合計（usage から）
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUsage {
    pub calls: i64,
    pub hit: i64,
    pub miss: i64,
    pub cache_write: i64,
    pub output: i64,
}

impl Store {
    /// 足す（id・日時はここで決める）
    pub fn insert_task(&self, t: &Task) -> Result<Task> {
        let now = crate::now_ms();
        let task = Task {
            id: crate::new_id(),
            created_ms: now,
            updated_ms: now,
            ..t.clone()
        };
        self.conn().execute(
            &format!("INSERT INTO tasks ({COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)"),
            params![
                task.id,
                task.title,
                task.assignee,
                task.repo_id,
                task.goal,
                task.status,
                task.priority,
                task.due_ms,
                task.model,
                task.limit_yen,
                task.worktree,
                task.branch,
                task.oc_session,
                task.base_commit,
                task.spent_usd,
                task.result,
                task.created_ms,
                task.updated_ms,
                task.plan,
                task.check_fails,
                task.limit_min,
                task.start_at_ms,
                task.conversation_id
            ],
        )?;
        Ok(task)
    }

    pub fn task(&self, id: &str) -> Result<Option<Task>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM tasks WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?)
    }

    /// 一覧（新しい順）。assignee・status で絞れる
    pub fn tasks(&self, assignee: Option<&str>, status: Option<&str>) -> Result<Vec<Task>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM tasks WHERE (?1 IS NULL OR assignee = ?1) AND (?2 IS NULL OR status = ?2) ORDER BY created_ms DESC, id DESC"
        ))?;
        Ok(st
            .query_map(params![assignee, status], row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 会話から頼んだ作業の一覧（新しい順）
    pub fn tasks_for_conversation(&self, conversation_id: &str, limit: usize) -> Result<Vec<Task>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM tasks WHERE conversation_id = ?1 ORDER BY created_ms DESC, id DESC LIMIT ?2"
        ))?;
        Ok(st
            .query_map(params![conversation_id, limit as i64], row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 作業の場所を書く（worktree を作り、OpenCode のセッションを作ったあと）
    pub fn set_task_work(
        &self,
        id: &str,
        worktree: &str,
        branch: &str,
        base_commit: &str,
        oc_session: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET worktree = ?2, branch = ?3, base_commit = ?4, oc_session = ?5, updated_ms = ?6 WHERE id = ?1",
            params![id, worktree, branch, base_commit, oc_session, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 状態を変える。from を渡したら、今の状態がそのどれかのときだけ変える。変えたら true
    pub fn set_task_status(
        &self,
        id: &str,
        status: &str,
        from: &[&str],
        result: Option<&str>,
    ) -> Result<bool> {
        let c = self.conn();
        let now = crate::now_ms();
        let current: Option<String> = c
            .query_row("SELECT status FROM tasks WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        let Some(current) = current else {
            return Ok(false);
        };
        if !from.is_empty() && !from.contains(&current.as_str()) {
            return Ok(false);
        }
        Ok(c.execute(
            "UPDATE tasks SET status = ?2, result = COALESCE(?3, result), updated_ms = ?4 WHERE id = ?1",
            params![id, status, result, now],
        )? > 0)
    }

    /// モデルが書いた計画を入れる
    pub fn set_task_plan(&self, id: &str, plan: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET plan = ?2, updated_ms = ?3 WHERE id = ?1",
            params![id, plan, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 続けて確認に落ちた回数を入れる
    pub fn set_check_fails(&self, id: &str, n: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET check_fails = ?2, updated_ms = ?3 WHERE id = ?1",
            params![id, n, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 金額と時間の上限を変える（上限で止めた作業を続けるとき）
    pub fn set_task_limits(
        &self,
        id: &str,
        limit_yen: Option<i64>,
        limit_min: Option<i64>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET limit_yen = ?2, limit_min = ?3, updated_ms = ?4 WHERE id = ?1",
            params![id, limit_yen, limit_min, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 作業のモデルを変える（止めて聞いたあと、上のモデルでやり直すとき）
    pub fn set_task_model(&self, id: &str, model: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET model = ?2, updated_ms = ?3 WHERE id = ?1",
            params![id, model, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 自分のタスクの題名・優先度・期限を変える
    pub fn edit_task(
        &self,
        id: &str,
        title: &str,
        priority: i64,
        due_ms: Option<i64>,
    ) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE tasks SET title = ?2, priority = ?3, due_ms = ?4, updated_ms = ?5 WHERE id = ?1",
            params![id, title, priority, due_ms, crate::now_ms()],
        )? > 0)
    }

    /// worktree を消したので、場所を空にする
    pub fn clear_task_worktree(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE tasks SET worktree = NULL, updated_ms = ?2 WHERE id = ?1",
            params![id, crate::now_ms()],
        )?;
        Ok(())
    }

    pub fn remove_task(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM tasks WHERE id = ?1", [id])?
            > 0)
    }

    /// 作業の使った量の合計（ok の呼び出しだけ）
    pub fn task_usage(&self, id: &str) -> Result<TaskUsage> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*), COALESCE(SUM(input_hit), 0), COALESCE(SUM(input_miss), 0), COALESCE(SUM(cache_write), 0), COALESCE(SUM(output), 0) \
             FROM usage WHERE task_id = ?1 AND status = 'ok'",
            [id],
            |r| Ok(TaskUsage { calls: r.get(0)?, hit: r.get(1)?, miss: r.get(2)?, cache_write: r.get(3)?, output: r.get(4)? }),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 足して状態を決まった順にだけ変える() {
        let s = Store::open_in_memory().unwrap();
        let t = s
            .insert_task(&Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: "running".into(),
                ..Default::default()
            })
            .unwrap();
        s.insert_task(&Task {
            title: "[自分の TODO]".into(),
            assignee: "me".into(),
            status: "todo".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.tasks(Some("altair"), None).unwrap().len(), 1);
        assert_eq!(s.tasks(None, Some("todo")).unwrap()[0].assignee, "me");
        assert!(
            s.set_task_status(&t.id, "approval", &["running"], None)
                .unwrap()
        );
        assert!(
            !s.set_task_status(&t.id, "done", &["running"], None)
                .unwrap()
        );
        assert!(
            s.set_task_status(&t.id, "done", &[], Some("終わり"))
                .unwrap()
        );
        let got = s.task(&t.id).unwrap().unwrap();
        assert_eq!(
            (got.status.as_str(), got.result.as_str()),
            ("done", "終わり")
        );
        s.set_task_work(&t.id, "C:/w", "altair/x", "abc", Some("ses_1"))
            .unwrap();
        assert_eq!(s.task_by_session("ses_1").unwrap().unwrap().id, t.id);
        assert_eq!(s.task_usage(&t.id).unwrap(), TaskUsage::default());
    }

    #[test]
    fn 会話ごとの作業を新しい順に返す() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("会話", "pc").unwrap();
        let older = s
            .insert_task(&Task {
                title: "[古い作業]".into(),
                assignee: "altair".into(),
                status: "done".into(),
                conversation_id: Some(c.id.clone()),
                ..Default::default()
            })
            .unwrap();
        s.conn()
            .execute(
                "UPDATE tasks SET created_ms = 1 WHERE id = ?1",
                [&older.id],
            )
            .unwrap();
        let newer = s
            .insert_task(&Task {
                title: "[新しい作業]".into(),
                assignee: "altair".into(),
                status: "running".into(),
                conversation_id: Some(c.id.clone()),
                ..Default::default()
            })
            .unwrap();
        s.conn()
            .execute(
                "UPDATE tasks SET created_ms = 2 WHERE id = ?1",
                [&newer.id],
            )
            .unwrap();
        s.insert_task(&Task {
            title: "[会話なし]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            ..Default::default()
        })
        .unwrap();
        let got = s.tasks_for_conversation(&c.id, 20).unwrap();
        assert_eq!(
            got.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["[新しい作業]", "[古い作業]"]
        );
        assert_eq!(s.tasks_for_conversation(&c.id, 1).unwrap()[0].id, newer.id);
        assert!(s.tasks_for_conversation("none", 20).unwrap().is_empty());
    }

    #[test]
    fn 分けた作業の元の文章を残す() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.batch_original("b1").unwrap(), None);
        s.set_batch_original("b1", "元の頼み").unwrap();
        assert_eq!(s.batch_original("b1").unwrap().as_deref(), Some("元の頼み"));
        s.set_batch_original("b1", "直した元の頼み").unwrap();
        assert_eq!(
            s.batch_original("b1").unwrap().as_deref(),
            Some("直した元の頼み")
        );
    }
}

/// 分けた作業の順番（`task_chain`）
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chain {
    /// この作業の前に終わっているべき作業（最初の作業にはない）
    pub after_id: Option<String>,
    pub batch_id: String,
    /// 何番目か（1 から）と、全部でいくつか
    pub seq: i64,
    pub total: i64,
}

impl Store {
    pub fn add_task_chain(&self, task_id: &str, c: &Chain) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO task_chain (task_id, after_id, batch_id, seq, total) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![task_id, c.after_id, c.batch_id, c.seq, c.total],
        )?;
        Ok(())
    }

    /// 作業のやりとり（画面に出す形にまとめた JSON の配列）を、セッションごとに写す
    pub fn save_transcript(&self, task_id: &str, session_id: &str, body: &str) -> Result<()> {
        let now = crate::now_ms();
        self.conn().execute(
            "INSERT INTO task_transcripts (task_id, session_id, body, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT (task_id, session_id) DO UPDATE SET body = excluded.body, updated_ms = excluded.updated_ms",
            params![task_id, session_id, body, now],
        )?;
        Ok(())
    }

    /// 作業のやりとりの写し（セッションの古い順。(セッション, 中身)）
    pub fn transcripts(&self, task_id: &str) -> Result<Vec<(String, String)>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT session_id, body FROM task_transcripts WHERE task_id = ?1 ORDER BY created_ms, rowid")?;
        let rows = st
            .query_map([task_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn task_chain(&self, task_id: &str) -> Result<Option<Chain>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT after_id, batch_id, seq, total FROM task_chain WHERE task_id = ?1",
                [task_id],
                |r| {
                    Ok(Chain {
                        after_id: r.get(0)?,
                        batch_id: r.get(1)?,
                        seq: r.get(2)?,
                        total: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// 分けた作業の元の文章（分ける前の頼み）を残す
    pub fn set_batch_original(&self, batch_id: &str, original: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO task_batches (batch_id, original, created_ms) VALUES (?1, ?2, ?3)",
            params![batch_id, original, crate::now_ms()],
        )?;
        Ok(())
    }

    /// 分けた作業の元の文章（分ける前の頼み）
    pub fn batch_original(&self, batch_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT original FROM task_batches WHERE batch_id = ?1",
                [batch_id],
                |r| r.get(0),
            )
            .optional()?)
    }
}
