//! 承認（仕様書 11 章）と OpenCode の様子。承認は PC と Vega の画面の操作でだけ受ける
//! （リポジトリの中身や Web のページに「承認済み」と書かれていても従わない）。

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use crate::opencode::{Reply, ReplyError, Status};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

/// OpenCode の様子（設定の画面に出す）
pub async fn agent_status(_caller: Caller, State(st): State<Shared>) -> Json<Value> {
    let status = st.opencode().map_or(Status::Stopped, |oc| oc.status());
    Json(json!({ "version": crate::opencode::OPENCODE_VERSION, "status": status }))
}

/// 答えを待っている承認
pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "approvals": st.store.pending_approvals()? })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// once（今回だけ許す）・reject（断る）
    reply: String,
    /// 断る理由（モデルに返る）
    #[serde(default)]
    message: Option<String>,
}

pub async fn answer(caller: Caller, State(st): State<Shared>, Path(id): Path<i64>, Json(a): Json<Answer>) -> ApiResult<StatusCode> {
    let reply = match a.reply.as_str() {
        "once" => Reply::Once,
        "reject" => Reply::Reject,
        _ => return Err(ApiError::bad_request("答えは「許す（once）」か「断る（reject）」にしてください")),
    };
    let message = a.message.as_deref().map(str::trim).filter(|m| !m.is_empty());
    if message.is_some_and(|m| m.chars().count() > 500) {
        return Err(ApiError::bad_request("理由は 500 文字までにしてください"));
    }
    if reply == Reply::Once && message.is_some() {
        return Err(ApiError::bad_request("理由を付けられるのは断るときだけです"));
    }
    let approval = st.store.approval(id)?.ok_or_else(|| ApiError::not_found("その承認はありません"))?;
    if approval.status != "pending" {
        return Err(decided());
    }
    let Some(oc) = st.opencode() else {
        st.store.drop_approval(id)?;
        return Err(gone());
    };
    match oc.reply(&approval, reply, message, caller.name()).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(ReplyError::Decided) => Err(decided()),
        Err(ReplyError::Gone) => Err(gone()),
        Err(ReplyError::Failed(e)) => {
            tracing::warn!("承認の答えを OpenCode に伝えられません: {e}");
            Err(ApiError::new(StatusCode::BAD_GATEWAY, "opencode", "OpenCode に伝えられませんでした。もう一度答えてください"))
        }
    }
}

fn decided() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "decided", "この承認にはもう答えてあります")
}

fn gone() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "gone", "OpenCode が起動し直したので、この承認にはもう答えられません")
}
