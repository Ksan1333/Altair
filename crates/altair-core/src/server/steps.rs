//! 決まった段階の手順の一覧（2026-12-06。work/steps.rs）。見るのは Vega からも、変えるのは PC の窓だけ。

use super::auth::{Caller, Owner};
use super::{ApiResult, Shared};
use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

fn view(st: &Shared) -> Value {
    json!({ "steps": st.settings().steps })
}

pub async fn get(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(view(&st)))
}

/// 一覧をまるごと置き換える（足す・直す・並べ替える・外す）。形の正しくない手順は捨て、最初からの手順は消せない
pub async fn put(
    _owner: Owner,
    State(st): State<Shared>,
    Json(steps): Json<crate::settings::Steps>,
) -> ApiResult<Json<Value>> {
    st.update_settings(|s| s.steps = steps.clone().clamped())?;
    Ok(Json(view(&st)))
}
