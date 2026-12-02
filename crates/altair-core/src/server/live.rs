//! 画面への知らせ（SSE）。作業か承認が変わったら、5 秒の読み直しを待たずに画面を新しくする。
//! `GET /api/live` は変わったときだけ `data:` を流し、何も変わらなくても 14 秒ごとに空の行を流してつなぎ続ける。

use super::Shared;
use super::auth::Caller;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use std::convert::Infallible;
use std::time::Duration;

/// 変わりを見に行く間隔
const STEP: Duration = Duration::from_millis(700);
/// 何も変わらなくても、これだけ空の行を流してつなぎ続ける（14 秒）
const KEEPALIVE_STEPS: u32 = 20;

pub async fn stream(_caller: Caller, State(st): State<Shared>) -> Response {
    let body = Body::from_stream(stream::unfold(
        (st, None::<i64>, 0u32),
        |(st, last, idle)| async move {
            let mut idle = idle;
            loop {
                tokio::time::sleep(STEP).await;
                match st.store.live_version().ok() {
                    Some(v) if Some(v) != last => {
                        let frame = format!("data: {v}\n\n");
                        return Some((Ok::<_, Infallible>(Bytes::from(frame)), (st, Some(v), 0)));
                    }
                    _ => {
                        idle += 1;
                        if idle >= KEEPALIVE_STEPS {
                            return Some((
                                Ok::<_, Infallible>(Bytes::from_static(b":\n\n")),
                                (st, last, 0),
                            ));
                        }
                    }
                }
            }
        },
    ));
    (
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}
