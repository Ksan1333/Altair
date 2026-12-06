//! 発言に添えた画像とファイル。画像は base64 のまま、ファイルは画面で取り出した文字を保存する。
//! 縮小と文字の取り出しは画面（WebView）で行い、ここでは形を確かめて保存するだけ。

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::{Error, Result, new_id, now_ms};

/// 1 件の発言に添えられる数
pub const MAX_ATTACHMENTS: usize = 10;
/// 画像の大きさ（base64 の文字数）。画面で長い辺 1600px に縮めるので、普通は 1MB もない
pub const MAX_IMAGE_BASE64: usize = 16 * 1024 * 1024;
/// ファイルから取り出した文字の数
pub const MAX_FILE_CHARS: usize = 1_000_000;

/// 表示用の情報（中身は持たない。画像は縮小画像だけ）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub message_id: String,
    /// "image" か "file"
    pub kind: String,
    pub name: String,
    pub mime: String,
    /// 元のファイルの大きさ（バイト）
    pub size: i64,
    /// 縮小画像（data URL）。ファイルにはない
    pub thumb: Option<String>,
    /// ファイルから取り出した文字の数。画像にはない
    pub chars: Option<i64>,
}

/// 画面から受け取る添付
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAttachment {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub mime: String,
    /// 画像は base64（data URL の前置きなし）、ファイルは取り出した文字
    pub data: String,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub size: i64,
}

/// 中身つき（大きな画像を見るときと、エンジンへ渡すとき）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentData {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub mime: String,
    pub data: String,
}

fn is_base64(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// 保存する前に形を確かめる。名前は前後の空白を除き、長すぎれば切る
pub fn validate(items: &[NewAttachment]) -> Result<Vec<NewAttachment>> {
    if items.len() > MAX_ATTACHMENTS {
        return Err(Error::Invalid(format!("添付は 1 回に {MAX_ATTACHMENTS} 個までです")));
    }
    items
        .iter()
        .map(|a| {
            let name: String = a.name.trim().chars().take(200).collect();
            let name = if name.is_empty() { "無題".to_string() } else { name };
            match a.kind.as_str() {
                "image" => {
                    if !is_base64(&a.data) {
                        return Err(Error::Invalid(format!("画像「{name}」の形式が正しくありません")));
                    }
                    if a.data.len() > MAX_IMAGE_BASE64 {
                        return Err(Error::Invalid(format!("画像「{name}」が大きすぎます")));
                    }
                    // 縮小画像は画面にそのまま出すので、画像の data URL だけを受け付ける
                    if a.thumb.as_deref().is_some_and(|t| !t.starts_with("data:image/")) {
                        return Err(Error::Invalid(format!("画像「{name}」の縮小画像の形式が正しくありません")));
                    }
                }
                "file" => {
                    if a.data.trim().is_empty() {
                        return Err(Error::Invalid(format!("「{name}」から文字を取り出せませんでした")));
                    }
                    if a.data.chars().count() > MAX_FILE_CHARS {
                        return Err(Error::Invalid(format!("「{name}」の文字が多すぎます（{MAX_FILE_CHARS} 文字まで）")));
                    }
                }
                other => return Err(Error::Invalid(format!("添付の種類が正しくありません: {other}"))),
            }
            Ok(NewAttachment {
                kind: a.kind.clone(),
                name,
                mime: a.mime.chars().take(100).collect(),
                data: a.data.clone(),
                thumb: if a.kind == "image" { a.thumb.clone() } else { None },
                size: a.size.max(0),
            })
        })
        .collect()
}

impl Store {
    /// 確かめ済みの添付を保存する（[`validate`] を通したもの）。すでにある添付の後ろに並べる
    pub(crate) fn insert_attachments(&self, message_id: &str, items: &[NewAttachment]) -> Result<()> {
        let now = now_ms();
        let start: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM attachments WHERE message_id = ?1",
            params![message_id],
            |r| r.get(0),
        )?;
        let mut st = self.conn.prepare_cached(
            "INSERT INTO attachments (id, message_id, kind, name, mime, data, thumb, size, position, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for (i, a) in items.iter().enumerate() {
            st.execute(params![new_id(), message_id, a.kind, a.name, a.mime, a.data, a.thumb, a.size, start + i as i64, now])?;
        }
        Ok(())
    }

    pub fn attachment_count(&self, message_id: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row("SELECT count(*) FROM attachments WHERE message_id = ?1", params![message_id], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// 添付を別の発言へ写す（添付のある発言を編集して送り直すとき）
    pub fn copy_attachments(&self, from_message: &str, to_message: &str) -> Result<()> {
        let mut st = self.conn.prepare_cached(
            "INSERT INTO attachments (id, message_id, kind, name, mime, data, thumb, size, position, created_at)
             SELECT ?3 || '-' || position, ?2, kind, name, mime, data, thumb, size, position, ?4
             FROM attachments WHERE message_id = ?1 ORDER BY position",
        )?;
        st.execute(params![from_message, to_message, new_id(), now_ms()])?;
        Ok(())
    }

    /// 会話のすべての発言の添付（発言 ID ごと、並び順）
    pub fn attachments_of_conversation(&self, conversation_id: &str) -> Result<HashMap<String, Vec<Attachment>>> {
        let mut st = self.conn.prepare_cached(
            "SELECT a.id, a.message_id, a.kind, a.name, a.mime, a.size, a.thumb,
                    CASE WHEN a.kind = 'file' THEN length(a.data) END
             FROM attachments a JOIN messages m ON m.id = a.message_id
             WHERE m.conversation_id = ?1 ORDER BY a.message_id, a.position",
        )?;
        let rows = st.query_map(params![conversation_id], |r| {
            Ok(Attachment {
                id: r.get(0)?,
                message_id: r.get(1)?,
                kind: r.get(2)?,
                name: r.get(3)?,
                mime: r.get(4)?,
                size: r.get(5)?,
                thumb: r.get(6)?,
                chars: r.get(7)?,
            })
        })?;
        let mut out: HashMap<String, Vec<Attachment>> = HashMap::new();
        for a in rows {
            let a = a?;
            out.entry(a.message_id.clone()).or_default().push(a);
        }
        Ok(out)
    }

    /// 1 件の発言の添付を中身ごと（エンジンへ渡すとき）
    pub fn attachment_data_of_message(&self, message_id: &str) -> Result<Vec<AttachmentData>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT id, kind, name, mime, data FROM attachments WHERE message_id = ?1 ORDER BY position")?;
        let rows = st.query_map(params![message_id], |r| {
            Ok(AttachmentData { id: r.get(0)?, kind: r.get(1)?, name: r.get(2)?, mime: r.get(3)?, data: r.get(4)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn attachment_data(&self, id: &str) -> Result<AttachmentData> {
        self.conn
            .query_row("SELECT id, kind, name, mime, data FROM attachments WHERE id = ?1", params![id], |r| {
                Ok(AttachmentData { id: r.get(0)?, kind: r.get(1)?, name: r.get(2)?, mime: r.get(3)?, data: r.get(4)? })
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("添付 {id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(name: &str) -> NewAttachment {
        NewAttachment {
            kind: "image".into(),
            name: name.into(),
            mime: "image/png".into(),
            data: "iVBORw0KGgo=".into(),
            thumb: Some("data:image/jpeg;base64,/9j/".into()),
            size: 1234,
        }
    }

    fn file(name: &str, text: &str) -> NewAttachment {
        NewAttachment { kind: "file".into(), name: name.into(), mime: "text/plain".into(), data: text.into(), thumb: None, size: 10 }
    }

    #[test]
    fn 形を確かめる() {
        assert!(validate(&[image("a.png"), file("b.txt", "中身")]).is_ok());
        let mut bad = image("x.png");
        bad.data = "data:image/png;base64,AAAA".into();
        assert!(validate(&[bad]).is_err(), "data URL のままは受け付けない");
        let mut bad = image("x.png");
        bad.thumb = Some("javascript:alert(1)".into());
        assert!(validate(&[bad]).is_err(), "縮小画像は画像の data URL だけ");
        assert!(validate(&[file("空.txt", "  \n")]).is_err(), "文字のないファイル");
        let other = NewAttachment { kind: "audio".into(), ..file("a", "b") };
        assert!(validate(&[other]).is_err());
        let many: Vec<_> = (0..=MAX_ATTACHMENTS).map(|i| file(&format!("{i}.txt"), "x")).collect();
        assert!(validate(&many).is_err());

        let v = validate(&[file("  名前.md  ", "x"), file("", "y")]).unwrap();
        assert_eq!((v[0].name.as_str(), v[1].name.as_str()), ("名前.md", "無題"));
        let v = validate(&[NewAttachment { thumb: Some("data:image/png;base64,x".into()), ..file("f", "x") }]).unwrap();
        assert_eq!(v[0].thumb, None, "ファイルに縮小画像は持たせない");
    }

    #[test]
    fn 保存して読み写せる_発言と一緒に消える() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("m", None).unwrap();
        let u = s.add_user_message(&c.id, None, "見て").unwrap();
        s.insert_attachments(&u, &validate(&[image("a.png"), file("b.txt", "本文です")]).unwrap()).unwrap();

        let all = s.attachments_of_conversation(&c.id).unwrap();
        let list = &all[&u];
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].kind.as_str(), list[0].name.as_str(), list[0].chars), ("image", "a.png", None));
        assert_eq!((list[1].kind.as_str(), list[1].chars), ("file", Some(4)));
        assert!(list[0].thumb.as_deref().unwrap().starts_with("data:image/"));

        let data = s.attachment_data(&list[1].id).unwrap();
        assert_eq!(data.data, "本文です");
        assert_eq!(s.attachment_data_of_message(&u).unwrap()[0].data, "iVBORw0KGgo=");

        let u2 = s.add_user_message(&c.id, None, "見て（直した）").unwrap();
        s.copy_attachments(&u, &u2).unwrap();
        let copied = s.attachment_data_of_message(&u2).unwrap();
        assert_eq!(copied.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a.png", "b.txt"]);
        assert_ne!(copied[0].id, list[0].id);

        s.delete_conversation_forever(&c.id).unwrap();
        let left: i64 = s.conn.query_row("SELECT count(*) FROM attachments", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "会話を消すと添付も消える");
        assert!(matches!(s.attachment_data(&list[0].id), Err(Error::NotFound(_))));
    }
}
