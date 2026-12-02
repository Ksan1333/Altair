//! Tailscale（仕様書 10・13 章）。Vega は `tailscale serve` の HTTPS（8443）を通して内蔵サーバー（127.0.0.1）につなぐ。
//!
//! - 自分のログイン名（`tailscale status --json` の `Self.UserID` → `User[…].LoginName`）を読み、`Tailscale-User-Login` と比べる
//! - `tailscale serve status --json` の `Web["<名前>:8443"].Handlers["/"].Proxy` が内蔵サーバーを指しているか見る
//! - `tailscale serve --bg --https=8443 http://127.0.0.1:<ポート>` は、PC の窓のボタンでだけ動かす（管理者の権限は要らない）
//!
//! 出力の形は 2026-11-30 にこの PC の Tailscale で確かめた（キーと型だけを見た）。

use crate::server::AppState;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Weak;
use std::time::Duration;

/// Vega の HTTPS の番号（443 は MediaRelay が使う）
pub const SERVE_PORT: u16 = 8443;

/// tailscale.exe の場所（PATH か、既定の入れ先）
pub fn cli() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "tailscale.exe"
    } else {
        "tailscale"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let p = pf.join("Tailscale").join(exe);
    p.is_file().then_some(p)
}

/// `tailscale status --json` から読むもの
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TsStatus {
    /// BackendState が Running か
    pub running: bool,
    pub login: Option<String>,
    /// この PC の名前（`<PC名>.<tailnet>.ts.net`。終わりの . は取る）
    pub dns_name: Option<String>,
}

pub fn parse_status(json: &str) -> Option<TsStatus> {
    let v: Value = serde_json::from_str(json).ok()?;
    let uid = v["Self"]["UserID"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| v["Self"]["UserID"].as_str().map(String::from));
    let login = uid
        .and_then(|u| {
            v["User"][u.as_str()]["LoginName"]
                .as_str()
                .map(String::from)
        })
        .filter(|l| !l.is_empty());
    let dns_name = v["Self"]["DNSName"]
        .as_str()
        .map(|d| d.trim_end_matches('.').to_string())
        .filter(|d| !d.is_empty());
    Some(TsStatus {
        running: v["BackendState"] == "Running",
        login,
        dns_name,
    })
}

/// 8443 の転送の様子
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ServeState {
    /// 8443 に何もない
    None,
    /// 内蔵サーバーを指している
    Ours,
    /// ほかを指している（target は転送先）
    Other { target: String },
}

pub fn parse_serve(json: &str, port: u16) -> ServeState {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return ServeState::None;
    };
    let suffix = format!(":{SERVE_PORT}");
    let Some(web) = v["Web"].as_object() else {
        return ServeState::None;
    };
    let Some((_, site)) = web.iter().find(|(k, _)| k.ends_with(&suffix)) else {
        return ServeState::None;
    };
    let target = site["Handlers"]["/"]["Proxy"]
        .as_str()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string();
    let ours = [
        format!("http://127.0.0.1:{port}"),
        format!("127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
    ];
    if ours.contains(&target) {
        ServeState::Ours
    } else {
        ServeState::Other { target }
    }
}

/// 8443 を内蔵サーバーに向けるコマンド（設定の画面に出す）
pub fn serve_command(port: u16) -> String {
    format!("tailscale serve --bg --https={SERVE_PORT} http://127.0.0.1:{port}")
}

async fn run(args: &[&str]) -> Result<String, String> {
    let exe = cli().ok_or("Tailscale が入っていません")?;
    let mut c = tokio::process::Command::new(exe);
    c.args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(20), c.output())
        .await
        .map_err(|_| "Tailscale が答えません".to_string())?
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let msg: String = String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(300)
            .collect();
        return Err(if msg.is_empty() {
            format!("tailscale {} が失敗しました", args.join(" "))
        } else {
            msg
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub async fn status() -> Result<TsStatus, String> {
    parse_status(&run(&["status", "--json"]).await?)
        .ok_or_else(|| "Tailscale の様子を読めません".into())
}

pub async fn serve_status(port: u16) -> Result<ServeState, String> {
    Ok(parse_serve(
        &run(&["serve", "status", "--json"]).await?,
        port,
    ))
}

/// 8443 を内蔵サーバーに向ける（PC の窓のボタンから）
pub async fn serve_on(port: u16) -> Result<(), String> {
    let https = format!("--https={SERVE_PORT}");
    let target = format!("http://127.0.0.1:{port}");
    run(&["serve", "--bg", &https, &target]).await.map(|_| ())
}

/// 自分のログイン名を読み直す（読めなければ None にして、Vega からの要求を受けない）
pub async fn refresh_login(app: &AppState) -> Option<TsStatus> {
    match status().await {
        Ok(s) => {
            if app.tailscale_login() != s.login {
                tracing::info!(
                    "Tailscale のログインを読みました（{}）",
                    if s.login.is_some() {
                        "あり"
                    } else {
                        "なし"
                    }
                );
            }
            app.set_tailscale_login(s.login.clone());
            Some(s)
        }
        Err(e) => {
            if app.tailscale_login().is_some() {
                tracing::warn!("Tailscale の様子を読めません: {e}");
            }
            app.set_tailscale_login(None);
            None
        }
    }
}

/// 起動時と 1 分ごとにログイン名を読み直す（Tailscale のアカウントを変えたら、Vega はそのアカウントの端末だけになる）
pub async fn watch_login(app: Weak<AppState>) {
    loop {
        let Some(a) = app.upgrade() else { return };
        refresh_login(&a).await;
        drop(a);
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // この PC の出力と同じ形（値は架空）
    const STATUS: &str = r#"{"Version":"1.90.0","BackendState":"Running","Self":{"ID":"n1","UserID":12345,"DNSName":"pc-name.example-tailnet.ts.net.","HostName":"pc-name"},
        "User":{"12345":{"ID":12345,"LoginName":"someone@example.com","DisplayName":"[名前]"},"999":{"ID":999,"LoginName":"other@example.com"}}}"#;

    #[test]
    fn 自分のログイン名とこのpcの名前を読む() {
        let s = parse_status(STATUS).unwrap();
        assert_eq!(
            s,
            TsStatus {
                running: true,
                login: Some("someone@example.com".into()),
                dns_name: Some("pc-name.example-tailnet.ts.net".into())
            }
        );
        let stopped =
            parse_status(r#"{"BackendState":"Stopped","Self":{"UserID":1},"User":{}}"#).unwrap();
        assert_eq!(
            stopped,
            TsStatus {
                running: false,
                login: None,
                dns_name: None
            }
        );
        assert!(parse_status("not json").is_none());
    }

    /// この PC の本物の Tailscale を読むだけ（変えない。ログイン名は出さない）。`cargo test -p altair-core -- --ignored 本物の`
    #[tokio::test]
    #[ignore]
    async fn 本物のtailscaleからログイン名とpcの名前と転送を読める() {
        let s = status().await.expect("tailscale status");
        assert!(s.running && s.login.as_deref().is_some_and(|l| l.contains('@')));
        assert!(
            s.dns_name
                .as_deref()
                .is_some_and(|d| d.ends_with(".ts.net"))
        );
        let serve = serve_status(8790).await.expect("tailscale serve status");
        println!(
            "8443 の転送: {}",
            match serve {
                ServeState::None => "なし",
                ServeState::Ours => "内蔵サーバー",
                ServeState::Other { .. } => "ほか",
            }
        );
    }

    #[test]
    fn 転送の先が内蔵サーバーかを見る() {
        let mediarelay = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"pc-name.example-tailnet.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:5000"}}}}}"#;
        assert_eq!(parse_serve(mediarelay, 8790), ServeState::None);
        let ours = r#"{"Web":{"pc-name.example-tailnet.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:5000"}}},
            "pc-name.example-tailnet.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8790"}}}}}"#;
        assert_eq!(parse_serve(ours, 8790), ServeState::Ours);
        assert_eq!(
            parse_serve(ours, 8791),
            ServeState::Other {
                target: "http://127.0.0.1:8790".into()
            }
        );
        assert_eq!(parse_serve("{}", 8790), ServeState::None);
        assert_eq!(
            serve_command(8790),
            "tailscale serve --bg --https=8443 http://127.0.0.1:8790"
        );
    }
}
