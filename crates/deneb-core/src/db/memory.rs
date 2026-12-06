//! メモリ（全体で 1 つ）。会話から AI が自動で覚えたことと、利用者が書き足したこと。
//! 生成のたびに、新しいものから決まった文字数までをシステムプロンプトへ足す（chat.rs）。

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use super::Store;
use crate::{Error, Result, new_id, now_ms};

/// 1 件の長さの上限
pub const MAX_MEMORY_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: String,
    pub content: String,
    /// "auto"（会話から自動で覚えた）か "manual"（利用者が書いた）
    pub source: String,
    pub conversation_id: Option<String>,
    /// 覚えたきっかけの会話の題名（会話がゴミ箱にあるか消えていれば None）
    pub conversation_title: Option<String>,
    pub message_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 会話の画面に出す「この発言から覚えたこと」
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryNote {
    pub id: String,
    pub content: String,
    pub message_id: String,
}

const MEMORY_SELECT: &str = "SELECT m.id, m.content, m.source, m.conversation_id,
       CASE WHEN c.deleted_at IS NULL THEN c.title END, m.message_id, m.created_at, m.updated_at
  FROM memories m LEFT JOIN conversations c ON c.id = m.conversation_id";

fn memory_from_row(r: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        content: r.get(1)?,
        source: r.get(2)?,
        conversation_id: r.get(3)?,
        conversation_title: r.get(4)?,
        message_id: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

/// 比べるための形（空白・句読点・括弧を除き、小文字にする）
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !"、。，．,.・「」『』（）()[]【】!！?？:：;；\"'“”‘’…〜~".contains(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// 同じことを言っているか。完全に同じか、6 文字以上で一方がもう一方を含むとき
pub fn is_duplicate(a: &str, b: &str) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    if a.is_empty() || b.is_empty() {
        return a == b;
    }
    if a == b {
        return true;
    }
    let (short, long) = if a.chars().count() <= b.chars().count() { (&a, &b) } else { (&b, &a) };
    short.chars().count() >= 6 && long.contains(short.as_str())
}

fn clean(content: &str) -> Result<String> {
    let one_line = content.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return Err(Error::Invalid("メモリの内容が空です".into()));
    }
    if one_line.chars().count() > MAX_MEMORY_CHARS {
        return Err(Error::Invalid(format!("メモリは 1 件 {MAX_MEMORY_CHARS} 文字までです")));
    }
    Ok(one_line)
}

impl Store {
    /// 新しく覚えた・直した順
    pub fn list_memories(&self) -> Result<Vec<Memory>> {
        let mut st = self.conn.prepare_cached(&format!("{MEMORY_SELECT} ORDER BY m.updated_at DESC, m.id DESC"))?;
        let rows = st.query_map([], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn memory(&self, id: &str) -> Result<Memory> {
        self.conn
            .query_row(&format!("{MEMORY_SELECT} WHERE m.id = ?1"), params![id], memory_from_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("メモリ {id}")))
    }

    /// 利用者が書き足す。同じ内容がすでにあれば知らせる
    pub fn add_memory(&self, content: &str) -> Result<Memory> {
        let content = clean(content)?;
        if self.list_memories()?.iter().any(|m| is_duplicate(&m.content, &content)) {
            return Err(Error::Invalid("同じ内容のメモリがすでにあります".into()));
        }
        self.insert_memory(&content, "manual", None, None)
    }

    fn insert_memory(&self, content: &str, source: &str, conversation_id: Option<&str>, message_id: Option<&str>) -> Result<Memory> {
        let id = new_id();
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO memories (id, content, source, conversation_id, message_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![id, content, source, conversation_id, message_id, now],
        )?;
        self.memory(&id)
    }

    /// 会話から自動で覚えたことを足す。すでにあるもの・同じ回で重なったものは除き、足した分を返す
    pub fn add_auto_memories(&self, items: &[String], conversation_id: &str, message_id: &str) -> Result<Vec<Memory>> {
        let mut known: Vec<String> = self.list_memories()?.into_iter().map(|m| m.content).collect();
        let mut added = Vec::new();
        for item in items {
            let Ok(content) = clean(item) else { continue };
            if known.iter().any(|k| is_duplicate(k, &content)) {
                continue;
            }
            added.push(self.insert_memory(&content, "auto", Some(conversation_id), Some(message_id))?);
            known.push(content);
        }
        Ok(added)
    }

    pub fn update_memory(&self, id: &str, content: &str) -> Result<Memory> {
        let content = clean(content)?;
        let n = self
            .conn
            .execute("UPDATE memories SET content = ?2, updated_at = ?3 WHERE id = ?1", params![id, content, now_ms()])?;
        if n == 0 {
            return Err(Error::NotFound(format!("メモリ {id}")));
        }
        self.memory(id)
    }

    pub fn delete_memory(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM memories WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// すべて消す。消した件数を返す
    pub fn clear_memories(&self) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM memories", [])?)
    }

    /// 会話へ渡すメモリ。新しいものから `budget` 文字に収まる分を選び、古い順に箇条書きにする。なければ None
    pub fn memory_prompt(&self, budget: usize) -> Result<Option<String>> {
        let mut picked = Vec::new();
        let mut used = 0;
        for m in self.list_memories()? {
            let n = m.content.chars().count() + 3;
            if used + n > budget {
                break;
            }
            used += n;
            picked.push(m.content);
        }
        if picked.is_empty() {
            return Ok(None);
        }
        picked.reverse();
        Ok(Some(picked.iter().map(|c| format!("- {c}")).collect::<Vec<_>>().join("\n")))
    }

    /// この会話の発言から覚えたこと（会話の画面に出す）
    pub fn memories_of_conversation(&self, conversation_id: &str) -> Result<Vec<MemoryNote>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, content, message_id FROM memories
             WHERE conversation_id = ?1 AND message_id IS NOT NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map(params![conversation_id], |r| Ok(MemoryNote { id: r.get(0)?, content: r.get(1)?, message_id: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 重なりを見分ける() {
        assert!(is_duplicate("ユーザーは猫を飼っている。", "ユーザーは 猫を飼っている"));
        assert!(is_duplicate("ユーザーは猫を飼っている", "猫を飼っている"), "一方がもう一方を含む");
        assert!(!is_duplicate("ユーザーは猫を飼っている", "ユーザーは犬を飼っている"));
        assert!(!is_duplicate("ユーザーはRustが好き", "Rust"), "短いものは含んでいても別扱い");
        assert!(is_duplicate("ユーザーは Rust が好き", "ユーザーはrustが好き"), "大文字小文字");
    }

    #[test]
    fn 書き足し_直し_消せる() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_memory("  ユーザーは\n週末に登山をする ").unwrap();
        assert_eq!((a.content.as_str(), a.source.as_str()), ("ユーザーは 週末に登山をする", "manual"));
        assert!(s.add_memory("ユーザーは週末に登山をする。").is_err(), "同じ内容");
        assert!(s.add_memory("   ").is_err());
        assert!(s.add_memory(&"長".repeat(MAX_MEMORY_CHARS + 1)).is_err());

        let b = s.update_memory(&a.id, "ユーザーは月に一度登山をする").unwrap();
        assert_eq!(b.content, "ユーザーは月に一度登山をする");
        assert!(b.updated_at >= a.updated_at);
        assert!(matches!(s.update_memory("none", "x"), Err(Error::NotFound(_))));

        s.add_memory("ユーザーはコーヒーより紅茶が好き").unwrap();
        assert_eq!(s.list_memories().unwrap().len(), 2);
        s.delete_memory(&a.id).unwrap();
        assert_eq!(s.list_memories().unwrap().len(), 1);
        assert_eq!(s.clear_memories().unwrap(), 1);
        assert!(s.list_memories().unwrap().is_empty());
    }

    #[test]
    fn 自動で覚えたものは重ねず_会話が消えても残る() {
        let s = Store::open_in_memory().unwrap();
        s.add_memory("ユーザーは猫を飼っている").unwrap();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "猫と暮らしています。最近ギターを始めました").unwrap();
        let added = s
            .add_auto_memories(
                &["猫を飼っている".into(), "ユーザーはギターを始めた".into(), "ユーザーは ギターを始めた。".into(), "  ".into()],
                &c.id,
                &u,
            )
            .unwrap();
        assert_eq!(added.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["ユーザーはギターを始めた"]);
        assert_eq!(added[0].source, "auto");
        assert_eq!(added[0].conversation_title.as_deref(), Some("新しい会話"));

        let notes = s.memories_of_conversation(&c.id).unwrap();
        assert_eq!((notes.len(), notes[0].message_id.as_str()), (1, u.as_str()));

        s.trash_conversation(&c.id).unwrap();
        assert_eq!(s.memory(&added[0].id).unwrap().conversation_title, None, "ゴミ箱の会話の題名は出さない");
        s.delete_conversation_forever(&c.id).unwrap();
        let m = s.memory(&added[0].id).unwrap();
        assert_eq!((m.conversation_id, m.message_id), (None, None));
        assert_eq!(s.list_memories().unwrap().len(), 2, "会話を消してもメモリは残る");
    }

    #[test]
    fn 会話へ渡すのは新しいものから収まる分を古い順に() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.memory_prompt(100).unwrap(), None);
        for (i, text) in ["ユーザーは古いこと", "ユーザーは中くらい", "ユーザーは新しいこと"].iter().enumerate() {
            let m = s.add_memory(text).unwrap();
            s.conn.execute("UPDATE memories SET updated_at = ?2 WHERE id = ?1", params![m.id, i as i64]).unwrap();
        }
        assert_eq!(s.memory_prompt(1000).unwrap().unwrap(), "- ユーザーは古いこと\n- ユーザーは中くらい\n- ユーザーは新しいこと");
        // 1 件 12〜13 文字なので、25 文字なら新しい 2 件まで
        assert_eq!(s.memory_prompt(25).unwrap().unwrap(), "- ユーザーは中くらい\n- ユーザーは新しいこと");
        assert_eq!(s.memory_prompt(5).unwrap(), None);
    }
}
