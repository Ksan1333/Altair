//! エージェントモードで AI が使った道具の記録（agent_steps）。

use std::collections::HashMap;

use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::{Result, now_ms};

/// 道具を 1 回使った記録。実行中・許可待ちのものは画面へ流すだけで、終わったものだけ保存する
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStep {
    pub id: String,
    pub message_id: String,
    pub round: i64,
    pub position: i64,
    /// その回に道具を呼ぶ前に AI が書いた文
    pub preface: String,
    pub tool: String,
    pub args: serde_json::Value,
    /// 許可を求めるときに見せる差分やコマンド
    pub preview: Option<String>,
    pub result: String,
    /// running（実行中）・pending（許可待ち）・done・denied・error・cancelled。保存するのは後ろの 4 つ
    pub status: String,
    pub created_at: i64,
}

const STEP_COLS: &str = "id, message_id, round, position, preface, tool, args_json, preview, result, status, created_at";

fn step_from_row(r: &Row) -> rusqlite::Result<AgentStep> {
    let args: String = r.get(6)?;
    Ok(AgentStep {
        id: r.get(0)?,
        message_id: r.get(1)?,
        round: r.get(2)?,
        position: r.get(3)?,
        preface: r.get(4)?,
        tool: r.get(5)?,
        args: serde_json::from_str(&args).unwrap_or(serde_json::Value::Null),
        preview: r.get(7)?,
        result: r.get(8)?,
        status: r.get(9)?,
        created_at: r.get(10)?,
    })
}

impl Store {
    /// 終わった道具の記録を保存する
    pub fn insert_step(&self, s: &AgentStep) -> Result<()> {
        self.conn.execute(
            &format!("INSERT INTO agent_steps ({STEP_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"),
            params![
                s.id,
                s.message_id,
                s.round,
                s.position,
                s.preface,
                s.tool,
                serde_json::to_string(&s.args)?,
                s.preview,
                s.result,
                s.status,
                if s.created_at > 0 { s.created_at } else { now_ms() },
            ],
        )?;
        Ok(())
    }

    /// 応答 1 件の道具の記録（使った順）
    pub fn steps_of_message(&self, message_id: &str) -> Result<Vec<AgentStep>> {
        let mut st = self
            .conn
            .prepare_cached(&format!("SELECT {STEP_COLS} FROM agent_steps WHERE message_id = ?1 ORDER BY round, position"))?;
        let rows = st.query_map(params![message_id], step_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 会話のすべての応答の道具の記録（応答 ID ごと、使った順）
    pub fn steps_of_conversation(&self, conversation_id: &str) -> Result<HashMap<String, Vec<AgentStep>>> {
        let cols = STEP_COLS.split(", ").map(|c| format!("s.{c}")).collect::<Vec<_>>().join(", ");
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {cols} FROM agent_steps s JOIN messages m ON m.id = s.message_id
             WHERE m.conversation_id = ?1 ORDER BY s.message_id, s.round, s.position"
        ))?;
        let mut out: HashMap<String, Vec<AgentStep>> = HashMap::new();
        for s in st.query_map(params![conversation_id], step_from_row)? {
            let s = s?;
            out.entry(s.message_id.clone()).or_default().push(s);
        }
        Ok(out)
    }
}
