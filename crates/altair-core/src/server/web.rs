//! 画面（`web/dist`。vite build の出力）を exe に埋め込んで返す。PC の窓と Vega で同じ画面を使う。
//! `web/dist` がまだないとき（画面を作る前の cargo test）は空で、画面の道は 404 になる。

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use serde_json::{Value, json};

use super::Shared;
use crate::settings::AppIcon;

#[derive(RustEmbed)]
#[folder = "../../web/dist/"]
#[allow_missing = true]
struct Assets;

/// 画面の HTML に付ける CSP。画面から外へは通信しない（モデルや GitHub との通信は Altair 本体が行う）
const CSP: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; font-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// 画面が埋め込まれているか（vite build のあとか）
#[cfg(test)]
pub fn has_index() -> bool {
    Assets::get("index.html").is_some()
}

pub async fn static_handler(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    // Deneb のページ（/deneb・/deneb/〜）は web/deneb/index.html
    let path = super::deneb::page_path(path).unwrap_or(path);
    let (file, name) = match Assets::get(path) {
        Some(f) => (f, path),
        // 拡張子のない道は画面の中の移動とみなし、index.html を返す
        None if !path.rsplit('/').next().unwrap_or("").contains('.') => {
            match Assets::get("index.html") {
                Some(f) => (f, "index.html"),
                None => return StatusCode::NOT_FOUND.into_response(),
            }
        }
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let mut res = Response::new(Body::from(file.data.into_owned()));
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
        h.insert(header::CONTENT_TYPE, v);
    }
    // 版を上げたらすぐ新しい画面になるように、毎回確かめさせる。アーティファクトのライブラリ（mermaid は 5MB ほど）は
    // 中身が変わらないので 1 日覚えさせる（Vega で開くたびに読み直さない）
    let cache = if name.starts_with("artifact-libs/") {
        "public, max-age=86400"
    } else {
        "no-cache"
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if name.ends_with(".html") {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
    }
    res
}

/// Vega の manifest（仕様書 10 章「見た目」）。アイコンは今の案（B・A・C）の PNG にし、案ごとに URL を変える
/// （Chrome はアイコンの URL が変わるとアプリの更新として扱う）。色は tokens.css の暗い地（`--bg`）
pub async fn manifest(State(st): State<Shared>) -> Response {
    let icon = match st.settings().look.icon {
        AppIcon::A => "a",
        AppIcon::B => "b",
        AppIcon::C => "c",
    };
    let icons: Vec<Value> = [192, 512]
        .iter()
        .map(|s| json!({ "src": format!("/icons/vega-{icon}-{s}.png"), "sizes": format!("{s}x{s}"), "type": "image/png", "purpose": "any" }))
        .collect();
    let body = json!({
        "id": "/",
        "name": "Vega",
        "short_name": "Vega",
        "description": "Altair（PC）をスマホから使う",
        "lang": "ja",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": "#0D1322",
        "theme_color": "#0D1322",
        "icons": icons,
    });
    let mut res = Response::new(Body::from(body.to_string()));
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/manifest+json"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}
