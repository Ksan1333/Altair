//! ReviewInsight（作業実績とレビュー指摘の記録。PC 版は Tauri）の DB を読む・実績を足す。
//!
//! PC 版は `<KSANHUB_HOME>\ReviewInsight\reviewinsight.db`（SQLite）を起動のときに読み、書くたびにファイルを丸ごと置き換える。
//! だから Altair が横から書くのは、ReviewInsight が起動していないときだけ（開いていると、アプリが次に保存したとき Altair の分が消える）。
//! 読むのはいつでもよい（読み取り専用で開く）。
//! 足す SQL は ReviewInsight の `contract/queries.json` の `insertWorkRecord`・`updateWorkRecordSteps` と同じ形にする
//! （同期のトリガーは DB の中にあり、そのまま動く）。

use crate::server::Shared;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const READ: &str = "reviewinsight_read";
pub const ADD_WORK: &str = "reviewinsight_add_work";
/// PC 版の exe の名前（起動しているかを見る）
const EXE: &str = "review-insight.exe";
/// 実績を足せる日の古さ（日）
const WRITE_BACK_DAYS: i64 = 62;

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            READ,
            "ReviewInsight の実績・レビュー指摘・プロジェクトを読む",
            false,
            json!({ "type": "function", "function": {
                "name": READ,
                "description": "持ち主の ReviewInsight（仕事の作業実績とレビュー指摘の記録）を読む。what=work は期間の作業時間の合計（プロジェクト別・工程別）と最近の実績、what=reviews は期間の指摘の数（分類別・原因別）と最近の指摘（query で文字を探せる）、what=projects はプロジェクトと案件の一覧。仕事の記録なので、答えるときは持ち主にだけ見せる。",
                "parameters": { "type": "object", "properties": {
                    "what": { "type": "string", "enum": ["work", "reviews", "projects"] },
                    "from": { "type": "string", "description": "最初の日 YYYY-MM-DD（省くと今月の 1 日）" },
                    "to": { "type": "string", "description": "最後の日 YYYY-MM-DD（省くと今日）" },
                    "query": { "type": "string", "description": "reviews のとき、指摘の文・原因・対策に含む文字" }
                }, "required": ["what"] }
            } }),
        ),
        (
            ADD_WORK,
            "ReviewInsight に作業実績を足す（確認つき。ReviewInsight を閉じているときだけ）",
            true,
            json!({ "type": "function", "function": {
                "name": ADD_WORK,
                "description": "持ち主の ReviewInsight に作業実績を 1 件足す。プロジェクトは今あるものの名前（reviewinsight_read の projects で確かめる）。ReviewInsight の PC 版が開いているときは書けない（閉じてもらう）。頼まれたら文で聞き返さずにすぐ呼ぶ（書く前の確認は Altair が出す）。",
                "parameters": { "type": "object", "properties": {
                    "project": { "type": "string", "description": "プロジェクトの名前（今あるもの）" },
                    "case": { "type": "string", "description": "案件の名前（そのプロジェクトの今あるもの。省ける）" },
                    "date": { "type": "string", "description": "作業した日 YYYY-MM-DD（省くと今日。62 日前まで）" },
                    "minutes": { "type": "integer", "description": "作業時間（分。1〜1440）" },
                    "process": { "type": "string", "description": "工程（例：実装・設計・テスト。省くと実装）" },
                    "notes": { "type": "string", "description": "メモ" }
                }, "required": ["project", "minutes"] }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    if name != ADD_WORK {
        return None;
    }
    let date = super::recent_date(&v["date"], crate::now_ms(), WRITE_BACK_DAYS)
        .unwrap_or_else(|e| format!("（{e}）"));
    let case = v["case"].as_str().filter(|s| !s.trim().is_empty()).map(|c| format!("・{c}")).unwrap_or_default();
    Some(format!(
        "ReviewInsight に実績を足す：{date} {}{case} {} {} 分",
        v["project"].as_str().unwrap_or_default(),
        v["process"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("実装"),
        v["minutes"].as_i64().unwrap_or_default()
    ))
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    if name != READ && name != ADD_WORK {
        return None;
    }
    let Some(home) = app.home() else {
        return Some(json!({ "error": "ホームのフォルダーが分かりません" }));
    };
    let path = db_path(&crate::home::ksan_home(&home));
    let v = v.clone();
    let write = name == ADD_WORK;
    let out = tokio::task::spawn_blocking(move || {
        if !path.exists() {
            return json!({ "error": "ReviewInsight の PC 版のデータがまだありません（PC 版を入れて、一度記録してから使う）" });
        }
        if write {
            if running() {
                return json!({ "error": "ReviewInsight が開いています。閉じてからもう一度頼んでください（開いたまま書くと、ReviewInsight が次に保存したとき消えます）" });
            }
            add_work(&path, &v, crate::now_ms(), &local_now())
        } else {
            read(&path, &v, crate::now_ms())
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }));
    Some(out)
}

pub fn db_path(ksan_home: &Path) -> PathBuf {
    ksan_home.join("ReviewInsight").join("reviewinsight.db")
}

/// ReviewInsight の PC 版が起動しているか（Windows の tasklist で見る）
fn running() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {EXE}"), "/NH"])
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains(EXE))
            .unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// ReviewInsight の時刻の形（ローカル時刻の `YYYY-MM-DD HH:MM:SS`。日本時間として作る）
fn local_now() -> String {
    let now = crate::now_ms();
    let jst = now + crate::clock::JST_MS;
    let secs = jst.rem_euclid(crate::clock::DAY_MS) / 1000;
    format!(
        "{} {:02}:{:02}:{:02}",
        crate::clock::ymd(now, crate::clock::JST_MS),
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

fn range(v: &Value, now_ms: i64) -> Result<(String, String), String> {
    let today = crate::clock::ymd(now_ms, crate::clock::JST_MS);
    let pick = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let to = pick("to").unwrap_or_else(|| today.clone());
    let from = pick("from").unwrap_or_else(|| format!("{}-01", &today[..7]));
    if !super::is_ymd(&from) || !super::is_ymd(&to) || from > to {
        return Err("期間は YYYY-MM-DD で、最初の日を最後の日より前にしてください".into());
    }
    Ok((from, to))
}

/// 読む（読み取り専用で開く）
pub fn read(path: &Path, v: &Value, now_ms: i64) -> Value {
    let db = match Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(d) => d,
        Err(e) => return json!({ "error": format!("ReviewInsight の DB を開けません（{e}）") }),
    };
    let r = match v["what"].as_str().unwrap_or("work") {
        "projects" => projects(&db),
        "reviews" => range(v, now_ms).map_err(rusqlite::Error::InvalidParameterName).and_then(|(f, t)| reviews(&db, &f, &t, v["query"].as_str().unwrap_or_default())),
        _ => range(v, now_ms).map_err(rusqlite::Error::InvalidParameterName).and_then(|(f, t)| work(&db, &f, &t)),
    };
    r.unwrap_or_else(|e| json!({ "error": format!("ReviewInsight を読めません（{e}）") }))
}

fn rows(db: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql], cols: &[&str]) -> rusqlite::Result<Vec<Value>> {
    let mut st = db.prepare(sql)?;
    let out = st
        .query_map(p, |r| {
            let mut o = serde_json::Map::new();
            for (i, c) in cols.iter().enumerate() {
                let v: rusqlite::types::Value = r.get(i)?;
                o.insert(
                    (*c).to_string(),
                    match v {
                        rusqlite::types::Value::Integer(n) => json!(n),
                        rusqlite::types::Value::Real(f) => json!(f),
                        rusqlite::types::Value::Text(s) => json!(cut(&s, 300)),
                        _ => Value::Null,
                    },
                );
            }
            Ok(Value::Object(o))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(out)
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn projects(db: &Connection) -> rusqlite::Result<Value> {
    let list = rows(
        db,
        "SELECT p.project_name,
                (SELECT COUNT(*) FROM work_cases c WHERE c.project_id = p.id AND c.tombstone = 0),
                (SELECT COUNT(*) FROM work_records w WHERE w.project_id = p.id AND w.tombstone = 0),
                (SELECT MAX(worked_on) FROM work_records w WHERE w.project_id = p.id AND w.tombstone = 0)
         FROM projects p WHERE p.tombstone = 0 ORDER BY 4 DESC, 1",
        &[],
        &["project", "cases", "records", "lastWorkedOn"],
    )?;
    let cases = rows(
        db,
        "SELECT p.project_name, c.case_name, c.status, c.due_date
         FROM work_cases c JOIN projects p ON p.id = c.project_id
         WHERE c.tombstone = 0 AND p.tombstone = 0 ORDER BY c.updated_at DESC LIMIT 40",
        &[],
        &["project", "case", "status", "due"],
    )?;
    Ok(json!({ "projects": list, "recentCases": cases }))
}

fn work(db: &Connection, from: &str, to: &str) -> rusqlite::Result<Value> {
    let p: [&dyn rusqlite::ToSql; 2] = [&from, &to];
    let total: i64 = db.query_row(
        "SELECT COALESCE(SUM(worked_minutes), 0) FROM work_records WHERE tombstone = 0 AND worked_on BETWEEN ?1 AND ?2",
        params![from, to],
        |r| r.get(0),
    )?;
    let by_project = rows(
        db,
        "SELECT p.project_name, SUM(w.worked_minutes) FROM work_records w JOIN projects p ON p.id = w.project_id
         WHERE w.tombstone = 0 AND w.worked_on BETWEEN ?1 AND ?2 GROUP BY p.project_name ORDER BY 2 DESC",
        &p,
        &["project", "minutes"],
    )?;
    let by_process = rows(
        db,
        "SELECT process, SUM(worked_minutes) FROM work_records
         WHERE tombstone = 0 AND worked_on BETWEEN ?1 AND ?2 GROUP BY process ORDER BY 2 DESC",
        &p,
        &["process", "minutes"],
    )?;
    let recent = rows(
        db,
        "SELECT w.worked_on, p.project_name, c.case_name, w.process, w.worked_minutes, w.merge_request_steps, w.notes
         FROM work_records w JOIN projects p ON p.id = w.project_id LEFT JOIN work_cases c ON c.id = w.case_id
         WHERE w.tombstone = 0 AND w.worked_on BETWEEN ?1 AND ?2 ORDER BY w.worked_on DESC, w.created_at DESC LIMIT 20",
        &p,
        &["date", "project", "case", "process", "minutes", "steps", "notes"],
    )?;
    Ok(json!({
        "from": from, "to": to,
        "totalMinutes": total, "personDays": (total as f64 / 480.0 * 100.0).round() / 100.0,
        "byProject": by_project, "byProcess": by_process, "recent": recent,
        "note": "人日は 480 分で 1 日"
    }))
}

fn reviews(db: &Connection, from: &str, to: &str, query: &str) -> rusqlite::Result<Value> {
    let like = format!("%{}%", query.trim().replace(['%', '_'], ""));
    let p: [&dyn rusqlite::ToSql; 3] = [&from, &to, &like];
    let day = "substr(COALESCE(reviewed_at, created_at), 1, 10)";
    let cond = format!(
        "tombstone = 0 AND {day} BETWEEN ?1 AND ?2 AND (COALESCE(original_text,'') || COALESCE(summary,'') || COALESCE(root_cause,'') || COALESCE(prevention,'')) LIKE ?3"
    );
    let total: i64 = db.query_row(&format!("SELECT COUNT(*) FROM review_comments WHERE {cond}"), params![from, to, like], |r| r.get(0))?;
    let by = |col: &str| {
        rows(
            db,
            &format!("SELECT COALESCE(NULLIF({col}, ''), '（なし）'), COUNT(*) FROM review_comments WHERE {cond} GROUP BY 1 ORDER BY 2 DESC LIMIT 10"),
            &p,
            &["name", "count"],
        )
    };
    let recent = rows(
        db,
        &format!(
            "SELECT {day}, project_name, process, COALESCE(NULLIF(summary, ''), original_text), category, severity, root_cause, prevention
             FROM review_comments WHERE {cond} ORDER BY {day} DESC LIMIT 20"
        ),
        &p,
        &["date", "project", "process", "issue", "category", "severity", "cause", "prevention"],
    )?;
    Ok(json!({
        "from": from, "to": to, "query": query, "total": total,
        "byCategory": by("category")?, "byCause": by("cause_process")?, "bySeverity": by("severity")?,
        "recent": recent
    }))
}

/// 実績を 1 件足す（ReviewInsight の insertWorkRecord・updateWorkRecordSteps と同じ形）
pub fn add_work(path: &Path, v: &Value, now_ms: i64, now_local: &str) -> Value {
    match try_add_work(path, v, now_ms, now_local) {
        Ok(x) => x,
        Err(e) => json!({ "error": e }),
    }
}

fn try_add_work(path: &Path, v: &Value, now_ms: i64, now_local: &str) -> Result<Value, String> {
    let date = super::recent_date(&v["date"], now_ms, WRITE_BACK_DAYS)?;
    let minutes = v["minutes"].as_i64().ok_or("作業時間（分）がありません")?;
    if !(1..=1440).contains(&minutes) {
        return Err("作業時間は 1〜1440 分で入れてください".into());
    }
    let project = v["project"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("プロジェクトの名前がありません")?;
    let process = v["process"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("実装");
    let notes = v["notes"].as_str().map(str::trim).unwrap_or_default();
    let mut db = Connection::open(path).map_err(|e| format!("ReviewInsight の DB を開けません（{e}）"))?;
    let find = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Vec<String>, String> {
        let mut st = db.prepare(sql).map_err(|e| e.to_string())?;
        let ids = st
            .query_map(p, |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        Ok(ids)
    };
    let pids = find("SELECT id FROM projects WHERE tombstone = 0 AND project_name = ?1", &[&project])?;
    let pid = match pids.as_slice() {
        [one] => one.clone(),
        [] => return Err(format!("プロジェクト「{project}」がありません（reviewinsight_read の projects で名前を確かめる）")),
        _ => return Err(format!("プロジェクト「{project}」が 2 つ以上あります。ReviewInsight で記録してください")),
    };
    let case_id = match v["case"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(c) => {
            let ids = find("SELECT id FROM work_cases WHERE tombstone = 0 AND project_id = ?1 AND case_name = ?2", &[&pid, &c])?;
            match ids.as_slice() {
                [one] => Some(one.clone()),
                [] => return Err(format!("案件「{c}」がそのプロジェクトにありません")),
                _ => return Err(format!("案件「{c}」が 2 つ以上あります。ReviewInsight で記録してください")),
            }
        }
    };
    let id = uuid_v4();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO work_records (id, project_id, case_id, worked_on, process, language, worked_minutes, person_days, notes, entry_source, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ROUND(?7 / 480.0, 4), ?8, ?9, ?10, ?10)",
        params![id, pid, case_id, date, process, "", minutes, notes, "altair", now_local],
    )
    .map_err(|e| format!("書けません（{e}）"))?;
    tx.execute(
        "UPDATE work_records SET language = ?2, added_steps = ?3, deleted_steps = ?4, merge_request_steps = ?3 + ?4, updated_at = ?5 WHERE id = ?1",
        params![id, "", 0, 0, now_local],
    )
    .map_err(|e| format!("書けません（{e}）"))?;
    tx.commit().map_err(|e| format!("書けません（{e}）"))?;
    Ok(json!({ "ok": true, "date": date, "project": project, "case": v["case"], "process": process, "minutes": minutes }))
}

/// ReviewInsight の newId（crypto.randomUUID）と同じ形の id
fn uuid_v4() -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(dir: &Path) -> PathBuf {
        let p = dir.join("reviewinsight.db");
        let db = Connection::open(&p).unwrap();
        db.execute_batch(
            "CREATE TABLE projects (id TEXT PRIMARY KEY, project_name TEXT, tombstone INTEGER DEFAULT 0);
             CREATE TABLE work_cases (id TEXT PRIMARY KEY, project_id TEXT, case_name TEXT, status TEXT, due_date TEXT, updated_at TEXT, tombstone INTEGER DEFAULT 0);
             CREATE TABLE work_records (id TEXT PRIMARY KEY, project_id TEXT, case_id TEXT, worked_on TEXT, process TEXT, language TEXT,
               merge_request_steps INTEGER DEFAULT 0, added_steps INTEGER DEFAULT 0, deleted_steps INTEGER DEFAULT 0, worked_minutes INTEGER,
               person_days REAL, notes TEXT, entry_source TEXT, created_at TEXT, updated_at TEXT, tombstone INTEGER DEFAULT 0);
             CREATE TABLE review_comments (id TEXT PRIMARY KEY, project_name TEXT, process TEXT, original_text TEXT, summary TEXT, category TEXT,
               severity TEXT, root_cause TEXT, prevention TEXT, cause_process TEXT, reviewed_at TEXT, created_at TEXT, tombstone INTEGER DEFAULT 0);
             INSERT INTO projects VALUES ('p1', '架空プロジェクト', 0), ('p2', '消したもの', 1);
             INSERT INTO work_cases VALUES ('c1', 'p1', '画面の改修', '進行中', NULL, '2026-12-01', 0);
             INSERT INTO work_records (id, project_id, worked_on, process, worked_minutes, created_at, tombstone)
               VALUES ('w1', 'p1', '2026-12-02', '実装', 120, '2026-12-02', 0), ('w2', 'p1', '2026-11-02', '設計', 60, '2026-11-02', 0);
             INSERT INTO review_comments (id, project_name, process, original_text, category, cause_process, reviewed_at, created_at, tombstone)
               VALUES ('r1', '架空プロジェクト', '実装', '変数名がわかりにくい', '命名', '実装', '2026-12-03', '2026-12-03', 0);",
        )
        .unwrap();
        p
    }

    #[test]
    fn 期間の実績と指摘を数える() {
        let dir = tempfile::tempdir().unwrap();
        let p = sample(dir.path());
        let now = crate::clock::days_from_civil(2026, 12, 7) * crate::clock::DAY_MS;
        let w = read(&p, &json!({ "what": "work" }), now);
        assert_eq!(w["totalMinutes"], 120, "{w}");
        assert_eq!(w["byProject"][0]["project"], "架空プロジェクト");
        let r = read(&p, &json!({ "what": "reviews", "query": "変数" }), now);
        assert_eq!(r["total"], 1, "{r}");
        assert_eq!(r["byCategory"][0]["name"], "命名");
        let pr = read(&p, &json!({ "what": "projects" }), now);
        assert_eq!(pr["projects"].as_array().unwrap().len(), 1, "{pr}");
    }

    #[test]
    fn 実績は今あるプロジェクトにだけ足す() {
        let dir = tempfile::tempdir().unwrap();
        let p = sample(dir.path());
        let now = crate::clock::days_from_civil(2026, 12, 7) * crate::clock::DAY_MS;
        let ok = add_work(&p, &json!({ "project": "架空プロジェクト", "case": "画面の改修", "minutes": 90, "notes": "Altair から" }), now, "2026-12-07 10:00:00");
        assert_eq!(ok["ok"], true, "{ok}");
        let db = Connection::open(&p).unwrap();
        let (m, src, pd, case): (i64, String, f64, String) = db
            .query_row("SELECT worked_minutes, entry_source, person_days, case_id FROM work_records WHERE entry_source = 'altair'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!((m, src.as_str(), pd, case.as_str()), (90, "altair", 0.1875, "c1"));
        assert!(add_work(&p, &json!({ "project": "消したもの", "minutes": 30 }), now, "x")["error"].is_string());
        assert!(add_work(&p, &json!({ "project": "架空プロジェクト", "minutes": 0 }), now, "x")["error"].is_string());
        assert!(add_work(&p, &json!({ "project": "架空プロジェクト", "case": "ない案件", "minutes": 30 }), now, "x")["error"].is_string());
    }
}
