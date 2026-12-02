//! ペアリングと端末（仕様書 10 章「つなぎ方」）。MediaRelay と同じ形：PC の窓に出す 6 桁の番号（5 分・5 回まで・1 回きり）を
//! Vega に入れると、端末ごとの鍵（32 バイト）を Cookie（HttpOnly・Secure・SameSite=Strict）で渡し、Altair は SHA-256 だけを持つ。
//! 番号は 1 度に 1 つ（新しく出すと前のものは使えない）。`tailscale serve` の設定（8443）もここ（PC の窓だけ）。

use super::auth::{self, Caller, Owner, TOKEN_COOKIE};
use super::{ApiError, ApiResult, Shared};
use crate::tailscale;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};

/// 番号が使える時間
const CODE_MS: i64 = 5 * 60 * 1000;
/// 間違えてよい回数
const CODE_TRIES: u32 = 5;
/// 端末の鍵の Cookie の寿命（400 日。ブラウザーの上限）
const TOKEN_MAX_AGE: u64 = 400 * 24 * 60 * 60;

/// 出している番号
#[derive(Debug, Clone)]
pub struct PairCode {
    code: String,
    expires_ms: i64,
    tries_left: u32,
}

impl PairCode {
    /// 期限の切れた番号（テスト用）
    #[cfg(test)]
    pub(crate) fn expired(code: &str) -> Self {
        Self {
            code: code.into(),
            expires_ms: crate::now_ms() - 1,
            tries_left: CODE_TRIES,
        }
    }

    fn new(now: i64) -> Self {
        let n: u32 = rand::rng().random_range(0..1_000_000);
        Self {
            code: format!("{n:06}"),
            expires_ms: now + CODE_MS,
            tries_left: CODE_TRIES,
        }
    }
}

/// 番号を出す（PC の窓だけ）。前の番号は使えなくなる
pub async fn start(_owner: Owner, State(st): State<Shared>) -> Json<Value> {
    let code = PairCode::new(crate::now_ms());
    let body = json!({ "code": code.code, "expiresMs": code.expires_ms, "tries": code.tries_left });
    *st.pairing.lock().unwrap_or_else(|e| e.into_inner()) = Some(code);
    tracing::info!("ペアリングの番号を出しました（5 分）");
    Json(body)
}

/// 番号を取り消す
pub async fn cancel(_owner: Owner, State(st): State<Shared>) -> StatusCode {
    *st.pairing.lock().unwrap_or_else(|e| e.into_inner()) = None;
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub struct PairInput {
    code: String,
    name: String,
}

/// Vega から番号と端末の名前を受け、合っていれば端末の鍵を Cookie で渡す
pub async fn pair(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(p): Json<PairInput>,
) -> ApiResult<Response> {
    if !auth::via_tailscale(&headers) {
        return Err(ApiError::bad_request(
            "ペアリングは Vega（tailscale serve の HTTPS）から行ってください",
        ));
    }
    let name = p.name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(ApiError::bad_request(
            "端末の名前は 1〜40 文字で入れてください",
        ));
    }
    let given = p.code.trim();
    {
        let mut slot = st.pairing.lock().unwrap_or_else(|e| e.into_inner());
        let Some(code) = slot.as_mut() else {
            return Err(ApiError::bad_request(
                "いま使える番号がありません。PC の Altair で番号を出してください",
            ));
        };
        if crate::now_ms() > code.expires_ms {
            *slot = None;
            return Err(ApiError::bad_request(
                "番号の期限（5 分）が切れました。PC で新しい番号を出してください",
            ));
        }
        if !(given.len() == 6 && auth::ct_eq(given, &code.code)) {
            code.tries_left -= 1;
            let left = code.tries_left;
            if left == 0 {
                *slot = None;
                tracing::warn!("ペアリングの番号を 5 回間違えたので、番号を取り消しました");
                return Err(ApiError::bad_request(
                    "番号を 5 回間違えたので、この番号は使えなくなりました。PC で新しい番号を出してください",
                ));
            }
            return Err(ApiError::bad_request(format!(
                "番号が違います（あと {left} 回）"
            )));
        }
        // 1 回きり
        *slot = None;
    }
    let token = auth::new_secret();
    let id = st.store.add_device(name, &auth::hash_secret(&token))?;
    tracing::info!("端末をペアリングしました（{id}）");
    let cookie = format!(
        "{TOKEN_COOKIE}={token}; Path=/; Max-Age={TOKEN_MAX_AGE}; HttpOnly; Secure; SameSite=Strict"
    );
    let mut res = (StatusCode::CREATED, Json(json!({ "id": id, "name": name }))).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| ApiError::bad_request(e.to_string()))?,
    );
    Ok(res)
}

/// 端末の一覧（今の端末に印を付ける）
pub async fn devices(caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let me = match &caller {
        Caller::Device { id, .. } => Some(*id),
        Caller::Owner => None,
    };
    let list: Vec<Value> = st
        .store
        .devices()?
        .into_iter()
        .map(|d| {
            let current = Some(d.id) == me;
            let mut v = serde_json::to_value(d).unwrap_or(Value::Null);
            v["current"] = json!(current);
            v
        })
        .collect();
    Ok(Json(json!({ "devices": list })))
}

/// 端末を解除する（PC の窓から、またはその端末自身から）。すぐ効く
pub async fn remove_device(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let allowed = match &caller {
        Caller::Owner => true,
        Caller::Device { id: me, .. } => *me == id,
    };
    if !allowed {
        return Err(ApiError::forbidden(
            "ほかの端末の解除は、PC の Altair の窓から行ってください",
        ));
    }
    if st.store.remove_device(id)? {
        tracing::info!("端末 {id} を解除しました");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("その端末はありません"))
    }
}

/// Tailscale の様子（PC の窓だけ）：入っているか・動いているか・Vega の URL・8443 の転送・設定のコマンド
pub async fn tailscale_status(_owner: Owner, State(st): State<Shared>) -> Json<Value> {
    let port = st.settings().port;
    let installed = tailscale::cli().is_some();
    let status = if installed {
        tailscale::refresh_login(&st).await
    } else {
        None
    };
    let serve = if status.as_ref().is_some_and(|s| s.running) {
        tailscale::serve_status(port).await.ok()
    } else {
        None
    };
    Json(json!({
        "installed": installed,
        "running": status.as_ref().is_some_and(|s| s.running),
        "login": status.as_ref().and_then(|s| s.login.clone()),
        "url": status.as_ref().and_then(|s| s.dns_name.as_ref()).map(|d| format!("https://{d}:{}/", tailscale::SERVE_PORT)),
        "serve": serve,
        "command": tailscale::serve_command(port),
    }))
}

/// 8443 を内蔵サーバーに向ける（PC の窓のボタン）。ほかを指しているときは変えない
pub async fn tailscale_serve(_owner: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let port = st.settings().port;
    match tailscale::serve_status(port).await {
        Ok(tailscale::ServeState::Other { target }) => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "serve_used",
                format!(
                    "8443 はもう {target} に向いています。ほかのアプリの設定かもしれないので、Altair は変えません"
                ),
            ));
        }
        Ok(tailscale::ServeState::Ours) => {
            return Ok(Json(json!({ "serve": tailscale::ServeState::Ours })));
        }
        _ => {}
    }
    tailscale::serve_on(port).await.map_err(|e| {
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "tailscale",
            format!("tailscale serve を動かせませんでした: {e}"),
        )
    })?;
    tracing::info!("tailscale serve で 8443 を内蔵サーバーに向けました");
    let serve = tailscale::serve_status(port).await.ok();
    Ok(Json(json!({ "serve": serve })))
}
