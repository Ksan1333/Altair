//! PC のアプリ（MediaShelf・InstaVault・Kiln）とやりとりする道具。
//!
//! - MediaShelf：`collect.db`（集めるの記録）を読み取り専用で開き、毎夜の取り込み（YouTube の再生リストの確かめ・ダウンロード）を
//!   今日したか、確かめていない候補がいくつあるかを答える。バックアップの古さは KsanHub の `app_status` が答える。
//! - InstaVault：`--auto-sync` で起こして新着の保存を始める（確認つき）。最後に保存した時刻は `archive.sqlite3` から読む。
//! - Kiln：プロンプトを焼成の予約（`kiln.db` の `queue`）に足す（確認つき）。生成の条件（モデル・歩数・大きさなど）は、
//!   最後に焼いた画像の記録から写す（Kiln の「同じ設定で再生成」と同じ考え）。Kiln の見張り役が拾って焼く（開いていなければ次に開いたとき）。
//!
//! どのアプリの DB も、決まった表を読む・Kiln の予約に 1 行足す以外はしない。

use crate::server::Shared;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const MEDIASHELF: &str = "mediashelf_status";
pub const INSTAVAULT: &str = "instavault_sync";
pub const KILN: &str = "kiln_fire";
pub const KILN_RESULTS: &str = "kiln_results";
/// 一度に予約できる枚数の上限
const KILN_MAX: i64 = 20;

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            MEDIASHELF,
            "MediaShelf の毎夜の取り込みを今日したか・確かめていない候補を見る",
            false,
            json!({ "type": "function", "function": {
                "name": MEDIASHELF,
                "description": "持ち主の MediaShelf（動画・画像の棚のアプリ）の「集める」の様子を見る。毎夜の日課（YouTube の再生リストの確かめとダウンロード）を今日したか、最後にした時刻、待っているダウンロード、まだ確かめていない新着の候補（新しい 10 件の題名）が返る。していなければ app_open で mediashelf を開くか、候補を見せる。バックアップが古いかは app_status で見る。",
                "parameters": { "type": "object", "properties": {} }
            } }),
        ),
        (
            INSTAVAULT,
            "InstaVault で新着の投稿を保存する（確認つき。アプリを起こす）",
            true,
            json!({ "type": "function", "function": {
                "name": INSTAVAULT,
                "description": "持ち主の InstaVault（許可したアカウントの投稿を保存するアプリ）を起こして、新着の投稿の保存を始める。最後に保存した時刻と、保存した投稿の数も返る。保存は InstaVault が裏で進める（数分かかる）。",
                "parameters": { "type": "object", "properties": {} }
            } }),
        ),
        (
            KILN,
            "Kiln の焼成の予約にプロンプトを足す（確認つき）",
            true,
            json!({ "type": "function", "function": {
                "name": KILN,
                "description": "持ち主の Kiln（ComfyUI で画像を作るアプリ）の焼成の予約に、プロンプトを足す。モデル・大きさなどの条件は最後に焼いたときのものを使う。Kiln が開いていれば 10 分以内に始まり、閉じていれば次に開いたときに始まる。プロンプトは英語のタグの並び（例：1girl, smile, outdoors）で書く。",
                "parameters": { "type": "object", "properties": {
                    "prompt": { "type": "string", "description": "プロンプト（英語のタグをカンマで区切る）" },
                    "negative": { "type": "string", "description": "ネガティブプロンプト（省くと前回のもの）" },
                    "count": { "type": "integer", "description": "焼く枚数（1〜20。省くと 1）" }
                }, "required": ["prompt"] }
            } }),
        ),
        (
            KILN_RESULTS,
            "Kiln の焼き上がり（最近の焼成・枚数・評価）を見る",
            false,
            json!({ "type": "function", "function": {
                "name": KILN_RESULTS,
                "description": "持ち主の Kiln の焼き上がりを見る。最近の焼成（プロンプト・目標の枚数・焼けた枚数・状態）、決めた日数の中の出来の内訳（fired＝合格・bisque＝素焼き・cracked＝割れ）、評価の高い画像のプロンプト、待っている予約の数が返る。kiln_fire で足したあとの「どうなった？」に使う。",
                "parameters": { "type": "object", "properties": {
                    "days": { "type": "integer", "description": "何日前から見るか（1〜30。省くと 1）" }
                } }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    match name {
        INSTAVAULT => Some("InstaVault を起こして、新着の投稿の保存を始める".into()),
        KILN => Some(format!(
            "Kiln の予約に足す：{} 枚「{}」",
            v["count"].as_i64().unwrap_or(1).clamp(1, KILN_MAX),
            v["prompt"].as_str().unwrap_or_default().trim().chars().take(120).collect::<String>()
        )),
        _ => None,
    }
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    if ![MEDIASHELF, INSTAVAULT, KILN, KILN_RESULTS].contains(&name) {
        return None;
    }
    let Some(home) = app.home() else {
        return Some(json!({ "error": "ホームのフォルダーが分かりません" }));
    };
    let ksan = crate::home::ksan_home(&home);
    let name = name.to_string();
    let v = v.clone();
    let out = tokio::task::spawn_blocking(move || match name.as_str() {
        MEDIASHELF => mediashelf(&ksan.join("MediaShelf").join("collect.db"), crate::now_ms()),
        INSTAVAULT => instavault(&home, &ksan.join("InstaVault").join("archive.sqlite3")),
        KILN_RESULTS => kiln_results(&ksan.join("Kiln").join("kiln.db"), v["days"].as_i64().unwrap_or(1), crate::now_ms()),
        _ => kiln(&ksan.join("Kiln").join("kiln.db"), &v, crate::now_ms()),
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }));
    Some(out)
}

fn open_ro(path: &Path, app: &str) -> Result<Connection, Value> {
    if !path.exists() {
        return Err(json!({ "error": format!("{app} のデータが見つかりません") }));
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| json!({ "error": format!("{app} のデータを開けません（{e}）") }))
}

/// ISO 8601 の時刻（`2026-12-06T09:46:28.37+00:00`・`...Z`・時差なしは UTC とみなす）をミリ秒に
pub fn iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let days = crate::clock::days_from_civil(n(0, 4)?, n(5, 7)? as u32, n(8, 10)? as u32);
    let mut ms = days * crate::clock::DAY_MS + (n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?) * 1000;
    let tail = &s[19..];
    if let Some(i) = tail.rfind(['+', '-']) {
        let t = &tail[i..];
        let h = t.get(1..3).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let m = t.get(4..6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let off = (h * 60 + m) * 60_000;
        ms -= if t.starts_with('+') { off } else { -off };
    }
    Some(ms)
}

/// 日本時間の `YYYY-MM-DD HH:MM`
fn jst(ms: i64) -> String {
    let secs = (ms + crate::clock::JST_MS).rem_euclid(crate::clock::DAY_MS) / 1000;
    format!("{} {:02}:{:02}", crate::clock::ymd(ms, crate::clock::JST_MS), secs / 3600, secs / 60 % 60)
}

pub fn mediashelf(path: &Path, now_ms: i64) -> Value {
    let db = match open_ro(path, "MediaShelf") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let one = |sql: &str| -> Option<String> { db.query_row(sql, [], |r| r.get::<_, Option<String>>(0)).ok().flatten() };
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
    let last_sync = one("SELECT finished_at FROM sync_run WHERE finished_at IS NOT NULL ORDER BY id DESC LIMIT 1").and_then(|s| iso_ms(&s));
    let last_dl = one("SELECT completed_at FROM download_log ORDER BY id DESC LIMIT 1").and_then(|s| iso_ms(&s));
    let today = crate::clock::ymd(now_ms, crate::clock::JST_MS);
    let is_today = |t: Option<i64>| t.is_some_and(|t| crate::clock::ymd(t, crate::clock::JST_MS) == today);
    let downloads_today = {
        let mut st = match db.prepare("SELECT completed_at FROM download_log ORDER BY id DESC LIMIT 500") {
            Ok(s) => s,
            Err(e) => return json!({ "error": format!("MediaShelf を読めません（{e}）") }),
        };
        st.query_map([], |r| r.get::<_, String>(0))
            .map(|it| it.flatten().filter(|s| is_today(iso_ms(s))).count())
            .unwrap_or(0)
    };
    let candidates: Vec<Value> = db
        .prepare("SELECT source, title FROM item WHERE reviewed_at IS NULL ORDER BY discovered_at DESC LIMIT 10")
        .and_then(|mut st| {
            st.query_map([], |r| Ok(json!({ "source": r.get::<_, String>(0)?, "title": r.get::<_, Option<String>>(1)? })))
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    let done = is_today(last_sync) || downloads_today > 0;
    json!({
        "doneToday": done,
        "lastPlaylistCheck": last_sync.map(jst),
        "lastDownload": last_dl.map(jst),
        "downloadsToday": downloads_today,
        "waitingDownloads": count("SELECT COUNT(*) FROM download_queue"),
        "unavailable": count("SELECT COUNT(*) FROM download_unavailable"),
        "unreviewed": count("SELECT COUNT(*) FROM item WHERE reviewed_at IS NULL"),
        "newestUnreviewed": candidates,
        "hint": if done { "今日の日課は済んでいます" } else { "今日はまだです。app_open で mediashelf を開くか、候補を見せる" }
    })
}

fn instavault(home: &Path, archive: &Path) -> Value {
    let (last, posts) = match open_ro(archive, "InstaVault") {
        Ok(db) => (
            db.query_row("SELECT MAX(archived_at) FROM posts", [], |r| r.get::<_, Option<String>>(0)).ok().flatten().and_then(|s| iso_ms(&s)).map(jst),
            db.query_row("SELECT COUNT(*) FROM posts", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
        ),
        Err(_) => (None, 0),
    };
    let Some(crate::ksanhub::LaunchTarget::Path(exe)) = crate::ksanhub::launch_target(home, &crate::ksanhub::env_vars(), "instavault") else {
        return json!({ "error": "InstaVault が入っていません（KsanHub から入れる）" });
    };
    match spawn(&exe, &["--auto-sync", "--auto-sync-delay", "5"]) {
        Ok(()) => json!({ "started": true, "lastSaved": last, "savedPosts": posts, "note": "InstaVault が裏で新着を保存します（数分）。サインインが切れていたら InstaVault の窓で入り直す" }),
        Err(e) => json!({ "error": e }),
    }
}

fn spawn(exe: &PathBuf, args: &[&str]) -> Result<(), String> {
    std::process::Command::new(exe)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("起動できません（{e}）"))
}

pub fn kiln(path: &Path, v: &Value, now_ms: i64) -> Value {
    match try_kiln(path, v, now_ms) {
        Ok(x) => x,
        Err(e) => json!({ "error": e }),
    }
}

fn try_kiln(path: &Path, v: &Value, now_ms: i64) -> Result<Value, String> {
    let prompt = v["prompt"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("プロンプトがありません")?;
    if prompt.chars().count() > 2000 {
        return Err("プロンプトは 2000 字までです".into());
    }
    let count = v["count"].as_i64().unwrap_or(1);
    if !(1..=KILN_MAX).contains(&count) {
        return Err(format!("枚数は 1〜{KILN_MAX} です"));
    }
    if !path.exists() {
        return Err("Kiln のデータが見つかりません".into());
    }
    let db = Connection::open(path).map_err(|e| format!("Kiln のデータを開けません（{e}）"))?;
    let _ = db.busy_timeout(std::time::Duration::from_secs(5));
    // 最後に焼いた画像の条件（ファイルを消したものも記録は使える）
    let last = db
        .query_row(
            "SELECT negative, steps, cfg, sampler, scheduler, width, height, checkpoint, loras FROM images ORDER BY id DESC LIMIT 1",
            [],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            },
        )
        .optional()
        .map_err(|e| format!("Kiln を読めません（{e}）"))?
        .ok_or("Kiln でまだ 1 枚も焼いていないので、条件が分かりません。一度 Kiln で焼いてから頼んでください")?;
    let settings: Value = db
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let req = kiln_request(prompt, v["negative"].as_str(), count, &last, &settings);
    let label = format!("Altair：{}", prompt.chars().take(60).collect::<String>());
    let pos: i64 = db
        .query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM queue", [], |r| r.get(0))
        .map_err(|e| format!("Kiln の予約を読めません（{e}）"))?;
    db.execute(
        "INSERT INTO queue (position, label, target, request, scheduled_at, created_at, kind) VALUES (?1, ?2, ?3, ?4, NULL, ?5, 'fire')",
        params![pos, label, count, req.to_string(), now_ms / 1000],
    )
    .map_err(|e| format!("Kiln の予約に足せません（{e}）"))?;
    Ok(json!({ "queued": true, "count": count, "checkpoint": last.7, "size": format!("{}x{}", req["params"]["width"], req["params"]["height"]),
        "note": "Kiln が開いていれば 10 分以内に始まります。閉じていれば次に開いたときに始まります" }))
}

/// Kiln の焼き上がり（読み取り専用。時刻は秒）
pub fn kiln_results(path: &Path, days: i64, now_ms: i64) -> Value {
    let db = match open_ro(path, "Kiln") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let days = days.clamp(1, 30);
    let since = now_ms / 1000 - days * 86_400;
    let at = |s: i64| jst(s * 1000);
    let read = || -> rusqlite::Result<Value> {
        let mut verdicts = serde_json::Map::new();
        let mut st = db.prepare("SELECT verdict, COUNT(*) FROM images WHERE created_at >= ?1 GROUP BY verdict")?;
        for r in st.query_map([since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (k, n) = r?;
            verdicts.insert(k, json!(n));
        }
        let mut st = db.prepare("SELECT prompt, target, fired, status, created_at, finished_at FROM runs ORDER BY id DESC LIMIT 5")?;
        let runs: Vec<Value> = st
            .query_map([], |r| {
                Ok(json!({
                    "prompt": r.get::<_, String>(0)?.chars().take(160).collect::<String>(),
                    "target": r.get::<_, i64>(1)?,
                    "fired": r.get::<_, i64>(2)?,
                    "status": r.get::<_, String>(3)?,
                    "started": at(r.get::<_, i64>(4)?),
                    "finished": r.get::<_, Option<i64>>(5)?.map(at),
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut st = db.prepare("SELECT positive, rating FROM images WHERE created_at >= ?1 AND rating > 0 ORDER BY rating DESC, id DESC LIMIT 5")?;
        let best: Vec<Value> = st
            .query_map([since], |r| Ok(json!({ "prompt": r.get::<_, String>(0)?.chars().take(160).collect::<String>(), "rating": r.get::<_, i64>(1)? })))?
            .collect::<rusqlite::Result<_>>()?;
        let waiting: i64 = db.query_row("SELECT COUNT(*) FROM queue WHERE status = 'pending'", [], |r| r.get(0)).unwrap_or(0);
        Ok(json!({ "days": days, "verdicts": verdicts, "recentRuns": runs, "bestRated": best, "waitingInQueue": waiting }))
    };
    read().unwrap_or_else(|e| json!({ "error": format!("Kiln を読めません（{e}）") }))
}

type LastImage = (Option<String>, Option<i64>, Option<f64>, Option<String>, Option<String>, Option<i64>, Option<i64>, Option<String>, Option<String>);

/// Kiln の焼成の頼み（Kiln の `RunRequest` の形。`rerun.rs` の `request_from_image` に合わせる）
pub fn kiln_request(prompt: &str, negative: Option<&str>, count: i64, last: &LastImage, settings: &Value) -> Value {
    let (neg, steps, cfg, sampler, scheduler, w, h, ckpt, loras) = last;
    let loras: Vec<Value> = loras
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|n| json!({ "name": n, "strength": 1.0 }))
        .collect();
    let factor = settings["attempts_factor"].as_i64().unwrap_or(5).max(1);
    json!({
        "baseUrl": settings["comfy_url"].as_str().unwrap_or("http://127.0.0.1:8188"),
        "params": {
            "positive": prompt,
            "negative": negative.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).or_else(|| neg.clone()).unwrap_or_default(),
            "seed": 0,
            "steps": steps.unwrap_or(28),
            "cfg": cfg.unwrap_or(5.5),
            "sampler_name": sampler.clone().unwrap_or_else(|| "euler_ancestral".into()),
            "scheduler": scheduler.clone().unwrap_or_else(|| "normal".into()),
            "width": w.unwrap_or(832),
            "height": h.unwrap_or(1216),
            "checkpoint": ckpt,
            "filename_prefix": "kiln",
            "loras": loras,
        },
        "target": count,
        "maxAttempts": count * factor,
        "gate": "standard",
        "keyTags": [],
        "thermal": null,
        "variables": {},
        "fixedSeed": null,
        "workflowId": null,
        "upscale": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_の時刻を時差つきで読む() {
        let base = crate::clock::days_from_civil(2026, 12, 6) * crate::clock::DAY_MS;
        assert_eq!(iso_ms("2026-12-06T09:00:00.123+00:00"), Some(base + 9 * 3_600_000));
        assert_eq!(iso_ms("2026-12-06T18:00:00+09:00"), Some(base + 9 * 3_600_000));
        assert_eq!(iso_ms("2026-12-06T09:00:00Z"), Some(base + 9 * 3_600_000));
        assert_eq!(iso_ms("x"), None);
    }

    #[test]
    fn mediashelf_は今日の取り込みと候補を答える() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("collect.db");
        let db = Connection::open(&p).unwrap();
        db.execute_batch(
            "CREATE TABLE sync_run(id INTEGER PRIMARY KEY, target TEXT, started_at TEXT, finished_at TEXT, result TEXT, detail TEXT);
             CREATE TABLE download_log(id INTEGER PRIMARY KEY, source TEXT, external_id TEXT, title TEXT, url TEXT, path TEXT, completed_at TEXT);
             CREATE TABLE download_queue(source TEXT, external_id TEXT, url TEXT, title TEXT, queued_at TEXT);
             CREATE TABLE download_unavailable(source TEXT, external_id TEXT, title TEXT, url TEXT, folder TEXT, error TEXT, failed_at TEXT);
             CREATE TABLE item(source TEXT, external_id TEXT, title TEXT, discovered_at TEXT, reviewed_at TEXT);
             INSERT INTO sync_run(target, started_at, finished_at, result) VALUES ('youtube', '2026-12-06T12:00:00+00:00', '2026-12-06T12:01:00+00:00', 'complete');
             INSERT INTO item VALUES ('youtube', 'a', '架空の動画', '2026-12-06T12:00:00+00:00', NULL);",
        )
        .unwrap();
        // 日本時間 12/6 21:01 に確かめた → 12/6 のうちは済み、12/7 はまだ
        let d6 = crate::clock::days_from_civil(2026, 12, 6) * crate::clock::DAY_MS + 13 * 3_600_000;
        let r = mediashelf(&p, d6);
        assert_eq!(r["doneToday"], true, "{r}");
        assert_eq!(r["lastPlaylistCheck"], "2026-12-06 21:01");
        let r = mediashelf(&p, d6 + crate::clock::DAY_MS);
        assert_eq!(r["doneToday"], false);
        assert_eq!(r["unreviewed"], 1);
        assert_eq!(r["newestUnreviewed"][0]["title"], "架空の動画");
    }

    #[test]
    fn kiln_results_は最近の焼成と出来の内訳を返す() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("kiln.db");
        let db = Connection::open(&p).unwrap();
        db.execute_batch(
            "CREATE TABLE runs(id INTEGER PRIMARY KEY, prompt TEXT NOT NULL, target INTEGER NOT NULL, max_attempts INTEGER NOT NULL, status TEXT NOT NULL,
               fired INTEGER NOT NULL DEFAULT 0, cracked INTEGER NOT NULL DEFAULT 0, bisque INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, finished_at INTEGER);
             CREATE TABLE images(id INTEGER PRIMARY KEY, run_id INTEGER, path TEXT, verdict TEXT NOT NULL, positive TEXT NOT NULL DEFAULT '', rating INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
             CREATE TABLE queue(id INTEGER PRIMARY KEY, status TEXT NOT NULL DEFAULT 'pending');
             INSERT INTO runs VALUES (1, 'scenery, lake', 4, 12, 'done', 3, 1, 0, 1000, 2000);
             INSERT INTO images VALUES (1, 1, 'a.png', 'fired', 'scenery, lake', 5, 1500), (2, 1, 'b.png', 'cracked', 'scenery, lake', 0, 1600), (3, 1, 'old.png', 'fired', 'x', 4, 10);
             INSERT INTO queue(status) VALUES ('pending'), ('done');",
        )
        .unwrap();
        let r = kiln_results(&p, 1, (86_400 + 1_000) * 1000);
        assert_eq!(r["verdicts"]["fired"], 1, "{r}");
        assert_eq!(r["verdicts"]["cracked"], 1);
        assert_eq!(r["recentRuns"][0]["fired"], 3);
        assert_eq!(r["bestRated"][0]["rating"], 5);
        assert_eq!(r["bestRated"].as_array().unwrap().len(), 1);
        assert_eq!(r["waitingInQueue"], 1);
    }

    #[test]
    fn kiln_は最後の画像の条件でプロンプトを予約に足す() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("kiln.db");
        let db = Connection::open(&p).unwrap();
        db.execute_batch(
            "CREATE TABLE images(id INTEGER PRIMARY KEY, negative TEXT, steps INTEGER, cfg REAL, sampler TEXT, scheduler TEXT, width INTEGER, height INTEGER, checkpoint TEXT, loras TEXT);
             CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE queue(id INTEGER PRIMARY KEY, position INTEGER NOT NULL, label TEXT NOT NULL, target INTEGER NOT NULL, request TEXT NOT NULL,
               status TEXT NOT NULL DEFAULT 'pending', scheduled_at INTEGER, run_id INTEGER, message TEXT, created_at INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT 'fire');
             INSERT INTO settings VALUES ('app', '{\"comfy_url\":\"http://127.0.0.1:8190\",\"attempts_factor\":3}');",
        )
        .unwrap();
        assert!(kiln(&p, &json!({ "prompt": "1girl" }), 0)["error"].is_string());
        db.execute(
            "INSERT INTO images(negative, steps, cfg, sampler, scheduler, width, height, checkpoint, loras) VALUES ('lowres', 30, 6.0, 'euler', 'karras', 1024, 1024, 'model.safetensors', '[\"style.safetensors\"]')",
            [],
        )
        .unwrap();
        let r = kiln(&p, &json!({ "prompt": "1girl, smile", "count": 2 }), 1_000_000);
        assert_eq!(r["queued"], true, "{r}");
        let (target, req, kind): (i64, String, String) =
            db.query_row("SELECT target, request, kind FROM queue", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        let req: Value = serde_json::from_str(&req).unwrap();
        assert_eq!((target, kind.as_str()), (2, "fire"));
        assert_eq!(req["baseUrl"], "http://127.0.0.1:8190");
        assert_eq!(req["maxAttempts"], 6);
        assert_eq!(req["params"]["positive"], "1girl, smile");
        assert_eq!(req["params"]["negative"], "lowres");
        assert_eq!(req["params"]["checkpoint"], "model.safetensors");
        assert_eq!(req["params"]["loras"][0]["name"], "style.safetensors");
        assert!(kiln(&p, &json!({ "prompt": "x", "count": 99 }), 0)["error"].is_string());
    }
}
