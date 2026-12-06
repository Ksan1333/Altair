//! 会話とメッセージ。メッセージは parent_id の木で、`active_leaf_id` が表示中の分岐の末端を指す。

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use super::{AgentStep, Attachment, MemoryNote, Store};
use crate::{Error, Result, new_id, now_ms};

/// ゴミ箱に残す期間（F-CONV-07）
pub const TRASH_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub model: String,
    pub preset_id: Option<String>,
    pub active_leaf_id: Option<String>,
    pub pinned: bool,
    pub archived: bool,
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub tags: Vec<String>,
    /// "chat" か "compare"（比較用の会話は一覧・検索に出さない）
    pub kind: String,
    /// この会話でメモリを使うか（使わないときは新しく覚えもしない）
    pub use_memory: bool,
    /// 一時チャット（アプリの中の DB にだけ置き、閉じると消える）
    pub temporary: bool,
    /// 引き継ぎ元の会話
    pub continued_from: Option<String>,
    /// 引き継いだときの要約。生成のたびにシステムプロンプトへ足す
    pub handoff_summary: Option<String>,
    /// エージェントモードの作業フォルダ。None は普通のチャット
    pub workspace: Option<String>,
    /// 書き換えとコマンドを許可を求めずに行う
    pub agent_auto: bool,
}

/// 新しい会話の設定
#[derive(Debug, Clone, PartialEq)]
pub struct ConvOptions {
    pub use_memory: bool,
    pub temporary: bool,
    pub workspace: Option<String>,
    pub agent_auto: bool,
}

impl Default for ConvOptions {
    fn default() -> Self {
        Self { use_memory: true, temporary: false, workspace: None, agent_auto: false }
    }
}

/// 別の会話へのリンク（引き継ぎの前後）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvLink {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub thinking: Option<String>,
    pub model: Option<String>,
    pub params_json: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub tokens_per_sec: Option<f64>,
    pub duration_ms: Option<i64>,
    pub stopped: bool,
    pub created_at: i64,
}

/// 表示中の分岐上の 1 件。兄弟（同じ親を持つメッセージ）の中での位置を添える
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathMessage {
    #[serde(flatten)]
    pub message: Message,
    pub sibling_index: usize,
    pub sibling_count: usize,
    pub prev_sibling_id: Option<String>,
    pub next_sibling_id: Option<String>,
    /// 兄弟の全員（自分を含む、作った順）。兄弟がいなければ空。会話の星図でほかの枝を描くのに使う
    pub siblings: Vec<SiblingInfo>,
    /// 添えた画像とファイル（中身は持たない）
    pub attachments: Vec<Attachment>,
    /// エージェントモードで使った道具
    pub steps: Vec<AgentStep>,
}

/// 分岐の兄弟の 1 件（星図の名前に出す分だけ）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiblingInfo {
    pub id: String,
    pub model: Option<String>,
    /// 本文の最初の 1 行（長ければ 40 字で切る）
    pub preview: String,
}

/// 本文の最初の 1 行。思考（`<think>…</think>`）は飛ばし、長ければ `max` 字で切って「…」を付ける
pub fn preview_line(content: &str, max: usize) -> String {
    let body = content.rsplit_once("</think>").map_or(content, |(_, rest)| rest);
    let line = body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > max {
        let mut cut: String = line.chars().take(max).collect();
        cut.push('…');
        cut
    } else {
        line
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDetail {
    pub conversation: Conversation,
    pub messages: Vec<PathMessage>,
    /// この会話の発言から覚えたこと
    pub memories: Vec<MemoryNote>,
    /// 引き継ぎ元（ゴミ箱にあれば出さない）
    pub continued_from: Option<ConvLink>,
    /// この会話を引き継いだ新しい会話
    pub continued_by: Option<ConvLink>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConvFilter {
    pub tag: Option<String>,
    pub archived: bool,
    pub trash: bool,
}

/// 変更する項目だけを指定する
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConvPatch {
    pub title: Option<String>,
    pub model: Option<String>,
    /// 外側の None は「変えない」、内側の None は「解除」
    #[serde(deserialize_with = "double_option")]
    pub preset_id: Option<Option<String>>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub use_memory: Option<bool>,
    /// 引き継いだ要約を直す（空にすると要約を外す）
    pub handoff_summary: Option<String>,
    /// エージェントモードの「すべて自動」を切り替える
    pub agent_auto: Option<bool>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub message_id: String,
    pub conversation_id: String,
    pub title: String,
    pub role: String,
    pub snippet: String,
    pub created_at: i64,
}

/// アシスタントの応答の入れ物を作るときの値
pub struct NewAssistant<'a> {
    pub conversation_id: &'a str,
    pub parent_id: &'a str,
    pub model: &'a str,
    pub params_json: &'a str,
}

const CONV_COLS: &str = "id, title, model, preset_id, active_leaf_id, pinned, archived, deleted_at, created_at, updated_at, \
                         kind, use_memory, temporary, continued_from, handoff_summary, workspace, agent_auto";
const MSG_COLS: &str = "id, conversation_id, parent_id, role, content, thinking, model, params_json, prompt_tokens, completion_tokens, tokens_per_sec, duration_ms, stopped, created_at";

/// 一覧でタグをつなぐ区切り（タグの名前には出てこない制御文字 U+001F）
const TAG_SEP_CODE: u32 = 0x1f;

/// group_concat でつないだタグを、名前の順（tags_of と同じ BINARY の順）に戻す
fn split_tags(joined: Option<String>) -> Vec<String> {
    let mut tags: Vec<String> = joined
        .map(|j| j.split(char::from_u32(TAG_SEP_CODE).unwrap()).map(str::to_string).collect())
        .unwrap_or_default();
    tags.sort();
    tags
}

fn conv_from_row(r: &Row) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: r.get(0)?,
        title: r.get(1)?,
        model: r.get(2)?,
        preset_id: r.get(3)?,
        active_leaf_id: r.get(4)?,
        pinned: r.get(5)?,
        archived: r.get(6)?,
        deleted_at: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        tags: Vec::new(),
        kind: r.get(10)?,
        use_memory: r.get(11)?,
        temporary: r.get(12)?,
        continued_from: r.get(13)?,
        handoff_summary: r.get(14)?,
        workspace: r.get(15)?,
        agent_auto: r.get(16)?,
    })
}

fn msg_from_row(r: &Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: r.get(3)?,
        content: r.get(4)?,
        thinking: r.get(5)?,
        model: r.get(6)?,
        params_json: r.get(7)?,
        prompt_tokens: r.get(8)?,
        completion_tokens: r.get(9)?,
        tokens_per_sec: r.get(10)?,
        duration_ms: r.get(11)?,
        stopped: r.get(12)?,
        created_at: r.get(13)?,
    })
}

/// 検索語を語ごとに分ける
fn tokens(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_string).collect()
}

/// 該当箇所の前後を切り出す
fn make_snippet(content: &str, tokens: &[String]) -> String {
    const AROUND: usize = 30;
    let chars: Vec<char> = content.chars().collect();
    let lower = content.to_lowercase();
    let at = tokens
        .iter()
        .filter_map(|t| lower.find(&t.to_lowercase()))
        .min()
        .map(|byte| lower[..byte].chars().count())
        .unwrap_or(0);
    let start = at.saturating_sub(AROUND);
    let end = (at + AROUND * 2).min(chars.len());
    let mut s: String = chars[start..end].iter().collect::<String>().replace(['\r', '\n'], " ");
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl Store {
    pub fn create_conversation(&self, model: &str, preset_id: Option<&str>) -> Result<Conversation> {
        self.create_conversation_with(model, preset_id, &ConvOptions::default())
    }

    pub fn create_conversation_with(&self, model: &str, preset_id: Option<&str>, opts: &ConvOptions) -> Result<Conversation> {
        let id = self.insert_conversation(model, preset_id, "chat")?;
        self.conn.execute(
            "UPDATE conversations SET use_memory = ?2, temporary = ?3, workspace = ?4, agent_auto = ?5 WHERE id = ?1",
            params![id, opts.use_memory, opts.temporary, opts.workspace, opts.agent_auto],
        )?;
        self.conversation(&id)
    }

    pub(crate) fn create_conversation_kind(&self, model: &str, preset_id: Option<&str>, kind: &str) -> Result<Conversation> {
        let id = self.insert_conversation(model, preset_id, kind)?;
        self.conversation(&id)
    }

    fn insert_conversation(&self, model: &str, preset_id: Option<&str>, kind: &str) -> Result<String> {
        let id = new_id();
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO conversations (id, model, preset_id, kind, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![id, model, preset_id, kind, now],
        )?;
        Ok(id)
    }

    /// 長い会話の続きを作る（[`crate::chat::handoff`]）。モデル・プリセット・タグ・メモリの設定は元の会話から引き継ぐ
    pub fn create_continuation(&mut self, from: &Conversation, title: &str, summary: &str) -> Result<Conversation> {
        let next = self.create_conversation_with(
            &from.model,
            from.preset_id.as_deref(),
            &ConvOptions {
                use_memory: from.use_memory,
                temporary: from.temporary,
                workspace: from.workspace.clone(),
                agent_auto: from.agent_auto,
            },
        )?;
        self.conn.execute(
            "UPDATE conversations SET title = ?2, continued_from = ?3, handoff_summary = ?4 WHERE id = ?1",
            params![next.id, title, from.id, summary],
        )?;
        if !from.tags.is_empty() {
            self.update_conversation(&next.id, &ConvPatch { tags: Some(from.tags.clone()), ..Default::default() })?;
        }
        self.conversation(&next.id)
    }

    pub fn has_conversation(&self, id: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM conversations WHERE id = ?1", params![id], |_| Ok(())).optional()?.is_some())
    }

    pub fn has_message(&self, id: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM messages WHERE id = ?1", params![id], |_| Ok(())).optional()?.is_some())
    }

    /// この DB にある添付か（添付の ID から保存先を選ぶとき）
    pub fn has_attachment(&self, id: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM attachments WHERE id = ?1", params![id], |_| Ok(())).optional()?.is_some())
    }

    /// 会話の発言 ID（一時チャットを閉じるとき、生成中のものを止めるため）
    pub fn message_ids_of(&self, conversation_id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT id FROM messages WHERE conversation_id = ?1")?;
        let rows = st.query_map(params![conversation_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn link(&self, sql: &str, id: &str) -> Result<Option<ConvLink>> {
        Ok(self
            .conn
            .query_row(sql, params![id], |r| Ok(ConvLink { id: r.get(0)?, title: r.get(1)? }))
            .optional()?)
    }

    fn tags_of(&self, id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached(
            "SELECT t.name FROM conversation_tags ct JOIN tags t ON t.id = ct.tag_id WHERE ct.conversation_id = ?1 ORDER BY t.name",
        )?;
        let rows = st.query_map(params![id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn conversation(&self, id: &str) -> Result<Conversation> {
        let mut c = self
            .conn
            .query_row(&format!("SELECT {CONV_COLS} FROM conversations WHERE id = ?1"), params![id], conv_from_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("会話 {id}")))?;
        c.tags = self.tags_of(id)?;
        Ok(c)
    }

    /// 会話一覧。ピン留めを先に、あとは更新日時の新しい順（F-CONV-01）。
    /// タグは会話ごとに引き直さず、JOIN して 1 回の問い合わせでまとめて取る
    pub fn list_conversations(&self, f: &ConvFilter) -> Result<Vec<Conversation>> {
        let cols = CONV_COLS.split(',').map(|c| format!("c.{}", c.trim())).collect::<Vec<_>>().join(", ");
        let mut sql = format!(
            "SELECT {cols}, group_concat(t.name, char({TAG_SEP_CODE})) FROM conversations c \
             LEFT JOIN conversation_tags ct ON ct.conversation_id = c.id LEFT JOIN tags t ON t.id = ct.tag_id \
             WHERE c.kind = 'chat'"
        );
        let mut args: Vec<Value> = Vec::new();
        if f.trash {
            sql.push_str(" AND c.deleted_at IS NOT NULL");
        } else {
            sql.push_str(" AND c.deleted_at IS NULL AND c.archived = ?");
            args.push(Value::Integer(f.archived as i64));
        }
        if let Some(tag) = &f.tag {
            sql.push_str(
                " AND EXISTS (SELECT 1 FROM conversation_tags ft JOIN tags fn ON fn.id = ft.tag_id WHERE ft.conversation_id = c.id AND fn.name = ?)",
            );
            args.push(Value::Text(tag.clone()));
        }
        sql.push_str(" GROUP BY c.id");
        sql.push_str(if f.trash { " ORDER BY c.deleted_at DESC" } else { " ORDER BY c.pinned DESC, c.updated_at DESC" });
        let mut st = self.conn.prepare(&sql)?;
        let tags_col = CONV_COLS.split(',').count();
        let list: Vec<Conversation> = st
            .query_map(params_from_iter(args), |r| {
                let mut c = conv_from_row(r)?;
                c.tags = split_tags(r.get::<_, Option<String>>(tags_col)?);
                Ok(c)
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(list)
    }

    pub fn list_tags(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT t.name FROM tags t JOIN conversation_tags ct ON ct.tag_id = t.id
             JOIN conversations c ON c.id = ct.conversation_id WHERE c.deleted_at IS NULL ORDER BY t.name",
        )?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_conversation(&mut self, id: &str, p: &ConvPatch) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(v) = &p.title {
            tx.execute("UPDATE conversations SET title = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = &p.model {
            tx.execute("UPDATE conversations SET model = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = &p.preset_id {
            tx.execute("UPDATE conversations SET preset_id = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = p.pinned {
            tx.execute("UPDATE conversations SET pinned = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = p.archived {
            tx.execute("UPDATE conversations SET archived = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = p.use_memory {
            tx.execute("UPDATE conversations SET use_memory = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = p.agent_auto {
            tx.execute("UPDATE conversations SET agent_auto = ?2 WHERE id = ?1", params![id, v])?;
        }
        if let Some(v) = &p.handoff_summary {
            let v = v.trim();
            tx.execute("UPDATE conversations SET handoff_summary = ?2 WHERE id = ?1", params![id, (!v.is_empty()).then_some(v)])?;
        }
        if let Some(tags) = &p.tags {
            tx.execute("DELETE FROM conversation_tags WHERE conversation_id = ?1", params![id])?;
            for name in tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
                tx.execute(
                    "INSERT INTO tags (id, name) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING",
                    params![new_id(), name],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO conversation_tags (conversation_id, tag_id) SELECT ?1, id FROM tags WHERE name = ?2",
                    params![id, name],
                )?;
            }
            tx.execute(
                "DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM conversation_tags)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn touch(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
        Ok(())
    }

    /// ゴミ箱へ移す（F-CONV-07）
    pub fn trash_conversation(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE conversations SET deleted_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
        Ok(())
    }

    pub fn restore_conversation(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE conversations SET deleted_at = NULL WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_conversation_forever(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 期限の切れたゴミ箱を消す。消した件数を返す
    pub fn purge_trash(&self, now: i64) -> Result<usize> {
        let limit = now - TRASH_DAYS * 24 * 60 * 60 * 1000;
        Ok(self.conn.execute("DELETE FROM conversations WHERE deleted_at IS NOT NULL AND deleted_at < ?1", params![limit])?)
    }

    pub fn message(&self, id: &str) -> Result<Message> {
        self.conn
            .query_row(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"), params![id], msg_from_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("メッセージ {id}")))
    }

    pub fn messages_of(&self, conversation_id: &str) -> Result<Vec<Message>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {MSG_COLS} FROM messages WHERE conversation_id = ?1 ORDER BY created_at, id"
        ))?;
        let rows = st.query_map(params![conversation_id], msg_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_user_message(&self, conversation_id: &str, parent_id: Option<&str>, content: &str) -> Result<String> {
        if let Some(pid) = parent_id {
            let parent = self.message(pid)?;
            if parent.conversation_id != conversation_id {
                return Err(Error::Invalid("別の会話のメッセージには続けられません".into()));
            }
        }
        let id = new_id();
        self.conn.execute(
            "INSERT INTO messages (id, conversation_id, parent_id, role, content, created_at) VALUES (?1, ?2, ?3, 'user', ?4, ?5)",
            params![id, conversation_id, parent_id, content, now_ms()],
        )?;
        self.set_active_leaf(conversation_id, &id)?;
        Ok(id)
    }

    /// 生成の前に応答の入れ物を作る。`stopped = 1` で始めて、完了したら 0 にする。
    /// こうしておくと、異常終了しても「途中で止まった応答」として残る（SPEC §10）
    pub fn add_assistant_placeholder(&self, a: &NewAssistant) -> Result<String> {
        let id = new_id();
        self.conn.execute(
            "INSERT INTO messages (id, conversation_id, parent_id, role, content, model, params_json, stopped, created_at)
             VALUES (?1, ?2, ?3, 'assistant', '', ?4, ?5, 1, ?6)",
            params![id, a.conversation_id, a.parent_id, a.model, a.params_json, now_ms()],
        )?;
        self.set_active_leaf(a.conversation_id, &id)?;
        Ok(id)
    }

    /// 生成途中の内容を保存する
    pub fn save_partial(&self, message_id: &str, content: &str, thinking: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET content = ?2, thinking = ?3 WHERE id = ?1",
            params![message_id, content, (!thinking.is_empty()).then_some(thinking)],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_message(
        &self,
        message_id: &str,
        content: &str,
        thinking: &str,
        stats: &crate::engine::ChatStats,
        stopped: bool,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET content = ?2, thinking = ?3, prompt_tokens = ?4, completion_tokens = ?5,
             tokens_per_sec = ?6, duration_ms = ?7, stopped = ?8 WHERE id = ?1",
            params![
                message_id,
                content,
                (!thinking.is_empty()).then_some(thinking),
                stats.prompt_tokens as i64,
                stats.completion_tokens as i64,
                stats.tps,
                stats.duration_ms as i64,
                stopped,
            ],
        )?;
        let conv: String =
            self.conn.query_row("SELECT conversation_id FROM messages WHERE id = ?1", params![message_id], |r| r.get(0))?;
        self.touch(&conv)
    }

    /// 応答が 1 文字もないまま失敗したとき、入れ物を消して親へ戻す
    pub fn discard_empty_assistant(&self, message_id: &str) -> Result<()> {
        let m = self.message(message_id)?;
        // 比較の記録が指していることがある（外部キーで消せなくなる）
        self.conn.execute("UPDATE compare_runs SET left_message_id = NULL WHERE left_message_id = ?1", params![message_id])?;
        self.conn.execute("UPDATE compare_runs SET right_message_id = NULL WHERE right_message_id = ?1", params![message_id])?;
        self.conn.execute("DELETE FROM messages WHERE id = ?1", params![message_id])?;
        // 比較用の会話は一覧に出ないので、応答がなければ残しておく意味がない
        let deleted = self.conn.execute(
            "DELETE FROM conversations WHERE id = ?1 AND kind = 'compare'",
            params![m.conversation_id],
        )?;
        if deleted == 0
            && let Some(parent) = m.parent_id
        {
            self.set_active_leaf(&m.conversation_id, &parent)?;
        }
        Ok(())
    }

    pub fn set_active_leaf(&self, conversation_id: &str, leaf: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE conversations SET active_leaf_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![conversation_id, leaf, now_ms()],
        )?;
        Ok(())
    }

    /// このメッセージから新しい方の子をたどった末端
    fn descend_latest(&self, message_id: &str) -> Result<String> {
        let mut cur = message_id.to_string();
        let mut st = self
            .conn
            .prepare_cached("SELECT id FROM messages WHERE parent_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1")?;
        while let Some(next) = st.query_row(params![cur], |r| r.get::<_, String>(0)).optional()? {
            cur = next;
        }
        Ok(cur)
    }

    /// 表示する分岐を切り替える（F-CHAT-06）。検索結果へのジャンプにも使う
    pub fn switch_branch(&self, message_id: &str) -> Result<()> {
        let m = self.message(message_id)?;
        let leaf = self.descend_latest(message_id)?;
        self.conn.execute("UPDATE conversations SET active_leaf_id = ?2 WHERE id = ?1", params![m.conversation_id, leaf])?;
        Ok(())
    }

    /// 根から `leaf` までの経路（根が先頭）
    pub fn path_to(&self, leaf: &str) -> Result<Vec<Message>> {
        let mut path = Vec::new();
        let mut cur = Some(leaf.to_string());
        while let Some(id) = cur {
            let m = self.message(&id)?;
            cur = m.parent_id.clone();
            path.push(m);
        }
        path.reverse();
        Ok(path)
    }

    /// 会話と、表示中の分岐のメッセージ（F-CHAT-06 の兄弟の情報つき）
    pub fn conversation_detail(&self, id: &str) -> Result<ConversationDetail> {
        let conversation = self.conversation(id)?;
        let all = self.messages_of(id)?;
        let mut attachments = self.attachments_of_conversation(id)?;
        let mut steps = self.steps_of_conversation(id)?;
        let continued_from = match &conversation.continued_from {
            Some(from) => self.link("SELECT id, title FROM conversations WHERE id = ?1 AND deleted_at IS NULL", from)?,
            None => None,
        };
        let continued_by = self.link(
            "SELECT id, title FROM conversations WHERE continued_from = ?1 AND deleted_at IS NULL ORDER BY created_at DESC LIMIT 1",
            id,
        )?;
        let mut by_id: HashMap<&str, &Message> = HashMap::new();
        let mut children: HashMap<Option<&str>, Vec<&str>> = HashMap::new();
        for m in &all {
            by_id.insert(&m.id, m);
            children.entry(m.parent_id.as_deref()).or_default().push(&m.id);
        }
        // 指す先がなければ最新のメッセージを見せる
        let leaf = conversation
            .active_leaf_id
            .as_deref()
            .filter(|l| by_id.contains_key(l))
            .or(all.last().map(|m| m.id.as_str()));
        let mut path: Vec<&Message> = Vec::new();
        let mut cur = leaf;
        while let Some(i) = cur {
            let Some(m) = by_id.get(i) else { break };
            path.push(m);
            cur = m.parent_id.as_deref();
        }
        path.reverse();
        let messages = path
            .into_iter()
            .map(|m| {
                let sib = children.get(&m.parent_id.as_deref()).cloned().unwrap_or_default();
                let idx = sib.iter().position(|s| *s == m.id).unwrap_or(0);
                PathMessage {
                    message: m.clone(),
                    sibling_index: idx,
                    sibling_count: sib.len(),
                    prev_sibling_id: idx.checked_sub(1).and_then(|i| sib.get(i)).map(|s| s.to_string()),
                    next_sibling_id: sib.get(idx + 1).map(|s| s.to_string()),
                    siblings: if sib.len() > 1 {
                        sib.iter()
                            .filter_map(|s| by_id.get(s))
                            .map(|s| SiblingInfo { id: s.id.clone(), model: s.model.clone(), preview: preview_line(&s.content, 40) })
                            .collect()
                    } else {
                        Vec::new()
                    },
                    attachments: attachments.remove(&m.id).unwrap_or_default(),
                    steps: steps.remove(&m.id).unwrap_or_default(),
                }
            })
            .collect();
        let memories = self.memories_of_conversation(id)?;
        Ok(ConversationDetail { conversation, messages, memories, continued_from, continued_by })
    }

    /// 全文検索（F-CONV-03）。
    /// trigram は 3 文字以上の語にしか効かないので、2 文字以下の語を含むときは LIKE で探す
    /// （日本語は「東京」のような 2 文字の検索が多い）。
    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>> {
        let toks = tokens(query);
        if toks.is_empty() {
            return Ok(Vec::new());
        }
        let base = "SELECT m.id, m.conversation_id, c.title, m.role, m.content, m.created_at
                    FROM messages m JOIN conversations c ON c.id = m.conversation_id";
        let visible = "c.deleted_at IS NULL AND c.kind = 'chat'";
        let (sql, args): (String, Vec<String>) = if toks.iter().all(|t| t.chars().count() >= 3) {
            let fts = toks.iter().map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect::<Vec<_>>().join(" AND ");
            (
                format!(
                    "{base} JOIN messages_fts f ON f.rowid = m.rowid
                     WHERE messages_fts MATCH ?1 AND {visible} ORDER BY m.created_at DESC LIMIT 50"
                ),
                vec![fts],
            )
        } else {
            let likes = (1..=toks.len()).map(|i| format!("m.content LIKE ?{i} ESCAPE '\\'")).collect::<Vec<_>>().join(" AND ");
            (
                format!("{base} WHERE {likes} AND {visible} ORDER BY m.created_at DESC LIMIT 50"),
                toks.iter().map(|t| format!("%{}%", escape_like(t))).collect(),
            )
        };
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = st.query_map(params_from_iter(args), |r| {
            let content: String = r.get(4)?;
            Ok(SearchHit {
                message_id: r.get(0)?,
                conversation_id: r.get(1)?,
                title: r.get(2)?,
                role: r.get(3)?,
                snippet: make_snippet(&content, &toks),
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ChatStats;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn assistant(s: &Store, conv: &str, parent: &str, text: &str) -> String {
        let id = s
            .add_assistant_placeholder(&NewAssistant { conversation_id: conv, parent_id: parent, model: "m", params_json: "{}" })
            .unwrap();
        s.finish_message(&id, text, "", &ChatStats::default(), false).unwrap();
        id
    }

    #[test]
    fn 会話の木をたどって表示する() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u1 = s.add_user_message(&c.id, None, "質問1").unwrap();
        let a1 = assistant(&s, &c.id, &u1, "回答1");
        let u2 = s.add_user_message(&c.id, Some(&a1), "質問2").unwrap();
        let a2 = assistant(&s, &c.id, &u2, "回答2");
        let d = s.conversation_detail(&c.id).unwrap();
        let ids: Vec<_> = d.messages.iter().map(|m| m.message.id.as_str()).collect();
        assert_eq!(ids, vec![u1.as_str(), a1.as_str(), u2.as_str(), a2.as_str()]);
        assert_eq!(d.conversation.active_leaf_id.as_deref(), Some(a2.as_str()));
        assert!(d.messages.iter().all(|m| m.sibling_count == 1));
    }

    #[test]
    fn 再生成は分岐として残り切り替えられる() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "質問").unwrap();
        let a1 = assistant(&s, &c.id, &u, "回答A");
        let a2 = assistant(&s, &c.id, &u, "回答B");
        let last = |s: &Store| s.conversation_detail(&c.id).unwrap().messages.last().unwrap().clone();

        let m = last(&s);
        assert_eq!(m.message.id, a2);
        assert_eq!((m.sibling_index, m.sibling_count), (1, 2));
        assert_eq!(m.prev_sibling_id.as_deref(), Some(a1.as_str()));
        assert_eq!(m.next_sibling_id, None);

        s.switch_branch(&a1).unwrap();
        let m = last(&s);
        assert_eq!(m.message.content, "回答A");
        assert_eq!(m.next_sibling_id.as_deref(), Some(a2.as_str()));
    }

    #[test]
    fn 兄弟の一覧を星図のために添える() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "質問").unwrap();
        let a1 = assistant(&s, &c.id, &u, "回答A");
        let a2 = assistant(&s, &c.id, &u, "回答B");
        let d = s.conversation_detail(&c.id).unwrap();
        // 分岐のない発言には付けない
        assert!(d.messages[0].siblings.is_empty());
        let sib = &d.messages[1].siblings;
        assert_eq!(sib.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec![a1.as_str(), a2.as_str()]);
        assert_eq!((sib[0].model.as_deref(), sib[0].preview.as_str()), (Some("m"), "回答A"));
    }

    #[test]
    fn 本文の最初の1行を短く取る() {
        assert_eq!(preview_line("\n\n  2 つ目を、もっと  不気味にして。\n次の行", 40), "2 つ目を、もっと 不気味にして。");
        assert_eq!(preview_line("<think>考える</think>\n答えです", 40), "答えです");
        assert_eq!(preview_line("あいうえおかきくけこ", 4), "あいうえ…");
        assert_eq!(preview_line("   ", 40), "");
    }

    #[test]
    fn 編集は同じ親の新しい枝になる() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u1 = s.add_user_message(&c.id, None, "元の質問").unwrap();
        let a1 = assistant(&s, &c.id, &u1, "元の回答");
        let u1b = s.add_user_message(&c.id, None, "直した質問").unwrap();
        let d = s.conversation_detail(&c.id).unwrap();
        assert_eq!(d.messages.len(), 1);
        assert_eq!(d.messages[0].message.id, u1b);
        assert_eq!(d.messages[0].sibling_count, 2);

        // 元の枝に戻ると、末端の回答まで出る
        s.switch_branch(&u1).unwrap();
        let d = s.conversation_detail(&c.id).unwrap();
        assert_eq!(d.messages.last().unwrap().message.id, a1);
    }

    #[test]
    fn 別の会話のメッセージには続けられない() {
        let s = store();
        let c1 = s.create_conversation("m", None).unwrap();
        let c2 = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c1.id, None, "x").unwrap();
        assert!(s.add_user_message(&c2.id, Some(&u), "y").is_err());
    }

    #[test]
    fn 入れ物は完了するまで停止扱い() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "q").unwrap();
        let id = s
            .add_assistant_placeholder(&NewAssistant { conversation_id: &c.id, parent_id: &u, model: "m", params_json: "{}" })
            .unwrap();
        s.save_partial(&id, "途中まで", "考え中").unwrap();
        // ここで落ちても、途中までと stopped = 1 が残る
        let m = s.message(&id).unwrap();
        assert!(m.stopped);
        assert_eq!((m.content.as_str(), m.thinking.as_deref()), ("途中まで", Some("考え中")));

        s.finish_message(&id, "完成", "", &ChatStats { prompt_tokens: 3, completion_tokens: 5, tps: 10.0, duration_ms: 500, limit_reached: false }, false)
            .unwrap();
        let m = s.message(&id).unwrap();
        assert!(!m.stopped);
        assert_eq!((m.prompt_tokens, m.completion_tokens, m.duration_ms), (Some(3), Some(5), Some(500)));
    }

    #[test]
    fn 空のまま失敗したら入れ物を消して親へ戻す() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "q").unwrap();
        let id = s
            .add_assistant_placeholder(&NewAssistant { conversation_id: &c.id, parent_id: &u, model: "m", params_json: "{}" })
            .unwrap();
        s.discard_empty_assistant(&id).unwrap();
        let d = s.conversation_detail(&c.id).unwrap();
        assert_eq!(d.messages.len(), 1);
        assert_eq!(d.conversation.active_leaf_id.as_deref(), Some(u.as_str()));
    }

    #[test]
    fn 一覧はピン留めが先で更新順() {
        let s = store();
        let a = s.create_conversation("m", None).unwrap();
        let b = s.create_conversation("m", None).unwrap();
        let c = s.create_conversation("m", None).unwrap();
        for (id, t) in [(&a.id, 100), (&b.id, 300), (&c.id, 200)] {
            s.conn.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![id, t]).unwrap();
        }
        let mut s = s;
        s.update_conversation(&a.id, &ConvPatch { pinned: Some(true), ..Default::default() }).unwrap();
        let ids: Vec<_> = s.list_conversations(&ConvFilter::default()).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![a.id.clone(), b.id.clone(), c.id.clone()]);

        s.update_conversation(&b.id, &ConvPatch { archived: Some(true), ..Default::default() }).unwrap();
        assert_eq!(s.list_conversations(&ConvFilter::default()).unwrap().len(), 2);
        let archived = s.list_conversations(&ConvFilter { archived: true, ..Default::default() }).unwrap();
        assert_eq!(archived[0].id, b.id);
    }

    #[test]
    fn 一覧のタグは会話ごとに名前の順でそろう() {
        let mut s = store();
        let a = s.create_conversation("m", None).unwrap();
        let b = s.create_conversation("m", None).unwrap();
        let c = s.create_conversation("m", None).unwrap();
        s.update_conversation(&a.id, &ConvPatch { tags: Some(vec!["z".into(), "a,b".into(), "あ".into(), "B".into()]), ..Default::default() })
            .unwrap();
        s.update_conversation(&b.id, &ConvPatch { tags: Some(vec!["a,b".into()]), ..Default::default() }).unwrap();
        let list = s.list_conversations(&ConvFilter::default()).unwrap();
        assert_eq!(list.len(), 3, "タグを JOIN しても会話は重ならない");
        for conv in &list {
            assert_eq!(conv.tags, s.conversation(&conv.id).unwrap().tags, "1 件ずつ読んだときと同じ");
        }
        let by_id = |id: &str| list.iter().find(|x| x.id == id).unwrap().tags.clone();
        assert_eq!(by_id(&a.id), vec!["B", "a,b", "z", "あ"]);
        assert_eq!(by_id(&b.id), vec!["a,b"]);
        assert!(by_id(&c.id).is_empty());
    }

    #[test]
    fn タグで絞り込み使われなくなったタグは消える() {
        let mut s = store();
        let a = s.create_conversation("m", None).unwrap();
        let b = s.create_conversation("m", None).unwrap();
        s.update_conversation(&a.id, &ConvPatch { tags: Some(vec!["検証".into(), " 日本語 ".into(), "".into()]), ..Default::default() })
            .unwrap();
        s.update_conversation(&b.id, &ConvPatch { tags: Some(vec!["検証".into()]), ..Default::default() }).unwrap();
        assert_eq!(s.conversation(&a.id).unwrap().tags, vec!["日本語", "検証"]);
        let hit = s.list_conversations(&ConvFilter { tag: Some("日本語".into()), ..Default::default() }).unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].id, a.id);
        assert_eq!(hit[0].tags, vec!["日本語", "検証"], "絞り込んでも、その会話のタグは全部返す");
        s.update_conversation(&a.id, &ConvPatch { tags: Some(vec![]), ..Default::default() }).unwrap();
        assert_eq!(s.list_tags().unwrap(), vec!["検証"]);
    }

    #[test]
    fn プリセットの解除と未指定を区別する() {
        let p: ConvPatch = serde_json::from_str(r#"{"title":"x"}"#).unwrap();
        assert_eq!(p.preset_id, None);
        let p: ConvPatch = serde_json::from_str(r#"{"presetId":null}"#).unwrap();
        assert_eq!(p.preset_id, Some(None));
        let p: ConvPatch = serde_json::from_str(r#"{"presetId":"a"}"#).unwrap();
        assert_eq!(p.preset_id, Some(Some("a".into())));
    }

    #[test]
    fn ゴミ箱は30日で消える_本文の検索索引も消える() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "ゴミ箱のテスト本文").unwrap();
        assistant(&s, &c.id, &u, "応答");
        s.trash_conversation(&c.id).unwrap();
        assert!(s.list_conversations(&ConvFilter::default()).unwrap().is_empty());
        assert_eq!(s.list_conversations(&ConvFilter { trash: true, ..Default::default() }).unwrap().len(), 1);
        assert!(s.search("ゴミ箱のテスト").unwrap().is_empty(), "ゴミ箱の会話は検索に出ない");

        s.restore_conversation(&c.id).unwrap();
        assert_eq!(s.search("ゴミ箱のテスト").unwrap().len(), 1);
        s.trash_conversation(&c.id).unwrap();

        let deleted_at = s.conversation(&c.id).unwrap().deleted_at.unwrap();
        let day = 24 * 60 * 60 * 1000;
        assert_eq!(s.purge_trash(deleted_at + 29 * day).unwrap(), 0);
        assert_eq!(s.purge_trash(deleted_at + 31 * day).unwrap(), 1);
        assert_eq!(s.messages_of(&c.id).unwrap().len(), 0, "メッセージも消える");
        // 索引の中身が残っていないことを、索引の整合性検査で確かめる
        s.conn.execute("INSERT INTO messages_fts(messages_fts) VALUES('integrity-check')", []).unwrap();
    }

    #[test]
    fn 検索は日本語の3文字以上も2文字以下も見つける() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        s.add_user_message(&c.id, None, "東京タワーの高さを教えてください").unwrap();
        s.add_user_message(&c.id, None, "Rust の所有権 100% 理解").unwrap();
        assert_eq!(s.search("東京タワー").unwrap().len(), 1);
        assert_eq!(s.search("東京").unwrap().len(), 1, "2 文字");
        assert_eq!(s.search("塔").unwrap().len(), 0);
        assert_eq!(s.search("東京 高さ").unwrap().len(), 1, "複数の語");
        assert_eq!(s.search("東京 所有権").unwrap().len(), 0, "両方を含むものだけ");
        assert_eq!(s.search("rust").unwrap().len(), 1, "大文字小文字を区別しない");
        assert_eq!(s.search("0%").unwrap().len(), 1, "% を文字として扱う");
        assert_eq!(s.search("  ").unwrap().len(), 0);
        assert_eq!(s.search("\"壊れた クエリ").unwrap().len(), 0, "FTS の構文として解釈させない");
    }

    #[test]
    fn 検索の切り抜きは該当箇所の周辺() {
        let long = format!("{}目印{}", "あ".repeat(100), "い".repeat(100));
        let snip = make_snippet(&long, &["目印".to_string()]);
        assert!(snip.starts_with('…') && snip.ends_with('…') && snip.contains("目印"), "{snip}");
        assert_eq!(make_snippet("短い\n文", &["短い".to_string()]), "短い 文");
    }

    #[test]
    fn 更新で索引も追いつく() {
        let s = store();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "q").unwrap();
        let id = s
            .add_assistant_placeholder(&NewAssistant { conversation_id: &c.id, parent_id: &u, model: "m", params_json: "{}" })
            .unwrap();
        s.save_partial(&id, "はじめの内容", "").unwrap();
        s.save_partial(&id, "あとの内容です", "").unwrap();
        assert!(s.search("はじめの").unwrap().is_empty());
        assert_eq!(s.search("あとの内容").unwrap()[0].message_id, id);
    }

    /// SPEC §10: 1 万メッセージで 300ms 以内
    #[test]
    fn 一万件でも検索は300ms以内() {
        let dir = super::super::testutil::temp_dir("perf");
        let mut s = Store::open(&dir.join("iori.db")).unwrap();
        let c = s.create_conversation("m", None).unwrap();
        let tx = s.conn.transaction().unwrap();
        for i in 0..10_000 {
            tx.execute(
                "INSERT INTO messages (id, conversation_id, role, content, created_at) VALUES (?1, ?2, 'user', ?3, ?4)",
                params![
                    new_id(),
                    c.id,
                    format!("{i} 番目のメッセージです。吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。"),
                    i
                ],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        for q in ["見当がつかぬ", "猫"] {
            let started = std::time::Instant::now();
            let hits = s.search(q).unwrap();
            let elapsed = started.elapsed();
            assert_eq!(hits.len(), 50, "{q}");
            eprintln!("search({q}) {elapsed:?}");
            // CI やデバッグビルドの揺れを見込んで、デバッグでは緩める
            let limit = if cfg!(debug_assertions) { 1500 } else { 300 };
            assert!(elapsed.as_millis() < limit, "{q}: {elapsed:?}");
        }
    }
}
