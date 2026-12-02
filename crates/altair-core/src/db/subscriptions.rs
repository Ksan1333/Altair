//! 月額の契約（Claude・OpenCode Go など。手で入れる。DEV-07）。支出の合計に含める（月の上限には入れない）。

use super::Store;
use crate::Result;
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub id: i64,
    pub name: String,
    pub monthly_yen: i64,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Subscription> {
    Ok(Subscription {
        id: r.get(0)?,
        name: r.get(1)?,
        monthly_yen: r.get(2)?,
        started_ms: r.get(3)?,
        ended_ms: r.get(4)?,
    })
}

const COLS: &str = "id, name, monthly_yen, started_ms, ended_ms";

impl Store {
    pub fn subscriptions(&self) -> Result<Vec<Subscription>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM subscriptions ORDER BY started_ms, id"
        ))?;
        Ok(st.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// 期間 [from, to) に 1 日でも続いていた契約
    pub fn subscriptions_in(&self, from_ms: i64, to_ms: i64) -> Result<Vec<Subscription>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM subscriptions WHERE started_ms < ?2 AND (ended_ms IS NULL OR ended_ms >= ?1) ORDER BY started_ms, id"
        ))?;
        Ok(st
            .query_map(params![from_ms, to_ms], row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_subscription(
        &self,
        name: &str,
        monthly_yen: i64,
        started_ms: i64,
        ended_ms: Option<i64>,
    ) -> Result<i64> {
        let c = self.conn();
        c.execute(
            "INSERT INTO subscriptions (name, monthly_yen, started_ms, ended_ms) VALUES (?1, ?2, ?3, ?4)",
            params![name, monthly_yen, started_ms, ended_ms],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// 書き換える。あれば true
    pub fn update_subscription(&self, s: &Subscription) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE subscriptions SET name = ?1, monthly_yen = ?2, started_ms = ?3, ended_ms = ?4 WHERE id = ?5",
            params![s.name, s.monthly_yen, s.started_ms, s.ended_ms, s.id],
        )? > 0)
    }

    pub fn remove_subscription(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM subscriptions WHERE id = ?1", [id])?
            > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{jst, month_range_jst};

    #[test]
    fn 月に_1_日でも続いていれば入れる() {
        let s = Store::open_in_memory().unwrap();
        let a = s
            .add_subscription("[契約 A]", 3000, jst(2026, 10, 15, 0, 0), None)
            .unwrap();
        let b = s
            .add_subscription(
                "[契約 B]",
                1600,
                jst(2026, 11, 1, 0, 0),
                Some(jst(2026, 11, 1, 12, 0)),
            )
            .unwrap();
        s.add_subscription("[契約 C]", 500, jst(2026, 12, 1, 0, 0), None)
            .unwrap();
        let (from, to) = month_range_jst(2026, 11);
        let ids: Vec<i64> = s
            .subscriptions_in(from, to)
            .unwrap()
            .iter()
            .map(|x| x.id)
            .collect();
        assert_eq!(ids, vec![a, b]);

        let mut changed = s.subscriptions().unwrap()[0].clone();
        changed.ended_ms = Some(jst(2026, 10, 31, 0, 0));
        assert!(s.update_subscription(&changed).unwrap());
        assert_eq!(s.subscriptions_in(from, to).unwrap().len(), 1);
        assert!(s.remove_subscription(b).unwrap());
        assert!(!s.remove_subscription(b).unwrap());
        assert!(s.subscriptions_in(from, to).unwrap().is_empty());
    }
}
