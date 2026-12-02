//! アーティファクト（仕様書 5 章「アーティファクト」）。会話の返事で作った HTML・SVG を、版を重ねて残す。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub conversation_id: String,
    pub title: String,
    /// html・svg
    pub kind: String,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// 版の情報（中身は含めない）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactVersion {
    pub version: i64,
    pub message_id: Option<i64>,
    /// 返事が途中で切れて、閉じの印がなかったら false
    pub complete: bool,
    pub created_ms: i64,
    /// 中身の長さ（バイト）
    pub bytes: i64,
}

const COLS: &str = "id, conversation_id, title, kind, created_ms, updated_ms";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Artifact> {
    Ok(Artifact {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        title: r.get(2)?,
        kind: r.get(3)?,
        created_ms: r.get(4)?,
        updated_ms: r.get(5)?,
    })
}

impl Store {
    /// 会話に版を 1 つ足す。同じ会話に同じ題名のものがあれば、その次の版にする（種類は新しいものにそろえる）。
    /// 戻り値は（アーティファクト、足した版の番号）
    pub fn save_artifact(
        &self,
        conversation_id: &str,
        title: &str,
        kind: &str,
        body: &str,
        complete: bool,
    ) -> Result<(Artifact, i64)> {
        let now = crate::now_ms();
        let mut c = self.conn();
        let tx = c.transaction()?;
        let found = tx
            .query_row(
                &format!("SELECT {COLS} FROM artifacts WHERE conversation_id = ?1 AND title = ?2 ORDER BY updated_ms DESC LIMIT 1"),
                params![conversation_id, title],
                row,
            )
            .optional()?;
        let mut a = match found {
            Some(a) => a,
            None => {
                let a = Artifact {
                    id: crate::new_id(),
                    conversation_id: conversation_id.into(),
                    title: title.into(),
                    kind: kind.into(),
                    created_ms: now,
                    updated_ms: now,
                };
                tx.execute(
                    &format!("INSERT INTO artifacts ({COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"),
                    params![
                        a.id,
                        a.conversation_id,
                        a.title,
                        a.kind,
                        a.created_ms,
                        a.updated_ms
                    ],
                )?;
                a
            }
        };
        let version: i64 = tx.query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM artifact_versions WHERE artifact_id = ?1",
            [&a.id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO artifact_versions (artifact_id, version, body, complete, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![a.id, version, body, complete as i64, now],
        )?;
        tx.execute(
            "UPDATE artifacts SET kind = ?2, updated_ms = ?3 WHERE id = ?1",
            params![a.id, kind, now],
        )?;
        tx.commit()?;
        a.kind = kind.into();
        a.updated_ms = now;
        Ok((a, version))
    }

    /// 会話の中で同じ題名のもののいちばん新しい版（アーティファクト・版・中身）。一部だけ直すときの元にする
    pub fn latest_artifact_by_title(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> Result<Option<(Artifact, i64, String)>> {
        let c = self.conn();
        let a = c
            .query_row(
                &format!("SELECT {COLS} FROM artifacts WHERE conversation_id = ?1 AND title = ?2 ORDER BY updated_ms DESC LIMIT 1"),
                params![conversation_id, title],
                row,
            )
            .optional()?;
        let Some(a) = a else { return Ok(None) };
        let v = c
            .query_row("SELECT version, body FROM artifact_versions WHERE artifact_id = ?1 ORDER BY version DESC LIMIT 1", [&a.id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        Ok(v.map(|(version, body)| (a, version, body)))
    }

    /// 版を作った返事を結ぶ（返事を記録したあとで呼ぶ）
    pub fn set_artifact_message(
        &self,
        artifact_id: &str,
        version: i64,
        message_id: i64,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE artifact_versions SET message_id = ?3 WHERE artifact_id = ?1 AND version = ?2",
            params![artifact_id, version, message_id],
        )?;
        Ok(())
    }

    pub fn artifact(&self, id: &str) -> Result<Option<Artifact>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM artifacts WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?)
    }

    /// 会話のアーティファクト（作った順）
    pub fn artifacts_in(&self, conversation_id: &str) -> Result<Vec<Artifact>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM artifacts WHERE conversation_id = ?1 ORDER BY created_ms, id"
        ))?;
        Ok(st
            .query_map([conversation_id], row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// 版の一覧（古い順）
    pub fn artifact_versions(&self, artifact_id: &str) -> Result<Vec<ArtifactVersion>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT version, message_id, complete, created_ms, length(CAST(body AS BLOB)) FROM artifact_versions WHERE artifact_id = ?1 ORDER BY version",
        )?;
        let rows = st.query_map([artifact_id], |r| {
            Ok(ArtifactVersion {
                version: r.get(0)?,
                message_id: r.get(1)?,
                complete: r.get::<_, i64>(2)? != 0,
                created_ms: r.get(3)?,
                bytes: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 版の中身
    pub fn artifact_body(&self, artifact_id: &str, version: i64) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT body FROM artifact_versions WHERE artifact_id = ?1 AND version = ?2",
                params![artifact_id, version],
                |r| r.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 同じ題名は版を重ね_違う題名は別になり_会話を消すと消える() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("画面の案", "pc").unwrap();
        let other = s.add_conversation("別", "pc").unwrap();
        let (a, v1) = s
            .save_artifact(&c.id, "ログイン画面", "html", "<p>1</p>", true)
            .unwrap();
        let (a2, v2) = s
            .save_artifact(&c.id, "ログイン画面", "html", "<p>2</p>", false)
            .unwrap();
        let (b, _) = s
            .save_artifact(&c.id, "アイコン", "svg", "<svg/>", true)
            .unwrap();
        // 別の会話では同じ題名でも別のもの
        let (x, xv) = s
            .save_artifact(&other.id, "ログイン画面", "html", "<p>x</p>", true)
            .unwrap();
        assert_eq!((v1, v2, xv), (1, 2, 1));
        assert_eq!(a.id, a2.id);
        assert_ne!(a.id, b.id);
        assert_ne!(a.id, x.id);
        assert_eq!(
            s.artifacts_in(&c.id)
                .unwrap()
                .iter()
                .map(|a| a.title.as_str())
                .collect::<Vec<_>>(),
            ["ログイン画面", "アイコン"]
        );
        let msg = s
            .add_message(&c.id, "assistant", "どうぞ", None, None, "ok")
            .unwrap();
        s.set_artifact_message(&a.id, 2, msg.id).unwrap();
        let vs = s.artifact_versions(&a.id).unwrap();
        assert_eq!(vs.len(), 2);
        assert_eq!(
            (vs[1].message_id, vs[1].complete, vs[1].bytes),
            (Some(msg.id), false, 8)
        );
        assert!(vs[0].complete);
        assert_eq!(
            s.artifact_body(&a.id, 1).unwrap().as_deref(),
            Some("<p>1</p>")
        );
        assert_eq!(s.artifact_body(&a.id, 3).unwrap(), None);
        s.remove_conversation(&c.id).unwrap();
        assert!(s.artifact(&a.id).unwrap().is_none());
        assert_eq!(s.artifact_body(&a.id, 1).unwrap(), None);
        assert!(s.artifact(&x.id).unwrap().is_some());
    }
}
