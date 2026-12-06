//! 会話の道具の使用（2026-12-04）。本文・引数は残さず、名前・所要・結果の大きさ・成否だけを持つ。

use super::Store;
use crate::Result;
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolEvent {
    pub id: i64,
    pub conversation_id: String,
    pub name: String,
    pub started_ms: i64,
    pub elapsed_ms: i64,
    pub result_len: i64,
    pub ok: bool,
}

const COLS: &str = "id, conversation_id, name, started_ms, elapsed_ms, result_len, ok";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ToolEvent> {
    Ok(ToolEvent {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        name: r.get(2)?,
        started_ms: r.get(3)?,
        elapsed_ms: r.get(4)?,
        result_len: r.get(5)?,
        ok: r.get::<_, i64>(6)? != 0,
    })
}

impl Store {
    /// 道具の使用を 1 行残す（中身は残さない）
    pub fn record_tool_event(
        &self,
        conversation_id: &str,
        name: &str,
        started_ms: i64,
        elapsed_ms: i64,
        result_len: usize,
        ok: bool,
    ) -> Result<()> {
        let c = self.conn();
        c.execute(
            "INSERT INTO tool_events (conversation_id, name, started_ms, elapsed_ms, result_len, ok) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                conversation_id,
                name,
                started_ms,
                elapsed_ms,
                result_len as i64,
                ok,
            ],
        )?;
        Ok(())
    }

    /// その会話で使った道具の名前（重なりなし）
    pub fn tool_names_in(&self, conversation_id: &str) -> Result<Vec<String>> {
        let c = self.conn();
        let mut stmt =
            c.prepare("SELECT DISTINCT name FROM tool_events WHERE conversation_id = ?1")?;
        let rows = stmt.query_map(params![conversation_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 新しい順に道具の使用を読む
    pub fn tool_events(&self, limit: i64) -> Result<Vec<ToolEvent>> {
        let c = self.conn();
        let mut stmt = c.prepare(&format!(
            "SELECT {COLS} FROM tool_events ORDER BY started_ms DESC, id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![limit.clamp(0, 1_000)], row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
