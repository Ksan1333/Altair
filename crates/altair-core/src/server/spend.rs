//! 支出の API（仕様書 6 章の「支出管理」。DEV-06・DEV-07）。金額はドルで記録してあり、ここで設定のレートで円にする。
//! 月は日本時間で区切る。月の上限と比べるのは API の分だけで、月額の契約は合計にだけ入れる。

use super::auth::Caller;
use super::{ApiError, ApiResult, AppState, Shared};
use crate::clock;
use crate::db::Subscription;
use crate::pricing;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct MonthQuery {
    month: Option<String>,
}

/// 月の支出（`?month=2026-11`。なければ日本時間の今月）
pub async fn get_spend(
    _caller: Caller,
    State(st): State<Shared>,
    Query(q): Query<MonthQuery>,
) -> ApiResult<Json<Value>> {
    let (year, month) = match q.month.as_deref() {
        Some(s) => clock::parse_month(s)
            .ok_or_else(|| ApiError::bad_request("月は「2026-11」の形で指定してください"))?,
        None => clock::month_jst(crate::now_ms()),
    };
    Ok(Json(spend_report(&st, year, month)?))
}

/// 支出の画面に出すもの（円は今の設定のレートで直す）
pub fn spend_report(st: &AppState, year: i64, month: u32) -> crate::Result<Value> {
    let s = st.settings();
    let rate = s.yen_per_usd;
    let (from, to) = clock::month_range_jst(year, month);
    let rows = st.store.spend_rows(from, to)?;
    let subs = st.store.subscriptions_in(from, to)?;
    let api_yen = rows.usd * rate;
    let subs_yen: i64 = subs.iter().map(|x| x.monthly_yen).sum();
    let cap = f64::from(s.budget.monthly_yen);
    // Claude 財布（T4）：今の残りと配分、この月の「1 円あたりの効き目」
    let wallet = crate::wallet::status(st, crate::now_ms())?;
    let effects = crate::wallet::effects(&st.store.wallet_samples(from, to)?, rate);
    Ok(json!({
        "claudeWallet": wallet,
        "claudeEffects": effects,
        "month": format!("{year:04}-{month:02}"),
        "yenPerUsd": rate,
        "budget": s.budget,
        "apiYen": api_yen,
        "apiUsd": rows.usd,
        "subscriptionsYen": subs_yen,
        "totalYen": api_yen + subs_yen as f64,
        // 月の上限の残り（API の分だけ。越えたら負）
        "remainingYen": cap - api_yen,
        "usedRatio": (cap > 0.0).then(|| api_yen / cap),
        "hitRate": pricing::hit_rate(rows.hit, rows.miss, rows.cache_write),
        "calls": rows.calls,
        "uncounted": rows.uncounted,
        "refused": rows.refused,
        "errors": rows.errors,
        "byDay": rows.by_day.iter().map(|(day, usd)| json!({ "day": day, "yen": usd * rate })).collect::<Vec<_>>(),
        "byModel": rows.by_model.iter().map(|x| json!({
            "provider": x.provider,
            "model": x.model,
            "yen": x.usd * rate,
            "calls": x.calls,
            "hitRate": pricing::hit_rate(x.hit, x.miss, x.cache_write),
        })).collect::<Vec<_>>(),
        "byTask": rows.by_task.iter().map(|x| json!({ "taskId": x.task_id, "title": x.title, "yen": x.usd * rate, "calls": x.calls })).collect::<Vec<_>>(),
        "subscriptions": subs,
    }))
}

/// 月額の契約の入力
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionInput {
    name: String,
    monthly_yen: i64,
    started_ms: i64,
    #[serde(default)]
    ended_ms: Option<i64>,
}

impl SubscriptionInput {
    fn checked(self, id: i64) -> ApiResult<Subscription> {
        let name = self.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(ApiError::bad_request("名前は 1〜60 文字で入れてください"));
        }
        if !(0..=1_000_000).contains(&self.monthly_yen) {
            return Err(ApiError::bad_request(
                "月額は 0〜1,000,000 円で入れてください",
            ));
        }
        if self.started_ms <= 0 {
            return Err(ApiError::bad_request("始めた日を入れてください"));
        }
        if self.ended_ms.is_some_and(|e| e < self.started_ms) {
            return Err(ApiError::bad_request(
                "やめた日は、始めた日より後にしてください",
            ));
        }
        Ok(Subscription {
            id,
            name,
            monthly_yen: self.monthly_yen,
            started_ms: self.started_ms,
            ended_ms: self.ended_ms,
        })
    }
}

pub async fn list_subscriptions(
    _caller: Caller,
    State(st): State<Shared>,
) -> ApiResult<Json<Vec<Subscription>>> {
    Ok(Json(st.store.subscriptions()?))
}

pub async fn add_subscription(
    _caller: Caller,
    State(st): State<Shared>,
    Json(input): Json<SubscriptionInput>,
) -> ApiResult<(StatusCode, Json<Subscription>)> {
    let mut s = input.checked(0)?;
    s.id = st
        .store
        .add_subscription(&s.name, s.monthly_yen, s.started_ms, s.ended_ms)?;
    Ok((StatusCode::CREATED, Json(s)))
}

pub async fn put_subscription(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
    Json(input): Json<SubscriptionInput>,
) -> ApiResult<Json<Subscription>> {
    let s = input.checked(id)?;
    if !st.store.update_subscription(&s)? {
        return Err(ApiError::not_found("その契約はありません"));
    }
    Ok(Json(s))
}

pub async fn delete_subscription(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    if !st.store.remove_subscription(id)? {
        return Err(ApiError::not_found("その契約はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}
