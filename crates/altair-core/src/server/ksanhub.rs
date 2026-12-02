//! KsanHub のアプリの一覧（`catalog.json` を読むだけ。書き換えない。2026-12-03）。

use super::auth::Caller;
use super::{ApiResult, Shared};
use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// この PC の KsanHub のアプリの一覧。読むだけで、入れる・消すはしない。
/// 「入っているか」は launch のパスを環境変数で展開し、そのファイルがあるかで決める。
/// 本物の環境変数を読むのはここだけ（展開そのものは `crate::ksanhub::expand` の純粋な関数）。
pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let Some(home) = st.home() else {
        return Ok(Json(json!({ "apps": [], "reason": "ホームのフォルダーが分かりません" })));
    };
    let vars: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    let (apps, reason) = crate::ksanhub::list(&home, &vars);
    Ok(Json(json!({ "apps": apps, "reason": reason })))
}
