//! API の手続き（M1 の骨組み）。

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use crate::settings::Look;
use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

/// 鍵なしで答える。Vega が、つないだ先が Altair かを確かめる
pub async fn ping() -> Json<Value> {
    Json(json!({ "app": "Altair", "version": crate::VERSION }))
}

/// 自分（PC の窓か、ペアリングした端末か）
pub async fn me(caller: Caller) -> Json<Value> {
    Json(
        json!({ "owner": caller.is_owner(), "deviceName": caller.name(), "version": crate::VERSION }),
    )
}

/// 見た目の設定（PC と Vega で 1 つ）
pub async fn get_look(_caller: Caller, State(st): State<Shared>) -> Json<Look> {
    Json(st.settings().look)
}

pub async fn put_look(
    _caller: Caller,
    State(st): State<Shared>,
    Json(look): Json<Look>,
) -> ApiResult<Json<Look>> {
    let s = st.update_settings(|s| s.look = look.clamped())?;
    st.notify_look(s.look);
    Ok(Json(s.look))
}

pub async fn not_found() -> ApiError {
    ApiError::not_found("その API はありません")
}
