//! KsanHub のカタログ（`%USERPROFILE%\Documents\Claude\KsanHub\catalog.json`）を読むだけの API（2026-12-03）。
//! アプリの一覧（名前・説明・種類・入っているか）を返す。catalog.json は書き換えない（入れない・消さない）。
//! 「入っているか」は catalog にないので、`launch`（環境変数を含む exe のパス）を展開し、そのファイルがあるかで決める。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// catalog.json の 1 アプリ（使う鍵だけ読む。ほかの鍵は読み飛ばし、欠けていても壊れない）
#[derive(Deserialize)]
struct RawApp {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    /// 「説明」
    #[serde(default)]
    tagline: String,
    #[serde(default)]
    kind: String,
    /// 環境変数を含む exe のパス（PC のアプリの一部にだけある）
    #[serde(default)]
    launch: Option<String>,
    /// 公開のページの URL（kind が pages のものだけにある）
    #[serde(default)]
    url: Option<String>,
}

/// catalog.json（一番上はオブジェクト。アプリは `apps` の配列。`ended` などは読まない）
#[derive(Deserialize)]
struct RawCatalog {
    #[serde(default)]
    apps: Vec<RawApp>,
}

/// 一覧に返す 1 アプリ（PC の道などは出さない）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogApp {
    pub id: String,
    pub name: String,
    /// 説明（catalog の tagline）
    pub description: String,
    pub kind: String,
    /// 入っているか（launch が無ければ null＝分からない）
    pub installed: Option<bool>,
    /// kind が pages のときの公開の URL（それ以外は出さない）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// catalog.json の場所（`%USERPROFILE%\Documents\Claude\KsanHub\catalog.json`）
pub fn catalog_path(home: &Path) -> PathBuf {
    let clone = home
        .join("Documents")
        .join("Claude")
        .join("KsanHub")
        .join("catalog.json");
    // clone がなければ、入っている KsanHub が持っている写しを読む（2026-12-07。clone がなく一覧が読めていなかった）
    let installed = home
        .join("AppData")
        .join("Local")
        .join("Programs")
        .join("KsanHub")
        .join("catalog.json");
    if !clone.is_file() && installed.is_file() {
        return installed;
    }
    clone
}

/// アプリの様子（会話の道具 app_status。2026-12-07）：KsanHub が覚えた最新の版（`<ksanhub>\KsanHub\latest.json`）と、
/// 最後のバックアップ（KsanHub のバックアップの記録）。id が空なら全部
pub fn status(ksan_home: &Path, id: &str) -> serde_json::Value {
    let read = |p: PathBuf| {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or(serde_json::Value::Null)
    };
    let latest = read(ksan_home.join("KsanHub").join("latest.json"));
    let backups = read(crate::notify::daily::backup_state_path(ksan_home));
    let mut ids: Vec<String> = latest
        .as_object()
        .map(|m| m.keys().filter(|k| !k.contains(':')).cloned().collect())
        .unwrap_or_default();
    if let Some(m) = backups["apps"].as_object() {
        ids.extend(m.keys().cloned());
    }
    ids.sort();
    ids.dedup();
    if !id.is_empty() {
        ids.retain(|k| k == id);
    }
    let apps: Vec<serde_json::Value> = ids
        .iter()
        .map(|k| {
            let b = &backups["apps"][k.as_str()];
            serde_json::json!({
                "id": k,
                "latestVersion": latest[k.as_str()].as_str(),
                "lastBackupAt": b["at"].as_str(),
                "lastBackupStatus": b["status"].as_str(),
            })
        })
        .collect();
    serde_json::json!({ "apps": apps })
}

/// KsanHub.exe の場所（catalog の ksanhub の launch。入っていなければ None）
pub fn hub_exe(home: &Path, vars: &BTreeMap<String, String>) -> Option<PathBuf> {
    match launch_target(home, vars, "ksanhub")? {
        LaunchTarget::Path(p) => Some(p),
        LaunchTarget::Url(_) => None,
    }
}

/// `%名前%` を、引数で渡した「名前→値」で展開する（純粋。環境変数は読まない）。
/// 知らない名前や閉じない `%` はそのまま残す。
pub fn expand(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            None => {
                out.push('%');
                out.push_str(after);
                return out;
            }
            Some(b) => {
                let name = &after[..b];
                // Windows の環境変数の名前は大文字・小文字を区別しない（%LocalAppData% と %LOCALAPPDATA% は同じ）
                match vars.get(name).or_else(|| {
                    vars.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(name))
                        .map(|(_, v)| v)
                }) {
                    Some(v) => out.push_str(v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 開く対象（PC のアプリの exe か、公開ページの URL）
#[derive(Debug, Clone, PartialEq)]
pub enum LaunchTarget {
    Path(PathBuf),
    Url(String),
}

/// id のアプリを catalog から引き、開く対象を返す（見つからない・開けないときは None）。
/// 画面から送られたパスや URL は使わず、catalog の値だけを使う。
pub fn launch_target(
    home: &Path,
    vars: &BTreeMap<String, String>,
    id: &str,
) -> Option<LaunchTarget> {
    let path = catalog_path(home);
    let text = std::fs::read_to_string(&path).ok()?;
    let raw = serde_json::from_str::<RawCatalog>(&text).ok()?;
    let app = raw.apps.into_iter().find(|a| a.id == id)?;
    if app.kind == "pages" {
        return app.url.map(LaunchTarget::Url);
    }
    let exe = PathBuf::from(expand(app.launch.as_deref()?, vars));
    exe.is_file().then_some(LaunchTarget::Path(exe))
}

/// `cmd /c start` に渡してよい URL か。https で始まり、cmd の特別な文字を含まないものだけ。
pub fn url_is_safe(url: &str) -> bool {
    url.starts_with("https://")
        && !url
            .chars()
            .any(|c| matches!(c, '"' | '&' | '|' | '^' | '<' | '>' | '%'))
}

/// 本物の環境変数（展開に渡す）。読めない名前・値は飛ばす。
/// 本物の環境変数を読むのはここだけ（展開そのものは [`expand`] の純粋な関数）。
pub fn env_vars() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// 開く対象を起動する（待たない）。URL は安全なものだけ `cmd /c start` で開く。
pub fn open_target(target: &LaunchTarget) -> Result<(), String> {
    match target {
        LaunchTarget::Url(url) => {
            if !url_is_safe(url) {
                return Err("この URL は開けません".into());
            }
            let comspec = std::env::var("ComSpec")
                .or_else(|_| std::env::var("SystemRoot").map(|r| format!(r"{r}\System32\cmd.exe")))
                .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
            let mut c = std::process::Command::new(comspec);
            c.args(["/c", "start", "", url.as_str()])
                .stdin(std::process::Stdio::null());
            // cmd の黒い窓を一瞬でも出さない（ブラウザーの窓は start が別に開く）
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000);
            }
            c.spawn()
                .map_err(|e| format!("ブラウザーを開けません: {e}"))?;
        }
        LaunchTarget::Path(exe) => {
            let mut c = std::process::Command::new(exe);
            if let Some(dir) = exe.parent() {
                c.current_dir(dir);
            }
            c.stdin(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("アプリを起動できません: {e}"))?;
        }
    }
    Ok(())
}

/// catalog.json を読んで一覧にする。見つからない・読めない・形が違うときは空と理由を返す。ファイルは書き換えない。
pub fn list(home: &Path, vars: &BTreeMap<String, String>) -> (Vec<CatalogApp>, Option<String>) {
    let path = catalog_path(home);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (
                Vec::new(),
                Some("KsanHub の catalog.json が見つかりません".into()),
            );
        }
        Err(e) => {
            return (
                Vec::new(),
                Some(format!("KsanHub の catalog.json を読めません: {e}")),
            );
        }
    };
    let raw = match serde_json::from_str::<RawCatalog>(&text) {
        Ok(r) => r,
        Err(e) => {
            return (
                Vec::new(),
                Some(format!("catalog.json の形が読めません: {e}")),
            );
        }
    };
    let apps = raw
        .apps
        .into_iter()
        .map(|a| {
            let installed = a
                .launch
                .as_deref()
                .map(|launch| Path::new(&expand(launch, vars)).is_file());
            let url = if a.kind == "pages" { a.url } else { None };
            CatalogApp {
                id: a.id,
                name: a.name,
                description: a.tagline,
                kind: a.kind,
                installed,
                url,
            }
        })
        .collect();
    (apps, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn 環境変数の名前を展開し_知らない名前はそのまま() {
        let v = vars(&[("LOCALAPPDATA", r"C:\Users\sample\AppData\Local")]);
        assert_eq!(
            expand(r"%LOCALAPPDATA%\Programs\App\App.exe", &v),
            r"C:\Users\sample\AppData\Local\Programs\App\App.exe"
        );
        assert_eq!(expand("%NOPE%\\x", &v), "%NOPE%\\x");
        assert_eq!(expand("no-percent", &v), "no-percent");
        // 名前の大文字・小文字は区別しない（Windows と同じ）
        assert_eq!(
            expand(r"%LocalAppData%\x", &v),
            r"C:\Users\sample\AppData\Local\x"
        );
        assert_eq!(expand("%LOCALAPPDATA", &v), "%LOCALAPPDATA");
    }

    #[test]
    fn 一覧を読み_入っているかを導出する() {
        let home = tempfile::tempdir().unwrap();
        let ksanhub = home.path().join("Documents").join("Claude").join("KsanHub");
        std::fs::create_dir_all(&ksanhub).unwrap();
        let apps_dir = home.path().join("Apps");
        let exe = apps_dir.join("InstaVault").join("InstaVault.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"x").unwrap();
        let catalog = serde_json::json!({
            "owner": "someone",
            "ended": [{ "id": "old", "name": "Old" }],
            "apps": [
                { "id": "instavault", "name": "InstaVault", "tagline": "金庫", "kind": "nsis",
                  "launch": "%APPDIR%\\InstaVault\\InstaVault.exe", "backup": "x" },
                { "id": "altair", "name": "Altair", "tagline": "相棒", "kind": "velopack",
                  "launch": "%APPDIR%\\Nope\\Nope.exe" },
                { "id": "basho", "name": "Basho", "tagline": "俳句", "kind": "pages", "url": "https://example.com/" },
                { "id": "weird", "name": "Weird", "kind": "unknown-kind" }
            ]
        });
        std::fs::write(
            ksanhub.join("catalog.json"),
            serde_json::to_vec(&catalog).unwrap(),
        )
        .unwrap();

        let appdir = apps_dir.to_string_lossy().into_owned();
        let (apps, reason) = list(home.path(), &vars(&[("APPDIR", appdir.as_str())]));
        assert!(reason.is_none(), "{reason:?}");
        assert_eq!(apps.len(), 4);
        assert_eq!(
            (
                apps[0].id.as_str(),
                apps[0].name.as_str(),
                apps[0].description.as_str()
            ),
            ("instavault", "InstaVault", "金庫")
        );
        assert_eq!(apps[0].installed, Some(true));
        assert_eq!(apps[0].url, None);
        assert_eq!(apps[1].installed, Some(false));
        assert_eq!(apps[2].kind, "pages");
        assert_eq!(apps[2].url.as_deref(), Some("https://example.com/"));
        assert_eq!(apps[2].installed, None);
        assert_eq!(apps[3].kind, "unknown-kind");
        assert_eq!(apps[3].installed, None);
        assert_eq!(apps[3].description, "");
    }

    #[test]
    fn 開く対象は_catalog_の値だけで決める() {
        let home = tempfile::tempdir().unwrap();
        let ksanhub = home.path().join("Documents").join("Claude").join("KsanHub");
        std::fs::create_dir_all(&ksanhub).unwrap();
        let exe = home.path().join("Apps").join("InstaVault.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"x").unwrap();
        let catalog = serde_json::json!({
            "apps": [
                { "id": "instavault", "name": "InstaVault", "kind": "nsis", "launch": "%APPDIR%\\Apps\\InstaVault.exe" },
                { "id": "basho", "name": "Basho", "kind": "pages", "url": "https://example.com/" },
                { "id": "gone", "name": "Gone", "kind": "nsis", "launch": "%APPDIR%\\Apps\\Gone.exe" },
                { "id": "web", "name": "Web", "kind": "web" },
                { "id": "altair", "name": "Altair", "kind": "velopack", "launch": "%APPDIR%\\Apps\\InstaVault.exe" }
            ]
        });
        std::fs::write(
            ksanhub.join("catalog.json"),
            serde_json::to_vec(&catalog).unwrap(),
        )
        .unwrap();
        let appdir = home.path().to_string_lossy().into_owned();
        let v = vars(&[("APPDIR", appdir.as_str())]);

        assert_eq!(
            launch_target(home.path(), &v, "instavault"),
            Some(LaunchTarget::Path(exe))
        );
        assert_eq!(
            launch_target(home.path(), &v, "basho"),
            Some(LaunchTarget::Url("https://example.com/".into()))
        );
        // 展開した先がない・url のない種類・知らない id は開けない
        assert_eq!(launch_target(home.path(), &v, "gone"), None);
        assert_eq!(launch_target(home.path(), &v, "web"), None);
        assert_eq!(launch_target(home.path(), &v, "nope"), None);
        // altair も catalog の値としては引ける（断るかどうかはサーバーが決める）
        assert!(matches!(
            launch_target(home.path(), &v, "altair"),
            Some(LaunchTarget::Path(_))
        ));
    }

    #[test]
    fn cmd_に渡してよい_url_かを決める() {
        assert!(url_is_safe("https://example.com/"));
        assert!(url_is_safe("https://example.com/a?b=c"));
        assert!(!url_is_safe("http://example.com/"));
        assert!(!url_is_safe("javascript:alert(1)"));
        for bad in [
            "https://x/\"",
            "https://x/&",
            "https://x/|",
            "https://x/^",
            "https://x/<",
            "https://x/>",
            "https://x/%",
        ] {
            assert!(!url_is_safe(bad), "{bad}");
        }
    }

    #[test]
    fn 見つからないときは空と理由() {
        let home = tempfile::tempdir().unwrap();
        let (apps, reason) = list(home.path(), &vars(&[]));
        assert!(apps.is_empty());
        assert_eq!(
            reason.as_deref(),
            Some("KsanHub の catalog.json が見つかりません")
        );
    }

    #[test]
    fn 一覧はcloneがなければ入っているksanhubの写しを読む() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path().join("AppData/Local/Programs/KsanHub");
        std::fs::create_dir_all(&inst).unwrap();
        std::fs::write(inst.join("catalog.json"), "{}").unwrap();
        assert_eq!(catalog_path(dir.path()), inst.join("catalog.json"));
        let clone = dir.path().join("Documents/Claude/KsanHub");
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::write(clone.join("catalog.json"), "{}").unwrap();
        assert_eq!(catalog_path(dir.path()), clone.join("catalog.json"));
    }

    #[test]
    fn アプリの様子は最新の版と最後のバックアップ() {
        let dir = tempfile::tempdir().unwrap();
        let hub = dir.path().join("KsanHub");
        std::fs::create_dir_all(hub.join("backups")).unwrap();
        std::fs::write(hub.join("latest.json"), r#"{"kiln":"2.6.1","web:x":{"tree":"a"}}"#).unwrap();
        std::fs::write(
            hub.join("backups/backup-state.json"),
            r#"{"apps":{"kiln":{"at":"2026-11-29T12:00:00+09:00","status":"ok"},"notoha":{"at":"2026-11-28T12:00:00+09:00","status":"warn"}}}"#,
        )
        .unwrap();
        let all = status(dir.path(), "");
        assert_eq!(all["apps"].as_array().unwrap().len(), 2);
        let k = status(dir.path(), "kiln");
        assert_eq!(k["apps"][0]["latestVersion"], "2.6.1");
        assert_eq!(k["apps"][0]["lastBackupStatus"], "ok");
    }
}

/// アプリの画面用の一覧（2026-12-07 ユーザーの希望「KsanHub と同じ表示」）：組・アプリ（説明・特徴・技術・必要なもの・詳しいこと）・終了したもの。
/// catalog.json のうち画面に出す項目だけを写す（PC の道・鍵の名前・配置のコマンドなどは出さない）
pub fn view(home: &Path, vars: &BTreeMap<String, String>) -> serde_json::Value {
    use serde_json::{Value, json};
    let path = catalog_path(home);
    let Some(c) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return json!({ "groups": [], "apps": [], "ended": [], "reason": "KsanHub の catalog.json を読めません" });
    };
    let strs = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect() };
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let common = |a: &Value| {
        json!({
            "id": s(&a["id"]), "name": s(&a["name"]), "tagline": s(&a["tagline"]), "color": s(&a["color"]),
            "hasIcon": a["icon"].as_str().is_some_and(icon_path_ok),
            "features": strs(&a["features"]), "stack": strs(&a["stack"]),
        })
    };
    let apps: Vec<Value> = c["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let mut v = common(a);
            let kind = s(&a["kind"]);
            let installed = a["launch"].as_str().map(|l| Path::new(&expand(l, vars)).is_file());
            let spec = &a["spec"];
            v["kind"] = json!(kind);
            v["group"] = json!(s(&a["group"]));
            v["installed"] = json!(installed);
            v["url"] = if kind == "pages" { a["url"].clone() } else { Value::Null };
            v["spec"] = json!({ "env": s(&spec["env"]), "need": s(&spec["need"]), "optional": s(&spec["optional"]), "guide": s(&spec["guide"]) });
            v["details"] = json!(strs(&a["details"]));
            v
        })
        .collect();
    let ended: Vec<Value> = c["ended"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let mut v = common(a);
            for k in ["status", "version", "endedOn", "repo"] {
                v[k] = json!(s(&a[k]));
            }
            v
        })
        .collect();
    let groups: Vec<Value> = c["groups"].as_array().into_iter().flatten().map(|g| json!({ "id": s(&g["id"]), "title": s(&g["title"]) })).collect();
    json!({ "groups": groups, "apps": apps, "ended": ended, "reason": null })
}

/// catalog の icon の値として受け付ける形（`icons/<名前>.png` か `.svg`。上のフォルダーへは出ない）
fn icon_path_ok(p: &str) -> bool {
    let Some(name) = p.strip_prefix("icons/") else { return false };
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !name.contains("..")
        && (name.ends_with(".png") || name.ends_with(".svg"))
}

/// アプリのアイコンの中身と種類（catalog の icon を、catalog.json のあるフォルダーから読む）
pub fn icon(home: &Path, id: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = catalog_path(home);
    let c: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    let rel = ["apps", "ended"]
        .iter()
        .flat_map(|k| c[*k].as_array().cloned().unwrap_or_default())
        .find(|a| a["id"].as_str() == Some(id))?["icon"]
        .as_str()
        .map(String::from)?;
    if !icon_path_ok(&rel) {
        return None;
    }
    let bytes = std::fs::read(path.parent()?.join(&rel)).ok()?;
    Some((bytes, if rel.ends_with(".svg") { "image/svg+xml" } else { "image/png" }))
}

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn 画面用の一覧は決めた項目だけを写し_アイコンはiconsの中だけ() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("Documents").join("Claude").join("KsanHub");
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("icons").join("a.png"), b"png").unwrap();
        std::fs::write(
            dir.join("catalog.json"),
            r#"{"groups":[{"id":"tauri","title":"Tauri（Rust）"}],
               "apps":[{"id":"a","name":"A","tagline":"説明","kind":"nsis","group":"tauri","icon":"icons/a.png","launch":"%NOPE%\\a.exe","deployScript":"秘密","features":["f"],"spec":{"env":"Windows"}},
                       {"id":"b","name":"B","kind":"pages","url":"https://example.com/","icon":"../x.png"}],
               "ended":[{"id":"e","name":"E","status":"終了","endedOn":"2026-12-07","icon":"icons/a.png"}]}"#,
        )
        .unwrap();
        let v = view(home.path(), &BTreeMap::new());
        assert_eq!(v["groups"][0]["id"], "tauri");
        assert_eq!(v["apps"][0]["hasIcon"], true);
        assert_eq!(v["apps"][0]["installed"], false);
        assert!(v["apps"][0].get("deployScript").is_none());
        assert_eq!(v["apps"][1]["url"], "https://example.com/");
        assert_eq!(v["apps"][1]["hasIcon"], false);
        assert_eq!(v["ended"][0]["endedOn"], "2026-12-07");
        assert_eq!(icon(home.path(), "e").unwrap().0, b"png");
        assert!(icon(home.path(), "b").is_none());
    }
}
