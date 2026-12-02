//! ペアリングした端末（仕様書 10 章）。鍵は SHA-256（16 進）だけを持つ。

use super::Store;
use crate::{Result, now_ms};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub created_ms: i64,
    pub last_used_ms: Option<i64>,
}

impl Store {
    /// 端末を足す。戻り値は ID
    pub fn add_device(&self, name: &str, token_hash: &str) -> Result<i64> {
        let c = self.conn();
        c.execute(
            "INSERT INTO devices (name, token_hash, created_ms) VALUES (?1, ?2, ?3)",
            params![name, token_hash, now_ms()],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// 鍵のハッシュから端末を探す
    pub fn device_by_token_hash(&self, token_hash: &str) -> Result<Option<Device>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id, name, created_ms, last_used_ms FROM devices WHERE token_hash = ?1",
                [token_hash],
                |r| {
                    Ok(Device {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        created_ms: r.get(2)?,
                        last_used_ms: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// 最後に使った時刻を今にする
    pub fn touch_device(&self, id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET last_used_ms = ?1 WHERE id = ?2",
            params![now_ms(), id],
        )?;
        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let c = self.conn();
        let mut st =
            c.prepare("SELECT id, name, created_ms, last_used_ms FROM devices ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok(Device {
                id: r.get(0)?,
                name: r.get(1)?,
                created_ms: r.get(2)?,
                last_used_ms: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 端末を解除する（すぐ効く）。あれば true
    pub fn remove_device(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM devices WHERE id = ?1", [id])?
            > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 足して探して解除する() {
        let s = Store::open_in_memory().unwrap();
        let id = s.add_device("[端末名]", "abc").unwrap();
        let d = s.device_by_token_hash("abc").unwrap().unwrap();
        assert_eq!(
            (d.id, d.name.as_str(), d.last_used_ms),
            (id, "[端末名]", None)
        );
        s.touch_device(id).unwrap();
        assert!(
            s.device_by_token_hash("abc")
                .unwrap()
                .unwrap()
                .last_used_ms
                .is_some()
        );
        assert!(s.device_by_token_hash("other").unwrap().is_none());
        assert_eq!(s.devices().unwrap().len(), 1);
        assert!(s.remove_device(id).unwrap());
        assert!(!s.remove_device(id).unwrap());
        assert!(s.device_by_token_hash("abc").unwrap().is_none());
    }
}
