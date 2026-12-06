//! 聞き返し（2026-12-06 持ち主の希望「エージェントが何も変えずに終わり、最後の発言が質問なら、失敗にせず問いとして止めて聞く」）。
//!
//! - 道具で聞く：OpenCode の `question` の道具を、作業（altair）と計画（altair-plan）のエージェントに使わせる。OpenCode が出す
//!   `question.asked` を承認と同じ表（approvals。種類 `question`）に残し、作業を「止めて聞いている」（わけ question）にする。
//!   答えたら `POST /question/{id}/reply` で OpenCode に返し、作業を元の状態（計画中・実行中）に戻して続ける。
//! - 文で聞く：何も変えずに終わり、最後の発言が質問なら、失敗にせず同じように「止めて聞いている」にする。答えは一言として送って続ける。
//! - 待っているあいだは時間の上限を数えない（「止めて聞いている」は数えない状態。道具の問いは、答えるまでの長さを動かし始めた時刻から引く。limits::run_started）。

use super::{WorkError, fail};
use crate::db::{Approval, Task};
use crate::server::{AppState, Shared};
use serde_json::{Value, json};

/// 承認の表の種類
pub const KIND: &str = "question";
/// 答えの長さの上限
pub const ANSWER_MAX: usize = 5000;
/// 問いの文の長さの上限（画面・知らせ・声に出す）
const QUESTION_MAX: usize = 1500;

/// 最後の発言が持ち主への質問か。最後の段落が「？」で終わるか、聞き返しの決まった言い方で終わる
pub fn is_question(text: &str) -> bool {
    // コードの囲みは除く（コードの中の ? で取り違えない）
    let mut plain = String::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if !in_code {
            plain.push_str(line);
            plain.push('\n');
        }
    }
    let last = plain
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .last()
        .unwrap_or_default();
    if last.is_empty() {
        return false;
    }
    let tail = last.trim_end_matches(|c: char| c.is_whitespace() || "*_`)）」』。.!！".contains(c));
    if tail.ends_with('？') || tail.ends_with('?') {
        return true;
    }
    let end: String = {
        let chars: Vec<char> = last.chars().collect();
        chars[chars.len().saturating_sub(80)..].iter().collect()
    };
    [
        "ますか",
        "でしょうか",
        "教えてください",
        "ご指示ください",
        "指示をください",
        "選んでください",
        "決めてください",
        "確認させてください",
        "please confirm",
        "let me know",
    ]
    .iter()
    .any(|w| end.contains(w))
}

/// OpenCode の問い（`questions`）を、画面・知らせ・声に出す 1 つの文にする
pub fn question_text(questions: &Value) -> String {
    let list = questions.as_array().cloned().unwrap_or_default();
    let parts: Vec<String> = list
        .iter()
        .filter_map(|q| {
            let text = q["question"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let opts: Vec<&str> = q["options"]
                .as_array()
                .map(|o| o.iter().filter_map(|x| x["label"].as_str()).collect())
                .unwrap_or_default();
            Some(if opts.is_empty() {
                text.to_string()
            } else {
                format!("{text}（{}）", opts.join("・"))
            })
        })
        .collect();
    cut(&parts.join(" / "), QUESTION_MAX)
}

/// 答えの文を、OpenCode の answers（問いごとに選んだ文字の配列）にする。選択肢の名前と同じならその名前、ほかは書いた文をそのまま
pub fn answers_for(questions: &Value, text: &str) -> Value {
    let text = text.trim();
    let list = questions.as_array().cloned().unwrap_or_default();
    let one = |q: &Value| -> Value {
        let hit = q["options"].as_array().and_then(|o| {
            o.iter()
                .filter_map(|x| x["label"].as_str())
                .find(|l| l.trim() == text)
        });
        json!([hit.unwrap_or(text)])
    };
    if list.is_empty() {
        return json!([[text]]);
    }
    Value::Array(list.iter().map(one).collect())
}

fn cut(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n).collect();
    out.push('…');
    out
}

/// その作業の、答えを待っている問い（新しいもの）
pub fn pending(app: &AppState, task_id: &str) -> Option<Approval> {
    app.store
        .pending_approvals()
        .ok()?
        .into_iter()
        .rfind(|a| a.kind == KIND && a.task_id.as_deref() == Some(task_id))
}

/// 作業を「止めて聞いている」（わけ question）にする。from は止める前に取りうる状態
fn to_stuck(app: &AppState, id: &str, question: &str, from: &[&str]) -> bool {
    let moved = app
        .store
        .set_task_status(
            id,
            "stuck",
            from,
            Some(&format!("エージェントが聞いています：{question}")),
        )
        .unwrap_or(false);
    if moved {
        // 止めたわけ（画面のカードと last_why）。知らせは question.asked で出す（notify.rs）ので、stuck では出さない
        let _ = app
            .store
            .add_task_event(id, "stuck", &json!({ "why": "question" }));
        tracing::info!("作業 {id} はエージェントの質問で止めて聞きます");
    }
    moved
}

/// OpenCode の `question.asked`（approvals に残したあと）：作業を止めて聞く
pub(crate) fn on_asked(app: &AppState, task_id: &str) -> crate::Result<bool> {
    let Some(a) = pending(app, task_id) else {
        return Ok(false);
    };
    let q = a.body["text"].as_str().unwrap_or_default().to_string();
    Ok(to_stuck(
        app,
        task_id,
        &q,
        &["planning", "running", "approval"],
    ))
}

/// 何も変えずに終わった作業：最後の発言が質問なら問いにして止めて聞き、そうでなければ失敗にする（失敗の文は fail_msg）
pub(crate) async fn finish_unchanged(app: Shared, task_id: String, fail_msg: String) {
    let text = last_text(&app, &task_id).await.unwrap_or_default();
    settle_unchanged(&app, &task_id, &text, &fail_msg);
}

/// 何も変えずに終わった作業を、最後の発言（text）で問いか失敗にする
pub(crate) fn settle_unchanged(app: &AppState, task_id: &str, text: &str, fail_msg: &str) {
    let (task_id, fail_msg) = (task_id.to_string(), fail_msg.to_string());
    if !text.is_empty() && is_question(text) {
        let q = cut(text, QUESTION_MAX);
        let t = app.store.task(&task_id).ok().flatten();
        let session = t.as_ref().and_then(|t| t.oc_session.clone());
        let from = t.map(|t| t.status).unwrap_or_default();
        let body = json!({ "text": q, "source": "text", "from": from });
        let request = format!("text-{}", crate::new_id());
        if let Ok(Some(id)) =
            app.store
                .add_approval(Some(&task_id), session.as_deref(), &request, KIND, &body)
            && to_stuck(app, &task_id, &q, &["running", "approval"])
        {
            let _ = app.store.add_task_event(
                &task_id,
                "question.asked",
                &json!({ "approvalId": id, "question": q, "source": "text" }),
            );
            return;
        }
    }
    if app
        .store
        .set_task_status(
            &task_id,
            "failed",
            &["running", "approval"],
            Some(&fail_msg),
        )
        .unwrap_or(false)
    {
        let _ = app.store.add_task_event(
            &task_id,
            "failed",
            &json!({ "message": fail_msg, "unchanged": true }),
        );
    }
}

/// 作業のセッションの最後のモデルの文
async fn last_text(app: &AppState, task_id: &str) -> Option<String> {
    let t = app.store.task(task_id).ok().flatten()?;
    let (session, dir) = (t.oc_session?, t.worktree?);
    let client = app.opencode()?.ensure().await.ok()?;
    let messages = client.messages(&session, &dir).await.ok()?;
    Some(super::flow::last_assistant_text(&messages))
}

/// 問いに答える。道具の問いは OpenCode に返して元の状態に戻し、文の問い（と、もう返せない問い）は一言として送って続ける
pub async fn answer(app: &Shared, id: &str, text: &str, by: &str) -> Result<Task, WorkError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > ANSWER_MAX {
        return Err(WorkError::Refused(format!(
            "答えは 1〜{ANSWER_MAX} 文字で入れてください"
        )));
    }
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    let Some(a) = pending(app, id) else {
        if t.status == "stuck" && super::last_why(app, id).as_deref() == Some("question") {
            // OpenCode が起動し直して道具の問いに答えられなくなった：一言として送って続ける
            let _ = app.store.add_task_event(
                id,
                "question.answered",
                &json!({ "text": text, "by": by }),
            );
            return super::say(app, id, text).await;
        }
        return Err(WorkError::Refused(
            "この作業は今、何も聞いていません".into(),
        ));
    };
    if a.body["source"] == "text" {
        if !app
            .store
            .decide_approval(a.id, "answered", by)
            .map_err(fail)?
        {
            return Err(WorkError::Refused(
                "その問いには、もう答えてあります".into(),
            ));
        }
        let r = super::say(app, id, text).await;
        match &r {
            Ok(_) => {
                let _ = app.store.add_task_event(
                    id,
                    "question.answered",
                    &json!({ "approvalId": a.id, "text": text, "by": by }),
                );
            }
            // 続けられなかったら、問いを待っている形に戻す（答え直せるように）
            Err(_) => {
                let _ = app.store.reopen_approval(a.id);
            }
        }
        return r;
    }
    // 道具の問い：OpenCode に返す（先に DB に書いて、2 つの端末から同時に答えても 1 つだけ通す）
    if !app
        .store
        .decide_approval(a.id, "answered", by)
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "その問いには、もう答えてあります".into(),
        ));
    }
    let oc = app.opencode().ok_or_else(|| {
        let _ = app.store.reopen_approval(a.id);
        WorkError::Failed("OpenCode を使えません".into())
    })?;
    let client = match oc.ensure().await {
        Ok(c) => c,
        Err(e) => {
            let _ = app.store.reopen_approval(a.id);
            return Err(WorkError::Failed(e));
        }
    };
    let directory = a.body["directory"].as_str().unwrap_or_default();
    let answers = answers_for(&a.body["questions"], text);
    if let Err(e) = client
        .reply_question(&a.request_id, directory, &answers)
        .await
    {
        if matches!(e, crate::opencode::ClientError::Status { status: 404, .. }) {
            // もう返せない（OpenCode が起動し直した）：一言として続ける
            let _ = app.store.drop_approval(a.id);
            let _ = app.store.add_task_event(
                id,
                "question.answered",
                &json!({ "approvalId": a.id, "text": text, "by": by }),
            );
            return super::say(app, id, text).await;
        }
        let _ = app.store.reopen_approval(a.id);
        return Err(WorkError::Failed(e.to_string()));
    }
    replied(app, id, &a, text, by)
}

/// OpenCode に答えを返せた：作業を元の状態（計画中・実行中）に戻し、答えを残す
pub(crate) fn replied(
    app: &AppState,
    id: &str,
    a: &Approval,
    text: &str,
    by: &str,
) -> Result<Task, WorkError> {
    let back = match a.body["from"].as_str() {
        Some("planning") => "planning",
        _ => "running",
    };
    let _ = app.store.set_task_status(id, back, &["stuck"], Some(""));
    let _ = app.store.add_task_event(
        id,
        "question.answered",
        &json!({ "approvalId": a.id, "text": text, "by": by }),
    );
    let _ = app.store.read_task_approval_notices(id, crate::now_ms());
    tracing::info!("作業 {id} の問いに {by} が答えました");
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

/// 止める・捨てるとき：OpenCode が待っている道具の問いを断る（断らないとセッションが問いを待ったままになる）
pub(crate) async fn reject_pending(app: &AppState, t: &Task) {
    let Some(a) = pending(app, &t.id) else {
        return;
    };
    let _ = app.store.decide_approval(a.id, "rejected", "Altair");
    if a.body["source"] == "text" {
        return;
    }
    if let Some(oc) = app.opencode()
        && let Ok(client) = oc.ensure().await
        && let Err(e) = client
            .reject_question(
                &a.request_id,
                a.body["directory"].as_str().unwrap_or_default(),
            )
            .await
    {
        tracing::warn!("作業 {} の問いを断れません: {e}", t.id);
    }
}

/// 道具の問いを待っていた長さの合計（from より後のもの。時間の上限から引く）
pub fn waited_ms(events: &[(i64, String, Value)], from: i64, now: i64) -> i64 {
    let mut total = 0;
    let mut asked: Option<i64> = None;
    for (at, k, b) in events.iter().filter(|(at, _, _)| *at >= from) {
        match k.as_str() {
            "question.asked" if b["source"] != "text" => asked = asked.or(Some(*at)),
            "question.answered" => {
                if let Some(s) = asked.take() {
                    total += at - s;
                }
            }
            _ => {}
        }
    }
    if let Some(s) = asked {
        total += now - s;
    }
    total.max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 最後の段落が質問なら問いとみなす() {
        assert!(is_question(
            "調べました。\n\nどちらのファイルを直しますか？"
        ));
        assert!(is_question("README と docs のどちらに書きますか?"));
        assert!(is_question(
            "候補は 2 つあります。\n\n**A と B のどちらにするか教えてください。**"
        ));
        assert!(is_question("この方針で進めてよろしいでしょうか"));
        // 途中に ? があっても、終わりが報告なら問いではない
        assert!(!is_question(
            "なぜ落ちるのか？を調べました。\n\n原因はパスの書き方でした。直す場所はありませんでした。"
        ));
        // コードの中の ? は見ない
        assert!(!is_question(
            "できています。\n\n```ts\nconst a = b ?? c?\n```"
        ));
        assert!(!is_question(""));
    }

    #[test]
    fn 問いの文と答えの形() {
        let qs = json!([
            { "question": "どの画面に足しますか", "header": "画面", "options": [{ "label": "設定" }, { "label": "ホーム" }] },
            { "question": "名前は？", "options": [] }
        ]);
        assert_eq!(
            question_text(&qs),
            "どの画面に足しますか（設定・ホーム） / 名前は？"
        );
        // 選択肢と同じならその名前、ほかは書いた文
        assert_eq!(answers_for(&qs, " 設定 "), json!([["設定"], ["設定"]]));
        assert_eq!(
            answers_for(
                &json!([{ "question": "どれ？", "options": [{ "label": "A" }] }]),
                "B にして"
            ),
            json!([["B にして"]])
        );
        assert_eq!(answers_for(&Value::Null, "はい"), json!([["はい"]]));
    }

    #[test]
    fn 道具の問いを待った長さだけ数える() {
        let ev = |at: i64, k: &str, b: Value| (at, k.to_string(), b);
        let events = vec![
            ev(100, "started", json!({})),
            ev(200, "question.asked", json!({ "source": "tool" })),
            ev(500, "question.answered", json!({})),
            // 文の問いは、答えると一言で続け直す（resumed で数え直す）ので引かない
            ev(600, "question.asked", json!({ "source": "text" })),
            ev(700, "question.answered", json!({})),
            ev(800, "question.asked", json!({})),
        ];
        assert_eq!(waited_ms(&events, 100, 1000), 300 + 200);
        assert_eq!(waited_ms(&events, 550, 1000), 200);
    }
}
