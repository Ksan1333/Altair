//! PC の窓の操作（最小化・最大化・閉じる・つかんで動かす）。窓は Windows のタイトルバーを出さず、画面のいちばん上の帯
//! （Kiln・MediaShelf と同じ考え）から、この API で窓を動かす。窓の側（src-tauri）が [`AppState::on_window`] で受ける。
//! 持ち主（PC の窓）だけ。Vega からは呼べない。

use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowAction {
    /// 何もせず、今の様子（最大化しているか）だけ返す
    State,
    Minimize,
    ToggleMaximize,
    /// 窓を閉じる（Altair はトレイに残る）
    Close,
    /// 押したままのマウスで窓を動かす（帯の空いている所を押したとき）
    Drag,
}

#[derive(Deserialize)]
pub struct WindowInput {
    action: WindowAction,
}

pub async fn act(
    _owner: Owner,
    State(st): State<Shared>,
    Json(input): Json<WindowInput>,
) -> ApiResult<Json<Value>> {
    let Some(hook) = st.window_hook() else {
        return Err(ApiError::bad_request(
            "この画面は Altair の窓ではありません",
        ));
    };
    let maximized = hook(input.action);
    Ok(Json(json!({ "maximized": maximized })))
}
