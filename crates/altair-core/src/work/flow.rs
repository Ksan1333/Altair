//! 計画→実行→確認（仕様書 7 章。M2-1）。
//!
//! - 計画中（planning）：読むだけのエージェント（altair-plan）に計画だけを書かせる。終わったら計画を取り出して「計画の承認待ち」（plan）
//! - 計画の承認：OK なら実行中（running）にして、Altair のエージェントに計画どおり変えさせる。直してほしい点を書けば計画を作り直す
//! - 実行が終わったら確認中（checking）：登録した確認のコマンドを Altair が自分で回す（`OpenCode::run_check`）
//! - 通ったら終わり（done。取り込みは M2-3）。落ちたら出力を渡して直させる。ふだんのモデルで続けて 3 回落ちたら止めて聞く（stuck）。
//!   途中で止まっても `check_fails` が DB に残るので、続きから数え直さずに再開できる（Issue #3）。
//!   勝手にモデルを上げない。持ち主が承認したときだけ上のモデルで最大 2 回やり直す（3+2）

use super::{WorkError, check_model, fail, read_common_rules, system_text};
use crate::db::Task;
use crate::opencode::{AGENT, PLAN_AGENT, check::CheckOutcome};
use crate::server::{AppState, Shared};
use serde_json::{Value, json};
use std::path::Path;

/// 計画に残す上限（文字）
const PLAN_MAX: usize = 20_000;
/// 直させるときにモデルへ渡す出力の上限（文字）
const FIX_TAIL: usize = 4000;
/// ふだんのモデルで、確認に続けて落ちても自分で直してやり直す回数（3+2 の「3」）。
/// ここまで落ちたら止めて聞き、持ち主が承認したときだけ上のモデルでさらに直す（2026-12-03）
pub const MAX_FIX_ATTEMPTS: i64 = 3;
/// 上のモデルで、承認のあとさらに直してやり直す回数（3+2 の「2」）
pub const MAX_UPPER_ATTEMPTS: i64 = 2;

/// 計画の 1 行目に書かせる、依頼の受け取り方の頭（2026-12-03 ユーザーの希望「解釈を 1 行で見せる」）
pub const INTERPRET_HEAD: &str = "解釈：";

/// 計画から、依頼の受け取り方の 1 行を取り出す（見出しの記号や太字が付いていてもよい。頭の 5 行までを見る）
pub fn interpretation_of(plan: &str) -> Option<String> {
    plan.lines().take(5).find_map(|l| {
        let l = l
            .trim()
            .trim_start_matches(['#', '*', '-', ' ', '0', '.', '　'])
            .trim_start_matches("**")
            .trim();
        let rest = l
            .strip_prefix(INTERPRET_HEAD)
            .or_else(|| l.strip_prefix("解釈:"))?;
        let rest = rest.trim().trim_matches('*').trim();
        (!rest.is_empty()).then(|| rest.chars().take(300).collect())
    })
}

/// 設計と、詰まったときに使う上のモデル（2026-12-03 ユーザーの希望「設計だけ上のモデル・詰まったら格上げ」）。
/// Claude の鍵（`altair.anthropic`）がないときに使う DeepSeek の上のモデル
pub const UPPER_MODEL: &str = "deepseek/deepseek-v4-pro";

/// Claude の鍵があるときの上のモデル（T3。2026-12-06）。計画と、詰まったときの格上げ（承認つき）に使う
pub const CLAUDE_UPPER: &str = "anthropic/claude-sonnet-5-5";

/// 今使う上のモデル：Claude の鍵があれば Sonnet 5.5、なければ DeepSeek V4 Pro
pub fn upper_model(app: &AppState) -> &'static str {
    if app
        .keys()
        .has(&crate::keys::target(crate::relay::ANTHROPIC))
    {
        CLAUDE_UPPER
    } else {
        UPPER_MODEL
    }
}

/// 上のモデル（どちらか）か
pub fn is_upper(model: &str) -> bool {
    model == UPPER_MODEL || model == CLAUDE_UPPER
}

/// 計画を書かせるモデル（T3。おすすめ 1：計画は承認なしで Sonnet 5.5。T4 の財布の決まりの中で使う）。
/// Claude の鍵があり、送り先が「制限なし」で、作業がローカルのモデルでないときだけ上のモデルにする。ほかは作業のモデルのまま
pub fn plan_model(app: &AppState, t: &Task) -> String {
    let open = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .is_some_and(|r| r.destination == "open");
    if !open || t.model.starts_with("local/") || upper_model(app) != CLAUDE_UPPER {
        return t.model.clone();
    }
    // Claude 財布（T4）：残り・配分・ペースの決まりを満たすときだけ
    let gate = crate::wallet::status(app, crate::now_ms())
        .map_err(|_| "wallet_error")
        .and_then(|st| crate::wallet::plan_gate(&st));
    match gate {
        Ok(()) => CLAUDE_UPPER.to_string(),
        Err(reason) => {
            let _ = app.store.add_task_event(
                &t.id,
                "plan.wallet",
                &json!({ "reason": reason, "text": crate::wallet::reason_text(reason) }),
            );
            t.model.clone()
        }
    }
}

/// 計画を頼む文
/// 頼みがあいまいなとき、計画の前に 1 問だけ聞かせる文（T1。question の道具はタスク 7 のもの）
pub const ASK_FIRST: &str = "この依頼はあいまいです。計画を書く前に、question の道具で持ち主に 1 問だけ聞いてください（選択肢を 2〜4 個。いちばん外れやすい点を聞く）。答えを受けてから、それに沿って計画を書きます。

";

pub fn plan_request(goal: &str, check_command: &str, ask_first: bool) -> String {
    let check = if check_command.trim().is_empty() {
        "確かめ方".to_string()
    } else {
        format!(
            "確かめ方（確認のコマンド `{}` が通ること）",
            check_command.trim()
        )
    };
    let ask = if ask_first { ASK_FIRST } else { "" };
    format!(
        "{ask}次の依頼の計画だけを書いてください。まだファイルは変えません（今のあなたは読むことしかできません）。\n\
         持ち主が計画を読んで承認してから、変更に進みます。\n\
         書く前に、このリポジトリの AGENTS.md・README と、AGENTS.md が指す文書（仕様書 docs/APP_SPECIFICATION.md など）があれば読み、\
         関係するコードを実際に開いて確かめてください（推測で書かない）。\n\
         計画は、system に写した共通のルールとこのリポジトリの AGENTS.md の決まりに沿って書いてください。\n\
         承認のあと手を動かすのは別の（安い）モデルです。調べ直さずに進められるよう、変える場所（ファイル・関数名・どこに何を書くか）を具体的に書いてください。\n\
         不具合を直す依頼なら、原因の候補を挙げ、コード・記録で確かめて絞ってから書きます（確かめられなかった候補は「未確認」と書く）。\n\n\
         計画の 1 行目は、必ず「{INTERPRET_HEAD}」で始め、依頼をどう受け取ったか（何を・どこを・どうなれば完了か）を 1 文で書きます。\
         依頼があいまいで決められないことは、勝手に決めずに「気になること」に質問として書きます。\n\n\
         書くこと：\n0. {INTERPRET_HEAD}（1 行目）\n1. 変えるファイル\n2. 手順\n3. {check}\n4. 気になること・持ち主への質問（あれば）\n\n# 依頼\n\n{}",
        goal.trim()
    )
}

/// 計画の承認のあと、変更を頼む文
pub fn approved_request(note: Option<&str>) -> String {
    let mut s = String::from(
        "計画を承認しました。上の計画どおりに変更し、確認のコマンドがあれば流して通ることを確かめ、git add と git commit までしてください。",
    );
    if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
        s.push_str(&format!("\n\n持ち主からの一言：\n{n}"));
    }
    s
}

/// 計画を直してもらう文
pub fn revise_request(note: &str) -> String {
    format!(
        "計画を直してください。直してほしい点：\n\n{}\n\nまだファイルは変えません。直した計画を、全部書き直してください。",
        note.trim()
    )
}

/// 確認に落ちたので直してもらう文
pub fn fix_request(command: &str, out: &CheckOutcome) -> String {
    let why = if out.timed_out {
        "時間切れで止まりました".to_string()
    } else {
        format!(
            "落ちました（終了コード {}）",
            out.code.map_or("不明".into(), |c| c.to_string())
        )
    };
    format!(
        "Altair が確認のコマンド `{}` を流したところ、{why}。出力の終わり：\n\n```\n{}\n```\n\n原因を直し、もう一度確認のコマンドが通ることを確かめてから、git commit してください。",
        command.trim(),
        super::super::opencode::check::tail(&out.tail, FIX_TAIL)
    )
}

/// 画面の確かめで見つかった不具合を直してもらう文（画像は送らず、文字にした issues だけを渡す）
pub fn shots_fix_request(issues: &[String]) -> String {
    let list = issues
        .iter()
        .map(|i| format!("- {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Altair が変更した画面を確かめたところ、次の不具合がありました。見た目と押しやすさを直し、確認のコマンドが通ることを確かめてから、git commit してください。\n\
         画面を撮り直すのは Altair が行うので、あなたは撮影の道具を実行しないでください。\n\n{list}"
    )
}

/// 上のモデルでやり直すときの文
pub fn retry_request(command: &str) -> String {
    format!(
        "確認のコマンド `{}` が続けて落ちたので、モデルを替えてやり直します。worktree の今の状態と、上の確認の出力を見て、\
         原因を直してください。確認のコマンドが通ることを確かめてから、git commit してください。",
        command.trim()
    )
}

/// OpenCode のセッションの発言から、最後のモデルの文を取り出す（計画）
pub fn last_assistant_text(messages: &Value) -> String {
    let Some(list) = messages.as_array() else {
        return String::new();
    };
    for m in list.iter().rev() {
        if m["info"]["role"] != "assistant" {
            continue;
        }
        let text: Vec<&str> = m["parts"]
            .as_array()
            .map(|ps| {
                ps.iter()
                    .filter(|p| p["type"] == "text" && p["synthetic"] != true)
                    .filter_map(|p| p["text"].as_str())
                    .collect()
            })
            .unwrap_or_default();
        let joined = text.join("\n").trim().to_string();
        if !joined.is_empty() {
            return joined.chars().take(PLAN_MAX).collect();
        }
    }
    String::new()
}

/// 確認のあとどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// 通った
    Done,
    /// 落ちた：出力を渡して直させる（ふだんのモデルは [`MAX_FIX_ATTEMPTS`] 回、上のモデルは [`MAX_UPPER_ATTEMPTS`] 回まで）
    Fix,
    /// 続けて上限まで落ちた：止めて聞く（ふだんのモデルなら承認を得て上のモデルへ、上のモデルなら停止）
    Stuck,
}

/// 確認が落ちたのが、コードではなく作業の場所（道具・ネット・権限）のせいか。そうなら理由を返す。
/// エージェントに直させると、権限を変えたり道具を探したりして承認が続く（2026-12-01 に 1 つの作業で 27 回）ので、すぐ止めて聞く
pub fn environment_problem(output: &str) -> Option<&'static str> {
    let o = output.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| o.contains(&w.to_lowercase()));
    if any(&[
        "内部コマンドまたは外部コマンド",
        "is not recognized as an internal or external command",
        "command not found",
        "コマンドが見つかりません",
    ]) {
        return Some("tool");
    }
    if any(&[
        "os error 10061",
        "econnrefused",
        "enotfound",
        "getaddrinfo",
        "etimedout",
        "failed to fetch",
        "tunnel error",
        "network request failed",
    ]) {
        return Some("network");
    }
    if any(&[
        "permission denied",
        "eperm",
        "eacces",
        "アクセスが拒否されました",
        "dubious ownership",
    ]) {
        return Some("permission");
    }
    None
}

/// 確認の結果と、それまで続けて落ちた回数・今のモデルから、次と新しい回数を決める。
/// ふだんのモデルは [`MAX_FIX_ATTEMPTS`] 回、上のモデルは [`MAX_UPPER_ATTEMPTS`] 回で止めて聞く
pub fn next_after_check(passed: bool, fails_before: i64, upper: bool) -> (Next, i64) {
    if passed {
        return (Next::Done, 0);
    }
    let n = fails_before + 1;
    let limit = if upper {
        MAX_UPPER_ATTEMPTS
    } else {
        MAX_FIX_ATTEMPTS
    };
    (if n >= limit { Next::Stuck } else { Next::Fix }, n)
}

/// 作業のセッションに頼む（system は毎回入れる）
pub(super) async fn prompt(
    app: &AppState,
    task: &Task,
    agent: &str,
    text: &str,
) -> Result<(), String> {
    let repo = task
        .repo_id
        .as_deref()
        .and_then(|id| app.store.repo(id).ok().flatten())
        .ok_or("リポジトリが見つかりません")?;
    let (Some(dir), Some(branch), Some(session)) = (&task.worktree, &task.branch, &task.oc_session)
    else {
        return Err("この作業には worktree とセッションがありません".into());
    };
    // 計画は上のモデル（Claude の鍵があれば Sonnet 5.5）で書かせる（T3）
    let model = if agent == crate::opencode::PLAN_AGENT {
        let m = plan_model(app, task);
        if m != task.model {
            let _ = app.store.add_task_event(
                &task.id,
                "plan.model",
                &json!({ "model": m, "from": task.model }),
            );
        }
        m
    } else {
        task.model.clone()
    };
    let (provider, model_id) = model
        .split_once('/')
        .ok_or("モデルの形が正しくありません")?;
    let oc = app.opencode().ok_or("OpenCode を使えません")?;
    let client = oc.ensure().await?;
    oc.watch(dir).await?;
    let rules = read_common_rules(app.common_rules().as_deref());
    let system = system_text(&repo, Path::new(dir), branch, rules.as_deref());
    client
        .prompt_async(
            session,
            dir,
            text,
            agent,
            (provider, model_id),
            Some(&system),
        )
        .await
        .map_err(|e| e.to_string())
}

/// 新しい OpenCode のセッションで続きを頼む。前のやりとりは持ち越さず、worktree の今の様子（git）から書いた引き継ぎだけを渡す
/// （2026-12-01：上のモデルでやり直したとき、前の 13〜16 万トークンを毎回送り直して 1 回 0.19 ドルかかった）
pub(super) async fn prompt_fresh(
    app: &AppState,
    task: &Task,
    agent: &str,
    text: &str,
    check_tail: Option<&str>,
) -> Result<(), String> {
    let repo = task
        .repo_id
        .as_deref()
        .and_then(|id| app.store.repo(id).ok().flatten())
        .ok_or("リポジトリが見つかりません")?;
    let (Some(dir), Some(branch), Some(base)) = (&task.worktree, &task.branch, &task.base_commit)
    else {
        return Err("この作業には worktree がありません".into());
    };
    let (provider, model_id) = task
        .model
        .split_once('/')
        .ok_or("モデルの形が正しくありません")?;
    let progress = super::worktree_of(app, &repo, Path::new(dir))
        .map(|wt| progress_text(&wt, base))
        .unwrap_or_default();
    // 新しいセッションに替える前に、今のやりとりを写しておく
    super::talk::snapshot(app, task).await;
    let oc = app.opencode().ok_or("OpenCode を使えません")?;
    let client = oc.ensure().await?;
    oc.watch(dir).await?;
    let session = client
        .create_session(
            dir,
            &task.title,
            agent,
            (provider, model_id),
            Some(crate::opencode::config::session_rules(
                &super::session_allow(&repo),
            )),
        )
        .await
        .map_err(|e| e.to_string())?;
    app.store
        .set_task_work(&task.id, dir, branch, base, Some(&session))
        .map_err(|e| e.to_string())?;
    let rules = read_common_rules(app.common_rules().as_deref());
    let system = system_text(&repo, Path::new(dir), branch, rules.as_deref());
    let body = handoff_text(&task.goal, &progress, check_tail, text);
    client
        .prompt_async(
            &session,
            dir,
            &body,
            agent,
            (provider, model_id),
            Some(&system),
        )
        .await
        .map_err(|e| e.to_string())
}

/// worktree の今の様子：元からの commit と、まだ commit していない変更
fn progress_text(wt: &crate::git::Wt, base: &str) -> String {
    let range = format!("{base}..HEAD");
    let log = crate::git::run_wt(wt, &["log", "--oneline", &range]).unwrap_or_default();
    let stat = crate::git::run_wt(wt, &["diff", "--stat", base]).unwrap_or_default();
    let status = crate::git::run_wt(wt, &["status", "--short"]).unwrap_or_default();
    let cut = |s: &str| s.trim().chars().take(3000).collect::<String>();
    format!(
        "元からの commit:\n{}\n\n元からの変更（commit していないものも含む）:\n{}\n\ngit status:\n{}",
        cut(&log),
        cut(&stat),
        cut(&status)
    )
}

/// 新しいセッションへの引き継ぎの文
pub fn handoff_text(goal: &str, progress: &str, check_tail: Option<&str>, next: &str) -> String {
    let mut s = format!(
        "# 頼まれている作業\n\n{}\n\n# ここまでの様子（前のセッションの続きです。worktree にそのまま残っています）\n\n{}\n",
        goal.trim(),
        progress.trim()
    );
    if let Some(t) = check_tail.map(str::trim).filter(|t| !t.is_empty()) {
        s.push_str(&format!(
            "\n# 最後の確認のコマンドの出力（終わりの部分）\n\n```\n{t}\n```\n"
        ));
    }
    s.push_str(&format!("\n# 次にしてほしいこと\n\n{}", next.trim()));
    s
}

/// 失敗にする（理由を記録に残す）
pub(super) fn failed(app: &AppState, id: &str, message: &str) {
    tracing::warn!("作業 {id} が失敗しました: {message}");
    let _ = app.store.set_task_status(id, "failed", &[], Some(message));
    let _ = app
        .store
        .add_task_event(id, "failed", &json!({ "message": message }));
}

/// 計画中のモデルが終わった：計画を取り出して「計画の承認待ち」にする
pub(super) async fn collect_plan(app: Shared, id: String) {
    let Ok(Some(t)) = app.store.task(&id) else {
        return;
    };
    let (Some(dir), Some(session)) = (&t.worktree, &t.oc_session) else {
        return;
    };
    let Some(oc) = app.opencode() else {
        return failed(&app, &id, "OpenCode を使えません");
    };
    let messages = match oc.ensure().await {
        Ok(c) => c.messages(session, dir).await.map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let plan = match messages {
        Ok(m) => last_assistant_text(&m),
        Err(e) => return failed(&app, &id, &format!("計画を読めません: {e}")),
    };
    if plan.is_empty() {
        return failed(&app, &id, "モデルが計画を書きませんでした");
    }
    if let Err(e) = app.store.set_task_plan(&id, &plan) {
        return failed(&app, &id, &e.to_string());
    }
    if app
        .store
        .set_task_status(&id, "plan", &["planning"], None)
        .unwrap_or(false)
    {
        let _ =
            app.store
                .add_task_event(&id, "plan.ready", &json!({ "chars": plan.chars().count() }));
        tracing::info!("作業 {id} の計画ができました（承認待ち）");
    }
}

/// 計画に答える：approve なら実行へ、そうでなければ note で作り直させる
pub async fn answer_plan(
    app: &Shared,
    id: &str,
    approve: bool,
    note: Option<&str>,
) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.status != "plan" {
        return Err(WorkError::Refused(
            "この作業は計画の承認待ちではありません".into(),
        ));
    }
    let _ = app.store.read_task_approval_notices(id, crate::now_ms());
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.chars().count() > 5000) {
        return Err(WorkError::Refused(
            "一言は 5,000 文字までにしてください".into(),
        ));
    }
    // 複数のリポジトリにまたがる作業の計画を承認した：リポジトリごとの作業を作って順に結ぶ（2026-12-06。multi.rs）
    if approve && super::multi::is_parent(app, id) {
        let _ = app
            .store
            .add_task_event(id, "plan.approved", &json!({ "note": note }));
        super::multi::approve_parent(app, &t).await?;
        return Ok(app.store.task(id).map_err(fail)?.unwrap_or(t));
    }
    if approve {
        wait_env(app, id).await?;
    }
    let (to, agent, text) = if approve {
        ("running", AGENT, approved_request(note))
    } else {
        let Some(n) = note else {
            return Err(WorkError::Refused("直してほしい点を書いてください".into()));
        };
        ("planning", PLAN_AGENT, revise_request(n))
    };
    if !app
        .store
        .set_task_status(id, to, &["plan"], None)
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "この作業は計画の承認待ちではありません".into(),
        ));
    }
    let _ = app.store.add_task_event(
        id,
        if approve {
            "plan.approved"
        } else {
            "plan.revise"
        },
        &json!({ "note": note }),
    );
    // 手を動かすのは普段の安いモデル。2026-12-04 から作業のモデルは選べず計画もふだんのモデルなので、ここを通るのは
    // 前の版で上のモデルに計画を書かせ、承認を待っていた作業だけ（上のモデルは 1 回が数倍高い）
    // 戻すのは外の高いモデル（前の版で選んだ上のモデル・Kimi）のときだけ。ローカルのモデル（外へ出さないリポジトリ）を外のふだんのモデルに替えない
    // （2026-12-04 の本物の Ollama での確かめで、承認のあと DeepSeek に替わり、作業の中身が外へ送られていた）
    let open = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .is_some_and(|r| r.destination == "open");
    let t = if approve
        && open
        && t.model != crate::opencode::config::DEFAULT_MODEL
        && !t.model.starts_with("local/")
    {
        let cheap = crate::opencode::config::DEFAULT_MODEL;
        app.store.set_task_model(id, cheap).map_err(fail)?;
        let _ =
            app.store
                .add_task_event(id, "model.switch", &json!({ "from": t.model, "to": cheap }));
        app.store.task(id).map_err(fail)?.unwrap_or(t)
    } else {
        t
    };
    if let Err(e) = prompt(app, &t, agent, &text).await {
        failed(app, id, &e);
        return Err(WorkError::Failed(e));
    }
    Ok(app.store.task(id).map_err(fail)?.unwrap_or(t))
}

/// 計画と同時に進めている依存の取得と作業の前の確かめが終わるのを待つ（実行の前）。通らずに失敗になっていれば断る。
/// 計画を始めてから 15 分より前の作業だけ待つ（前の版で始めた作業には確かめの記録がない）
async fn wait_env(app: &AppState, id: &str) -> Result<(), WorkError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    loop {
        let events = app.store.task_events(id).map_err(fail)?;
        if events.iter().any(|(_, k, _)| k == "preflight") {
            return Ok(());
        }
        let recent = events
            .iter()
            .rev()
            .find(|(_, k, _)| k == "started")
            .is_some_and(|(at, _, _)| crate::now_ms() - at < 15 * 60_000);
        if !recent {
            return Ok(());
        }
        let t = app
            .store
            .task(id)
            .map_err(fail)?
            .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
        if t.status == "failed" {
            return Err(WorkError::Refused(format!(
                "作業の場所の確かめが通らなかったので、進められません。{}",
                t.result
            )));
        }
        if std::time::Instant::now() > deadline {
            return Err(WorkError::Refused("依存の取得と作業の前の確かめが 10 分で終わりません。少し待ってからもう一度承認してください".into()));
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// 実行が終わった：確認のコマンドを回し、次を決める
pub(super) async fn check_and_next(app: Shared, id: String) {
    let Ok(Some(t)) = app.store.task(&id) else {
        return;
    };
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten());
    let command = repo
        .map(|r| r.check_command.trim().to_string())
        .unwrap_or_default();
    let Some(dir) = t.worktree.clone() else {
        return failed(&app, &id, "worktree がありません");
    };
    let Some(oc) = app.opencode() else {
        return failed(&app, &id, "OpenCode を使えません");
    };
    let skip = can_skip_check(&app, &t, Path::new(&dir));
    let out = if skip {
        tracing::info!(
            "作業 {id} は文書だけの変更で、元のコードの確認は通っているので、確認のコマンドを省きます"
        );
        CheckOutcome {
            passed: true,
            code: Some(0),
            timed_out: false,
            tail: String::new(),
            secs: 0,
        }
    } else {
        tracing::info!("作業 {id} の確認のコマンドを回します");
        match oc.run_check(Path::new(&dir), &command).await {
            Ok(o) => o,
            Err(e) => return failed(&app, &id, &e),
        }
    };
    let mut ev = json!({ "command": command, "passed": out.passed, "code": out.code, "timedOut": out.timed_out, "secs": out.secs, "tail": crate::opencode::check::tail(&out.tail, 2000) });
    if skip {
        ev["skipped"] = json!(true);
    }
    let _ = app.store.add_task_event(&id, "check", &ev);
    // 確認のコマンドが通ったときだけ、変更に関係する画面を撮って検査する（画像はモデルに渡さない）
    let mut shot = super::shots::Run::default();
    if out.passed {
        tracing::info!("作業 {id} の画面を確かめます");
        shot = super::shots::run(&app, &t, Path::new(&dir)).await;
        if !shot.screens.is_empty() || !shot.issues.is_empty() || shot.error.is_some() {
            let sev = json!({
                "passed": shot.passed(),
                "screens": &shot.screens,
                "issues": &shot.issues,
                "secs": shot.secs,
                "tail": crate::opencode::check::tail(&shot.tail, 2000),
            });
            let _ = app.store.add_task_event(&id, "shots", &sev);
        }
    }
    let passed = out.passed && shot.passed();
    let (next, fails) = next_after_check(passed, t.check_fails, is_upper(&t.model));
    let _ = app.store.set_check_fails(&id, fails);
    // 画面を撮る道具そのものが動かないときは、モデルに直させずに止めて聞く（道具・ネット・権限）
    if out.passed && shot.error.is_some() && shot.issues.is_empty() {
        let e = shot.error.clone().unwrap_or_default();
        let kind = environment_problem(&e).unwrap_or("shots");
        tracing::warn!("作業 {id} の画面の確かめができません（{kind}）: {e}");
        let _ = app
            .store
            .add_task_event(&id, "shots.env", &json!({ "kind": kind, "message": e }));
        super::limits::to_stuck(&app, &id, super::limits::Why::Check, &["checking"]);
        return;
    }
    match next {
        Next::Done => {
            if !shot.screens.is_empty() {
                let images: Vec<(&str, &str, &str, &[u8])> = shot
                    .shots
                    .iter()
                    .map(|s| {
                        (
                            s.name.as_str(),
                            s.screen.as_str(),
                            s.surface.as_str(),
                            s.png.as_slice(),
                        )
                    })
                    .collect();
                if let Err(e) = app.store.replace_task_shots(&id, &images) {
                    return failed(&app, &id, &format!("画面を記録できません: {e}"));
                }
            }
            tracing::info!("作業 {id} の確認が通りました。終わりの手順に進みます");
            Box::pin(super::steps::after_check(app.clone(), id.clone())).await;
        }
        Next::Stuck => {
            // 続けて上限まで落ちた：勝手にモデルを上げず、止めて聞く。
            // ふだんのモデルなら、持ち主が承認したときだけ「やり直す」（上のモデル）で続ける（3+2）
            super::limits::to_stuck(&app, &id, super::limits::Why::Check, &["checking"]);
        }
        Next::Fix if let Some(kind) = environment_problem(&out.tail) => {
            tracing::warn!(
                "作業 {id} の確認が作業の場所のせいで落ちました（{kind}）。直させずに止めて聞きます"
            );
            let _ = app
                .store
                .add_task_event(&id, "check.env", &json!({ "kind": kind }));
            super::limits::to_stuck(&app, &id, super::limits::Why::Check, &["checking"]);
        }
        Next::Fix => {
            if app
                .store
                .set_task_status(&id, "running", &["checking"], None)
                .unwrap_or(false)
            {
                let _ = app
                    .store
                    .add_task_event(&id, "fix", &json!({ "attempt": fails }));
                let text = if shot.issues.is_empty() {
                    fix_request(&command, &out)
                } else {
                    shots_fix_request(&shot.issues)
                };
                if let Err(e) = prompt(&app, &t, AGENT, &text).await {
                    failed(&app, &id, &e);
                }
            }
        }
    }
}

/// 文書だけ（.md・.txt など）の変更なら確認のコマンドを省けるか：作業の前の確かめが通っていて（元のコードは通る）、
/// 確認が文書を見ない（Rust の doc テスト・prettier・markdownlint などがない）とき。1 回 20〜30 秒かかる確認を省く
fn can_skip_check(app: &AppState, t: &Task, dir: &Path) -> bool {
    let base_ok = app
        .store
        .task_events(&t.id)
        .unwrap_or_default()
        .iter()
        .any(|(_, k, b)| k == "preflight" && b["passed"] == true);
    if !base_ok {
        return false;
    }
    let Some(repo) = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
    else {
        return false;
    };
    let Some(base) = t.base_commit.as_deref() else {
        return false;
    };
    let Ok(wt) = super::worktree_of(app, &repo, dir) else {
        return false;
    };
    let Ok(files) = crate::git::changed_files(&wt, base) else {
        return false;
    };
    let paths: Vec<String> = files.into_iter().map(|c| c.path).collect();
    docs_only(&paths) && !checks_docs(dir, &repo.check_command)
}

/// 変えたファイルが全部文書か
pub fn docs_only(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            [".md", ".markdown", ".txt", ".rst"]
                .iter()
                .any(|e| p.to_lowercase().ends_with(e))
        })
}

/// 確認が文書を見ているかもしれないか（見ていそうなら省かない）
pub fn checks_docs(dir: &Path, check_command: &str) -> bool {
    const TOOLS: [&str; 7] = [
        "prettier",
        "markdownlint",
        "remark",
        "textlint",
        "cspell",
        "vale",
        "doctest",
    ];
    if dir.join("Cargo.toml").is_file() || TOOLS.iter().any(|w| check_command.contains(w)) {
        return true;
    }
    // ルートと 1〜2 段下の package.json・設定ファイル
    let mut texts = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    for sub in ["apps", "packages", "services", "libs"] {
        for e in std::fs::read_dir(dir.join(sub))
            .into_iter()
            .flatten()
            .flatten()
        {
            dirs.push(e.path());
        }
    }
    for d in &dirs {
        if let Ok(t) = std::fs::read_to_string(d.join("package.json")) {
            texts.push(t);
        }
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains("prettier")
                || n.contains("markdownlint")
                || n.contains("textlint")
                || n.contains("cspell")
                || n.starts_with(".remarkrc")
            {
                return true;
            }
        }
    }
    texts.iter().any(|t| TOOLS.iter().any(|w| t.contains(w)))
}

/// 止めて聞いた作業を、上のモデル（か同じモデル）でやり直す
pub async fn retry(app: &Shared, id: &str, model: Option<&str>) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.status != "stuck" || super::limits::last_why(app, id).is_some_and(|w| w != "check") {
        return Err(WorkError::Refused("やり直せるのは、確認に落ちて止めて聞いている作業だけです（上限で止めたものは「続ける」）".into()));
    }
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .ok_or_else(|| WorkError::NotFound("リポジトリが見つかりません".into()))?;
    let wanted = model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(&t.model);
    // やり直せるのは、同じモデルか、Altair が勧めた上のモデル（3+2）だけ。ほかのモデルは選べない（2026-12-04）
    let events = app.store.task_events(id).unwrap_or_default();
    if wanted != t.model
        && !(wanted == upper_model(app)
            && super::limits::upgradable(app, &t)
            && super::limits::escalation_pending(&events))
    {
        return Err(WorkError::Refused(
            "やり直せるのは、同じモデルか、勧めた上のモデルだけです".into(),
        ));
    }
    let model = check_model(app, &repo, wanted)?;
    if !app
        .store
        .set_task_status(id, "running", &["stuck"], None)
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "やり直せるのは、止めて聞いている作業だけです".into(),
        ));
    }
    // 格上げを聞いていたなら、その答えを残す（G-7）
    if super::limits::escalation_pending(&app.store.task_events(id).unwrap_or_default()) {
        let (kind, body) = if is_upper(&model) {
            (
                crate::ai::events::ESCALATION_APPROVED,
                json!({ "from": t.model, "to": model }),
            )
        } else {
            (
                crate::ai::events::ESCALATION_REJECTED,
                json!({ "from": t.model, "choice": "同じモデルでやり直す" }),
            )
        };
        crate::ai::events::record(app, id, kind, body, crate::now_ms());
    }
    app.store.set_task_model(id, &model).map_err(fail)?;
    app.store.set_check_fails(id, 0).map_err(fail)?;
    let _ = app
        .store
        .add_task_event(id, "retry", &json!({ "model": model }));
    let t = app.store.task(id).map_err(fail)?.unwrap_or(t);
    let tail = app
        .store
        .task_events(id)
        .unwrap_or_default()
        .iter()
        .rev()
        .find(|(_, k, _)| k == "check")
        .and_then(|(_, _, b)| b["tail"].as_str().map(str::to_string));
    if let Err(e) = prompt_fresh(
        app,
        &t,
        AGENT,
        &retry_request(&repo.check_command),
        tail.as_deref(),
    )
    .await
    {
        failed(app, id, &e);
        return Err(WorkError::Failed(e));
    }
    Ok(t)
}
