//! Notoha（メモのアプリ）を探す・新しいメモを足す道具（2026-12-07 ユーザーの希望「ぜんぶいれてくれ」）。
//!
//! 置き場は `%USERPROFILE%\.ksanhub-local\Notoha`（共通ルールの例外）。メモの本文は `notes/<id>.md`、付帯情報は
//! `metadata/<id>.json`、探すための索引は `index.sqlite`（Notoha の `workspace.rs`・`db.rs` と同じ形で書く）。
//! - 探すのは索引を読み取り専用で開いて題名と本文から（鍵をかけたメモは題名だけ出し、本文は渡さない）。
//! - 足すのは新しいメモだけ（今あるメモは書き換えない。Notoha で開いているメモとぶつからないように）。

use crate::server::Shared;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const SEARCH: &str = "notoha_search";
pub const ADD: &str = "notoha_add";
const MAX_HITS: usize = 8;

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            SEARCH,
            "Notoha のメモを探す",
            false,
            json!({ "type": "function", "function": {
                "name": SEARCH,
                "description": "持ち主の Notoha（メモのアプリ）のメモを、言葉で探す（題名と本文）。新しい順に 8 件まで、題名・更新した日・本文のはじめ（600 字）が返る。言葉を省くと最近のメモ。鍵をかけたメモは本文を返さない。",
                "parameters": { "type": "object", "properties": {
                    "query": { "type": "string", "description": "探す言葉（スペースで区切ると全部を含むもの）" }
                } }
            } }),
        ),
        (
            ADD,
            "Notoha に新しいメモを足す（確認つき）",
            true,
            json!({ "type": "function", "function": {
                "name": ADD,
                "description": "持ち主の Notoha に新しいメモ（Markdown）を 1 つ足す（持ち主の確認が要る）。今あるメモは書き換えない。",
                "parameters": { "type": "object", "properties": {
                    "title": { "type": "string", "description": "題名（80 字まで）" },
                    "body": { "type": "string", "description": "本文（Markdown。2 万字まで）" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "タグ（省ける）" }
                }, "required": ["title", "body"] }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    match name {
        ADD => Some(format!(
            "Notoha にメモを足す：「{}」（{} 字）",
            v["title"].as_str().unwrap_or_default().trim().chars().take(80).collect::<String>(),
            v["body"].as_str().unwrap_or_default().chars().count()
        )),
        _ => None,
    }
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    if ![SEARCH, ADD].contains(&name) {
        return None;
    }
    let Some(home) = app.home() else {
        return Some(json!({ "error": "ホームのフォルダーが分かりません" }));
    };
    let root = root(&home);
    let name = name.to_string();
    let v = v.clone();
    let out = tokio::task::spawn_blocking(move || {
        let r = if name == SEARCH {
            search(&root, v["query"].as_str().unwrap_or_default())
        } else {
            add(&root, &v, crate::now_ms())
        };
        r.unwrap_or_else(|e| json!({ "error": e }))
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }));
    Some(out)
}

/// Notoha の置き場（Notoha の `local_data::root` と同じ）
pub fn root(home: &Path) -> PathBuf {
    home.join(".ksanhub-local").join("Notoha")
}

pub fn search(root: &Path, query: &str) -> Result<Value, String> {
    let path = root.join("index.sqlite");
    if !path.is_file() {
        return Err("Notoha のメモが見つかりません（Notoha を一度開いてください）".into());
    }
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("Notoha を開けません（{e}）"))?;
    let words: Vec<String> = query.split_whitespace().take(5).map(|w| format!("%{}%", w.replace(['%', '_'], ""))).filter(|w| w.len() > 2).collect();
    let mut sql = String::from(
        "SELECT n.id, n.title, n.updated_at, n.locked, n.tags_json, f.content FROM notes n LEFT JOIN note_fts f ON f.id = n.id WHERE 1=1",
    );
    for i in 0..words.len() {
        // 鍵をかけたメモは、本文では探さない
        sql.push_str(&format!(" AND (n.title LIKE ?{0} OR (n.locked = 0 AND f.content LIKE ?{0}))", i + 1));
    }
    sql.push_str(&format!(" ORDER BY n.updated_at DESC LIMIT {MAX_HITS}"));
    let mut st = db.prepare(&sql).map_err(|e| format!("Notoha を読めません（{e}）"))?;
    let rows = st
        .query_map(rusqlite::params_from_iter(words.iter()), |r| {
            let locked: bool = r.get(3)?;
            let content: Option<String> = r.get(5)?;
            let tags: Vec<String> = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
            Ok(json!({
                "title": r.get::<_, String>(1)?,
                "updated": r.get::<_, String>(2)?.chars().take(10).collect::<String>(),
                "tags": tags,
                "locked": locked,
                "text": if locked { Value::Null } else { json!(content.unwrap_or_default().chars().take(600).collect::<String>()) },
            }))
        })
        .map_err(|e| format!("Notoha を読めません（{e}）"))?;
    let hits: Vec<Value> = rows.filter_map(Result::ok).collect();
    Ok(json!({ "count": hits.len(), "notes": hits }))
}

pub fn add(root: &Path, v: &Value, now_ms: i64) -> Result<Value, String> {
    let title: String = v["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("題名がありません")?.chars().take(80).collect();
    let body = v["body"].as_str().unwrap_or_default();
    if body.trim().is_empty() {
        return Err("本文がありません".into());
    }
    if body.chars().count() > 20_000 {
        return Err("本文は 2 万字までです".into());
    }
    let tags: Vec<String> = v["tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t.as_str()).map(|t| t.trim().chars().take(30).collect::<String>()).filter(|t| !t.is_empty()).take(10).collect())
        .unwrap_or_default();
    if !root.join("workspace.json").is_file() || !root.join("index.sqlite").is_file() {
        return Err("Notoha の置き場が見つかりません（Notoha を一度開いてください）".into());
    }
    let id = uuid::Uuid::now_v7().to_string();
    let rel = format!("notes/{id}.md");
    let hash = format!("{:x}", Sha256::digest(body.as_bytes()));
    let at = rfc3339(now_ms);
    let meta = json!({
        "id": id, "title": title, "kind": "markdown", "relativePath": rel, "category": null, "tags": tags,
        "favorite": false, "locked": false, "createdAt": at, "updatedAt": at, "contentHash": hash, "revision": 1, "source": null
    });
    std::fs::create_dir_all(root.join("notes")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root.join("metadata")).map_err(|e| e.to_string())?;
    let note = root.join(&rel);
    let meta_path = root.join("metadata").join(format!("{id}.json"));
    std::fs::write(&note, body).map_err(|e| format!("メモを書けません（{e}）"))?;
    let written = std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta).unwrap_or_default())
        .map_err(|e| format!("メモを書けません（{e}）"))
        .and_then(|_| index(root, &id, &title, &rel, &tags, &at, &hash, body));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&note);
        let _ = std::fs::remove_file(&meta_path);
        return Err(e);
    }
    Ok(json!({ "ok": true, "title": title, "note": "Notoha の一覧に出ます（開いていれば、一覧を読み直すと出ます）" }))
}

#[allow(clippy::too_many_arguments)]
fn index(root: &Path, id: &str, title: &str, rel: &str, tags: &[String], at: &str, hash: &str, body: &str) -> Result<(), String> {
    let db = Connection::open(root.join("index.sqlite")).map_err(|e| format!("Notoha の索引を開けません（{e}）"))?;
    let _ = db.busy_timeout(std::time::Duration::from_secs(5));
    let tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
    db.execute(
        "INSERT INTO notes (id, title, kind, relative_path, category, tags_json, favorite, locked, created_at, updated_at, content_hash, revision)
         VALUES (?1, ?2, 'markdown', ?3, NULL, ?4, 0, 0, ?5, ?5, ?6, 1)",
        params![id, title, rel, tags_json, at, hash],
    )
    .map_err(|e| format!("Notoha の索引に書けません（{e}）"))?;
    db.execute("INSERT INTO note_fts(id, title, content, tags) VALUES (?1, ?2, ?3, ?4)", params![id, title, body, tags.join(" ")])
        .map_err(|e| format!("Notoha の索引に書けません（{e}）"))?;
    Ok(())
}

/// ミリ秒を `2026-12-07T05:20:00.000Z` に（Notoha の `now()` と同じ形）
pub fn rfc3339(ms: i64) -> String {
    let days = ms.div_euclid(crate::clock::DAY_MS);
    let rest = ms.rem_euclid(crate::clock::DAY_MS);
    let (y, m, d) = crate::clock::civil_from_days(days);
    let s = rest / 1000;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, rest % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("workspace.json"), "{}").unwrap();
        let db = Connection::open(dir.path().join("index.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE notes (id TEXT PRIMARY KEY, title TEXT NOT NULL, kind TEXT NOT NULL, relative_path TEXT NOT NULL, category TEXT,
               tags_json TEXT NOT NULL, favorite INTEGER NOT NULL DEFAULT 0, locked INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL, content_hash TEXT NOT NULL, revision INTEGER NOT NULL, source_json TEXT, parent_id TEXT, icon TEXT, cover TEXT, cover_position REAL);
             CREATE VIRTUAL TABLE note_fts USING fts5(id UNINDEXED, title, content, tags, tokenize='unicode61');
             INSERT INTO notes VALUES ('k', '鍵のメモ', 'markdown', 'notes/k.md', NULL, '[]', 0, 1, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', 'h', 1, NULL, NULL, NULL, NULL, NULL);
             INSERT INTO note_fts VALUES ('k', '鍵のメモ', '架空の合言葉', '');",
        )
        .unwrap();
        dir
    }

    #[test]
    fn 新しいメモを_notoha_の形で書き_探せる() {
        let dir = workspace();
        let r = add(dir.path(), &json!({ "title": "買う物", "body": "# 買う物\n架空の牛乳", "tags": ["生活"] }), 1_765_084_800_000).unwrap();
        assert_eq!(r["ok"], true);
        let metas: Vec<_> = std::fs::read_dir(dir.path().join("metadata")).unwrap().collect();
        assert_eq!(metas.len(), 1);
        let meta: Value = serde_json::from_slice(&std::fs::read(metas[0].as_ref().unwrap().path()).unwrap()).unwrap();
        assert_eq!(meta["kind"], "markdown");
        assert_eq!(meta["createdAt"], "2025-12-07T05:20:00.000Z");
        let body = std::fs::read_to_string(dir.path().join(meta["relativePath"].as_str().unwrap())).unwrap();
        assert_eq!(meta["contentHash"], format!("{:x}", Sha256::digest(body.as_bytes())));
        assert!(uuid::Uuid::parse_str(meta["id"].as_str().unwrap()).is_ok());
        let s = search(dir.path(), "牛乳").unwrap();
        assert_eq!(s["count"], 1);
        assert_eq!(s["notes"][0]["title"], "買う物");
        assert_eq!(s["notes"][0]["tags"][0], "生活");
    }

    #[test]
    fn 鍵をかけたメモは本文で探さず_本文を返さない() {
        let dir = workspace();
        assert_eq!(search(dir.path(), "合言葉").unwrap()["count"], 0);
        let s = search(dir.path(), "鍵").unwrap();
        assert_eq!(s["count"], 1);
        assert!(s["notes"][0]["text"].is_null());
    }

    #[test]
    fn 置き場がない_空のメモは断る() {
        let dir = tempfile::tempdir().unwrap();
        assert!(add(dir.path(), &json!({ "title": "x", "body": "y" }), 0).is_err());
        let ws = workspace();
        assert!(add(ws.path(), &json!({ "title": "x", "body": " " }), 0).is_err());
        assert!(search(dir.path(), "x").is_err());
    }
}
