//! モデルの出来事（G-7。`docs/AI_SYSTEM.md` 4 章）。作業の記録（task_events）に残し、あとから何が起きたかを追えるようにする。
//! 本文（頼みや答え）・鍵は入れない。画面ではやりとりのタブに Altair の注として出し、予備のモデルへの切り替えは知らせる

use crate::server::AppState;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// 作業に使うモデルを決めた（理由つき）
pub const SELECTED: &str = "model.selected";
/// いつものモデルが使えず、予備（0 円）のモデルで答えた
pub const FALLBACK: &str = "model.fallback";
/// モデルが使えなかった（つながらない・混雑・残高切れ・鍵がない・上限）
pub const UNAVAILABLE: &str = "model.unavailable";
/// 能力が足りない・分からないので候補から外した
pub const CAPABILITY_REJECTED: &str = "model.capability_rejected";
/// 上のモデルへの格上げを持ち主に聞いた（3+2）
pub const ESCALATION_REQUESTED: &str = "model.escalation_requested";
/// 持ち主が格上げを承認した
pub const ESCALATION_APPROVED: &str = "model.escalation_approved";
/// 持ち主が格上げを選ばなかった（同じモデルでやり直す・やめる）
pub const ESCALATION_REJECTED: &str = "model.escalation_rejected";

pub const KINDS: &[&str] = &[
    SELECTED,
    FALLBACK,
    UNAVAILABLE,
    CAPABILITY_REJECTED,
    ESCALATION_REQUESTED,
    ESCALATION_APPROVED,
    ESCALATION_REJECTED,
];

/// 同じ作業の同じ出来事（同じモデル・同じわけ）を記録し直さない長さ（OpenCode のやり直しで続けて起きるため）
const QUIET_MS: i64 = 10 * 60 * 1000;

static LAST: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

fn quiet_key(task_id: &str, kind: &str, body: &Value) -> Option<String> {
    matches!(kind, FALLBACK | UNAVAILABLE | CAPABILITY_REJECTED).then(|| {
        format!(
            "{task_id}|{kind}|{}|{}|{}",
            body["from"].as_str().unwrap_or_default(),
            body["to"]
                .as_str()
                .or(body["model"].as_str())
                .unwrap_or_default(),
            body["reason"].as_str().unwrap_or_default()
        )
    })
}

/// 記録する（同じ出来事が続くときは 10 分に 1 回）。記録したら true
pub fn record(app: &AppState, task_id: &str, kind: &str, body: Value, now_ms: i64) -> bool {
    debug_assert!(KINDS.contains(&kind));
    if let Some(k) = quiet_key(task_id, kind, &body) {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let map = g.get_or_insert_with(HashMap::new);
        if map.get(&k).is_some_and(|&t| now_ms - t < QUIET_MS) {
            return false;
        }
        map.insert(k, now_ms);
        if map.len() > 1000 {
            map.retain(|_, t| now_ms - *t < QUIET_MS);
        }
    }
    match app.store.add_task_event(task_id, kind, &body) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!("作業 {task_id} の出来事 {kind} を残せません: {e}");
            false
        }
    }
}

/// わけ（中継の記録の note）を日本語にする
pub fn reason_text(reason: &str) -> String {
    match reason {
        "balance" => "残高切れ".into(),
        "auth" => "鍵が通らない".into(),
        "daily_limit" => "一日の上限".into(),
        "nokey" => "鍵が登録されていない".into(),
        "month_cap" => "今月の上限".into(),
        "task_cap" => "この作業の上限".into(),
        "bad_rate" => "円の換算の設定".into(),
        "network" => "つながらない".into(),
        "http_429" => "混雑".into(),
        r if r.starts_with("http_5") => format!("上流の障害（{}）", &r[5..]),
        r => r.to_string(),
    }
}

/// やりとりのタブに出す注（作業の記録 1 つ）。モデルの出来事でなければ None
pub fn text(kind: &str, body: &Value) -> Option<String> {
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
    Some(match kind {
        // 作業の途中で持ち主がモデルを替えた（2026-12-06）
        SELECTED if body["switched"] == true => format!(
            "モデルを {} から {} に替えました（{}）",
            s("from"),
            s("model"),
            s("why")
        ),
        SELECTED => format!("モデル {} で進めます（{}）", s("model"), s("why")),
        // エージェントの聞き返しに答えた（2026-12-06）
        "question.answered" => format!("質問に答えました：{}", s("text")),
        // 決まった段階の手順（2026-12-06。work/steps.rs）
        "step.done" if body["skipped"].as_bool() == Some(true) => {
            format!("手順「{}」：{}", s("name"), s("note"))
        }
        "step.done" => {
            let note = s("note");
            let changed = if body["changed"].as_bool() == Some(true) {
                "（直しました）"
            } else {
                ""
            };
            if note.is_empty() {
                format!("手順「{}」が済みました{changed}", s("name"))
            } else {
                format!("手順「{}」が済みました{changed}：{note}", s("name"))
            }
        }
        "step.failed" => format!("手順「{}」が通りませんでした：{}", s("name"), s("note")),
        "steps.recheck" => {
            "取り込みの前の手順で直したので、もう一度確認のコマンドを回します".to_string()
        }
        FALLBACK => format!(
            "いつものモデル（{}）が使えなかった（{}）ので、予備のモデル（{}）で答えました。{}",
            s("from"),
            reason_text(&s("reason")),
            s("to"),
            s("cost")
        ),
        UNAVAILABLE => format!(
            "モデル {} が使えませんでした（{}）",
            s("model"),
            reason_text(&s("reason"))
        ),
        CAPABILITY_REJECTED => format!(
            "モデル {} は候補から外しました（{}）",
            s("model"),
            s("reasons")
        ),
        ESCALATION_REQUESTED => format!(
            "上のモデル（{}）でやり直すかを聞いています（{}）",
            s("to"),
            s("price")
        ),
        ESCALATION_APPROVED => format!("上のモデル（{}）でのやり直しが承認されました", s("to")),
        ESCALATION_REJECTED => format!(
            "上のモデルでのやり直しは選ばれませんでした（{}）",
            s("choice")
        ),
        // 取り込みの出来事のうち、自動で衝突を直させたもの（2026-12-04）
        "merge.autofix" => format!(
            "既定のブランチの最新と衝突したので、最新を取り込んでエージェントに直させています（{} 回目。{}）",
            body["attempt"].as_i64().unwrap_or(1),
            body["files"]
                .as_array()
                .map(|a| a
                    .iter()
                    .filter_map(Value::as_str)
                    .take(5)
                    .collect::<Vec<_>>()
                    .join("・"))
                .unwrap_or_default()
        ),
        _ => return None,
    })
}

/// 予備のモデルに切り替えた記録の本文。費用への影響も書く（0 円のモデルは予算に数えない）
pub fn fallback_body(from: &str, to: &str, reason: &str) -> Value {
    json!({
        "from": from,
        "to": to,
        "reason": reason,
        "cost": "予備のモデルは 0 円で、予算には数えません",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Store, Task};
    use crate::settings::Settings;

    fn app() -> (std::sync::Arc<AppState>, String) {
        let st = AppState::new(
            Store::open_in_memory().unwrap(),
            Settings::default(),
            None,
            None,
        );
        let t = st
            .store
            .insert_task(&Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                ..Default::default()
            })
            .unwrap();
        (st, t.id)
    }

    #[test]
    fn 同じ切り替えは10分に1回だけ残す() {
        let (st, id) = app();
        let b = fallback_body(
            "deepseek/deepseek-flash",
            "local/altair-qwen3_8b:32k",
            "balance",
        );
        assert!(record(&st, &id, FALLBACK, b.clone(), 1_000));
        assert!(!record(&st, &id, FALLBACK, b.clone(), 1_000 + QUIET_MS - 1));
        // わけが違えば残す
        let other = fallback_body(
            "deepseek/deepseek-flash",
            "local/altair-qwen3_8b:32k",
            "http_429",
        );
        assert!(record(&st, &id, FALLBACK, other, 2_000));
        assert!(record(&st, &id, FALLBACK, b, 1_000 + QUIET_MS));
        let ev = st.store.task_events(&id).unwrap();
        assert_eq!(ev.iter().filter(|(_, k, _)| k == FALLBACK).count(), 3);
        // 選んだ・格上げは毎回残す
        assert!(record(
            &st,
            &id,
            SELECTED,
            json!({ "model": "m", "why": "w" }),
            1
        ));
        assert!(record(
            &st,
            &id,
            SELECTED,
            json!({ "model": "m", "why": "w" }),
            1
        ));
    }

    #[test]
    fn 注の文() {
        let t = text(
            FALLBACK,
            &fallback_body("deepseek/deepseek-flash", "local/x", "balance"),
        )
        .unwrap();
        assert!(
            t.contains("残高切れ") && t.contains("local/x") && t.contains("0 円"),
            "{t}"
        );
        assert_eq!(
            text(
                UNAVAILABLE,
                &json!({ "model": "deepseek/deepseek-flash", "reason": "http_503" })
            )
            .unwrap(),
            "モデル deepseek/deepseek-flash が使えませんでした（上流の障害（503））"
        );
        assert!(text("stuck", &json!({})).is_none());
        for k in KINDS {
            assert!(text(k, &json!({})).is_some(), "{k}");
        }
    }
}
