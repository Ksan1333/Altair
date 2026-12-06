//! Deneb（完全ローカルの会話。2026-12-07 に統合）の API。どれも PC の窓からだけ（`Owner`。Vega からは断る）。
//!
//! - `POST /api/deneb/invoke/{命令}`：Deneb の命令を動かす。応答は 1 行に 1 つの JSON（Channel の知らせ・返り値・失敗）。
//!   返り値のあとも、流す返事などが終わるまで続く
//! - `GET /api/deneb/events`：Deneb の知らせ（会話が変わった・外と通信しているなど）を SSE で流す
//! - `POST /api/deneb/dialog`：PC に Windows の標準のファイルのダイアログを出し、選んだパスを返す
//! - `POST /api/deneb/drop?name=<名前>`：ドラッグで落としたファイルを一時フォルダーに置き、パスを返す
//!
//! Deneb は最初に使うときに開く（Altair の起動を遅らせず、使わなければ Deneb の DB を開かない）。
//! Altair の機能と Deneb の機能は互いに干渉しない（Altair の会話・記憶・作業は Deneb のデータを読まず、その逆もしない）。

use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::sync::mpsc;

/// 落としたファイルの大きさの上限（Deneb の添付と同じくらい）
pub const DROP_MAX: usize = 64 * 1024 * 1024;

/// Deneb を開く（1 回だけ。開けなかった理由も覚える）
pub fn host(st: &Shared) -> Result<deneb_host::AppHandle, String> {
    st.deneb
        .get_or_init(|| {
            // 試験では本物の Deneb のデータに触れない（一時フォルダーの中に作る）
            if cfg!(test) {
                let dir =
                    std::env::temp_dir().join(format!("altair-deneb-test-{}", crate::new_id()));
                return deneb_host::open(None, Some(dir), env!("CARGO_PKG_VERSION"));
            }
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
            deneb_host::open(home, None, env!("CARGO_PKG_VERSION"))
        })
        .clone()
}

fn stream_response(rx: mpsc::UnboundedReceiver<Value>) -> Response {
    let lines = futures_util::stream::unfold(rx, |mut rx| async move {
        let v = rx.recv().await?;
        let mut line = v.to_string();
        line.push('\n');
        Some((Ok::<Bytes, std::io::Error>(Bytes::from(line)), rx))
    });
    let mut res = Response::new(Body::from_stream(lines));
    let h = res.headers_mut();
    // text/event-stream にして、圧縮の層に溜めさせない（中身は 1 行に 1 つの JSON）
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

/// Deneb の命令を動かす
pub async fn invoke(
    _owner: Owner,
    State(st): State<Shared>,
    Path(cmd): Path<String>,
    Json(args): Json<Value>,
) -> ApiResult<Response> {
    if !deneb_host::COMMANDS.contains(&cmd.as_str()) {
        return Err(ApiError::not_found("その命令はありません"));
    }
    let app = host(&st).map_err(|e| ApiError::internal(format!("Deneb を開けません: {e}")))?;
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let out = deneb_host::invoke(&app, &cmd, args, tx.clone()).await;
        let line = match out {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "err": e }),
        };
        let _ = tx.send(line);
        // ここで tx を落とす。Channel を持った続きの処理（流す返事など）が終わると、応答も終わる
    });
    Ok(stream_response(rx))
}

/// Deneb の知らせを SSE で流す
pub async fn events(_owner: Owner, State(st): State<Shared>) -> ApiResult<Response> {
    let app = host(&st).map_err(|e| ApiError::internal(format!("Deneb を開けません: {e}")))?;
    let rx = app.subscribe();
    let s = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    let data = json!({ "event": e.event, "payload": e.payload }).to_string();
                    return Some((
                        Ok::<Bytes, std::io::Error>(Bytes::from(format!("data: {data}\n\n"))),
                        rx,
                    ));
                }
                // 遅れて取りこぼした分は飛ばす
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    });
    let mut res = Response::new(Body::from_stream(s));
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(res)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    name: String,
    extensions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogReq {
    /// open・folder・save
    kind: String,
    #[serde(default)]
    multiple: bool,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    #[serde(default)]
    default_path: Option<String>,
}

/// ファイルのダイアログを出す（PC の画面に出る。持ち主が押したときだけ呼ばれる）
pub async fn dialog(_owner: Owner, Json(r): Json<DialogReq>) -> ApiResult<Json<Value>> {
    if cfg!(test) {
        return Ok(Json(json!({ "paths": null })));
    }
    let mut d = rfd::AsyncFileDialog::new();
    if let Some(t) = &r.title {
        d = d.set_title(t);
    }
    for f in &r.filters {
        let ext: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        d = d.add_filter(&f.name, &ext);
    }
    if let Some(p) = r.default_path.as_deref().filter(|p| !p.is_empty()) {
        let p = std::path::Path::new(p);
        if p.is_absolute()
            && let Some(dir) = p.parent()
        {
            d = d.set_directory(dir);
        }
        if let Some(name) = p.file_name() {
            d = d.set_file_name(name.to_string_lossy());
        }
    }
    let paths: Option<Vec<String>> = match r.kind.as_str() {
        "folder" => d
            .pick_folder()
            .await
            .map(|h| vec![h.path().display().to_string()]),
        "save" => d
            .save_file()
            .await
            .map(|h| vec![h.path().display().to_string()]),
        _ if r.multiple => d
            .pick_files()
            .await
            .map(|hs| hs.iter().map(|h| h.path().display().to_string()).collect()),
        _ => d
            .pick_file()
            .await
            .map(|h| vec![h.path().display().to_string()]),
    };
    Ok(Json(json!({ "paths": paths })))
}

#[derive(Deserialize)]
pub struct DropQuery {
    name: String,
}

/// 落としたファイルの名前から、置いてよい名前を作る（フォルダーの区切り・Windows で使えない文字を除く）
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let s: String = base
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') && !c.is_control())
        .collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() {
        "file".into()
    } else {
        s.chars().take(120).collect()
    }
}

/// ドラッグで落としたファイルを一時フォルダーに置き、パスを返す（Deneb の画面は、Tauri と同じくパスで添付を読む）
pub async fn drop_file(
    _owner: Owner,
    Query(q): Query<DropQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    if body.len() > DROP_MAX {
        return Err(ApiError::bad_request("ファイルが大きすぎます（64MB まで）"));
    }
    let dir = std::env::temp_dir()
        .join("altair-deneb-drop")
        .join(crate::new_id());
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::internal(e.to_string()))?;
    let path = dir.join(safe_name(&q.name));
    std::fs::write(&path, &body).map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({ "paths": [path.display().to_string()] })))
}

/// `/deneb` で始まる道の画面のファイル（拡張子がなければ Deneb のページ）
pub fn page_path(path: &str) -> Option<&'static str> {
    let p = path.trim_start_matches('/');
    (p == "deneb" || (p.starts_with("deneb/") && !p.rsplit('/').next().unwrap_or("").contains('.')))
        .then_some("deneb/index.html")
}
