//! 画面への知らせ（SSE）。作業か承認が変わったら、5 秒の読み直しを待たずに画面を新しくする。
//! `GET /api/live` は変わった側（`tasks` / `approvals`）だけを `data:` で流し、何も変わらなくても 14 秒ごとに空の行を流してつなぎ続ける。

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

/// 変わった側だけを 1 つの `data:` にする。何も変わっていなければ None
fn changed_frame(
    tasks: i64,
    approvals: i64,
    last_tasks: Option<i64>,
    last_approvals: Option<i64>,
) -> Option<String> {
    let mut parts = Vec::new();
    if Some(tasks) != last_tasks {
        parts.push(format!("\"tasks\":{tasks}"));
    }
    if Some(approvals) != last_approvals {
        parts.push(format!("\"approvals\":{approvals}"));
    }
    (!parts.is_empty()).then(|| format!("data: {{{}}}\n\n", parts.join(",")))
}

pub async fn stream(_caller: Caller, State(st): State<Shared>) -> Response {
    let body = Body::from_stream(stream::unfold(
        (st, None::<i64>, None::<i64>, 0u32),
        |(st, last_tasks, last_approvals, idle)| async move {
            let mut idle = idle;
            loop {
                tokio::time::sleep(STEP).await;
                let next = st
                    .store
                    .live_versions()
                    .ok()
                    .and_then(|(tasks, approvals)| {
                        changed_frame(tasks, approvals, last_tasks, last_approvals)
                            .map(|frame| (frame, tasks, approvals))
                    });
                if let Some((frame, tasks, approvals)) = next {
                    return Some((
                        Ok::<_, Infallible>(Bytes::from(frame)),
                        (st, Some(tasks), Some(approvals), 0),
                    ));
                }
                idle += 1;
                if idle >= KEEPALIVE_STEPS {
                    return Some((
                        Ok::<_, Infallible>(Bytes::from_static(b":\n\n")),
                        (st, last_tasks, last_approvals, 0),
                    ));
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

#[cfg(test)]
mod tests {
    use super::changed_frame;

    #[test]
    fn 変わった側だけを流す() {
        assert_eq!(
            changed_frame(2, 3, None, None).as_deref(),
            Some("data: {\"tasks\":2,\"approvals\":3}\n\n")
        );
        assert_eq!(
            changed_frame(4, 3, Some(2), Some(3)).as_deref(),
            Some("data: {\"tasks\":4}\n\n")
        );
        assert_eq!(
            changed_frame(2, 5, Some(2), Some(3)).as_deref(),
            Some("data: {\"approvals\":5}\n\n")
        );
        assert_eq!(changed_frame(2, 3, Some(2), Some(3)), None);
    }
}
