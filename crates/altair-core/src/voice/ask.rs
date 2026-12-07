//! 作業の知らせを声で伝え、承認待ちなら声の「はい・いいえ」で答える（2026-12-01 ユーザーの希望
//! 「計画ができたら知らせますと言われたのに知らせが来ない」「音声で返信できるようにしたい」）。
//!
//! - 知らせ（notify::scan）が PC に出たとき、声を使っていれば Altair が読み上げる（夜にまとめた知らせは読まない）
//! - 承認待ち（計画・コマンド・取り込み）は問いかけにし、答えを待つ（10 分まで）。「はい」なら承認、「いいえ」なら断る・やめる
//! - 読み上げた文は、いま続いている PC の声の会話があるときだけそこに残し、そのまま答えられるようにする
//!   （会話が無ければ作らない。一覧が承認の問いで埋まらないように。2026-12-02）

use super::intent::Answer;
use crate::server::Shared;
use serde_json::Value;

/// 声の答えを待っている承認
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Plan {
        task_id: String,
    },
    Command {
        approval_id: i64,
    },
    /// 同じ作業のコマンドがいくつも待っている（まとめて聞く）
    Commands {
        approval_ids: Vec<i64>,
    },
    Merge {
        task_id: String,
    },
    /// 会話の道具の実行の確認（2026-12-04）
    Tool {
        id: String,
        summary: String,
    },
    /// 毎日の声の呼びかけの問い（「はい」でそのアプリを開く。2026-12-07）
    Open {
        app_id: String,
        label: String,
    },
    /// 会話の道具 ask の問い（選択肢を声で答える。T1。2026-12-06）
    Choice {
        id: String,
        options: Vec<String>,
    },
}

impl Ask {
    /// 記録に出す短い名前
    pub fn kind(&self) -> &'static str {
        match self {
            Ask::Plan { .. } => "plan",
            Ask::Command { .. } => "command",
            Ask::Commands { .. } => "commands",
            Ask::Merge { .. } => "merge",
            Ask::Tool { .. } => "tool",
            Ask::Choice { .. } => "choice",
            Ask::Open { .. } => "open",
        }
    }
}

/// コマンドの承認は、続けて来るものを待ってまとめる長さ（2026-12-01 に同じ形の問いが 2〜3 回続き、どれへの答えか分からなかった）
const GATHER_MS: u64 = 1_500;

/// まとめて聞く文
pub fn commands_announcement(ids: Vec<i64>) -> (String, Ask) {
    (
        format!(
            "コマンドが {} 個 待っています。全部 許してよいですか？",
            ids.len()
        ),
        Ask::Commands { approval_ids: ids },
    )
}

/// 問いかけの答えを待つ長さ
pub const ASK_TTL_MS: i64 = 10 * 60 * 1000;

/// 作業の記録 1 つを読み上げる文にする。承認待ちなら問いかけと、答えを待つものも返す。
/// 短く言う（2026-12-01 に「いちいち作業名をフルで言う」「よくわからない文章で聞き取りにくい」と言われた）：
/// 作業名は言わず、コマンドは「このコマンド」と読む。全文は画面の字幕に出る（いま続いている PC の声の会話があるときは、そこにも残る）
/// 出来事に書いた「何をしたか」（commit の件名）
fn summary(body: &Value) -> Option<String> {
    body.get("summary")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn announcement(
    kind: &str,
    _title: &str,
    _plan: &str,
    _result: &str,
    body: &Value,
    command: Option<(i64, &str)>,
) -> Option<(String, Option<Ask>)> {
    match kind {
        "plan.ready" => Some((
            "計画ができました。この計画で進めてよいですか？".into(),
            Some(Ask::Plan {
                task_id: String::new(),
            }),
        )),
        "approval.asked" => {
            let (id, cmd) = command?;
            // 字幕にはコマンドを出し、読み上げでは「このコマンド」と言う（reading.rs）
            // 危ないコマンドなら、どういう処理かを先に言う（2026-12-04）
            let why = body["danger"]
                .as_str()
                .map(|d| format!("{d}。"))
                .unwrap_or_default();
            Some((
                format!("{why}`{}` を実行してよいですか？", short_command(cmd)),
                Some(Ask::Command { approval_id: id }),
            ))
        }
        "merge.review" => Some((
            match summary(body) {
                Some(s) => format!("「{s}」をしました。確認も通っています。取り込んでよいですか？"),
                None => "確認が通りました。取り込んでよいですか？".into(),
            },
            Some(Ask::Merge {
                task_id: String::new(),
            }),
        )),
        "merged" => Some((
            summary(body).map_or_else(
                || "作業が終わりました。".into(),
                |s| format!("「{s}」を取り込みました。"),
            ),
            None,
        )),
        "merge.nothing" | "done" => Some(("作業が終わりました。".into(), None)),
        "failed" => Some(("作業が失敗しました。画面で見てください。".into(), None)),
        // エージェントの聞き返し（2026-12-06）。答えは「はい・いいえ」でないことが多いので、読み上げて画面か会話で答えてもらう
        "question.asked" => Some((
            format!(
                "エージェントから質問です。{}。画面か会話で答えてください。",
                body["question"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_end_matches(['。', '？', '?'])
            ),
            None,
        )),
        "stuck" if body["why"] == "question" => None,
        "stuck" => {
            let why = match body.get("why").and_then(Value::as_str).unwrap_or("") {
                "check" => "確認のコマンドに続けて落ちました",
                "money" => "作業の金額の上限に達しました",
                "approvals" => "コマンドの承認が多すぎるので止めました",
                "time" => "時間の上限に達しました",
                _ => "作業が止まって、聞きたいことがあります",
            };
            Some((format!("{why}。画面で見てください。"), None))
        }
        _ => None,
    }
}

/// 字幕に出すコマンド（長ければ 60 文字で切る。` は除く）
fn short_command(cmd: &str) -> String {
    let one: String = cmd
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('`', "");
    if one.chars().count() <= 60 {
        one
    } else {
        format!("{}…", one.chars().take(60).collect::<String>())
    }
}

/// まだ答えを待っているか（画面で先に答えたら、声では聞かない・答えない）
pub fn still_open(app: &Shared, ask: &Ask) -> bool {
    match ask {
        Ask::Plan { task_id } => app
            .store
            .task(task_id)
            .ok()
            .flatten()
            .is_some_and(|t| t.status == "plan"),
        Ask::Merge { task_id } => app
            .store
            .task(task_id)
            .ok()
            .flatten()
            .is_some_and(|t| t.status == "review"),
        Ask::Command { approval_id } => app
            .store
            .approval(*approval_id)
            .ok()
            .flatten()
            .is_some_and(|a| a.status == "pending"),
        Ask::Commands { approval_ids } => approval_ids.iter().any(|id| {
            app.store
                .approval(*id)
                .ok()
                .flatten()
                .is_some_and(|a| a.status == "pending")
        }),
        Ask::Tool { id, .. } => app.confirm_open(id),
        Ask::Choice { id, .. } => app.choice_open(id),
        Ask::Open { .. } => true,
    }
}

/// ask の問いを読み上げる文
pub fn choice_line(question: &str, options: &[String]) -> String {
    format!("{question}　{}　のどれにしますか？", options.join("、"))
}

/// 声の答えから選択肢を選ぶ（選択肢の言葉を含む・「2 つ目」「最後」など）。決められなければ None
pub fn pick(text: &str, options: &[String]) -> Option<usize> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| !c.is_whitespace() && !"、。！？!?・「」".contains(*c))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let t = norm(text);
    if t.is_empty() {
        return None;
    }
    // 選択肢の言葉を含む（いちばん長く当たったもの。2 つが同じ長さで当たれば決めない）
    let mut best: Option<(usize, usize)> = None;
    let mut tie = false;
    for (i, o) in options.iter().enumerate() {
        let o = norm(o);
        if o.is_empty() {
            continue;
        }
        let hit = if t.contains(&o) {
            o.chars().count()
        } else if t.chars().count() >= 2 && o.contains(&t) {
            t.chars().count()
        } else {
            0
        };
        if hit == 0 {
            continue;
        }
        match best {
            Some((_, n)) if n > hit => {}
            Some((_, n)) if n == hit => tie = true,
            _ => {
                best = Some((i, hit));
                tie = false;
            }
        }
    }
    if let (Some((i, _)), false) = (best, tie) {
        return Some(i);
    }
    let ordinals: [&[&str]; 4] = [
        &["1つ目", "一つ目", "ひとつめ", "1番", "一番目", "最初"],
        &["2つ目", "二つ目", "ふたつめ", "2番", "二番"],
        &["3つ目", "三つ目", "みっつめ", "3番", "三番"],
        &["4つ目", "四つ目", "よっつめ", "4番", "四番"],
    ];
    if t.contains("最後") {
        return options.len().checked_sub(1);
    }
    ordinals
        .iter()
        .take(options.len())
        .position(|words| words.iter().any(|w| t.contains(&norm(w))))
}

/// ask への声の答え。選んだ選択肢を返して、読み上げる返事を返す
pub fn answer_choice(app: &Shared, ask: &Ask, text: &str) -> String {
    let Ask::Choice { id, options } = ask else {
        return String::new();
    };
    let Some(i) = pick(text, options) else {
        return "どれか分かりませんでした。画面で選んでください。".into();
    };
    if app.answer_choice(id, &options[i]) {
        format!("{}ですね。", options[i])
    } else {
        "その問いには、もう答えてあります。".into()
    }
}

/// その作業の、待っているコマンドの承認（古い順）
fn pending_commands(app: &Shared, task_id: &str) -> Vec<(i64, String)> {
    app.store
        .pending_approvals()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.task_id.as_deref() == Some(task_id) && a.kind == "bash")
        .filter_map(|a| {
            a.body
                .get("command")
                .and_then(Value::as_str)
                .map(|c| (a.id, c.to_string()))
        })
        .collect()
}

/// 知らせを出したあとに呼ぶ：声を使っていれば読み上げ、承認待ちなら答えを待つ
pub fn announce(app: &Shared, kind: &str, task_id: &str, body: &Value) {
    let v = app.settings().voice;
    if !v.enabled {
        return;
    }
    let Some(t) = app.store.task(task_id).ok().flatten() else {
        return;
    };
    if kind == "approval.asked" {
        // 少し待って、続けて来たものとまとめて 1 回だけ聞く
        static GATHERING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        {
            let mut g = GATHERING.lock().unwrap_or_else(|e| e.into_inner());
            if g.iter().any(|x| x == task_id) {
                return;
            }
            g.push(task_id.to_string());
        }
        let (app, task_id) = (app.clone(), task_id.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(GATHER_MS)).await;
            GATHERING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|x| x != &task_id);
            let cmds = pending_commands(&app, &task_id);
            match cmds.len() {
                0 => {}
                1 => {
                    if let Some((text, ask)) = announcement(
                        "approval.asked",
                        "",
                        "",
                        "",
                        &Value::Null,
                        Some((cmds[0].0, cmds[0].1.as_str())),
                    ) {
                        app.voice().announce(text, ask);
                    }
                }
                _ => {
                    let (text, ask) =
                        commands_announcement(cmds.iter().map(|(id, _)| *id).collect());
                    app.voice().announce(text, Some(ask));
                }
            }
        });
        return;
    }
    let command: Option<(i64, String)> = None;
    let Some((text, ask)) = announcement(
        kind,
        &t.title,
        &t.plan,
        &t.result,
        body,
        command.as_ref().map(|(i, c)| (*i, c.as_str())),
    ) else {
        return;
    };
    let ask = ask.map(|a| match a {
        Ask::Plan { .. } => Ask::Plan {
            task_id: task_id.into(),
        },
        Ask::Merge { .. } => Ask::Merge {
            task_id: task_id.into(),
        },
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
            let Some(a) = app.store.approval(*approval_id).ok().flatten() else {
                return "その承認はもうありません。".into();
            };
            if a.status != "pending" {
                return "その承認には、もう答えてあります。".into();
            }
            let Some(oc) = app.opencode() else {
                return "エージェントが止まっているので、答えられませんでした。".into();
            };
            let reply = if yes {
                crate::opencode::Reply::Once
            } else {
                crate::opencode::Reply::Reject
            };
            match oc.reply(&a, reply, None, "声").await {
                Ok(()) => (if yes {
                    "許しました。"
                } else {
                    "断りました。"
                })
                .into(),
                Err(e) => format!("答えを伝えられませんでした（{e:?}）。画面で答えてください。"),
            }
        }
        Ask::Commands { approval_ids } => {
            let Some(oc) = app.opencode() else {
                return "エージェントが止まっているので、答えられませんでした。".into();
            };
            let reply = if yes {
                crate::opencode::Reply::Once
            } else {
                crate::opencode::Reply::Reject
            };
            let (mut done, mut failed) = (0, 0);
            for id in approval_ids {
                let Some(a) = app
                    .store
                    .approval(*id)
                    .ok()
                    .flatten()
                    .filter(|a| a.status == "pending")
                else {
                    continue;
                };
                match oc.reply(&a, reply, None, "声").await {
                    Ok(()) => done += 1,
                    Err(_) => failed += 1,
                }
            }
            let verb = if yes {
                "許しました"
            } else {
                "断りました"
            };
            match (done, failed) {
                (0, 0) => "それには、もう答えてあります。".into(),
                (n, 0) => format!("{n} 個 {verb}。"),
                (n, f) => format!(
                    "{n} 個 {verb}。{f} 個は答えを伝えられなかったので、画面で答えてください。"
                ),
            }
        }
        Ask::Tool { id, .. } => {
            if app.answer_confirm(id, yes) {
                if yes {
                    "実行します。".into()
                } else {
                    "やめておきます。".into()
                }
            } else {
                "その確認は、もう終わっています。".into()
            }
        }
        Ask::Choice { .. } => String::new(),
        Ask::Open { app_id, label } => {
            if !yes {
                return "分かりました。".into();
            }
            let Some(home) = app.home() else {
                return format!("{label} を開けませんでした。");
            };
            match crate::ksanhub::launch_target(&home, &crate::ksanhub::env_vars(), app_id)
                .ok_or_else(|| "見つかりません".to_string())
                .and_then(|t| crate::ksanhub::open_target(&t))
            {
                Ok(()) => format!("{label} を開きます。"),
                Err(_) => format!("{label} を開けませんでした。KsanHub から開いてください。"),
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
    fn 問いかけは短く_作業名とコマンドの続きは言わない() {
        let (text, ask) = announcement(
            "plan.ready",
            "README に一行追記",
            "## 計画",
            "",
            &Value::Null,
            None,
        )
        .unwrap();
        assert_eq!(text, "計画ができました。この計画で進めてよいですか？");
        assert!(matches!(ask, Some(Ask::Plan { .. })));
        let (text, ask) = announcement(
            "approval.asked",
            "x",
            "",
            "",
            &Value::Null,
            Some((7, "corepack pnpm install --frozen-lockfile")),
        )
        .unwrap();
        assert_eq!(
            text,
            "`corepack pnpm install --frozen-lockfile` を実行してよいですか？"
        );
        assert_eq!(
            crate::voice::reading::for_speech(&text),
            "このコマンド を実行してよいですか？"
        );
        assert_eq!(ask, Some(Ask::Command { approval_id: 7 }));
        let (text, ask) = commands_announcement(vec![3, 4, 5]);
        assert_eq!(
            text,
            "コマンドが 3 個 待っています。全部 許してよいですか？"
        );
        assert_eq!(
            ask,
            Ask::Commands {
                approval_ids: vec![3, 4, 5]
            }
        );
        assert!(announcement("approval.asked", "x", "", "", &Value::Null, None).is_none());
        // 何をしたか（commit の件名）があれば 1 文で言う
        let (text, _) = announcement(
            "merge.review",
            "x",
            "",
            "",
            &serde_json::json!({ "summary": "境目のテストを足す" }),
            None,
        )
        .unwrap();
        assert_eq!(
            text,
            "「境目のテストを足す」をしました。確認も通っています。取り込んでよいですか？"
        );
        let (text, _) = announcement(
            "merged",
            "x",
            "",
            "",
            &serde_json::json!({ "summary": "README を直す" }),
            None,
        )
        .unwrap();
        assert_eq!(text, "「README を直す」を取り込みました。");
        assert_eq!(
            announcement("merge.review", "x", "", "", &Value::Null, None)
                .unwrap()
                .0,
            "確認が通りました。取り込んでよいですか？"
        );
        let (text, ask) = announcement(
            "failed",
            "x",
            "",
            "確認のコマンドが落ちました",
            &Value::Null,
            None,
        )
        .unwrap();
        assert_eq!(
            (text.as_str(), ask),
            ("作業が失敗しました。画面で見てください。", None)
        );
        assert!(announcement("plan.approved", "x", "", "", &Value::Null, None).is_none());
    }

    #[test]
    fn はいといいえだけを答えとみなす() {
        assert_eq!(yes_no("はい"), Some(true));
        assert_eq!(yes_no("いいえ"), Some(false));
        assert_eq!(yes_no("今日の天気は？"), None);
    }

    #[test]
    fn 声で選択肢を選ぶ() {
        let o: Vec<String> = ["今やる", "明日", "無視"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(pick("明日で", &o), Some(1));
        assert_eq!(pick("今やる。", &o), Some(0));
        assert_eq!(pick("最後のやつ", &o), Some(2));
        assert_eq!(pick("2つ目", &o), Some(1));
        assert_eq!(pick("天気は？", &o), None);
        let p: Vec<String> = ["作業の一覧", "会話の一覧"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // 「一覧」だけでは決めない
        assert_eq!(pick("一覧", &p), None);
        assert_eq!(pick("会話のほう", &p), None);
        assert_eq!(pick("会話の一覧で", &p), Some(1));
    }
}
