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
    home.join("Documents")
        .join("Claude")
        .join("KsanHub")
        .join("catalog.json")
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
}
