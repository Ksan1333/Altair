//! 会話の道具を増やす（T5。2026-12-06）。PC のアプリ・その場で書くスクリプト・登録したフォルダーのファイル・GitHub・天気・予定。
//!
//! - `pc_script`：モデルがその場で PowerShell のスクリプトを書き、持ち主が画面で中身を見て「実行する」を押したときだけ動かす。
//!   声だけでは承認しない（中身を見ずに通さないため）。`git push`・`gh release` など Altair の決まりで止めているものと、
//!   消す・鍵に触る・隠して動かす類いは、確認の前に断る。持ち主のユーザーで動き、時間は 2 分まで、出力は 8,000 文字まで。
//! - `pc_apps`・`pc_app_open`：スタートメニューのショートカットから、この PC に入っているアプリを探して開く（開くのは確認つき）。
//!   KsanHub のアプリは今までどおり `apps`・`app_open`。
//! - `file_find`・`file_read`：設定で登録したフォルダーの中だけ。鍵らしいファイルは読まない（`repofs` と同じ決まり）。
//! - `github`：`gh` で Issue と PR を読むだけ（登録したリポジトリの origin から owner/name を取る）。
//! - `weather`：Open-Meteo（鍵なし）。外へ出るのは設定した場所の緯度・経度だけ。
//! - `calendar`：Google カレンダーの「iCal 形式の非公開 URL」を鍵の置き場（`altair.calendar-ics`）に入れると、読むだけ。
//!   繰り返しの予定（RRULE）は最初の 1 回しか分からない。
//!
//! どれも個人に触れるので、入力を学習に使うモデルには渡さない（`ai::OPEN_TOOLS` に入れない）。

use crate::server::Shared;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PC_SCRIPT: &str = "pc_script";
pub const PC_APPS: &str = "pc_apps";
pub const PC_APP_OPEN: &str = "pc_app_open";
pub const FILE_FIND: &str = "file_find";
pub const FILE_READ: &str = "file_read";
pub const GITHUB: &str = "github";
pub const WEATHER: &str = "weather";
pub const CALENDAR: &str = "calendar";

/// スクリプトの時間の上限
pub const SCRIPT_SECS: u64 = 120;
/// スクリプトの出力の上限（標準出力・エラー出力それぞれ）
pub const SCRIPT_OUT_MAX: usize = 8_000;
/// スクリプトの長さの上限
pub const SCRIPT_MAX: usize = 20_000;
/// 予定の鍵の名前
pub const CALENDAR_KEY: &str = "calendar-ics";
/// Kurashi（持ち主の食事と運動の記録の Web アプリ）に体重を書く（2026-12-07）
pub const KURASHI_WEIGHT: &str = "kurashi_weight";
/// Kurashi の URL と合言葉の鍵（資格情報マネージャー）
pub const KURASHI_URL_KEY: &str = "kurashi-url";
pub const KURASHI_TOKEN_KEY: &str = "kurashi-token";

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    // (名前, 設定の 1 行, 確認が要るか, 仕様)
    vec![
        (
            PC_SCRIPT,
            "その場で PowerShell のスクリプトを書いて動かす（画面で中身を見て確認が要る）",
            true,
            json!({ "type": "function", "function": {
                "name": PC_SCRIPT,
                "description": "この PC で PowerShell のスクリプトを動かす。ほかの道具でできないこと（ファイルの整理・変換、アプリの操作、情報を集めるなど）に使う。持ち主が画面でスクリプトの中身を見て承認したときだけ動く。持ち主のユーザーで動き、2 分で止まる。標準出力が結果として返る。消す・上書きする操作は、先に何が変わるかを書き出してから。git push・git tag・gh release・gh workflow・支払い・送金・他の人へのメッセージ・鍵や資格情報に触る操作はしない（断られる）。",
                "parameters": { "type": "object", "properties": {
                    "purpose": { "type": "string", "description": "何をするスクリプトか（持ち主に見せる 1 文）" },
                    "script": { "type": "string", "description": "PowerShell 5.1 で動くスクリプト" }
                }, "required": ["purpose", "script"] }
            } }),
        ),
        (
            PC_APPS,
            "この PC に入っているアプリ（スタートメニュー）を探す",
            false,
            json!({ "type": "function", "function": {
                "name": PC_APPS,
                "description": "この PC のスタートメニューにあるアプリを名前で探す（読み取り専用）。開くときは pc_app_open に name を渡す。",
                "parameters": { "type": "object", "properties": {
                    "query": { "type": "string", "description": "名前に含まれる言葉（空なら最初の 40 件）" }
                } }
            } }),
        ),
        (
            PC_APP_OPEN,
            "この PC のアプリを開く（確認が要る）",
            true,
            json!({ "type": "function", "function": {
                "name": PC_APP_OPEN,
                "description": "この PC のアプリを開く（持ち主の確認が要る）。name は pc_apps の結果の name をそのまま使う。",
                "parameters": { "type": "object", "properties": {
                    "name": { "type": "string", "description": "pc_apps の name" }
                }, "required": ["name"] }
            } }),
        ),
        (
            FILE_FIND,
            "登録したフォルダーの中でファイルを名前で探す",
            false,
            json!({ "type": "function", "function": {
                "name": FILE_FIND,
                "description": "持ち主が設定で登録したフォルダーの中で、ファイルを名前の一部で探す（読み取り専用）。結果は絶対パス。",
                "parameters": { "type": "object", "properties": {
                    "query": { "type": "string", "description": "ファイル名に含まれる言葉" }
                }, "required": ["query"] }
            } }),
        ),
        (
            FILE_READ,
            "登録したフォルダーのファイルを読む",
            false,
            json!({ "type": "function", "function": {
                "name": FILE_READ,
                "description": "登録したフォルダーの中のテキストのファイルを読む（48KB まで）。path は file_find の結果の絶対パス。",
                "parameters": { "type": "object", "properties": {
                    "path": { "type": "string", "description": "絶対パス" }
                }, "required": ["path"] }
            } }),
        ),
        (
            GITHUB,
            "GitHub の Issue と PR を読む（gh）",
            false,
            json!({ "type": "function", "function": {
                "name": GITHUB,
                "description": "登録したリポジトリの GitHub の Issue と PR を読む（読み取り専用）。一覧は kind に issues か prs、1 件の中身は issue か pr と number。",
                "parameters": { "type": "object", "properties": {
                    "repo": { "type": "string", "description": "Altair に登録したリポジトリの名前" },
                    "kind": { "type": "string", "enum": ["issues", "prs", "issue", "pr"] },
                    "number": { "type": "integer", "description": "issue・pr のとき" }
                }, "required": ["repo", "kind"] }
            } }),
        ),
        (
            WEATHER,
            "設定した場所の天気（Open-Meteo）",
            false,
            json!({ "type": "function", "function": {
                "name": WEATHER,
                "description": "持ち主が設定した場所の、今日から数日の天気（最高・最低気温、降水確率、天気）を見る。",
                "parameters": { "type": "object", "properties": {
                    "days": { "type": "integer", "description": "何日分か（1〜7。既定 3）" }
                } }
            } }),
        ),
        (
            KURASHI_WEIGHT,
            "Kurashi に体重を記録する（確認つき。URL と合言葉を鍵に入れる）",
            true,
            json!({ "type": "function", "function": {
                "name": KURASHI_WEIGHT,
                "description": "持ち主の Kurashi（食事と運動の記録の Web アプリ）に、その日の体重を記録する。ほかの記録（習慣・食事・メモ）は変えない。声では「暮らし」「クラシ」「クラス」などと聞き取られることがある。記録を頼まれたら、文で聞き返さずにすぐ呼ぶ（書く前の確認は Altair が画面と声で出す）。",
                "parameters": { "type": "object", "properties": {
                    "weight": { "type": "number", "description": "体重（kg。20〜300。0.1 kg まで）" },
                    "date": { "type": "string", "description": "日付 YYYY-MM-DD（日本時間。省くと今日。7 日前まで）" }
                }, "required": ["weight"] }
            } }),
        ),
        (
            CALENDAR,
            "Google カレンダーの予定を読む（iCal の URL を鍵に入れる）",
            false,
            json!({ "type": "function", "function": {
                "name": CALENDAR,
                "description": "持ち主の Google カレンダーの予定を読む（読み取り専用。足す・変えることはできない）。繰り返しの予定は最初の回しか分からないことがある。",
                "parameters": { "type": "object", "properties": {
                    "days": { "type": "integer", "description": "今日から何日分か（1〜14。既定 2）" }
                } }
            } }),
        ),
    ]
}

/// 確認の画面に出す文。スクリプトは 1 行目に目的、空行のあとに中身（画面は中身をコードとして出す）
pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    match name {
        PC_SCRIPT => Some(format!(
            "スクリプトを動かす：{}\n\n{}",
            v["purpose"].as_str().unwrap_or_default().trim(),
            v["script"].as_str().unwrap_or_default()
        )),
        PC_APP_OPEN => Some(format!(
            "アプリを開く：{}",
            v["name"].as_str().unwrap_or_default().trim()
        )),
        KURASHI_WEIGHT => Some(match kurashi_input(v, crate::now_ms()) {
            Ok((date, w)) => format!("Kurashi に体重を記録する：{date} に {w:.1} kg"),
            Err(e) => format!("Kurashi に体重を記録する（{e}）"),
        }),
        _ => None,
    }
}

/// 確認の前に断るか（Altair の決まりで止めていること・取り返しのつかないこと・隠して動かすこと）。断るわけを返す
pub fn script_denied(script: &str) -> Option<&'static str> {
    if script.trim().is_empty() {
        return Some("スクリプトが空です");
    }
    if script.len() > SCRIPT_MAX {
        return Some("スクリプトが長すぎます（20,000 文字まで）");
    }
    let s = script.to_ascii_lowercase().replace(['\t', '`'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    const RULES: [(&str, &str); 22] = [
        ("git push", "git push は Altair の決まりでしません"),
        ("git tag", "git tag は Altair の決まりでしません"),
        ("gh release", "Release は持ち主が行います"),
        ("gh workflow", "GitHub Actions は使いません"),
        (
            "gh api",
            "gh api は書き込みもできるので使いません（github の道具で読みます）",
        ),
        ("format-volume", "ドライブの初期化はしません"),
        ("clear-disk", "ドライブの初期化はしません"),
        ("diskpart", "ドライブの操作はしません"),
        ("bcdedit", "起動の設定は変えません"),
        ("vssadmin", "復元ポイントには触りません"),
        ("cipher /w", "消去はしません"),
        ("cmdkey", "資格情報には触りません"),
        ("credentialmanager", "資格情報には触りません"),
        ("get-storedcredential", "資格情報には触りません"),
        ("\\.ssh", "鍵のフォルダーには触りません"),
        ("/.ssh", "鍵のフォルダーには触りません"),
        ("-encodedcommand", "中身を隠したコマンドは動かしません"),
        ("frombase64string", "中身を隠したコマンドは動かしません"),
        ("downloadstring", "取ってきたコードは動かしません"),
        ("invoke-expression", "組み立てたコードは動かしません"),
        ("set-executionpolicy", "実行の決まりは変えません"),
        ("send-mailmessage", "他の人へのメッセージは送りません"),
    ];
    for (w, why) in RULES {
        if s.contains(w) {
            return Some(why);
        }
    }
    // iex（invoke-expression の短い名前）。単語として出てきたときだけ
    if s.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .any(|w| w == "iex")
    {
        return Some("組み立てたコードは動かしません");
    }
    // 鍵の置き場（altair.<名前>）を読む・消す
    if s.contains("altair.") && (s.contains("credential") || s.contains("vault")) {
        return Some("鍵の置き場には触りません");
    }
    None
}

/// 出力を上限で切る
fn clip(s: &str, max: usize) -> (String, bool) {
    if s.chars().count() <= max {
        return (s.to_string(), false);
    }
    (s.chars().take(max).collect(), true)
}

/// スクリプトを動かす（確認が済んだあと）。スクリプトは `<データ>\scripts\<ID>.ps1` に残す
async fn run_script(app: &Shared, v: &Value) -> Value {
    let script = v["script"].as_str().unwrap_or_default();
    if let Some(why) = script_denied(script) {
        return json!({ "error": why });
    }
    let Some(home) = app.home() else {
        return json!({ "error": "データの場所が分かりません" });
    };
    let dir = home.join("scripts");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return json!({ "error": format!("スクリプトの置き場を作れません: {e}") });
    }
    let file = dir.join(format!("{}.ps1", crate::new_id()));
    // PowerShell 5.1 が日本語を読み違えないよう、BOM つきの UTF-8 で書く
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend_from_slice(
        format!("$OutputEncoding = [Console]::OutputEncoding = [Text.Encoding]::UTF8\r\n{script}")
            .as_bytes(),
    );
    if let Err(e) = std::fs::write(&file, body) {
        return json!({ "error": format!("スクリプトを書けません: {e}") });
    }
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&file)
    .current_dir(&dir)
    .stdin(std::process::Stdio::null())
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let started = std::time::Instant::now();
    match tokio::time::timeout(Duration::from_secs(SCRIPT_SECS), cmd.output()).await {
        Err(_) => json!({ "error": format!("{SCRIPT_SECS} 秒で終わらなかったので止めました") }),
        Ok(Err(e)) => json!({ "error": format!("PowerShell を起動できません: {e}") }),
        Ok(Ok(out)) => {
            let (stdout, cut_out) = clip(&String::from_utf8_lossy(&out.stdout), SCRIPT_OUT_MAX);
            let (stderr, cut_err) = clip(&String::from_utf8_lossy(&out.stderr), SCRIPT_OUT_MAX);
            json!({
                "exitCode": out.status.code(),
                "stdout": stdout,
                "stderr": stderr,
                "truncated": cut_out || cut_err,
                "seconds": started.elapsed().as_secs(),
            })
        }
    }
}

/// スタートメニューの置き場（PC 全体とこのユーザー）
fn start_menu_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("ProgramData") {
        out.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(p) = std::env::var("APPDATA") {
        out.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    out
}

/// ショートカットを集める（名前 → パス）。アンインストールの類いは除く
pub fn collect_shortcuts(dirs: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 4 {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let ext = p
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
                continue;
            }
            let name = p
                .file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_string();
            let low = name.to_lowercase();
            if name.is_empty() || low.contains("uninstall") || name.contains("アンインストール")
            {
                continue;
            }
            if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                out.push((name, p));
            }
        }
    }
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out
}

/// 名前で絞る（大文字・小文字は区別しない）
pub fn match_apps<'a>(apps: &'a [(String, PathBuf)], query: &str) -> Vec<&'a str> {
    let q = query.trim().to_lowercase();
    apps.iter()
        .filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q))
        .map(|(n, _)| n.as_str())
        .take(40)
        .collect()
}

/// 登録したフォルダー（今あるものだけ）
fn folders(app: &Shared) -> Vec<PathBuf> {
    app.settings()
        .tools
        .folders
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

/// 絶対パスが登録したフォルダーの中か。中なら（根, 根からの相対パス）
pub fn inside(roots: &[PathBuf], path: &Path) -> Option<(PathBuf, String)> {
    let p = std::fs::canonicalize(path).ok()?;
    for r in roots {
        let Ok(root) = std::fs::canonicalize(r) else {
            continue;
        };
        if let Ok(rel) = p.strip_prefix(&root) {
            return Some((r.clone(), rel.to_string_lossy().replace('\\', "/")));
        }
    }
    None
}

/// origin の URL から owner/name を取る（github.com のものだけ）
pub fn github_slug(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = u
        .strip_prefix("https://github.com/")
        .or_else(|| u.strip_prefix("git@github.com:"))
        .or_else(|| u.strip_prefix("ssh://git@github.com/"))?;
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (ok(owner) && ok(name) && parts.next().is_none()).then(|| format!("{owner}/{name}"))
}

async fn github(app: &Shared, v: &Value) -> Value {
    let repo_name = v["repo"].as_str().unwrap_or_default().trim();
    let Some(repo) = app
        .store
        .repos()
        .unwrap_or_default()
        .into_iter()
        .find(|r| r.name.eq_ignore_ascii_case(repo_name))
    else {
        return json!({ "error": "そのリポジトリは Altair に登録されていません" });
    };
    if repo.destination == "local" {
        return json!({ "error": "このリポジトリは「ローカルだけ」なので、外のモデルに Issue と PR を見せません" });
    }
    let path = repo.path.clone();
    let origin = tokio::task::spawn_blocking(move || {
        crate::git::run(Path::new(&path), &["remote", "get-url", "origin"])
    })
    .await
    .ok()
    .and_then(|r| r.ok());
    let Some(slug) = origin.and_then(|u| github_slug(&u)) else {
        return json!({ "error": "origin が GitHub ではありません" });
    };
    let n = v["number"].as_u64().unwrap_or(0).to_string();
    let args: Vec<&str> = match v["kind"].as_str().unwrap_or_default() {
        "issues" => vec![
            "issue",
            "list",
            "--repo",
            &slug,
            "--limit",
            "20",
            "--json",
            "number,title,state,updatedAt,labels",
        ],
        "prs" => vec![
            "pr",
            "list",
            "--repo",
            &slug,
            "--limit",
            "20",
            "--json",
            "number,title,state,updatedAt,headRefName",
        ],
        "issue" => vec![
            "issue",
            "view",
            &n,
            "--repo",
            &slug,
            "--json",
            "number,title,state,body,comments",
        ],
        "pr" => vec![
            "pr",
            "view",
            &n,
            "--repo",
            &slug,
            "--json",
            "number,title,state,body,files,comments",
        ],
        _ => return json!({ "error": "kind は issues・prs・issue・pr のどれかです" }),
    };
    let mut cmd = tokio::process::Command::new("gh");
    cmd.args(&args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
        Err(_) => json!({ "error": "gh が 30 秒で終わりませんでした" }),
        Ok(Err(e)) => json!({ "error": format!("gh を起動できません: {e}") }),
        Ok(Ok(out)) if !out.status.success() => {
            json!({ "error": clip(&String::from_utf8_lossy(&out.stderr), 500).0 })
        }
        Ok(Ok(out)) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let (t, cut) = clip(&text, 16_000);
            json!({ "repo": slug, "result": serde_json::from_str::<Value>(&t).unwrap_or(Value::String(t)), "truncated": cut })
        }
    }
}

/// Open-Meteo の答えを短くする（日付ごとの最高・最低・降水確率・天気）
pub fn weather_days(v: &Value) -> Vec<Value> {
    let d = &v["daily"];
    let dates = d["time"].as_array().cloned().unwrap_or_default();
    dates
        .iter()
        .enumerate()
        .map(|(i, date)| {
            json!({
                "date": date,
                "max": d["temperature_2m_max"][i],
                "min": d["temperature_2m_min"][i],
                "rain": d["precipitation_probability_max"][i],
                "sky": weather_word(d["weather_code"][i].as_i64().unwrap_or(-1)),
            })
        })
        .collect()
}

/// WMO の天気の番号を言葉にする
pub fn weather_word(code: i64) -> &'static str {
    match code {
        0 => "晴れ",
        1 | 2 => "晴れ時々くもり",
        3 => "くもり",
        45 | 48 => "霧",
        51..=57 => "霧雨",
        61..=67 | 80..=82 => "雨",
        71..=77 | 85 | 86 => "雪",
        95..=99 => "雷雨",
        _ => "不明",
    }
}

async fn weather(app: &Shared, v: &Value) -> Value {
    let t = app.settings().tools;
    let (Some(lat), Some(lon)) = (t.weather_lat, t.weather_lon) else {
        return json!({ "error": "天気の場所が設定されていません（設定の「道具」の「道具の設定」で緯度・経度を入れる）" });
    };
    let days = v["days"].as_u64().unwrap_or(3).clamp(1, 7);
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=Asia%2FTokyo&forecast_days={days}"
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build();
    let res = match client {
        Ok(c) => c.get(url).send().await,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    match res {
        Ok(r) if r.status().is_success() => match r.json::<Value>().await {
            Ok(body) => json!({ "place": t.weather_place, "days": weather_days(&body) }),
            Err(e) => json!({ "error": format!("天気の答えを読めません: {e}") }),
        },
        Ok(r) => json!({ "error": format!("天気を取れません（{}）", r.status()) }),
        Err(e) => json!({ "error": format!("天気を取れません: {e}") }),
    }
}

/// iCal の 1 件
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub start: String,
    pub end: String,
    pub summary: String,
    pub location: String,
    pub all_day: bool,
    pub repeats: bool,
}

/// iCal の日時を「YYYY-MM-DD HH:MM」（日本時間）にする。Z（UTC）は 9 時間足す。日付だけなら終日
pub fn ics_time(value: &str) -> Option<(String, bool, i64)> {
    let v = value.trim();
    let digits: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 8 {
        let (y, m, d) = (&digits[0..4], &digits[4..6], &digits[6..8]);
        let key = format!("{y}{m}{d}0000").parse().ok()?;
        return Some((format!("{y}-{m}-{d}"), true, key));
    }
    if digits.len() < 12 {
        return None;
    }
    let (y, mo, d, h, mi): (i32, u32, u32, u32, u32) = (
        digits[0..4].parse().ok()?,
        digits[4..6].parse().ok()?,
        digits[6..8].parse().ok()?,
        digits[8..10].parse().ok()?,
        digits[10..12].parse().ok()?,
    );
    let (y, mo, d, h) = if v.ends_with('Z') {
        add_hours(y, mo, d, h, 9)
    } else {
        (y, mo, d, h)
    };
    let key = format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}").parse().ok()?;
    Some((format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}"), false, key))
}

fn add_hours(y: i32, mo: u32, d: u32, h: u32, add: u32) -> (i32, u32, u32, u32) {
    let h2 = h + add;
    if h2 < 24 {
        return (y, mo, d, h2);
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let last = match mo {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (y, mo, d) = if d < last {
        (y, mo, d + 1)
    } else if mo < 12 {
        (y, mo + 1, 1)
    } else {
        (y + 1, 1, 1)
    };
    (y, mo, d, h2 - 24)
}

/// iCal の本文から、from〜to（YYYYMMDDHHMM の数）に始まる予定を拾う。折り返した行をつなぐ
pub fn parse_ics(text: &str, from: i64, to: i64) -> Vec<Event> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let unescape = |s: &str| {
        s.replace("\\n", " ")
            .replace("\\,", ",")
            .replace("\\;", ";")
            .replace("\\\\", "\\")
    };
    let mut out = Vec::new();
    // 読んでいる予定と、その始まりの並べるための数（YYYYMMDDHHMM）
    let mut cur: Option<(Event, Option<i64>)> = None;
    for l in lines {
        if l == "BEGIN:VEVENT" {
            let blank = Event {
                start: String::new(),
                end: String::new(),
                summary: String::new(),
                location: String::new(),
                all_day: false,
                repeats: false,
            };
            cur = Some((blank, None));
            continue;
        }
        if l == "END:VEVENT" {
            if let Some((e, Some(key))) = cur.take()
                && key >= from
                && key < to
            {
                out.push(e);
            }
            continue;
        }
        let Some((e, key)) = cur.as_mut() else {
            continue;
        };
        let Some((head, value)) = l.split_once(':') else {
            continue;
        };
        let prop = head.split(';').next().unwrap_or_default();
        match prop {
            "DTSTART" => {
                if let Some((s, all_day, k)) = ics_time(value) {
                    e.start = s;
                    e.all_day = all_day;
                    *key = Some(k);
                }
            }
            "DTEND" => e.end = ics_time(value).map(|x| x.0).unwrap_or_default(),
            "SUMMARY" => e.summary = unescape(value),
            "LOCATION" => e.location = unescape(value),
            "RRULE" => e.repeats = true,
            _ => {}
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start));
    out
}

async fn calendar(app: &Shared, v: &Value) -> Value {
    let Some(url) = app.keys().read(&crate::keys::target(CALENDAR_KEY)) else {
        return json!({ "error": "予定の URL が入っていません（設定の鍵の置き場に Google カレンダーの「iCal 形式の非公開 URL」を入れる）" });
    };
    if !url.starts_with("https://") {
        return json!({ "error": "予定の URL は https で始まるものだけ使えます" });
    }
    let days = v["days"].as_i64().unwrap_or(2).clamp(1, 14);
    let now = crate::now_ms();
    let fmt = |ms: i64| -> i64 {
        let d = crate::clock::ymd(ms, crate::clock::JST_MS).replace('-', "");
        format!("{d}0000").parse().unwrap_or(0)
    };
    let (from, to) = (fmt(now), fmt(now + days * crate::clock::DAY_MS));
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    let text = match client.get(url).send().await {
        Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
        Ok(r) => return json!({ "error": format!("予定を取れません（{}）", r.status()) }),
        Err(_) => return json!({ "error": "予定を取れません（つながりません）" }),
    };
    let events: Vec<Value> = parse_ics(&text, from, to)
        .into_iter()
        .take(60)
        .map(|e| json!({ "start": e.start, "end": e.end, "title": e.summary, "place": e.location, "allDay": e.all_day, "repeats": e.repeats }))
        .collect();
    json!({ "days": days, "events": events, "note": "繰り返しの予定は最初の回だけが出ることがあります" })
}

/// Kurashi の道具の入力を確かめる：(日付, 体重)。日付は日本時間の今日から 7 日前まで（先の日は断る）
pub fn kurashi_input(v: &Value, now_ms: i64) -> Result<(String, f64), String> {
    let w = v["weight"].as_f64().ok_or("体重がありません")?;
    if !(20.0..=300.0).contains(&w) {
        return Err("体重は 20〜300 kg で入れてください".into());
    }
    let w = (w * 10.0).round() / 10.0;
    let today = crate::clock::ymd(now_ms, crate::clock::JST_MS);
    let date = match v["date"].as_str().map(str::trim).filter(|d| !d.is_empty()) {
        None => today.clone(),
        Some(d) => d.to_string(),
    };
    let ok_form = date.len() == 10
        && date.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
    if !ok_form {
        return Err("日付は YYYY-MM-DD で入れてください".into());
    }
    let week_ago = crate::clock::ymd(now_ms - 7 * crate::clock::DAY_MS, crate::clock::JST_MS);
    if date > today {
        return Err("先の日には記録できません".into());
    }
    if date < week_ago {
        return Err("記録できるのは 7 日前までです".into());
    }
    Ok((date, w))
}

/// Kurashi のその日の記録に体重だけを入れる（ほかの項目は今のまま。Kurashi の PUT /api/days はその日をまるごと置き換えるので、知っている項目をそろえて返す）
pub fn kurashi_day(existing: Option<&Value>, weight: f64) -> Value {
    let e = existing.cloned().unwrap_or_else(|| json!({}));
    let get = |k: &str, d: Value| e.get(k).filter(|x| !x.is_null()).cloned().unwrap_or(d);
    json!({
        "checks": get("checks", json!({})),
        "weight": weight,
        "todos": get("todos", json!([])),
        "memo": get("memo", json!("")),
        "meals": get("meals", json!({})),
        "review": e.get("review").cloned().unwrap_or(Value::Null),
        "nums": get("nums", json!({})),
        "cheat": e.get("cheat").cloned().unwrap_or(Value::Null),
        "photos": get("photos", json!({})),
        "ex": get("ex", json!([])),
    })
}

/// Kurashi に体重を書く。URL と合言葉は鍵の置き場から読み、モデルには渡さない
async fn kurashi_weight(app: &Shared, v: &Value) -> Value {
    let (date, w) = match kurashi_input(v, crate::now_ms()) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e }),
    };
    let keys = app.keys();
    let (Some(base), Some(token)) = (
        keys.read(&crate::keys::target(KURASHI_URL_KEY)),
        keys.read(&crate::keys::target(KURASHI_TOKEN_KEY)),
    ) else {
        return json!({ "error": "Kurashi の URL と合言葉が入っていません（設定の鍵の置き場に入れる）" });
    };
    let base = base.trim().trim_end_matches('/').to_string();
    if !base.starts_with("https://") {
        return json!({ "error": "Kurashi の URL は https で始まるものだけ使えます" });
    }
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(30)).build() {
        Ok(c) => c,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    let auth = format!("Bearer {}", token.trim());
    // その日の今の記録を読む（Kurashi には 1 日だけを読む口がないので、全体を読んでその日だけ使う）
    let state: Value = match client.get(format!("{base}/api/state")).header("authorization", &auth).send().await {
        Ok(r) if r.status().as_u16() == 401 => return json!({ "error": "Kurashi の合言葉が違います（鍵の置き場で入れ直す）" }),
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null),
        Ok(r) => return json!({ "error": format!("Kurashi の記録を読めません（{}）", r.status()) }),
        Err(_) => return json!({ "error": "Kurashi につながりません" }),
    };
    let existing = state["days"].get(&date);
    let before = existing.and_then(|d| d["weight"].as_f64());
    let day = kurashi_day(existing, w);
    match client
        .put(format!("{base}/api/days/{date}"))
        .header("authorization", &auth)
        .json(&day)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => json!({ "ok": true, "date": date, "weight": w, "before": before }),
        Ok(r) => json!({ "error": format!("Kurashi に書けません（{}）", r.status()) }),
        Err(_) => json!({ "error": "Kurashi につながりません" }),
    }
}

/// 道具を動かす（確認は呼ぶ側で済ませる）。知らない名前なら None
pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    Some(match name {
        PC_SCRIPT => run_script(app, v).await,
        PC_APPS => {
            let apps = collect_shortcuts(&start_menu_dirs());
            let names = match_apps(&apps, v["query"].as_str().unwrap_or_default());
            json!({ "apps": names.iter().map(|n| json!({ "name": n })).collect::<Vec<_>>(), "total": apps.len() })
        }
        PC_APP_OPEN => {
            let want = v["name"].as_str().unwrap_or_default().trim();
            let apps = collect_shortcuts(&start_menu_dirs());
            let Some((n, path)) = apps.iter().find(|(n, _)| n.eq_ignore_ascii_case(want)) else {
                return Some(
                    json!({ "error": "そのアプリは見つかりません（pc_apps の name を使う）" }),
                );
            };
            if n.to_lowercase().contains("altair") {
                return Some(json!({ "error": "Altair 自身は Altair からは開けません" }));
            }
            // explorer にショートカットを渡して開く（cmd を通さないので、名前の記号で別のコマンドにならない）
            let mut c = std::process::Command::new("explorer.exe");
            c.arg(path).stdin(std::process::Stdio::null());
            match c.spawn() {
                Ok(_) => json!({ "opened": n }),
                Err(e) => json!({ "error": format!("開けませんでした: {e}") }),
            }
        }
        FILE_FIND => {
            let q = v["query"].as_str().unwrap_or_default().trim();
            if q.is_empty() {
                return Some(json!({ "error": "探す言葉を入れてください" }));
            }
            let roots = folders(app);
            if roots.is_empty() {
                return Some(
                    json!({ "error": "探すフォルダーが登録されていません（設定の「道具」の「道具の設定」で足す）" }),
                );
            }
            let mut found = Vec::new();
            for r in &roots {
                for rel in crate::repofs::find(r, q) {
                    found.push(r.join(rel).to_string_lossy().to_string());
                }
            }
            found.truncate(crate::repofs::FIND_MAX);
            json!({ "files": found })
        }
        FILE_READ => {
            let p = v["path"].as_str().unwrap_or_default().trim();
            let roots = folders(app);
            let Some((root, rel)) = inside(&roots, Path::new(p)) else {
                return Some(json!({ "error": "登録したフォルダーの中のファイルだけ読めます" }));
            };
            match crate::repofs::resolve(&root, &rel).and_then(|f| crate::repofs::read_text(&f)) {
                Ok((text, cut)) => json!({ "path": p, "text": text, "truncated": cut }),
                Err(e) => json!({ "error": e }),
            }
        }
        GITHUB => github(app, v).await,
        WEATHER => weather(app, v).await,
        CALENDAR => calendar(app, v).await,
        KURASHI_WEIGHT => kurashi_weight(app, v).await,
        _ => return None,
    })
}

#[cfg(test)]
mod kurashi_tests {
    use super::*;

    // 2026-12-07 12:00 JST
    const NOW: i64 = 1_796_612_400_000;

    #[test]
    fn 体重と日付を確かめる() {
        let today = crate::clock::ymd(NOW, crate::clock::JST_MS);
        assert_eq!(kurashi_input(&json!({ "weight": 84 }), NOW).unwrap(), (today.clone(), 84.0));
        assert_eq!(kurashi_input(&json!({ "weight": 84.26 }), NOW).unwrap().1, 84.3);
        assert!(kurashi_input(&json!({ "weight": 5 }), NOW).is_err());
        assert!(kurashi_input(&json!({}), NOW).is_err());
        assert!(kurashi_input(&json!({ "weight": 84, "date": "2026/12/07" }), NOW).is_err());
        let tomorrow = crate::clock::ymd(NOW + crate::clock::DAY_MS, crate::clock::JST_MS);
        assert!(kurashi_input(&json!({ "weight": 84, "date": tomorrow }), NOW).is_err());
        let old = crate::clock::ymd(NOW - 8 * crate::clock::DAY_MS, crate::clock::JST_MS);
        assert!(kurashi_input(&json!({ "weight": 84, "date": old }), NOW).is_err());
        let yday = crate::clock::ymd(NOW - crate::clock::DAY_MS, crate::clock::JST_MS);
        assert_eq!(kurashi_input(&json!({ "weight": 84, "date": yday.clone() }), NOW).unwrap().0, yday);
    }

    #[test]
    fn 体重だけを変えてほかの記録は残す() {
        let old = json!({ "checks": { "walk": true }, "weight": 85.0, "memo": "[メモ]", "nums": { "steps": 8000 }, "cheat": true, "ex": [{ "id": "a", "name": "[種目]" }] });
        let d = kurashi_day(Some(&old), 84.0);
        assert_eq!(d["weight"], json!(84.0));
        assert_eq!(d["checks"], json!({ "walk": true }));
        assert_eq!(d["memo"], json!("[メモ]"));
        assert_eq!(d["nums"]["steps"], json!(8000));
        assert_eq!(d["cheat"], json!(true));
        assert_eq!(d["ex"][0]["name"], json!("[種目]"));
        let fresh = kurashi_day(None, 84.0);
        assert_eq!(fresh["todos"], json!([]));
        assert_eq!(fresh["review"], Value::Null);
        assert_eq!(fresh["meals"], json!({}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn スクリプトは決まりで止めているものを確認の前に断る() {
        assert!(script_denied("Get-ChildItem $env:USERPROFILE\\Downloads | Select Name").is_none());
        assert!(script_denied("Start-Process notepad").is_none());
        assert!(script_denied("").is_some());
        assert!(script_denied("git  push origin main").is_some());
        assert!(script_denied("git `\n push").is_some());
        assert!(script_denied("GH RELEASE create v1").is_some());
        assert!(script_denied("powershell -EncodedCommand AAAA").is_some());
        assert!(script_denied("$x = 'a'; iex $x").is_some());
        assert!(script_denied("Get-Content C:\\Users\\a\\.ssh\\id_ed25519").is_some());
        assert!(script_denied("cmdkey /list").is_some());
        // iex を含むだけの別の言葉は通す
        assert!(script_denied("Write-Output 'complex'").is_none());
        assert!(script_denied(&"a".repeat(SCRIPT_MAX + 1)).is_some());
    }

    #[test]
    fn スタートメニューのショートカットを集めて名前で絞る() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Tools");
        std::fs::create_dir_all(&sub).unwrap();
        for f in ["Notepad Plus.lnk", "Uninstall Foo.lnk", "readme.txt"] {
            std::fs::write(dir.path().join(f), "").unwrap();
        }
        std::fs::write(sub.join("Paint Studio.lnk"), "").unwrap();
        std::fs::write(sub.join("ツール アンインストール.lnk"), "").unwrap();
        let apps = collect_shortcuts(&[dir.path().to_path_buf()]);
        let names: Vec<&str> = apps.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["Notepad Plus", "Paint Studio"]);
        assert_eq!(match_apps(&apps, "paint"), vec!["Paint Studio"]);
        assert_eq!(match_apps(&apps, "").len(), 2);
    }

    #[test]
    fn 登録したフォルダーの外は読まない() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "x").unwrap();
        std::fs::write(dir.path().join("b.md"), "y").unwrap();
        let roots = vec![root.clone()];
        assert_eq!(inside(&roots, &root.join("a.md")).unwrap().1, "a.md");
        assert!(inside(&roots, &dir.path().join("b.md")).is_none());
        assert!(inside(&roots, &root.join("..").join("b.md")).is_none());
    }

    #[test]
    fn github_の_owner_と_name() {
        assert_eq!(
            github_slug("https://github.com/owner-1/repo.name.git").as_deref(),
            Some("owner-1/repo.name")
        );
        assert_eq!(
            github_slug("git@github.com:owner/repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(github_slug("https://gitlab.com/owner/repo"), None);
        assert_eq!(github_slug("https://github.com/owner/repo/extra"), None);
        assert_eq!(github_slug("https://github.com/own er/repo"), None);
    }

    #[test]
    fn 天気の答えを短くする() {
        let v = json!({ "daily": { "time": ["2026-12-06", "2026-12-07"], "temperature_2m_max": [12.3, 10.0], "temperature_2m_min": [3.1, 2.0], "precipitation_probability_max": [10, 80], "weather_code": [1, 61] } });
        let d = weather_days(&v);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0]["sky"], "晴れ時々くもり");
        assert_eq!(d[1]["sky"], "雨");
        assert_eq!(d[1]["rain"], 80);
    }

    #[test]
    fn 予定を日本時間で拾い_範囲の外と折り返しを扱う() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20261206T233000Z\r\nDTEND:20261207T003000Z\r\nSUMMARY:朝の\r\n  打ち合わせ\r\nLOCATION:会議室\\, 3 階\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261208\r\nSUMMARY:ゴミの日\r\nRRULE:FREQ=WEEKLY\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20261220T100000\r\nSUMMARY:範囲の外\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let ev = parse_ics(ics, 202612070000, 202612090000);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].start, "2026-12-07 08:30");
        assert_eq!(ev[0].summary, "朝の 打ち合わせ");
        assert_eq!(ev[0].location, "会議室, 3 階");
        assert!(ev[1].all_day && ev[1].repeats);
        // 年の終わりで日付をまたぐ
        assert_eq!(ics_time("20261231T200000Z").unwrap().0, "2027-01-01 05:00");
    }
}
