//! KsanHub のアプリの一覧と、アプリを開く（`catalog.json` を読むだけ。書き換えない。2026-12-03）。

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// この PC の KsanHub のアプリの一覧。読むだけで、入れる・消すはしない。
/// 「入っているか」は launch のパスを環境変数で展開し、そのファイルがあるかで決める。
/// 本物の環境変数を読むのはここだけ（展開そのものは `crate::ksanhub::expand` の純粋な関数）。
pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let Some(home) = st.home() else {
        return Ok(Json(
            json!({ "apps": [], "reason": "ホームのフォルダーが分かりません" }),
        ));
    };
    let vars = env_vars();
    let (apps, reason) = crate::ksanhub::list(&home, &vars);
    Ok(Json(json!({ "apps": apps, "reason": reason })))
}

/// アプリを開く（持ち主だけ）。要求の id で catalog を引き、catalog にある exe か URL だけを開く。
/// 画面から送られたパスや URL は使わない。Altair 自身・見つからない・開けないものは断る。
pub async fn open(
    _owner: Owner,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if id == "altair" {
        return Err(ApiError::forbidden("Altair 自身は Altair からは開けません"));
    }
    let Some(home) = st.home() else {
        return Err(ApiError::not_found("ホームのフォルダーが分かりません"));
    };
    match crate::ksanhub::launch_target(&home, &env_vars(), &id) {
        None => Err(ApiError::not_found(
            "そのアプリは見つからないか、入っていません",
        )),
        Some(crate::ksanhub::LaunchTarget::Url(url)) => {
            if !crate::ksanhub::url_is_safe(&url) {
                return Err(ApiError::bad_request("この URL は開けません"));
            }
            let comspec = std::env::var("ComSpec")
                .or_else(|_| std::env::var("SystemRoot").map(|r| format!(r"{r}\System32\cmd.exe")))
                .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
            let mut c = std::process::Command::new(comspec);
            c.args(["/c", "start", "", url.as_str()])
                .stdin(std::process::Stdio::null());
            // cmd の黒い窓を一瞬でも出さない（ブラウザーの窓は start が別に開く）
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000);
            }
            c.spawn()
                .map_err(|e| ApiError::internal(format!("ブラウザーを開けません: {e}")))?;
            Ok(Json(json!({ "ok": true })))
        }
        Some(crate::ksanhub::LaunchTarget::Path(exe)) => {
            let mut c = std::process::Command::new(&exe);
            if let Some(dir) = exe.parent() {
                c.current_dir(dir);
            }
            c.stdin(std::process::Stdio::null())
                .spawn()
                .map_err(|e| ApiError::internal(format!("アプリを起動できません: {e}")))?;
            Ok(Json(json!({ "ok": true })))
        }
    }
}

/// 本物の環境変数（展開に渡す）。読めない名前・値は飛ばす。
fn env_vars() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}
