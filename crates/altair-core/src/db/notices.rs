//! 知らせの履歴と Web Push の宛先（仕様書 8 章・12 章。M2-4）

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub id: i64,
    pub at_ms: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub link: String,
    pub state: String,
    pub read_ms: Option<i64>,
}

/// Web Push の宛先
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    pub id: i64,
    pub device_id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

const COLS: &str = "id, at_ms, kind, title, body, urgent, link, state, read_ms";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Notice> {
    Ok(Notice {
        id: r.get(0)?,
        at_ms: r.get(1)?,
        kind: r.get(2)?,
        title: r.get(3)?,
        body: r.get(4)?,
        urgent: r.get::<_, i64>(5)? != 0,
        link: r.get(6)?,
        state: r.get(7)?,
        read_ms: r.get(8)?,
    })
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn add_notice(
        &self,
        at_ms: i64,
        kind: &str,
        title: &str,
        body: &str,
        key: &str,
        urgent: bool,
        link: &str,
        state: &str,
    ) -> Result<i64> {
        let c = self.conn();
        c.execute(
            "INSERT INTO notifications (at_ms, kind, title, body, key, urgent, link, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![at_ms, kind, title, body, key, urgent as i64, link, state],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// 同じキーの知らせを since_ms より後に作ったか
    pub fn notice_key_since(&self, key: &str, since_ms: i64) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT 1 FROM notifications WHERE key = ?1 AND at_ms > ?2 LIMIT 1",
                params![key, since_ms],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// from_ms 以降に出した（急ぎでない）知らせの数
    pub fn sent_plain_since(&self, from_ms: i64) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*) FROM notifications WHERE at_ms >= ?1 AND urgent = 0 AND state = 'sent' AND kind <> 'summary'",
            [from_ms],
            |r| r.get(0),
        )?)
    }

    /// 知らせ 1 つの種類・キー・題名・開く画面（問いの知らせに答えるとき）
    pub fn notice_meta(&self, id: i64) -> Result<Option<(String, String, String, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT kind, key, title, link FROM notifications WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?)
    }

    /// 問いの知らせに答えたことにする（同じキーの前の知らせも。読んだことにもする。状態を answered にし、選択肢を出さない）
    pub fn answer_notice(&self, id: i64, at_ms: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE notifications SET read_ms = COALESCE(read_ms, ?1), state = 'answered' WHERE key = (SELECT key FROM notifications WHERE id = ?2)",
            rusqlite::params![at_ms, id],
        )?)
    }

    /// 新しい順
    pub fn notices(&self, limit: i64) -> Result<Vec<Notice>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM notifications ORDER BY id DESC LIMIT ?1"
        ))?;
        let rows = st.query_map([limit], row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 作業の承認待ちの知らせを読んだことにする（計画・コマンド・取り込みに答えたら。2026-12-01 に「承認したのに急ぎの知らせが消えない」と言われた）
    pub fn read_task_approval_notices(&self, task_id: &str, at_ms: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE notifications SET read_ms = ?1 WHERE read_ms IS NULL AND kind = 'approval' AND link = ?2",
            rusqlite::params![at_ms, format!("#/work/{task_id}")],
        )?)
    }

    pub fn unread_notices(&self) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*) FROM notifications WHERE read_ms IS NULL",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn read_all_notices(&self, at_ms: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE notifications SET read_ms = ?1 WHERE read_ms IS NULL",
            [at_ms],
        )?)
    }

    /// 夜に取っておいた知らせを朝のまとめにする。まとめた数を返す
    pub fn summarize_night(&self) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE notifications SET state = 'summarized' WHERE state = 'night'",
            [],
        )?)
    }

    pub fn night_notices(&self) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*) FROM notifications WHERE state = 'night'",
            [],
            |r| r.get(0),
        )?)
    }

    /// 端末の宛先を入れる（同じ宛先なら上書き）
    pub fn add_push_target(
        &self,
        device_id: i64,
        endpoint: &str,
        p256dh: &str,
        auth: &str,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO push_subscriptions (device_id, endpoint, p256dh, auth, created_ms) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(endpoint) DO UPDATE SET device_id = excluded.device_id, p256dh = excluded.p256dh, auth = excluded.auth",
            params![device_id, endpoint, p256dh, auth, crate::now_ms()],
        )?;
        Ok(())
    }

    pub fn push_targets(&self) -> Result<Vec<PushTarget>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, device_id, endpoint, p256dh, auth FROM push_subscriptions ORDER BY id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(PushTarget {
                id: r.get(0)?,
                device_id: r.get(1)?,
                endpoint: r.get(2)?,
                p256dh: r.get(3)?,
                auth: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn device_has_push(&self, device_id: i64) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT 1 FROM push_subscriptions WHERE device_id = ?1 LIMIT 1",
                [device_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn remove_push_target(&self, endpoint: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM push_subscriptions WHERE endpoint = ?1",
            [endpoint],
        )? > 0)
    }

    pub fn remove_device_push(&self, device_id: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM push_subscriptions WHERE device_id = ?1",
            [device_id],
        )?)
    }

    /// 作業の記録で、id が after より後のもの。(id, 作業, 種類, 中身)
    pub fn task_events_after(&self, after: i64) -> Result<Vec<(i64, String, String, Value)>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, task_id, kind, body FROM task_events WHERE id > ?1 ORDER BY id LIMIT 200",
        )?;
        let rows = st.query_map([after], |r| {
            let body: String = r.get(3)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                serde_json::from_str(&body).unwrap_or(Value::Null),
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// その時刻からの、その種類の作業の記録の数（朝のまとめ）
    pub fn task_events_since(&self, since_ms: i64, kinds: &[&str]) -> Result<i64> {
        let c = self.conn();
        let mut n = 0;
        for k in kinds {
            n += c.query_row(
                "SELECT COUNT(*) FROM task_events WHERE at_ms >= ?1 AND kind = ?2",
                params![since_ms, k],
                |r| r.get::<_, i64>(0),
            )?;
        }
        Ok(n)
    }

    pub fn last_task_event_id(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT COALESCE(MAX(id), 0) FROM task_events", [], |r| {
                r.get(0)
            })?)
    }

    pub fn add_balance(&self, provider: &str, at_ms: i64, usd: f64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO balances (provider, at_ms, usd) VALUES (?1, ?2, ?3)",
            params![provider, at_ms, usd],
        )?;
        Ok(())
    }

    /// いちばん新しい残高。(日時, ドル)
    pub fn last_balance(&self, provider: &str) -> Result<Option<(i64, f64)>> {
        Ok(self
            .conn()
            .query_row("SELECT at_ms, usd FROM balances WHERE provider = ?1 ORDER BY at_ms DESC, id DESC LIMIT 1", [provider], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// at_ms までで、いちばん新しい残高（突き合わせの起点。G-8）
    pub fn balance_at_or_before(&self, provider: &str, at_ms: i64) -> Result<Option<(i64, f64)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT at_ms, usd FROM balances WHERE provider = ?1 AND at_ms <= ?2 ORDER BY at_ms DESC, id DESC LIMIT 1",
                params![provider, at_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// 期間 [from, to) に中継が数えた、あるプロバイダーの金額（ドル）
    pub fn provider_usd_between(&self, provider: &str, from_ms: i64, to_ms: i64) -> Result<f64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(usd), 0) FROM usage WHERE provider = ?1 AND at_ms >= ?2 AND at_ms < ?3",
            params![provider, from_ms, to_ms],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 答えた作業の承認待ちの知らせだけを読んだことにする() {
        let s = Store::open_in_memory().unwrap();
        s.add_notice(
            1000,
            "approval",
            "計画の承認待ち",
            "x",
            "k1",
            true,
            "#/work/a",
            "sent",
        )
        .unwrap();
        s.add_notice(
            1100,
            "result",
            "失敗しました",
            "x",
            "k2",
            true,
            "#/work/a",
            "sent",
        )
        .unwrap();
        s.add_notice(
            1200,
            "approval",
            "承認待ち",
            "x",
            "k3",
            true,
            "#/work/b",
            "sent",
        )
        .unwrap();
        assert_eq!(s.read_task_approval_notices("a", 2000).unwrap(), 1);
        let left: Vec<String> = s
            .notices(10)
            .unwrap()
            .into_iter()
            .filter(|n| n.read_ms.is_none())
            .map(|n| n.title)
            .collect();
        assert_eq!(left, ["承認待ち", "失敗しました"]);
    }

    #[test]
    fn 履歴と既読と宛先() {
        let s = Store::open_in_memory().unwrap();
        s.add_notice(
            1000,
            "result",
            "終わりました",
            "x",
            "k1",
            false,
            "#/work/a",
            "sent",
        )
        .unwrap();
        s.add_notice(2000, "approval", "承認待ち", "y", "k2", true, "", "night")
            .unwrap();
        assert!(s.notice_key_since("k1", 500).unwrap() && !s.notice_key_since("k1", 1500).unwrap());
        assert_eq!(s.sent_plain_since(0).unwrap(), 1);
        assert_eq!(s.notices(10).unwrap()[0].title, "承認待ち");
        assert_eq!(s.unread_notices().unwrap(), 2);
        s.read_all_notices(3000).unwrap();
        assert_eq!(s.unread_notices().unwrap(), 0);
        assert_eq!(s.night_notices().unwrap(), 1);
        assert_eq!(s.summarize_night().unwrap(), 1);
        let d = s.add_device("[端末名]", "h").unwrap();
        s.add_push_target(d, "https://push.example.invalid/1", "p", "a")
            .unwrap();
        s.add_push_target(d, "https://push.example.invalid/1", "p2", "a2")
            .unwrap();
        assert_eq!(s.push_targets().unwrap().len(), 1);
        assert_eq!(s.push_targets().unwrap()[0].p256dh, "p2");
        // 端末を解除したら宛先も消える
        s.remove_device(d).unwrap();
        assert!(s.push_targets().unwrap().is_empty());
        s.add_balance("deepseek", 10, 4.5).unwrap();
        s.add_balance("deepseek", 20, 3.0).unwrap();
        assert_eq!(s.last_balance("deepseek").unwrap(), Some((20, 3.0)));
    }
}
