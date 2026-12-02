//! 記憶（仕様書 9 章）。1 件 1 文の短いメモ。全文検索は FTS5 の trigram。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: i64,
    /// preference・decision・fact・project
    pub kind: String,
    pub text: String,
    pub pinned: bool,
    /// auto・manual
    pub source: String,
    pub conversation_id: Option<String>,
    pub message_id: Option<i64>,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub used_ms: Option<i64>,
    pub use_count: i64,
}

const COLS: &str = "id, kind, text, pinned, source, conversation_id, message_id, created_ms, updated_ms, used_ms, use_count";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        kind: r.get(1)?,
        text: r.get(2)?,
        pinned: r.get::<_, i64>(3)? != 0,
        source: r.get(4)?,
        conversation_id: r.get(5)?,
        message_id: r.get(6)?,
        created_ms: r.get(7)?,
        updated_ms: r.get(8)?,
        used_ms: r.get(9)?,
        use_count: r.get(10)?,
    })
}

/// 新しく覚えるもの
#[derive(Debug, Clone, Default)]
pub struct NewMemory<'a> {
    pub kind: &'a str,
    pub text: &'a str,
    pub source: &'a str,
    pub conversation_id: Option<&'a str>,
    pub message_id: Option<i64>,
}

impl Store {
    pub fn add_memory(&self, m: NewMemory<'_>) -> Result<Memory> {
        let now = crate::now_ms();
        let c = self.conn();
        c.execute(
            "INSERT INTO memories (kind, text, source, conversation_id, message_id, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![m.kind, m.text, m.source, m.conversation_id, m.message_id, now],
        )?;
        let id = c.last_insert_rowid();
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM memories WHERE id = ?1"),
            [id],
            row,
        )?)
    }

    pub fn memory(&self, id: i64) -> Result<Option<Memory>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM memories WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?)
    }

    /// 全部（固定したものが先、新しいものが先）
    pub fn memories(&self) -> Result<Vec<Memory>> {
        let c = self.conn();
        let mut s = c.prepare(&format!(
            "SELECT {COLS} FROM memories ORDER BY pinned DESC, updated_ms DESC, id DESC"
        ))?;
        Ok(s.query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn pinned_memories(&self) -> Result<Vec<Memory>> {
        let c = self.conn();
        let mut s = c.prepare(&format!(
            "SELECT {COLS} FROM memories WHERE pinned = 1 ORDER BY updated_ms DESC"
        ))?;
        Ok(s.query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 全文検索（`fts` は FTS5 の MATCH の式。よく当たる順）
    pub fn search_memories(&self, fts: &str, limit: i64) -> Result<Vec<Memory>> {
        let c = self.conn();
        let cols = COLS
            .split(", ")
            .map(|x| format!("m.{x}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut s = c.prepare(&format!(
            "SELECT {cols} FROM memories_fts f JOIN memories m ON m.id = f.rowid WHERE memories_fts MATCH ?1 ORDER BY bm25(memories_fts) LIMIT ?2"
        ))?;
        Ok(s.query_map(params![fts, limit], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 文字の一部で探す（3 文字より短い言葉は trigram で探せないので LIKE）
    pub fn find_memories_like(&self, part: &str, limit: i64) -> Result<Vec<Memory>> {
        let c = self.conn();
        let pat = format!(
            "%{}%",
            part.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut s = c.prepare(&format!("SELECT {COLS} FROM memories WHERE text LIKE ?1 ESCAPE '\\' ORDER BY updated_ms DESC LIMIT ?2"))?;
        Ok(s.query_map(params![pat, limit], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn update_memory(
        &self,
        id: i64,
        kind: Option<&str>,
        text: Option<&str>,
        pinned: Option<bool>,
    ) -> Result<bool> {
        let now = crate::now_ms();
        let c = self.conn();
        let n = c.execute(
            "UPDATE memories SET kind = COALESCE(?2, kind), text = COALESCE(?3, text), pinned = COALESCE(?4, pinned), updated_ms = ?5 WHERE id = ?1",
            params![id, kind, text, pinned.map(i64::from), now],
        )?;
        Ok(n > 0)
    }

    /// 消す。自動で覚えたものは、同じことをまた覚えないように取り消しの印を残す
    pub fn delete_memory(&self, id: i64) -> Result<Option<Memory>> {
        let Some(m) = self.memory(id)? else {
            return Ok(None);
        };
        let c = self.conn();
        c.execute("DELETE FROM memories WHERE id = ?1", [id])?;
        if m.source == "auto" {
            c.execute(
                "INSERT OR REPLACE INTO memory_rejects (text, at_ms) VALUES (?1, ?2)",
                params![m.text, crate::now_ms()],
            )?;
        }
        Ok(Some(m))
    }

    /// 覚えたことを出す返事を結ぶ
    pub fn set_memory_message(&self, id: i64, message_id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE memories SET message_id = ?2 WHERE id = ?1",
            params![id, message_id],
        )?;
        Ok(())
    }

    pub fn memory_rejected(&self, text: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT 1 FROM memory_rejects WHERE text = ?1",
                [text],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// 返事に使った記憶を残し、使った回数と時刻を進める
    pub fn link_used_memories(&self, message_id: i64, ids: &[i64]) -> Result<()> {
        let now = crate::now_ms();
        let c = self.conn();
        for id in ids {
            c.execute(
                "INSERT OR IGNORE INTO message_memories (message_id, memory_id) VALUES (?1, ?2)",
                params![message_id, id],
            )?;
            c.execute(
                "UPDATE memories SET used_ms = ?2, use_count = use_count + 1 WHERE id = ?1",
                params![id, now],
            )?;
        }
        Ok(())
    }

    /// 会話の返事ごとの、使った記憶（返事の id・記憶）
    pub fn used_memories_in(&self, conversation_id: &str) -> Result<Vec<(i64, Memory)>> {
        let c = self.conn();
        let cols = COLS
            .split(", ")
            .map(|x| format!("m.{x}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut s = c.prepare(&format!(
            "SELECT mm.message_id, {cols} FROM message_memories mm JOIN messages g ON g.id = mm.message_id JOIN memories m ON m.id = mm.memory_id \
             WHERE g.conversation_id = ?1 ORDER BY mm.message_id, m.id"
        ))?;
        let list = s
            .query_map([conversation_id], |r| {
                let mid: i64 = r.get(0)?;
                let m = Memory {
                    id: r.get(1)?,
                    kind: r.get(2)?,
                    text: r.get(3)?,
                    pinned: r.get::<_, i64>(4)? != 0,
                    source: r.get(5)?,
                    conversation_id: r.get(6)?,
                    message_id: r.get(7)?,
                    created_ms: r.get(8)?,
                    updated_ms: r.get(9)?,
                    used_ms: r.get(10)?,
                    use_count: r.get(11)?,
                };
                Ok((mid, m))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(list)
    }

    /// 会話で覚えたこと（返事の id が付いたもの）
    pub fn learned_memories_in(&self, conversation_id: &str) -> Result<Vec<Memory>> {
        let c = self.conn();
        let mut s = c.prepare(&format!("SELECT {COLS} FROM memories WHERE conversation_id = ?1 AND message_id IS NOT NULL ORDER BY id"))?;
        Ok(s.query_map([conversation_id], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 覚える候補を作る会話：最後のやりとりから idle_ms 以上たち、前に候補を作ったあとに持ち主のひとことがあるもの
    pub fn conversations_to_remember(
        &self,
        now: i64,
        idle_ms: i64,
        limit: i64,
    ) -> Result<Vec<String>> {
        let c = self.conn();
        let mut s = c.prepare(
            "SELECT c.id FROM conversations c WHERE c.updated_ms <= ?1 AND c.updated_ms >= ?2 \
             AND EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = c.id AND m.role = 'user' AND m.created_ms > COALESCE(c.remembered_ms, 0)) \
             ORDER BY c.updated_ms LIMIT ?3",
        )?;
        // 2 日より前の会話は見ない（入れ替えたばかりの Altair が昔の会話をまとめて読まないように）
        let list = s
            .query_map(params![now - idle_ms, now - 2 * 86_400_000, limit], |r| {
                r.get(0)
            })?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(list)
    }

    pub fn conversation_remembered_ms(&self, id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT remembered_ms FROM conversations WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_conversation_remembered(&self, id: &str, at_ms: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE conversations SET remembered_ms = ?2 WHERE id = ?1",
            params![id, at_ms],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(s: &Store, text: &str, source: &str) -> Memory {
        s.add_memory(NewMemory {
            kind: "fact",
            text,
            source,
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn 覚えて_日本語の一部で探せて_直すと探し直せる() {
        let s = Store::open_in_memory().unwrap();
        let a = add(&s, "朝はコーヒーより紅茶が好き", "manual");
        add(&s, "Basho のデータは東京に置く", "auto");
        let hit = s.search_memories("\"紅茶が\"", 5).unwrap();
        assert_eq!(hit.iter().map(|m| m.id).collect::<Vec<_>>(), vec![a.id]);
        s.update_memory(a.id, None, Some("朝は緑茶が好き"), Some(true))
            .unwrap();
        assert!(s.search_memories("\"紅茶が\"", 5).unwrap().is_empty());
        assert_eq!(s.search_memories("\"緑茶が\"", 5).unwrap().len(), 1);
        assert!(s.memory(a.id).unwrap().unwrap().pinned);
        assert_eq!(s.pinned_memories().unwrap().len(), 1);
        assert_eq!(s.find_memories_like("東京", 5).unwrap().len(), 1);
    }

    #[test]
    fn 自動で覚えたものを消すと_取り消しの印が残る() {
        let s = Store::open_in_memory().unwrap();
        let a = add(&s, "夜は静かにしてほしい", "auto");
        let b = add(&s, "猫を飼っている", "manual");
        s.delete_memory(a.id).unwrap();
        s.delete_memory(b.id).unwrap();
        assert!(s.memory_rejected("夜は静かにしてほしい").unwrap());
        assert!(!s.memory_rejected("猫を飼っている").unwrap());
        assert!(s.search_memories("\"静かに\"", 5).unwrap().is_empty());
    }

    #[test]
    fn 返事に使った記憶と_覚えたことを会話ごとに読める() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("[題名]", "pc").unwrap();
        s.add_message(&c.id, "user", "こんにちは", None, None, "ok")
            .unwrap();
        let reply = s
            .add_message(&c.id, "assistant", "どうも", None, None, "ok")
            .unwrap();
        let m = add(&s, "名前はニックネームで呼ぶ", "manual");
        s.link_used_memories(reply.id, &[m.id]).unwrap();
        let used = s.used_memories_in(&c.id).unwrap();
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].0, reply.id);
        assert_eq!(s.memory(m.id).unwrap().unwrap().use_count, 1);
        let learned = s
            .add_memory(NewMemory {
                kind: "preference",
                text: "短く答えてほしい",
                source: "auto",
                conversation_id: Some(&c.id),
                message_id: Some(reply.id),
            })
            .unwrap();
        assert_eq!(s.learned_memories_in(&c.id).unwrap(), vec![learned]);
    }

    #[test]
    fn 覚える候補は_黙ってしばらくたった会話で_前に作ったあとに話したものだけ() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("[題名]", "pc").unwrap();
        s.add_message(&c.id, "user", "こんにちは", None, None, "ok")
            .unwrap();
        let now = crate::now_ms();
        assert!(
            s.conversations_to_remember(now, 300_000, 5)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            s.conversations_to_remember(now + 400_000, 300_000, 5)
                .unwrap(),
            vec![c.id.clone()]
        );
        s.set_conversation_remembered(&c.id, now + 400_000).unwrap();
        assert!(
            s.conversations_to_remember(now + 800_000, 300_000, 5)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            s.conversation_remembered_ms(&c.id).unwrap(),
            Some(now + 400_000)
        );
    }
}
