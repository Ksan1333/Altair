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
    /// once（今回だけ許す）・always（今後も許す）・reject（断る）
    reply: String,
    /// 断る理由（モデルに返る）
    #[serde(default)]
    message: Option<String>,
    /// 押してからこの要求を送るまで（ミリ秒。速さの記録に使う）
    #[serde(default)]
    press_wait_ms: Option<i64>,
}

pub async fn answer(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
    Json(a): Json<Answer>,
) -> ApiResult<StatusCode> {
    // always：今回許し、このリポジトリでは次から聞かない（リポジトリの許すコマンドに足す）
    let always = a.reply == "always";
    let reply = match a.reply.as_str() {
        "once" | "always" => Reply::Once,
        "reject" => Reply::Reject,
        _ => {
            return Err(ApiError::bad_request(
                "答えは「許す（once）」「今後も許す（always）」「断る（reject）」のどれかにしてください",
            ));
        }
    };
    let message = a
        .message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    if message.is_some_and(|m| m.chars().count() > 500) {
        return Err(ApiError::bad_request("理由は 500 文字までにしてください"));
    }
    if reply == Reply::Once && message.is_some() {
        return Err(ApiError::bad_request(
            "理由を付けられるのは断るときだけです",
        ));
    }
    let approval = st
        .store
        .approval(id)?
        .ok_or_else(|| ApiError::not_found("その承認はありません"))?;
    if approval.status != "pending" {
        return Err(decided());
    }
    // 聞き返しは許す・断るではなく、答えの文で答える（2026-12-06。POST /api/tasks/{id}/answer）
    if approval.kind == crate::work::question::KIND {
        return Err(ApiError::bad_request(
            "これはエージェントからの質問です。答えの文で答えてください",
        ));
    }
    let Some(oc) = st.opencode() else {
        st.store.drop_approval(id)?;
        return Err(gone());
    };
    let started = crate::now_ms();
    match oc.reply(&approval, reply, message, caller.name()).await {
        Ok(()) => {
            if let Some(task_id) = approval.task_id.as_deref() {
                let ms = answered_latency_ms(a.press_wait_ms, started, crate::now_ms());
                let body = json!({ "approvalId": approval.id, "phase": "answered", "ms": ms });
                if let Err(e) = st.store.add_task_event(task_id, "approval.latency", &body) {
                    tracing::warn!("承認の時間を記録できません: {e}");
                }
            }
            if always {
                remember(&st, &approval);
            }
            Ok(StatusCode::NO_CONTENT)
        }
        Err(ReplyError::Decided) => Err(decided()),
        Err(ReplyError::Gone) => Err(gone()),
        Err(ReplyError::Failed(e)) => {
            tracing::warn!("承認の答えを OpenCode に伝えられません: {e}");
            Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                "opencode",
                "OpenCode に伝えられませんでした。もう一度答えてください",
            ))
        }
    }
}

/// 承認カードが画面に出たこと。聞かれてから出るまでの時間を残す（PC と Vega の時計のずれを避ける）
pub async fn seen(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let Some(approval) = st.store.approval(id)? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if approval.status != "pending" {
        return Ok(StatusCode::NO_CONTENT);
    }
    if let Some(task_id) = approval.task_id.as_deref() {
        let ms = (crate::now_ms() - approval.created_ms).max(0);
        let body = json!({ "approvalId": approval.id, "phase": "shown", "ms": ms });
        if let Err(e) = st.store.add_task_event(task_id, "approval.latency", &body) {
            tracing::warn!("承認の表示までの時間を記録できません: {e}");
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 押してから送るまでと、送ってから OpenCode が受けるまでを足す（負の値は 0 にする）
fn answered_latency_ms(press_wait_ms: Option<i64>, started: i64, done: i64) -> i64 {
    press_wait_ms.unwrap_or(0).max(0) + (done - started).max(0)
}

/// 「今後も許す」：作業のリポジトリの許すコマンドに足す（次の作業から効く）
fn remember(st: &Shared, approval: &crate::db::Approval) {
    if approval.kind != "bash" {
        return;
    }
    let Some(cmd) = crate::opencode::command_to_remember(&approval.body) else {
        return;
    };
    let Some(task) = approval
        .task_id
        .as_deref()
        .and_then(|t| st.store.task(t).ok().flatten())
    else {
        return;
    };
    let Some(mut repo) = task
        .repo_id
        .as_deref()
        .and_then(|r| st.store.repo(r).ok().flatten())
    else {
        return;
    };
    if repo.allow_commands.iter().any(|c| c == &cmd) {
        return;
    }
    repo.allow_commands.push(cmd.clone());
    match st.store.update_repo(&repo) {
        Ok(_) => tracing::info!("{} で「{cmd}」を今後も許します", repo.name),
        Err(e) => tracing::warn!("許すコマンドを足せません: {e}"),
    }
}

fn decided() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "decided",
        "この承認にはもう答えてあります",
    )
}

fn gone() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "gone",
        "OpenCode が起動し直したので、この承認にはもう答えられません",
    )
}

#[cfg(test)]
mod tests {
    use super::answered_latency_ms;

    #[test]
    fn 回答までの時間は押してから送るまでと送ってからを足す() {
        assert_eq!(answered_latency_ms(Some(2000), 100, 160), 2060);
        assert_eq!(answered_latency_ms(None, 100, 100), 0);
        assert_eq!(answered_latency_ms(Some(-5), 160, 100), 0);
    }
}
