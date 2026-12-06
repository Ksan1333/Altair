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

/// あいまいな頼みは計画の前に 1 問だけ聞くか（T1。2026-12-06）
pub async fn get_ask_first(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "askFirst": st.settings().ask_first })))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskFirst {
    ask_first: bool,
}

pub async fn put_ask_first(
    _owner: Owner,
    State(st): State<Shared>,
    Json(b): Json<AskFirst>,
) -> ApiResult<Json<Value>> {
    let s = st.update_settings(|s| s.ask_first = b.ask_first)?;
    Ok(Json(json!({ "askFirst": s.ask_first })))
}
