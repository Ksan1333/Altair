//! Claude 財布（T4）の材料：Claude（anthropic）に使った額と、効き目を測る作業の記録。
//! 中継は Claude の呼び出しの note に使い道（plan・upgrade・other）を書く

use super::Store;
use crate::Result;
use rusqlite::params;
use std::collections::HashMap;

/// 効き目を測る 1 つの作業
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WalletSample {
    pub task_id: String,
    /// 1 回目の確認のコマンドが通ったか
    pub first_pass: bool,
    /// 計画に Claude を使った（出来事 plan.model）
    pub plan_claude: bool,
    /// 格上げで Claude を使った（出来事 model.escalation_approved の to が anthropic/…）
    pub upgrade_claude: bool,
    /// この作業で Claude に使ったドル
    pub claude_usd: f64,
    /// 変えた行数（出来事 stat の added＋removed。取り込んでいなければ 0）
    pub lines: i64,
    /// 上のモデルへの格上げを勧めた（出来事 model.escalation_requested）
    pub escalated: bool,
    /// 1 回目より後の確認のどれかが通った
    pub passed_later: bool,
}

impl Store {
    /// 期間 [from, to) に Claude に使ったドル。use_ があれば使い道（note）で、task があれば作業で絞る
    pub fn claude_usd(
        &self,
        from_ms: i64,
        to_ms: i64,
        use_: Option<&str>,
        task_id: Option<&str>,
    ) -> Result<f64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(usd), 0) FROM usage
             WHERE provider = 'anthropic' AND at_ms >= ?1 AND at_ms < ?2
               AND (?3 IS NULL OR note = ?3) AND (?4 IS NULL OR task_id = ?4)",
            params![from_ms, to_ms, use_, task_id],
            |r| r.get(0),
        )?)
    }

    /// 期間 [from, to) に最初の確認をした作業の記録（効き目の計算に使う）
    pub fn wallet_samples(&self, from_ms: i64, to_ms: i64) -> Result<Vec<WalletSample>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT task_id, kind, body FROM task_events
             WHERE kind IN ('check', 'plan.model', 'model.escalation_requested', 'model.escalation_approved', 'stat')
               AND task_id IN (
                 SELECT task_id FROM task_events WHERE kind = 'check'
                 GROUP BY task_id HAVING MIN(at_ms) >= ?1 AND MIN(at_ms) < ?2)
             ORDER BY id",
        )?;
        let rows = st
            .query_map(params![from_ms, to_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut order: Vec<String> = Vec::new();
        let mut by: HashMap<String, (WalletSample, bool)> = HashMap::new();
        for (task, kind, body) in rows {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let (s, checked) = by.entry(task.clone()).or_insert_with(|| {
                order.push(task.clone());
                (
                    WalletSample {
                        task_id: task.clone(),
                        ..Default::default()
                    },
                    false,
                )
            });
            match kind.as_str() {
                "check" if !*checked && v["afterRebase"].as_bool() != Some(true) => {
                    s.first_pass = v["passed"].as_bool() == Some(true);
                    *checked = true;
                }
                "check" => s.passed_later |= v["passed"].as_bool() == Some(true),
                "model.escalation_requested" => s.escalated = true,
                "plan.model" => {
                    s.plan_claude |= v["model"]
                        .as_str()
                        .is_some_and(|m| m.starts_with("anthropic/"))
                }
                "model.escalation_approved" => {
                    s.upgrade_claude |= v["to"]
                        .as_str()
                        .is_some_and(|m| m.starts_with("anthropic/"))
                }
                "stat" => {
                    s.lines = v["added"].as_i64().unwrap_or(0) + v["removed"].as_i64().unwrap_or(0)
                }
                _ => {}
            }
        }
        let mut usd: HashMap<String, f64> = HashMap::new();
        {
            let mut st = c.prepare(
                "SELECT task_id, SUM(usd) FROM usage WHERE provider = 'anthropic' AND task_id IS NOT NULL GROUP BY task_id",
            )?;
            for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))? {
                let (k, v) = r?;
                usd.insert(k, v);
            }
        }
        Ok(order
            .into_iter()
            .filter_map(|t| by.remove(&t))
            .map(|(mut s, _)| {
                s.claude_usd = usd.get(&s.task_id).copied().unwrap_or(0.0);
                s
            })
            .collect())
    }
}
