//! 会話に付けた画像の置き場（`uploads`）。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};

/// 付けた画像 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct Upload {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl Store {
    pub fn add_upload(
        &self,
        conversation_id: &str,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> Result<String> {
        let id = crate::new_id();
        self.conn().execute(
            "INSERT INTO uploads (id, conversation_id, name, mime, data, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, conversation_id, name, mime, data, crate::now_ms()],
        )?;
        Ok(id)
    }

    pub fn upload(&self, id: &str) -> Result<Option<Upload>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT name, mime, data FROM uploads WHERE id = ?1",
                [id],
                |r| {
                    Ok(Upload {
                        name: r.get(0)?,
                        mime: r.get(1)?,
                        data: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }
}
