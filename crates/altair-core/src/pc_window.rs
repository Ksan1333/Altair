//! PC の窓（src-tauri が作る WebView2）の決まりのうち、Tauri に依存しない部分（テストできるように、ここに置く）。
//!
//! 窓は内蔵サーバーの画面（`http://127.0.0.1:<ポート>/`）を開くだけで、Vega と同じ画面を使う。
//! 持ち主の印として、起動ごとに作る鍵を Cookie で窓にだけ渡す（MediaRelay の `mr_owner` と同じ考え方）。

use crate::server::auth::OWNER_COOKIE;

/// 窓が開く内蔵サーバーの場所
pub fn origin(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// 窓の鍵を Cookie に置くスクリプト。WebView2 の文書ができるたびに、ページのスクリプトより先に動く。
/// 自分のサーバーの画面のときだけ置く（ほかのページに移っても渡さない）
pub fn owner_cookie_script(port: u16, key: &str) -> String {
    let cookie = format!("{OWNER_COOKIE}={key}; path=/; SameSite=Strict");
    format!(
        "if (location.origin === {}) {{ document.cookie = {}; }}",
        js_string(&origin(port)),
        js_string(&cookie)
    )
}

/// 窓の中で開いてよい場所か（自分のサーバーの画面だけ。ほかの場所へは移らない）
pub fn allowed_navigation(
    scheme: &str,
    host: Option<&str>,
    port: Option<u16>,
    own_port: u16,
) -> bool {
    scheme == "http" && host == Some("127.0.0.1") && port == Some(own_port)
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 鍵は自分のサーバーの画面にだけ置く() {
        let s = owner_cookie_script(8790, "KEY_abc-123");
        assert_eq!(
            s,
            r#"if (location.origin === "http://127.0.0.1:8790") { document.cookie = "altair_owner=KEY_abc-123; path=/; SameSite=Strict"; }"#
        );
    }

    #[test]
    fn 窓の中で開けるのは自分のサーバーだけ() {
        assert!(allowed_navigation(
            "http",
            Some("127.0.0.1"),
            Some(8790),
            8790
        ));
        assert!(!allowed_navigation(
            "https",
            Some("127.0.0.1"),
            Some(8790),
            8790
        ));
        assert!(!allowed_navigation(
            "http",
            Some("localhost"),
            Some(8790),
            8790
        ));
        assert!(!allowed_navigation(
            "http",
            Some("127.0.0.1"),
            Some(8791),
            8790
        ));
        assert!(!allowed_navigation("http", Some("127.0.0.1"), None, 8790));
        assert!(!allowed_navigation(
            "https",
            Some("example.com"),
            None,
            8790
        ));
    }
}
