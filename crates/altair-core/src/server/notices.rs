//! 知らせの API（仕様書 8 章・M2-4）。履歴を見る・既読にする・種類を止める・Vega の Web Push の登録

use super::Shared;
use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::notify::{self, KINDS, push};
use crate::settings::Notify;
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

fn kinds() -> Value {
    KINDS
        .iter()
        .map(|(k, l)| json!({ "kind": k, "label": l }))
        .collect()
}

/// 履歴（新しい順に 50 件）・読んでいない数・設定
pub async fn list(caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let now = crate::now_ms();
    let items: Vec<Value> = st
        .store
        .notices(50)
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|n| {
            let mut v = json!(n);
            // 問いにする知らせには、答えるまで選択肢を付ける（読んだだけでは消さない。T1）
            if notify::asks(&n.kind)
                && n.state != "answered"
                && now - n.at_ms < notify::ASK_FRESH_MS
            {
                v["choices"] = json!(notify::choices_of(&n.kind));
            }
            v
        })
        .collect();
    let unread = st.store.unread_notices().map_err(ApiError::internal)?;
    let subscribed = match &caller {
        Caller::Device { id, .. } => st.store.device_has_push(*id).map_err(ApiError::internal)?,
        Caller::Owner => false,
    };
    Ok(Json(
        json!({ "items": items, "unread": unread, "settings": st.settings().notify, "kinds": kinds(), "subscribed": subscribed }),
    ))
}

/// 開いたら既読にする
pub async fn read_all(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let n = st
        .store
        .read_all_notices(crate::now_ms())
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "read": n })))
}

/// 設定を変える（種類を止める・1 日の数・夜・残高の額）。うるさくしない向きの変更なので、Vega からもできる
pub async fn put_settings(
    caller: Caller,
    State(st): State<Shared>,
    Json(mut body): Json<Notify>,
) -> ApiResult<Json<Value>> {
    body.muted.retain(|k| KINDS.iter().any(|(n, _)| n == k));
    body.muted.sort();
    body.muted.dedup();
    if body.night_from > 23
        || body.night_to > 23
        || body.morning_hour > 23
        || body.noon_hour > 17
        || body.evening_hour > 23
    {
        return Err(ApiError::bad_request("夜の時刻は 0〜23 時で入れてください"));
    }
    if !(body.balance_floor_usd.is_finite() && (0.0..=10_000.0).contains(&body.balance_floor_usd)) {
        return Err(ApiError::bad_request(
            "残高の額は 0〜10000 ドルで入れてください",
        ));
    }
    body.daily_max = body.daily_max.min(100);
    body.backup_days = body.backup_days.clamp(1, 365);
    // 問いへの答えで止めているものは、設定の画面から消さない
    body.snoozed = st.settings().notify.snoozed;
    let s = st
        .update_settings(|s| s.notify = body)
        .map_err(ApiError::internal)?;
    tracing::info!("{} が知らせの設定を変えました", caller.name());
    Ok(Json(json!(s.notify)))
}

#[derive(Deserialize)]
pub struct Choice {
    choice: String,
}

/// 問いの知らせに答える（今やる・明日・無視。T1）。うるさくしない向きの操作なので Vega からもできる
pub async fn answer(
    caller: Caller,
    State(st): State<Shared>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(c): Json<Choice>,
) -> ApiResult<Json<Value>> {
    let (kind, key, title, link) = st
        .store
        .notice_meta(id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("その知らせはありません"))?;
    let now = crate::now_ms();
    let s = st.settings().notify;
    let effect = notify::answer_effect(
        &kind,
        &key,
        &title,
        &link,
        c.choice.trim(),
        now,
        s.morning_hour,
    )
    .ok_or_else(|| ApiError::bad_request("この知らせには、その答えはありません"))?;
    st.store
        .answer_notice(id, now)
        .map_err(ApiError::internal)?;
    tracing::info!(
        "{} が知らせ {id}（{kind}）に「{}」と答えました",
        caller.name(),
        c.choice.trim()
    );
    Ok(Json(match effect {
        notify::Answer::Propose {
            repo_id,
            title,
            goal,
        } => {
            json!({ "propose": { "repoId": repo_id, "title": title, "goal": goal } })
        }
        notify::Answer::Open { link } => json!({ "open": link }),
        notify::Answer::Snooze { key, until_ms } => {
            st.update_settings(|s| {
                s.notify
                    .snoozed
                    .retain(|x| x.until_ms > now && x.key != key);
                s.notify.snoozed.push(crate::settings::Snooze {
                    key: key.clone(),
                    until_ms,
                });
            })
            .map_err(ApiError::internal)?;
            json!({ "snoozedUntil": until_ms })
        }
        notify::Answer::Wallet { approve } => {
            let applied = crate::wallet::decide(&st, approve).map_err(ApiError::internal)?;
            json!({ "walletPlanShare": applied })
        }
    }))
}

/// VAPID の公開鍵
pub async fn key(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let k = tokio::task::spawn_blocking(move || push::public_key(&st))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "publicKey": k })))
}

#[derive(Deserialize)]
pub struct SubKeys {
    p256dh: String,
    auth: String,
}

#[derive(Deserialize)]
pub struct Subscribe {
    endpoint: String,
    keys: SubKeys,
}

fn device(caller: &Caller) -> ApiResult<i64> {
    match caller {
        Caller::Device { id, .. } => Ok(*id),
        Caller::Owner => Err(ApiError::bad_request(
            "PC には Windows の通知で出します。Web Push はスマホ（Vega）から登録してください",
        )),
    }
}

/// 端末の Web Push の宛先を入れる
pub async fn subscribe(
    caller: Caller,
    State(st): State<Shared>,
    Json(b): Json<Subscribe>,
) -> ApiResult<Json<Value>> {
    let id = device(&caller)?;
    if !b.endpoint.starts_with("https://") || b.endpoint.len() > 2048 {
        return Err(ApiError::bad_request("通知の宛先が正しくありません"));
    }
    push::check_keys(&b.keys.p256dh, &b.keys.auth).map_err(ApiError::bad_request)?;
    st.store
        .add_push_target(id, &b.endpoint, &b.keys.p256dh, &b.keys.auth)
        .map_err(ApiError::internal)?;
    tracing::info!("{} が通知を受け取るようにしました", caller.name());
    Ok(Json(json!({ "ok": true })))
}

/// 端末の宛先を消す
pub async fn unsubscribe(caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let id = device(&caller)?;
    let n = st
        .store
        .remove_device_push(id)
        .map_err(ApiError::internal)?;
    tracing::info!("{} が通知を止めました", caller.name());
    Ok(Json(json!({ "removed": n })))
}

/// 試しに知らせる（決まりを通さず、PC と登録した端末に出す。履歴には残さない）
pub async fn test(caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let n = notify::Notice::new(
        "test",
        "Altair の試しの知らせ",
        format!("{} から送りました", caller.name()),
        "test",
    )
    .link("#/notices");
    let toast = st
        .notifier()
        .toast
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(f) = &toast {
        f(&n);
    }
    let sent = push::to_all(&st, &n).await;
    Ok(Json(json!({ "pc": toast.is_some(), "pushed": sent })))
}
