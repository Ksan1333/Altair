//! 上限と中断・再開（仕様書 7 章。M2-2）。
//!
//! - お金：中継が作業の上限・月の上限で呼び出しを断る（402）。OpenCode はそこで止まるので、「失敗」ではなく「止めて聞く」にする
//! - 時間：作業ごとの上限（既定 2 時間）。見張りが 30 秒ごとに見て、超えたらセッションを止めて「止めて聞く」にする。
//!   数えるのは、モデルが動き出した時刻（頼んだ・計画を承認した・やり直した・再開した）から。持ち主の答えを待つ間は数えない
//! - 止める：「中断」（interrupted）にし、worktree とセッションは残す。「再開」で、中断したときの段階から続ける
//! - Altair が止まった：起動したとき、動いていた作業を「中断」にする（OpenCode も一緒に止まっているため）
//! - 作業が動いている間は PC をスリープさせない（`power::KeepAwake`）

use super::flow::{check_and_next, prompt};
use super::{WorkError, fail};
use crate::db::Task;
use crate::opencode::{AGENT, PLAN_AGENT};
use crate::server::{AppState, Shared};
use serde_json::json;
use std::sync::Weak;
use std::time::Duration;

/// モデルか Altair が動いている状態（時間を数え、スリープさせない）
pub const ACTIVE: &[&str] = &["planning", "running", "approval", "checking", "merging"];
/// 時間の上限を数える状態（モデルが動いている段階。確認・取り込みは Altair の仕事なので数えない）
const TIMED: &[&str] = &["planning", "running", "approval"];
/// 見張りの間隔
const TICK: Duration = Duration::from_secs(30);

/// 止めて聞くわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 確認のコマンドに続けて落ちた（ふだんのモデル 3 回・上のモデル 2 回。3+2）
    Check,
    /// 1 つの作業の金額の上限
    Money,
    /// 月の上限
    Month,
    /// 時間の上限
    Time,
    /// 取り込み：rebase で衝突した
    Conflict,
    /// 取り込み：ワークフローが変わっている
    Workflow,
    /// 取り込み：push できない
    Push,
    /// コマンドの承認が多すぎる（環境を探し回っているなど。2026-12-01 に 1 行の作業で 38 回聞いた）
    Approvals,
    /// フォルダーの写しで作業したが、写してから元のフォルダーが変わっていた（書き戻さない。2026-12-06）
    FolderChanged,
}

/// 動かし始めて（再開して）から、これより多くコマンドの承認を聞いたら止めて聞く
pub const MAX_APPROVALS: usize = 5;

/// 最後に動かし始めて（始めた・再開した・やり直した・計画を承認した）から、承認を聞いた回数
pub fn approvals_since_go(events: &[(i64, String, serde_json::Value)]) -> usize {
    let from = events
        .iter()
        .rposition(|(_, k, _)| {
            matches!(
                k.as_str(),
                "started" | "resumed" | "retry" | "plan.approved"
            )
        })
        .map_or(0, |i| i + 1);
    events[from..]
        .iter()
        .filter(|(_, k, _)| k == "approval.asked")
        .count()
}

/// 承認が多すぎたら、もう聞かない（2026-12-05 持ち主の希望：「多すぎるから」）。待っている承認は自動で許す
pub(crate) fn stop_if_too_many_approvals(app: &Shared, id: &str) {
    let events = app.store.task_events(id).unwrap_or_default();
    if approvals_since_go(&events) <= MAX_APPROVALS {
        return;
    }
    // 承認が多すぎるので、もう聞かない（2026-12-05 持ち主の希望）。待っている承認は自動で許す
    let (app, id) = (app.clone(), id.to_string());
    tokio::spawn(async move {
        if let Ok(list) = app.store.pending_approvals() {
            let Some(oc) = app.opencode() else {
                return;
            };
            for a in list
                .iter()
                .filter(|a| a.task_id.as_deref() == Some(id.as_str()))
            {
                let _ = oc
                    .reply(a, crate::opencode::Reply::Once, None, "altair")
                    .await;
            }
        }
    });
}

/// 確認に落ちて止めたときの文（3+2）。ふだんのモデルなら承認制で上のモデルを、上のモデルなら停止を伝える。
/// 持ち主が決められるように、モデル名・料金・残りの上限を出す（2026-12-03）
fn check_message(
    t: &Task,
    yen_limit: i64,
    s: &crate::settings::Settings,
    upgradable: bool,
    upper: &str,
) -> String {
    use super::flow::{MAX_FIX_ATTEMPTS, MAX_UPPER_ATTEMPTS};
    if super::flow::is_upper(&t.model) {
        return format!(
            "確認のコマンドが上のモデル（{}）でも {MAX_UPPER_ATTEMPTS} 回落ちました。やめる（捨てる）か、同じモデルでもう一度やり直すかを選んでください",
            t.model
        );
    }
    // 送り先が外へ出さない設定（ローカルのモデルで作業している）なら、外の上のモデルは勧めない
    if !upgradable {
        return format!(
            "確認のコマンドが {MAX_FIX_ATTEMPTS} 回続けて落ちました。このリポジトリは外へ出さない設定なので、上のモデルへは切り替えません。同じモデルでもう一度やり直すか、やめる（捨てる）かを選んでください"
        );
    }
    let note = crate::pricing::price_table(&s.prices)
        .get(upper)
        .copied()
        .map_or_else(String::new, |p| {
            format!(
                "。料金は 100 万トークンあたり入力 {:.0} 円・出力 {:.0} 円",
                p.miss * s.yen_per_usd,
                p.output * s.yen_per_usd
            )
        });
    let left = (yen_limit as f64 - t.spent_usd * s.yen_per_usd).max(0.0);
    format!(
        "確認のコマンドが {MAX_FIX_ATTEMPTS} 回続けて落ちました。上のモデル（{upper}）で最大 {MAX_UPPER_ATTEMPTS} 回やり直すか、やめる（捨てる）かを選んでください{note}。残りの上限は約 {left:.0} 円です"
    )
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Check => "check",
            Why::Money => "money",
            Why::Month => "month",
            Why::Time => "time",
            Why::Conflict => "conflict",
            Why::Workflow => "workflow",
            Why::Push => "push",
            Why::Approvals => "approvals",
            Why::FolderChanged => "folder_changed",
        }
    }

    fn message(
        self,
        t: &Task,
        yen_limit: i64,
        min_limit: i64,
        s: &crate::settings::Settings,
        upgradable: bool,
        upper: &str,
    ) -> String {
        match self {
            Why::Check => check_message(t, yen_limit, s, upgradable, upper),
            Why::Money => format!(
                "1 つの作業の上限（{yen_limit} 円）に達したので止めました。上限を上げて続けるか、やめるかを選んでください"
            ),
            Why::Month => "月の上限に達したので止めました。設定の予算を上げると続けられます".into(),
            Why::Time => format!(
                "時間の上限（{min_limit} 分）に達したので止めました。上限を延ばして続けるか、やめるかを選んでください"
            ),
            Why::Conflict | Why::Workflow | Why::Push => "取り込めませんでした".into(),
            Why::Approvals => format!(
                "コマンドの承認を {MAX_APPROVALS} 回より多く聞いたので止めました（作業の場所がおかしいなどで、エージェントが探し回っているかもしれません）。出来事を見て、続けるか、やめるかを選んでください"
            ),
            Why::FolderChanged => "写しを作ってから元のフォルダーが変わっていたので、書き戻さずに止めました。元のフォルダーを確かめ、もう一度「反映する」で書き戻すか（変わった所を上書きします）、やめるかを選んでください".into(),
        }
    }
}

/// いちばん新しい確認（`check`・画面の `shots`）が作業の場所（道具・ネット・権限）のせいで落ちたか。
/// そうなら上のモデルへ替えても直らないので、格上げを勧めない
pub fn environment_failed(events: &[(i64, String, serde_json::Value)]) -> bool {
    let last = events
        .iter()
        .rev()
        .find(|(_, k, _)| k == "check" || k == "shots")
        .map(|(at, _, _)| *at);
    last.is_some_and(|c| {
        events
            .iter()
            .any(|(at, k, _)| (k == "check.env" || k == "shots.env") && *at >= c)
    })
}

/// 作業の金額の上限（円）と時間の上限（分）。作業に書いていなければ設定の既定
pub fn limits(app: &AppState, t: &Task) -> (i64, i64) {
    let b = app.settings().budget;
    (
        t.limit_yen.unwrap_or(i64::from(b.task_yen)),
        t.limit_min.unwrap_or(i64::from(b.task_min)),
    )
}

/// 作業で使った金額（円）
pub fn spent_yen(app: &AppState, t: &Task) -> f64 {
    t.spent_usd * app.settings().yen_per_usd
}

/// モデルが動き出した時刻（時間の上限はここから数える）
pub fn run_started(events: &[(i64, String, serde_json::Value)], fallback: i64) -> i64 {
    events
        .iter()
        .filter(|(_, k, _)| {
            matches!(
                k.as_str(),
                "started"
                    | "scheduled.start"
                    | "plan.approved"
                    | "plan.revise"
                    | "retry"
                    | "resumed"
                    // 衝突を直させるとき（それまでの作業と確認の時間で、すぐ時間の上限にしない。2026-12-04 の見直し）
                    | "merge.autofix"
            )
        })
        .map(|(at, _, _)| *at)
        .max()
        .unwrap_or(fallback)
}

/// お金の上限に達して止まったか（OpenCode が止まったときに見る）
pub fn money_why(app: &AppState, t: &Task, now_ms: i64) -> Option<Why> {
    let (yen_limit, _) = limits(app, t);
    if spent_yen(app, t) >= yen_limit as f64 {
        return Some(Why::Money);
    }
    let s = app.settings();
    let (y, m) = crate::clock::month_jst(now_ms);
    let (from, to) = crate::clock::month_range_jst(y, m);
    let month = app.store.api_usd_between(from, to).ok()? * s.yen_per_usd;
    (month >= f64::from(s.budget.monthly_yen)).then_some(Why::Month)
}

/// 格上げの先が Claude のとき、財布の残りとペースを添える（T4。承認がそのまま「Claude を使う前に聞く」になる）
fn wallet_note(app: &AppState) -> String {
    if super::flow::upper_model(app) != super::flow::CLAUDE_UPPER {
        return String::new();
    }
    let Ok(st) = crate::wallet::status(app, crate::now_ms()) else {
        return String::new();
    };
    let mut note = format!(
        "。Claude 財布の残りは約 {:.0} 円（格上げの 1 回の上限は {:.0} 円）",
        st.balance_yen,
        crate::wallet::UPGRADE_CALL_YEN
    );
    if st.pace > crate::wallet::PACE_LIMIT {
        note.push_str(&format!(
            "。今月の使うペースが速めです（{:.1} 倍）",
            st.pace
        ));
    }
    note
}

/// 止めて聞く（理由を記録に残す）。from の状態のときだけ変える。変えたら true
pub fn to_stuck(app: &AppState, id: &str, why: Why, from: &[&str]) -> bool {
    let Ok(Some(t)) = app.store.task(id) else {
        return false;
    };
    let (y, m) = limits(app, &t);
    let upgradable = upgradable(app, &t);
    let moved = app
        .store
        .set_task_status(
            id,
            "stuck",
            from,
            Some(&format!(
                "{}{}",
                why.message(
                    &t,
                    y,
                    m,
                    &app.settings(),
                    upgradable,
                    super::flow::upper_model(app)
                ),
                if why == Why::Check && upgradable {
                    wallet_note(app)
                } else {
                    String::new()
                }
            )),
        )
        .unwrap_or(false);
    if moved {
        let _ = app
            .store
            .add_task_event(id, "stuck", &json!({ "why": why.as_str() }));
        // 上のモデルへの格上げを持ち主に聞いた（3+2。G-7）。料金も残す。
        // 作業の場所のせいで落ちた（check.env・shots.env）ときは、モデルを替えても直らないので勧めない（画面もボタンを出さない）
        let env = environment_failed(&app.store.task_events(id).unwrap_or_default());
        if why == Why::Check && upgradable && !env {
            let s = app.settings();
            let price = crate::pricing::price_table(&s.prices)
                .get(super::flow::upper_model(app))
                .map_or_else(
                    || "料金表にありません".to_string(),
                    |p| {
                        format!(
                            "100 万トークンあたり入力 {:.0} 円・出力 {:.0} 円",
                            p.miss * s.yen_per_usd,
                            p.output * s.yen_per_usd
                        )
                    },
                );
            crate::ai::events::record(
                app,
                id,
                crate::ai::events::ESCALATION_REQUESTED,
                json!({ "from": t.model, "to": super::flow::upper_model(app), "price": price, "attempts": super::flow::MAX_UPPER_ATTEMPTS }),
                crate::now_ms(),
            );
        }
        tracing::info!("作業 {id} を止めて聞きます（{}）", why.as_str());
    }
    moved
}

/// 確認に落ちたとき、上のモデルへの格上げを勧めてよいか：今が上のモデルでなく、送り先が「制限なし」のとき
/// （外へ出さない設定のリポジトリは、外の上のモデルを使えない）
pub fn upgradable(app: &AppState, t: &Task) -> bool {
    !super::flow::is_upper(&t.model)
        && t.repo_id
            .as_deref()
            .and_then(|r| app.store.repo(r).ok().flatten())
            .is_some_and(|r| r.destination == "open")
}

/// 格上げを聞いたまま、まだ答えていないか（最後のモデルの格上げの出来事が「聞いた」）
pub fn escalation_pending(events: &[(i64, String, serde_json::Value)]) -> bool {
    use crate::ai::events::{ESCALATION_APPROVED, ESCALATION_REJECTED, ESCALATION_REQUESTED};
    events
        .iter()
        .rev()
        .find(|(_, k, _)| {
            matches!(
                k.as_str(),
                ESCALATION_REQUESTED | ESCALATION_APPROVED | ESCALATION_REJECTED
            )
        })
        .is_some_and(|(_, k, _)| k == ESCALATION_REQUESTED)
}

/// 最後に止めて聞いたわけ
pub fn last_why(app: &AppState, id: &str) -> Option<String> {
    let events = app.store.task_events(id).ok()?;
    events
        .iter()
        .rev()
        .find(|(_, k, _)| k == "stuck")
        .and_then(|(_, _, b)| b["why"].as_str().map(str::to_string))
}

/// OpenCode のセッションを止める（できなくても続ける）
async fn abort(app: &AppState, t: &Task) {
    if let (Some(oc), Some(session), Some(dir)) = (app.opencode(), &t.oc_session, &t.worktree)
        && let Ok(client) = oc.ensure().await
        && let Err(e) = client.abort(session, dir).await
    {
        tracing::warn!("作業 {} のセッションを止められません: {e}", t.id);
    }
}

/// 持ち主が止めた：中断にする（worktree とセッションは残し、再開で続ける）
pub async fn interrupt(app: &Shared, id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "止められるのは Altair の作業だけです".into(),
        ));
    }
    // 順番待ちは、まだ何も始めていないので「やめる」にする
    if t.status == "queued" {
        if app
            .store
            .set_task_status(id, "canceled", &["queued"], Some("予約をやめました"))
            .map_err(fail)?
        {
            let _ = app
                .store
                .add_task_event(id, "stopped", &json!({ "queued": true }));
        }
        return app
            .store
            .task(id)
            .map_err(fail)?
            .ok_or_else(|| WorkError::NotFound("その作業はありません".into()));
    }
    if t.status == "merging" {
        return Err(WorkError::Refused(
            "取り込みの途中なので止められません。終わるまで待ってください".into(),
        ));
    }
    if !super::STOPPABLE.contains(&t.status.as_str()) {
        return Err(WorkError::Refused("動いていない作業です".into()));
    }
    if ACTIVE.contains(&t.status.as_str()) {
        abort(app, &t).await;
    }
    // 聞き返しを待っていたら、OpenCode の問いを断ってから止める（問いを待ったままにしない）
    if t.status == "stuck" {
        super::question::reject_pending(app, &t).await;
    }
    if app
        .store
        .set_task_status(
            id,
            "interrupted",
            super::STOPPABLE,
            Some("止めました（再開で続けられます）"),
        )
        .map_err(fail)?
    {
        let _ = app.store.add_task_event(
            id,
            "interrupted",
            &json!({ "from": t.status, "by": "owner" }),
        );
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

/// Altair が起動したとき：前に動いていた作業を中断にする（OpenCode も一緒に止まっているため）。中断にした数を返す
pub fn interrupt_orphans(app: &AppState) -> usize {
    let Ok(tasks) = app.store.tasks(Some("altair"), None) else {
        return 0;
    };
    let mut n = 0;
    for t in tasks.iter().filter(|t| ACTIVE.contains(&t.status.as_str())) {
        if app
            .store
            .set_task_status(
                &t.id,
                "interrupted",
                ACTIVE,
                Some("Altair が止まったので中断しました（再開で続けられます）"),
            )
            .unwrap_or(false)
        {
            let _ = app.store.add_task_event(
                &t.id,
                "interrupted",
                &json!({ "from": t.status, "by": "restart" }),
            );
            n += 1;
        }
    }
    if n > 0 {
        tracing::info!("前に動いていた作業 {n} 件を中断にしました");
    }
    n
}

/// 中断した作業か、上限で止めて聞いている作業を続ける。上限を上げるときは新しい上限を渡す
pub async fn resume(
    app: &Shared,
    id: &str,
    limit_yen: Option<i64>,
    limit_min: Option<i64>,
) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    let why = last_why(app, id);
    let resumable = t.status == "interrupted"
        || (t.status == "stuck"
            && matches!(
                why.as_deref(),
                Some("money" | "month" | "time" | "approvals")
            ));
    if !resumable {
        return Err(WorkError::Refused(if t.status == "stuck" {
            "確認に落ちた作業は「やり直す」、取り込みで止めた作業は「もう一度取り込む」で続けてください".into()
        } else {
            "再開できるのは、中断した作業と上限で止めた作業だけです".into()
        }));
    }
    if t.worktree.is_none() || t.oc_session.is_none() {
        return Err(WorkError::Refused(
            "この作業には worktree とセッションがないので、続けられません".into(),
        ));
    }
    if let Some(y) = limit_yen
        && !(1..=100_000).contains(&y)
    {
        return Err(WorkError::Refused(
            "上限は 1〜100,000 円で入れてください".into(),
        ));
    }
    if let Some(m) = limit_min
        && !(1..=24 * 60).contains(&m)
    {
        return Err(WorkError::Refused(
            "時間の上限は 1〜1,440 分で入れてください".into(),
        ));
    }
    app.store
        .set_task_limits(id, limit_yen.or(t.limit_yen), limit_min.or(t.limit_min))
        .map_err(fail)?;
    let t = app.store.task(id).map_err(fail)?.unwrap_or(t);
    // まだ上限に達しているなら、続けてもすぐ止まるので断る
    let (yen_limit, _) = limits(app, &t);
    if spent_yen(app, &t) >= yen_limit as f64 {
        return Err(WorkError::Refused(format!(
            "使った金額が上限（{yen_limit} 円）に達しています。上限を上げてから続けてください"
        )));
    }
    if money_why(app, &t, crate::now_ms()) == Some(Why::Month) {
        return Err(WorkError::Refused(
            "月の上限に達しています。設定の予算を上げてから続けてください".into(),
        ));
    }
    // 中断したときの段階から続ける（上限で止めたものは実行から）
    let from = app
        .store
        .task_events(id)
        .map_err(fail)?
        .iter()
        .rev()
        .find(|(_, k, _)| k == "interrupted")
        .and_then(|(_, _, b)| b["from"].as_str().map(str::to_string))
        .filter(|_| t.status == "interrupted")
        .unwrap_or_else(|| "running".into());
    // 取り込みの途中で止まり、worktree のフォルダーがもうない（後片付けの途中で止まった、など）。
    // push は済んでいるかもしれず、続けても確認のコマンドが動かない（2026-12-02 に「ディレクトリ名が無効です」で失敗した）
    if from == "merging"
        && t.worktree
            .as_deref()
            .is_some_and(|w| !std::path::Path::new(w).is_dir())
    {
        return Err(WorkError::Refused("作業の場所（worktree）がもうありません。取り込みの後片付けの途中で止まったので、push は済んでいるかもしれません。既定のブランチの履歴を確かめてください".into()));
    }
    // 衝突を直させている途中で止まったなら（最後の衝突の直しのあとに確認がない）、続きも衝突の直しを頼む
    // （決まった「git commit までして」で頼むと、印ごとコミットされうる。2026-12-04 の見直し）
    let events = app.store.task_events(id).map_err(fail)?;
    let resolving = events
        .iter()
        .rev()
        .find(|(_, k, _)| k == "merge.autofix" || k == "check")
        .filter(|(_, k, _)| k == "merge.autofix")
        .map(|(_, _, b)| {
            b["files"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        });
    let resolve_text = resolving.as_ref().map(|files| {
        let branch = t
            .repo_id
            .as_deref()
            .and_then(|r| app.store.repo(r).ok().flatten())
            .map_or_else(|| "main".to_string(), |r| r.default_branch);
        super::merge::resolve_request(&branch, files)
    });
    let (to, agent, text): (&str, Option<&str>, &str) = match from.as_str() {
        "planning" => (
            "planning",
            Some(PLAN_AGENT),
            "中断していたので、計画の続きを書いてください。まだファイルは変えません。",
        ),
        "plan" => ("plan", None, ""),
        "checking" => ("checking", None, ""),
        "merging" => ("merging", None, ""),
        "review" => ("review", None, ""),
        "stuck" => ("stuck", None, ""),
        _ => (
            "running",
            Some(AGENT),
            resolve_text.as_deref().unwrap_or(
                "中断していた作業を、続きから進めてください。worktree の今の状態を見て、終わったら確認のコマンドを流し、git commit までしてください。",
            ),
        ),
    };
    if !app
        .store
        .set_task_status(id, to, &["interrupted", "stuck"], Some(""))
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "再開できる状態ではなくなりました".into(),
        ));
    }
    let _ = app.store.add_task_event(
        id,
        "resumed",
        &json!({ "to": to, "limitYen": limit_yen, "limitMin": limit_min }),
    );
    // 実行の続きは新しいセッションで（前のやりとりを送り直さない）。計画の続きは短いので同じセッションで
    let sent = match agent {
        Some(a) if a == AGENT => super::flow::prompt_fresh(app, &t, a, text, None).await,
        Some(a) => prompt(app, &t, a, text).await,
        None => Ok(()),
    };
    if let Err(e) = sent {
        let _ = app.store.set_task_status(id, "interrupted", &[], Some(&e));
        return Err(WorkError::Failed(e));
    }
    if to == "checking" {
        tokio::spawn(check_and_next(app.clone(), id.to_string()));
    }
    if to == "merging" {
        // 取り込みの途中で止まったものは、確かめからやり直す（rebase・push は何度しても同じ結果になる）
        let _ = app
            .store
            .set_task_status(id, "checking", &["merging"], None);
        tokio::spawn(check_and_next(app.clone(), id.to_string()));
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

/// 見張りの 1 回：時間の上限を超えた作業を止めて聞く。動いている作業があるかを返す
pub async fn tick(app: &Shared, now_ms: i64) -> bool {
    let Ok(tasks) = app.store.tasks(Some("altair"), None) else {
        return false;
    };
    let mut busy = false;
    for t in tasks.iter().filter(|t| ACTIVE.contains(&t.status.as_str())) {
        busy = true;
        if !TIMED.contains(&t.status.as_str()) {
            continue;
        }
        let (_, min_limit) = limits(app, t);
        let events = app.store.task_events(&t.id).unwrap_or_default();
        let started = run_started(&events, t.created_ms);
        // 聞き返しの答えを待っていた長さは数えない（2026-12-06）
        let waited = super::question::waited_ms(&events, started, now_ms);
        if now_ms - started - waited >= min_limit * 60_000 {
            // 先に状態を変えてから止める（変えられなかった＝ほかが先に動かしたなら止めない）
            if to_stuck(app, &t.id, Why::Time, TIMED) {
                abort(app, t).await;
            }
        }
    }
    busy
}

/// 見張り：30 秒ごとに時間の上限を見て、作業がある間は PC をスリープさせない。Altair が終わったら止まる
pub async fn watch(app: Weak<AppState>, awake: crate::power::KeepAwake) {
    loop {
        let Some(st) = app.upgrade() else { break };
        let now = crate::now_ms();
        let busy = tick(&st, now).await;
        crate::notify::scan(&st, now).await;
        super::sched::tick(&st, now).await;
        crate::memory::tick(&st, now).await;
        crate::routine::tick(&st, now).await;
        // ローカルのモデル（Ollama）の一覧と能力を 6 時間に 1 回読み直す（動いていなければ何もしない）
        crate::ai::ollama::tick(&st, now).await;
        awake.set_busy(busy);
        drop(st);
        tokio::time::sleep(TICK).await;
    }
    awake.set_busy(false);
}

#[cfg(test)]
mod approval_tests {
    use super::*;

    #[test]
    fn 動かし始めてからの承認だけを数える() {
        let e = |k: &str| (0_i64, k.to_string(), serde_json::Value::Null);
        let ev = vec![
            e("started"),
            e("approval.asked"),
            e("approval.asked"),
            e("resumed"),
            e("approval.asked"),
        ];
        assert_eq!(approvals_since_go(&ev), 1);
        assert_eq!(approvals_since_go(&ev[..3]), 2);
        assert_eq!(approvals_since_go(&[]), 0);
    }

    #[test]
    fn 確認や画面が作業の場所のせいで落ちたら格上げしない() {
        let e = |at: i64, k: &str| (at, k.to_string(), serde_json::Value::Null);
        // 普通に確認が落ちただけなら、格上げを勧めてよい
        assert!(!environment_failed(&[e(1, "check")]));
        // そのあとの確認が作業の場所のせいなら勧めない
        assert!(environment_failed(&[e(1, "check"), e(2, "check.env")]));
        // 画面の確かめの道具が動かないときも勧めない（check.env と同じ扱い）
        assert!(environment_failed(&[
            e(1, "check"),
            e(2, "shots"),
            e(3, "shots.env")
        ]));
        // 前の作業の環境の失敗は、新しい確認には効かない
        assert!(!environment_failed(&[
            e(1, "check.env"),
            e(2, "check"),
            e(3, "shots")
        ]));
    }
}
