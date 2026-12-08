//! 呼び出しごとの費用（仕様書 6 章の「支出管理」。DEV-06）。中継が書き、支出の画面が集計を読む。
//! 頼みと答えの中身は持たない。金額はドルで持ち、円は読むときに設定のレートで直す。

use super::Store;
use crate::Result;
use crate::pricing::Usage;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

/// 1 回の呼び出しの記録
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageRecord {
    pub at_ms: i64,
    pub provider: String,
    pub model: String,
    pub task_id: Option<String>,
    pub conversation_id: Option<String>,
    pub oc_session: Option<String>,
    pub usage: Usage,
    pub peak: bool,
    pub usd: f64,
    /// ok・uncounted・refused・unpriced・error
    pub status: &'static str,
    pub note: Option<String>,
    pub ms: i64,
}

/// 記録した 1 回の呼び出し（どのモデルに送り、どうなったか）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRow {
    pub provider: String,
    pub model: String,
    pub status: String,
    pub note: Option<String>,
}

/// 作業の上限を見るための値
#[derive(Debug, Clone, PartialEq)]
pub struct TaskBudget {
    pub id: String,
    /// 作業ごとの上限（円）。なければ設定の既定
    pub limit_yen: Option<i64>,
    pub spent_usd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpend {
    pub provider: String,
    pub model: String,
    pub usd: f64,
    pub calls: i64,
    pub hit: i64,
    pub miss: i64,
    pub cache_write: i64,
    pub output: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSpend {
    pub task_id: String,
    pub title: String,
    pub usd: f64,
    pub calls: i64,
}

/// 期間の集計
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpendRows {
    /// 日本時間の日ごと（"2026-11-30"、ドル）
    pub by_day: Vec<(String, f64)>,
    pub by_model: Vec<ModelSpend>,
    pub by_task: Vec<TaskSpend>,
    pub usd: f64,
    pub hit: i64,
    pub miss: i64,
    pub cache_write: i64,
    /// 数えられた呼び出し
    pub calls: i64,
    /// 使った量が返らなかった呼び出し（途中で切れたなど。上流では払っているかもしれない）
    pub uncounted: i64,
    /// 上限で断った呼び出し
    pub refused: i64,
    /// 上流の失敗・つながらない・料金表にない
    pub errors: i64,
}

impl Store {
    /// 記録する。作業に結びついていれば、作業の使った金額にも足す
    pub fn record_usage(&self, r: &UsageRecord) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO usage (at_ms, provider, model, task_id, conversation_id, oc_session, input_hit, input_miss, output, cache_write, peak, usd, status, note, ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                r.at_ms,
                r.provider,
                r.model,
                r.task_id,
                r.conversation_id,
                r.oc_session,
                r.usage.hit,
                r.usage.miss,
                r.usage.output,
                r.usage.cache_write,
                r.peak,
                r.usd,
                r.status,
                r.note,
                r.ms
            ],
        )?;
        if let Some(task) = &r.task_id
            && r.usd > 0.0
        {
            tx.execute(
                "UPDATE tasks SET spent_usd = spent_usd + ?1 WHERE id = ?2",
                params![r.usd, task],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// OpenCode のセッションから作業を探す
    pub fn task_by_session(&self, session: &str) -> Result<Option<TaskBudget>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id, limit_yen, spent_usd FROM tasks WHERE oc_session = ?1",
                [session],
                |r| {
                    Ok(TaskBudget {
                        id: r.get(0)?,
                        limit_yen: r.get(1)?,
                        spent_usd: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// 作業の from_ms 以降の呼び出し（新しい順に limit 件）。失敗の文面で、どのモデルで動いたかを見る
    pub fn task_calls_since(
        &self,
        task_id: &str,
        from_ms: i64,
        limit: u32,
    ) -> Result<Vec<CallRow>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT provider, model, status, note FROM usage
             WHERE task_id = ?1 AND at_ms >= ?2 ORDER BY at_ms DESC, id DESC LIMIT ?3",
        )?;
        let rows = st
            .query_map(params![task_id, from_ms, limit], |r| {
                Ok(CallRow {
                    provider: r.get(0)?,
                    model: r.get(1)?,
                    status: r.get(2)?,
                    note: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 会話ごとの使った量（トークンの合計・ドル）。カレンダーの会話の列に出す（2026-12-07）
    pub fn conversation_usage(&self, conversation_id: &str) -> Result<(i64, f64)> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(input_hit + input_miss + output + cache_write), 0), COALESCE(SUM(usd), 0) FROM usage WHERE conversation_id = ?1",
            params![conversation_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// この会話で since 以降に実際に答えたモデル（"提供元/モデル"。残高切れなどで代わりのモデルが答えたときに、表示を本当のものにする。2026-12-08）
    pub fn answered_by(&self, conversation_id: &str, since_ms: i64) -> Result<Option<String>> {
        let r = self.conn().query_row(
            "SELECT provider || '/' || model FROM usage WHERE conversation_id = ?1 AND at_ms >= ?2 AND status = 'ok' ORDER BY id DESC LIMIT 1",
            params![conversation_id, since_ms],
            |r| r.get::<_, String>(0),
        );
        match r {
            Ok(s) => Ok(Some(s)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// 期間 [from, to) の API の金額（ドル）
    pub fn api_usd_between(&self, from_ms: i64, to_ms: i64) -> Result<f64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(usd), 0) FROM usage WHERE at_ms >= ?1 AND at_ms < ?2",
            params![from_ms, to_ms],
            |r| r.get(0),
        )?)
    }

    /// 期間 [from, to) の集計。日は日本時間で区切る
    pub fn spend_rows(&self, from_ms: i64, to_ms: i64) -> Result<SpendRows> {
        let c = self.conn();
        let mut out = SpendRows::default();
        let jst = crate::clock::JST_MS;
        {
            let mut st = c.prepare(
                "SELECT strftime('%Y-%m-%d', (at_ms + ?3) / 1000, 'unixepoch') AS day, SUM(usd)
                 FROM usage WHERE at_ms >= ?1 AND at_ms < ?2 GROUP BY day ORDER BY day",
            )?;
            out.by_day = st
                .query_map(params![from_ms, to_ms, jst], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare(
                "SELECT provider, model, SUM(usd), SUM(status = 'ok'), SUM(input_hit), SUM(input_miss), SUM(cache_write), SUM(output)
                 FROM usage WHERE at_ms >= ?1 AND at_ms < ?2 AND status = 'ok'
                 GROUP BY provider, model ORDER BY SUM(usd) DESC",
            )?;
            out.by_model = st
                .query_map(params![from_ms, to_ms], |r| {
                    Ok(ModelSpend {
                        provider: r.get(0)?,
                        model: r.get(1)?,
                        usd: r.get(2)?,
                        calls: r.get(3)?,
                        hit: r.get(4)?,
                        miss: r.get(5)?,
                        cache_write: r.get(6)?,
                        output: r.get(7)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare(
                "SELECT u.task_id, COALESCE(t.title, ''), SUM(u.usd), SUM(u.status = 'ok')
                 FROM usage u LEFT JOIN tasks t ON t.id = u.task_id
                 WHERE u.at_ms >= ?1 AND u.at_ms < ?2 AND u.task_id IS NOT NULL
                 GROUP BY u.task_id ORDER BY SUM(u.usd) DESC",
            )?;
            out.by_task = st
                .query_map(params![from_ms, to_ms], |r| {
                    Ok(TaskSpend {
                        task_id: r.get(0)?,
                        title: r.get(1)?,
                        usd: r.get(2)?,
                        calls: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        c.query_row(
            "SELECT COALESCE(SUM(usd), 0), COALESCE(SUM(input_hit), 0), COALESCE(SUM(input_miss), 0), COALESCE(SUM(cache_write), 0),
                    COALESCE(SUM(status = 'ok'), 0), COALESCE(SUM(status = 'uncounted'), 0), COALESCE(SUM(status = 'refused'), 0),
                    COALESCE(SUM(status IN ('error', 'unpriced')), 0)
             FROM usage WHERE at_ms >= ?1 AND at_ms < ?2",
            params![from_ms, to_ms],
            |r| {
                out.usd = r.get(0)?;
                out.hit = r.get(1)?;
                out.miss = r.get(2)?;
                out.cache_write = r.get(3)?;
                out.calls = r.get(4)?;
                out.uncounted = r.get(5)?;
                out.refused = r.get(6)?;
                out.errors = r.get(7)?;
                Ok(())
            },
        )?;
        Ok(out)
    }
}

/// 作業を 1 つ足す（テスト用。作業の作り方は M1-4 で作る）
#[cfg(test)]
pub(crate) fn add_task(
    s: &Store,
    id: &str,
    title: &str,
    session: Option<&str>,
    limit_yen: Option<i64>,
) {
    s.conn()
        .execute(
            "INSERT INTO tasks (id, title, assignee, oc_session, limit_yen, created_ms, updated_ms) VALUES (?1, ?2, 'altair', ?3, ?4, 0, 0)",
            params![id, title, session, limit_yen],
        )
        .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::jst;

    fn rec(
        at_ms: i64,
        model: &str,
        task: Option<&str>,
        usd: f64,
        status: &'static str,
    ) -> UsageRecord {
        UsageRecord {
            at_ms,
            provider: "deepseek".into(),
            model: model.into(),
            task_id: task.map(Into::into),
            usage: Usage {
                hit: 900,
                miss: 100,
                output: 10,
                ..Default::default()
            },
            usd,
            status,
            ..Default::default()
        }
    }

    #[test]
    fn 会話ごとの使った量を足し合わせる() {
        let s = Store::open_in_memory().unwrap();
        let mut a = rec(1, "deepseek-flash", None, 0.01, "ok");
        a.conversation_id = Some("c1".into());
        let mut b = rec(2, "deepseek-flash", None, 0.02, "ok");
        b.conversation_id = Some("c1".into());
        s.record_usage(&a).unwrap();
        s.record_usage(&b).unwrap();
        s.record_usage(&rec(3, "deepseek-flash", None, 0.5, "ok")).unwrap();
        let (tokens, usd) = s.conversation_usage("c1").unwrap();
        assert!(tokens > 0);
        assert!((usd - 0.03).abs() < 1e-9);
        assert_eq!(s.conversation_usage("none").unwrap(), (0, 0.0));
    }

    #[test]
    fn 記録すると作業の金額にも足し_期間と日本時間の日で集計する() {
        let s = Store::open_in_memory().unwrap();
        add_task(&s, "t1", "[作業の名前]", Some("ses_a"), Some(100));
        assert_eq!(
            s.task_by_session("ses_a").unwrap(),
            Some(TaskBudget {
                id: "t1".into(),
                limit_yen: Some(100),
                spent_usd: 0.0
            })
        );
        assert_eq!(s.task_by_session("ses_none").unwrap(), None);

        // 11 月 30 日 23 時（日本時間）と、12 月 1 日 0 時 30 分（UTC ではまだ 11 月 30 日）
        let late = jst(2026, 11, 30, 23, 0);
        let next = jst(2026, 12, 1, 0, 30);
        s.record_usage(&rec(late, "deepseek-flash", Some("t1"), 0.01, "ok"))
            .unwrap();
        s.record_usage(&rec(late + 1, "deepseek-v4-pro", None, 0.02, "ok"))
            .unwrap();
        s.record_usage(&rec(next, "deepseek-flash", Some("t1"), 0.04, "ok"))
            .unwrap();
        s.record_usage(&UsageRecord {
            usage: Usage::default(),
            ..rec(next + 1, "deepseek-flash", Some("t1"), 0.0, "uncounted")
        })
        .unwrap();
        s.record_usage(&UsageRecord {
            usage: Usage::default(),
            ..rec(next + 2, "deepseek-flash", None, 0.0, "refused")
        })
        .unwrap();
        s.record_usage(&UsageRecord {
            usage: Usage::default(),
            ..rec(next + 3, "x", None, 0.0, "unpriced")
        })
        .unwrap();

        assert!((s.task_by_session("ses_a").unwrap().unwrap().spent_usd - 0.05).abs() < 1e-12);
        let (nov_from, nov_to) = crate::clock::month_range_jst(2026, 11);
        assert!((s.api_usd_between(nov_from, nov_to).unwrap() - 0.03).abs() < 1e-12);

        let dec = crate::clock::month_range_jst(2026, 12);
        let r = s.spend_rows(dec.0, dec.1).unwrap();
        assert_eq!(r.by_day, vec![("2026-12-01".to_string(), 0.04)]);
        assert_eq!((r.calls, r.uncounted, r.refused, r.errors), (1, 1, 1, 1));
        assert_eq!(r.by_task.len(), 1);
        assert_eq!(
            (r.by_task[0].title.as_str(), r.by_task[0].calls),
            ("[作業の名前]", 1)
        );

        let nov = s.spend_rows(nov_from, nov_to).unwrap();
        assert_eq!(nov.by_day, vec![("2026-11-30".to_string(), 0.03)]);
        assert_eq!(
            nov.by_model
                .iter()
                .map(|m| m.model.as_str())
                .collect::<Vec<_>>(),
            vec!["deepseek-v4-pro", "deepseek-flash"]
        );
        assert_eq!((nov.hit, nov.miss), (1800, 200));
    }
}
