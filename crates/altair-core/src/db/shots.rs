//! 取り込みの前に撮った画面（`task_shots`）。画像はモデルに渡さず、承認待ちの画面に出す。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

/// 撮った画像 1 つ（中身は含めない）
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskShot {
    pub id: String,
    pub task_id: String,
    pub name: String,
    pub screen: String,
    pub surface: String,
    pub mime: String,
    pub created_ms: i64,
}

impl Store {
    /// 作業の画面を全部入れ替える（取り込みの確認のたびに、前の撮影を消して新しいものにする）
    pub fn replace_task_shots(
        &self,
        task_id: &str,
        shots: &[(&str, &str, &str, &[u8])],
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM task_shots WHERE task_id = ?1", [task_id])?;
        let now = crate::now_ms();
        for (name, screen, surface, data) in shots {
            tx.execute(
                "INSERT INTO task_shots (id, task_id, name, screen, surface, mime, data, created_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 'image/png', ?6, ?7)",
                params![
                    crate::new_id(),
                    task_id,
                    name,
                    screen,
                    surface,
                    data,
                    now
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 画面の一覧（中身は含めない。PC を先、Vega を後）
    pub fn task_shots(&self, task_id: &str) -> Result<Vec<TaskShot>> {
        let conn = self.conn();
        let mut st = conn.prepare(
            "SELECT id, task_id, name, screen, surface, mime, created_ms FROM task_shots \
             WHERE task_id = ?1 ORDER BY CASE surface WHEN 'pc' THEN 0 ELSE 1 END, name",
        )?;
        Ok(st
            .query_map([task_id], |r| {
                Ok(TaskShot {
                    id: r.get(0)?,
                    task_id: r.get(1)?,
                    name: r.get(2)?,
                    screen: r.get(3)?,
                    surface: r.get(4)?,
                    mime: r.get(5)?,
                    created_ms: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 画面の中身（返すときの種類と PNG）。その作業の画面かも確かめる
    pub fn task_shot(&self, task_id: &str, id: &str) -> Result<Option<(String, Vec<u8>)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT mime, data FROM task_shots WHERE task_id = ?1 AND id = ?2",
                [task_id, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }
}
