//! 小さな会話の道具（2026-12-07 ユーザーの希望「ぜんぶいれてくれ」）。
//!
//! - `web_fetch`：URL のページを読んで文字にする（http・https だけ。この PC と家の中の住所には行かない）。
//! - `clipboard`：文をクリップボードに写す（確認なし。読むことはしない）。
//! - `app_install`：KsanHub の `--install <id>` で、自作アプリを最新の Release で入れる・更新する（確認つき）。
//!   起動中のアプリは入れ替えない（Tauri のインストーラーは起動中のアプリを閉じてしまうので、先に断る）。

use crate::server::Shared;
use serde_json::{Value, json};
use std::time::Duration;

pub const WEB_FETCH: &str = "web_fetch";
pub const CLIPBOARD: &str = "clipboard";
pub const APP_INSTALL: &str = "app_install";
/// 読むページの大きさの上限
const FETCH_MAX_BYTES: usize = 3 * 1024 * 1024;
/// モデルに返す文字の上限
const FETCH_MAX_CHARS: usize = 12_000;
/// 入れる・更新するのを待つ長さ
const INSTALL_MS: u64 = 15 * 60 * 1000;

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            WEB_FETCH,
            "URL のページを読んで文字にする",
            false,
            json!({ "type": "function", "function": {
                "name": WEB_FETCH,
                "description": "持ち主が渡した URL（http・https）のページを読んで、題名と本文の文字を返す（長いページは先頭の 12000 字）。要約・翻訳・質問に答えるときに使う。この PC と家の中の住所は読めない。",
                "parameters": { "type": "object", "properties": {
                    "url": { "type": "string", "description": "読むページの URL" }
                }, "required": ["url"] }
            } }),
        ),
        (
            CLIPBOARD,
            "文をクリップボードに写す",
            false,
            json!({ "type": "function", "function": {
                "name": CLIPBOARD,
                "description": "文をこの PC のクリップボードに写す（持ち主が「コピーして」と頼んだとき）。クリップボードを読むことはできない。",
                "parameters": { "type": "object", "properties": {
                    "text": { "type": "string", "description": "写す文（2 万字まで）" }
                }, "required": ["text"] }
            } }),
        ),
        (
            APP_INSTALL,
            "KsanHub で自作アプリを入れる・更新する（確認つき）",
            true,
            json!({ "type": "function", "function": {
                "name": APP_INSTALL,
                "description": "KsanHub で、自作の Windows アプリを最新の Release で入れる・更新する（持ち主の確認が要る）。id は apps の一覧の id。最新かどうかは先に app_status で見る。アプリが起動中なら入れ替えずに断るので、閉じてもらう。KsanHub 自身と Altair はここでは更新できない（KsanHub の画面から）。数分かかる。",
                "parameters": { "type": "object", "properties": {
                    "id": { "type": "string", "description": "apps の一覧の id" }
                }, "required": ["id"] }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    match name {
        APP_INSTALL => Some(format!("KsanHub で最新の版を入れる：{}", v["id"].as_str().unwrap_or_default())),
        _ => None,
    }
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    Some(match name {
        WEB_FETCH => web_fetch(v["url"].as_str().unwrap_or_default()).await,
        CLIPBOARD => {
            let text = v["text"].as_str().unwrap_or_default().to_string();
            tokio::task::spawn_blocking(move || clipboard(&text))
                .await
                .unwrap_or_else(|e| json!({ "error": e.to_string() }))
        }
        APP_INSTALL => app_install(app, v["id"].as_str().unwrap_or_default().trim()).await,
        _ => return None,
    })
}

// ---- web_fetch ----

/// 読みに行ってよい URL か（http・https で、この PC と家の中の住所でない）
pub fn allowed_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "URL の形ではありません".to_string())?;
    if !["http", "https"].contains(&url.scheme()) {
        return Err("http か https の URL だけ読めます".into());
    }
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() || private_host(&host) {
        return Err("この PC と家の中の住所は読めません".into());
    }
    Ok(url)
}

fn private_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") || host.ends_with(".lan") || !host.contains(['.', ':']) {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => false,
    }
}

async fn web_fetch(raw: &str) -> Value {
    let url = match allowed_url(raw) {
        Ok(u) => u,
        Err(e) => return json!({ "error": e }),
    };
    // 転送先も同じ決まりで確かめる（外の URL から家の中へ回されないように）
    let policy = reqwest::redirect::Policy::custom(|a| {
        if a.previous().len() >= 5 || allowed_url(a.url().as_str()).is_err() {
            a.stop()
        } else {
            a.follow()
        }
    });
    let client = match reqwest::Client::builder()
        .redirect(policy)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Altair")
        .build()
    {
        Ok(c) => c,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    tracing::info!("会話: ページを読む（{}）", url.host_str().unwrap_or_default());
    let mut res = match client.get(url.clone()).send().await {
        Ok(r) => r,
        Err(e) => return json!({ "error": format!("読めませんでした（{}）", if e.is_timeout() { "時間切れ".to_string() } else { e.without_url().to_string() }) }),
    };
    if res.status().is_redirection() {
        return json!({ "error": "読めない住所へ転送されたので止めました" });
    }
    if !res.status().is_success() {
        return json!({ "error": format!("読めませんでした（{}）", res.status().as_u16()) });
    }
    let ctype = res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|h| h.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
    if !(ctype.is_empty() || ctype.contains("html") || ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("xml")) {
        return json!({ "error": format!("文字のページではありません（{ctype}）") });
    }
    let mut body: Vec<u8> = Vec::new();
    loop {
        match res.chunk().await {
            Ok(Some(c)) => {
                body.extend_from_slice(&c);
                if body.len() > FETCH_MAX_BYTES {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => return json!({ "error": format!("途中で切れました（{}）", e.without_url()) }),
        }
    }
    let text = String::from_utf8_lossy(&body);
    let (title, mut content) = if ctype.contains("html") || ctype.is_empty() && text.trim_start().starts_with('<') {
        html_text(&text)
    } else {
        (String::new(), text.into_owned())
    };
    let total = content.chars().count();
    if total > FETCH_MAX_CHARS {
        content = content.chars().take(FETCH_MAX_CHARS).collect();
    }
    json!({ "url": url.as_str(), "title": title, "text": content, "truncated": total > FETCH_MAX_CHARS })
}

/// HTML から題名と本文の文字を取り出す（script・style などは捨て、段落の区切りは改行に）
pub fn html_text(html: &str) -> (String, String) {
    let lower = html.to_ascii_lowercase();
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|s| lower[s..].find("</title").map(|e| decode(html[s..s + e].trim())))
        .unwrap_or_default();
    let mut out = String::new();
    let mut i = 0;
    let b = html.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let rest = &lower[i..];
            let skip = ["script", "style", "noscript", "svg", "head", "template"].iter().find(|t| rest[1..].starts_with(**t) && rest[1 + t.len()..].starts_with([' ', '>', '\n', '\t', '/']));
            if let Some(t) = skip {
                let close = format!("</{t}");
                i += rest.find(&close).map(|e| e + close.len()).unwrap_or(rest.len());
                i += lower[i..].find('>').map(|e| e + 1).unwrap_or(0);
                continue;
            }
            if rest.starts_with("<!--") {
                i += rest.find("-->").map(|e| e + 3).unwrap_or(rest.len());
                continue;
            }
            let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            let tag = rest[1..end].trim_start_matches('/');
            if ["p", "br", "div", "li", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "section", "article", "pre", "blockquote"]
                .iter()
                .any(|t| tag.starts_with(t) && tag[t.len()..].starts_with([' ', '>', '/', '\n']))
            {
                out.push('\n');
            }
            i += end;
            continue;
        }
        let next = lower[i..].find('<').map(|e| i + e).unwrap_or(b.len());
        out.push_str(&decode(&html[i..next]));
        i = next;
    }
    let mut lines: Vec<String> = Vec::new();
    for l in out.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if !l.is_empty() {
            lines.push(l);
        }
    }
    (title, lines.join("\n"))
}

fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- clipboard ----

fn clipboard(text: &str) -> Value {
    if text.is_empty() {
        return json!({ "error": "写す文がありません" });
    }
    if text.chars().count() > 20_000 {
        return json!({ "error": "写せるのは 2 万字までです" });
    }
    #[cfg(windows)]
    {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        // clip.exe は UTF-16LE（BOM つき）で渡すと、日本語も崩れずに写る
        let mut bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let child = std::process::Command::new("clip")
            .stdin(std::process::Stdio::piped())
            .creation_flags(0x0800_0000)
            .spawn();
        match child {
            Ok(mut c) => {
                let wrote = c.stdin.take().map(|mut s| s.write_all(&bytes)).transpose();
                let ok = wrote.is_ok() && c.wait().map(|s| s.success()).unwrap_or(false);
                if ok {
                    json!({ "ok": true, "chars": text.chars().count() })
                } else {
                    json!({ "error": "クリップボードに写せませんでした" })
                }
            }
            Err(e) => json!({ "error": format!("クリップボードに写せませんでした（{e}）") }),
        }
    }
    #[cfg(not(windows))]
    {
        json!({ "error": "この PC ではクリップボードに写せません" })
    }
}

// ---- app_install ----

async fn app_install(app: &Shared, id: &str) -> Value {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return json!({ "error": "入れるアプリの id を入れてください" });
    }
    if ["altair", "ksanhub"].contains(&id) {
        return json!({ "error": "Altair と KsanHub 自身は、KsanHub の画面から更新してください" });
    }
    let Some(home) = app.home() else {
        return json!({ "error": "ホームのフォルダーが分かりません" });
    };
    let vars = crate::ksanhub::env_vars();
    let Some(exe) = crate::ksanhub::hub_exe(&home, &vars) else {
        return json!({ "error": "KsanHub が入っていません" });
    };
    // 起動中なら入れ替えない（Tauri のインストーラーは起動中のアプリを閉じてしまう）
    if let Some(crate::ksanhub::LaunchTarget::Path(p)) = crate::ksanhub::launch_target(&home, &vars, id) {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if !name.is_empty() && tokio::task::spawn_blocking(move || super::exe_running(&name)).await.unwrap_or(true) {
            return json!({ "error": "そのアプリが起動中です。閉じてから、もう一度頼んでください" });
        }
    }
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(["--install", id]).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    tracing::info!("会話から KsanHub でアプリを入れます: {id}");
    match tokio::time::timeout(Duration::from_millis(INSTALL_MS), cmd.output()).await {
        Ok(Ok(out)) => {
            let tail = |b: &[u8]| -> String {
                let s = String::from_utf8_lossy(b);
                let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
                lines[lines.len().saturating_sub(4)..].join("\n").chars().take(400).collect()
            };
            match out.status.code() {
                Some(0) => {
                    let after = crate::ksanhub::status(&crate::home::ksan_home(&home), id);
                    json!({ "ok": true, "message": tail(&out.stdout), "status": after })
                }
                Some(2) => json!({ "error": "そのアプリが起動中です。閉じてから、もう一度頼んでください" }),
                Some(3) => json!({ "error": tail(&out.stderr) }),
                Some(c) if c != 1 => json!({ "error": "この KsanHub は会話からの入れ替えに対応していません。KsanHub を更新してください", "exitCode": c }),
                _ => json!({ "error": tail(&out.stderr) }),
            }
        }
        Ok(Err(e)) => json!({ "error": format!("KsanHub を動かせません: {e}") }),
        Err(_) => json!({ "error": "15 分たっても終わりませんでした" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 読みに行く_url_は外の_http_と_https_だけ() {
        assert!(allowed_url("https://example.com/a?b=1").is_ok());
        assert!(allowed_url("http://203.0.113.5/").is_ok());
        for bad in ["file:///C:/x", "ftp://example.com", "http://localhost:3000", "http://127.0.0.1/", "http://192.168.1.2/", "http://10.0.0.1",
            "http://172.20.0.1", "http://169.254.169.254/latest", "http://[::1]/", "http://100.100.1.1/", "http://intranet/", "http://nas.local/", "あいう"] {
            assert!(allowed_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn html_から題名と本文を取り出し_script_は捨てる() {
        let (t, b) = html_text("<html><head><title>架空の記事 &amp; 例</title><style>p{}</style></head><body><script>var x='<p>';</script><h1>見出し</h1><p>一つ目&nbsp;の段落。</p><!-- メモ --><p>二つ目 &#x3042;&#12354;</p><ul><li>項目</li></ul></body></html>");
        assert_eq!(t, "架空の記事 & 例");
        assert_eq!(b, "見出し\n一つ目 の段落。\n二つ目 ああ\n項目");
        assert!(!b.contains("var x"));
    }

    #[test]
    fn 写す文は空と長すぎを断る() {
        assert!(clipboard("")["error"].is_string());
        assert!(clipboard(&"あ".repeat(20_001))["error"].is_string());
    }
}
