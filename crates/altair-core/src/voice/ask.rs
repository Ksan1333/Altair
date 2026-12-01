//! 作業の知らせを声で伝え、承認待ちなら声の「はい・いいえ」で答える（2026-12-01 ユーザーの希望
//! 「計画ができたら知らせますと言われたのに知らせが来ない」「音声で返信できるようにしたい」）。
//!
//! - 知らせ（notify::scan）が PC に出たとき、声を使っていれば Altair が読み上げる（夜にまとめた知らせは読まない）
//! - 承認待ち（計画・コマンド・取り込み）は問いかけにし、答えを待つ（10 分まで）。「はい」なら承認、「いいえ」なら断る・やめる
//! - 読み上げた文は PC の声の会話に残し、そのまま答えられるようにする

use super::intent::Answer;
use crate::server::Shared;
use serde_json::Value;

/// 声の答えを待っている承認
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Plan { task_id: String },
    Command { approval_id: i64 },
    Merge { task_id: String },
}

/// 問いかけの答えを待つ長さ
pub const ASK_TTL_MS: i64 = 10 * 60 * 1000;

/// 作業の記録 1 つを読み上げる文にする。承認待ちなら問いかけと、答えを待つものも返す
pub fn announcement(kind: &str, title: &str, plan: &str, result: &str, body: &Value, command: Option<(i64, &str)>) -> Option<(String, Option<Ask>)> {
    let t = clip(title, 30);
    match kind {
        "plan.ready" => {
            let summary = plan_summary(plan);
            let mid = if summary.is_empty() { String::new() } else { format!("{summary}。") };
            Some((format!("「{t}」の計画ができました。{mid}この計画で進めてよいですか？"), Some(Ask::Plan { task_id: String::new() })))
        }
        "approval.asked" => {
            let (id, cmd) = command?;
            Some((format!("「{t}」で、{} を実行してよいですか？", clip(cmd, 40)), Some(Ask::Command { approval_id: id })))
        }
        "merge.review" => Some((format!("「{t}」の確認が通りました。取り込んでよいですか？"), Some(Ask::Merge { task_id: String::new() }))),
        "merged" | "merge.nothing" | "done" => Some((format!("「{t}」が終わりました。"), None)),
        "failed" => Some((format!("「{t}」が失敗しました。{}", if result.is_empty() { String::new() } else { format!("{}。", clip(result, 40)) }), None)),
        "stuck" => {
            let why = match body.get("why").and_then(Value::as_str).unwrap_or("") {
                "check" => "確認のコマンドに続けて落ちました",
                "money" => "作業の金額の上限に達しました",
                "time" => "時間の上限に達しました",
                _ => "止めて聞いています",
            };
            Some((format!("「{t}」で、{why}。画面で見てください。"), None))
        }
        _ => None,
    }
}

/// 計画の手順の頭 2 つ（Markdown の記号を除く。読み上げるので短く）
fn plan_summary(plan: &str) -> String {
    let items: Vec<String> = plan
        .lines()
        .map(str::trim)
        .filter_map(|l| {
            let rest = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| {
                let d = l.find(|c: char| !c.is_ascii_digit())?;
                (d > 0).then(|| l[d..].strip_prefix(". ").or_else(|| l[d..].strip_prefix(") "))).flatten()
            })?;
            let s: String = rest.chars().filter(|c| !"`*#".contains(*c)).collect();
            (!s.trim().is_empty()).then(|| clip(s.trim(), 30))
        })
        .take(2)
        .collect();
    items.join("。")
}

fn clip(s: &str, n: usize) -> String {
    let one = s.lines().next().unwrap_or("").trim();
    if one.chars().count() <= n {
        one.to_string()
    } else {
        format!("{}…", one.chars().take(n).collect::<String>())
    }
}

/// 知らせを出したあとに呼ぶ：声を使っていれば読み上げ、承認待ちなら答えを待つ
pub fn announce(app: &Shared, kind: &str, task_id: &str, body: &Value) {
    let v = app.settings().voice;
    if !v.enabled {
        return;
    }
    let Some(t) = app.store.task(task_id).ok().flatten() else { return };
    let command = if kind == "approval.asked" {
        app.store
            .pending_approvals()
            .unwrap_or_default()
            .into_iter()
            .rev()
            .find(|a| a.task_id.as_deref() == Some(task_id) && a.kind == "bash")
            .and_then(|a| a.body.get("command").and_then(Value::as_str).map(|c| (a.id, c.to_string())))
    } else {
        None
    };
    let Some((text, ask)) = announcement(kind, &t.title, &t.plan, &t.result, body, command.as_ref().map(|(i, c)| (*i, c.as_str()))) else { return };
    let ask = ask.map(|a| match a {
        Ask::Plan { .. } => Ask::Plan { task_id: task_id.into() },
        Ask::Merge { .. } => Ask::Merge { task_id: task_id.into() },
        other => other,
    });
    app.voice().announce(text, ask);
}

/// 声の答え（はい・いいえ）で承認に答え、読み上げる返事を返す
pub async fn answer(app: &Shared, ask: &Ask, yes: bool) -> String {
    match ask {
        Ask::Plan { task_id } => {
            if !yes {
                return "分かりました。直してほしい点は、作業の画面で書いてください。".into();
            }
            match crate::work::answer_plan(app, task_id, true, None).await {
                Ok(_) => "計画で進めます。".into(),
                Err(e) => format!("進められませんでした。{e}"),
            }
        }
        Ask::Command { approval_id } => {
            let Some(a) = app.store.approval(*approval_id).ok().flatten() else { return "その承認はもうありません。".into() };
            if a.status != "pending" {
                return "その承認には、もう答えてあります。".into();
            }
            let Some(oc) = app.opencode() else { return "エージェントが止まっているので、答えられませんでした。".into() };
            let reply = if yes { crate::opencode::Reply::Once } else { crate::opencode::Reply::Reject };
            match oc.reply(&a, reply, None, "声").await {
                Ok(()) => (if yes { "許しました。" } else { "断りました。" }).into(),
                Err(e) => format!("答えを伝えられませんでした（{e:?}）。画面で答えてください。"),
            }
        }
        Ask::Merge { task_id } => {
            if !yes {
                return "取り込まずに置いておきます。".into();
            }
            match crate::work::approve_merge(app, task_id).await {
                Ok(_) => "取り込みます。終わったら知らせます。".into(),
                Err(e) => format!("取り込めませんでした。{e}"),
            }
        }
    }
}

/// 待っている問いかけへの答えか（はい・いいえのときだけ Some）
pub fn yes_no(text: &str) -> Option<bool> {
    match super::intent::answer_of(text) {
        Answer::Yes => Some(true),
        Answer::No => Some(false),
        Answer::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 計画は手順の頭を添えて問いかける() {
        let plan = "## 計画\n\n### 1. 変えるファイル\n- `README.md` のみ（最後に 1 行追加）\n\n1. 末尾に 1 行を追記する\n2. `git commit`\n";
        let (text, ask) = announcement("plan.ready", "README に一行追記", plan, "", &Value::Null, None).unwrap();
        assert_eq!(text, "「README に一行追記」の計画ができました。README.md のみ（最後に 1 行追加）。末尾に 1 行を追記する。この計画で進めてよいですか？");
        assert!(matches!(ask, Some(Ask::Plan { .. })));
    }

    #[test]
    fn コマンドは中身を読んで問いかけ_結果は伝えるだけ() {
        let (text, ask) = announcement("approval.asked", "README に一行追記", "", "", &Value::Null, Some((7, "pnpm --version"))).unwrap();
        assert_eq!(text, "「README に一行追記」で、pnpm --version を実行してよいですか？");
        assert_eq!(ask, Some(Ask::Command { approval_id: 7 }));
        assert!(announcement("approval.asked", "x", "", "", &Value::Null, None).is_none());
        let (text, ask) = announcement("failed", "x", "", "確認のコマンドが落ちました", &Value::Null, None).unwrap();
        assert_eq!((text.as_str(), ask), ("「x」が失敗しました。確認のコマンドが落ちました。", None));
        assert!(announcement("plan.approved", "x", "", "", &Value::Null, None).is_none());
    }

    #[test]
    fn はいといいえだけを答えとみなす() {
        assert_eq!(yes_no("はい"), Some(true));
        assert_eq!(yes_no("いいえ"), Some(false));
        assert_eq!(yes_no("今日の天気は？"), None);
    }
}
