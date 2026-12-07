//! 誰からの要求か（仕様書 10・11 章）。
//!
//! 使えるのは PC の持ち主（PC の窓）だけ：`127.0.0.1` から、窓だけが知る起動ごとの鍵の Cookie（`altair_owner`）を持って来たとき。
//! 2026-12-07 にスマホの画面（Vega）・ペアリング・`tailscale serve` をやめた（ユーザーの希望「スマホから使わない」）。
//! `tailscale serve` を通った要求（`Tailscale-User-Login` のヘッダーがある）は断る（[`peer_guard`]）。
//! 状態を変える呼び出しは `X-Altair` のヘッダーも求める（[`csrf_guard`]）。
//!
//! 同じ PC の中のプログラムは、ヘッダーをまねて直接 `127.0.0.1` につなげる。それは守れない（11 章の「守りきれないこと」）

use super::{ApiError, Shared};
use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;

pub const OWNER_COOKIE: &str = "altair_owner";
/// `tailscale serve` が付ける、つないできた人のログイン名
pub const TS_LOGIN_HEADER: &str = "tailscale-user-login";
/// 状態を変える呼び出しに求めるヘッダー（他のサイトからのなりすまし対策）
pub const CSRF_HEADER: &str = "x-altair";

/// 32 バイトの乱数（URL に使える Base64）。持ち主の鍵と端末の鍵に使う
pub fn new_secret() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, b)
}

/// 鍵を DB に置く形（SHA-256 の 16 進）にする
pub fn hash_secret(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// 長さ以外で時間差の出ない比較
pub fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// 自分の PC の中（ループバック）以外からの接続と、`tailscale serve` を通った要求を断る
pub async fn peer_guard(req: Request, next: Next) -> Response {
    let loopback = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| c.0.ip().is_loopback());
    if !loopback {
        return ApiError::forbidden("この PC の外からは直接つなげません").into_response();
    }
    if req.headers().contains_key(TS_LOGIN_HEADER) {
        return ApiError::forbidden("スマホからは使えません（Vega はやめました）").into_response();
    }
    next.run(req).await
}

/// 状態を変える API の呼び出し（POST・PUT・PATCH・DELETE）は `X-Altair` のヘッダーを求める。
/// 他のサイトのページは、独自のヘッダーを付けた要求を送れない（送るには CORS の確認が要り、Altair は答えない）
pub async fn csrf_guard(req: Request, next: Next) -> Response {
    let changes = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if changes && req.uri().path().starts_with("/api/") && !req.headers().contains_key(CSRF_HEADER)
    {
        return ApiError::forbidden("この操作は Altair の画面からだけできます").into_response();
    }
    next.run(req).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// PC の窓
    Owner,
}

impl Caller {
    pub fn is_owner(&self) -> bool {
        matches!(self, Caller::Owner)
    }

    pub fn name(&self) -> &str {
        match self {
            Caller::Owner => "この PC",
        }
    }
}

fn is_owner(parts: &Parts, st: &Shared) -> bool {
    let Some(key) = st.owner_key() else {
        return false;
    };
    !parts.headers.contains_key(TS_LOGIN_HEADER)
        && cookie(&parts.headers, OWNER_COOKIE).is_some_and(|v| ct_eq(&v, key))
}

impl FromRequestParts<Shared> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &Shared) -> Result<Self, Self::Rejection> {
        if is_owner(parts, st) {
            return Ok(Caller::Owner);
        }
        Err(ApiError::unauthorized())
    }
}

/// PC の窓からだけできる操作（ペアリングの番号を出す・端末を解除する・子プロセスの管理など）
pub struct Owner;

impl FromRequestParts<Shared> for Owner {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &Shared) -> Result<Self, Self::Rejection> {
        if is_owner(parts, st) {
            Ok(Owner)
        } else {
            Err(ApiError::forbidden(
                "PC の Altair の窓からだけできる操作です",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 鍵とハッシュ() {
        let a = new_secret();
        assert_eq!(a.len(), 43);
        assert_ne!(a, new_secret());
        assert_eq!(hash_secret(&a).len(), 64);
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "ab"));
    }

    #[test]
    fn cookie_を名前で読む() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "a=1; altair_owner=xyz; b=2".parse().unwrap(),
        );
        assert_eq!(cookie(&h, OWNER_COOKIE).as_deref(), Some("xyz"));
        assert_eq!(cookie(&h, "altair_token"), None);
    }
}
