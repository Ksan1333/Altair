//! 短い編集の依頼（仕様書 6 章「コード編集の依頼」。M1）。リポジトリから作業用の worktree を作り、OpenCode のセッションで頼む。
//! 確認・取り込み（push）は M2。ここでは、モデルが終わったら作業を「終わり」にし、変えたファイルと使った金額を見せる。
//!
//! 流れ：送り先とモデルを確かめる → 作業を足す → worktree（`<作業の場所>\<リポジトリ>-<8 文字>`、ブランチ `altair/<8 文字>`）
//! → OpenCode を起こして出来事を読み始める → セッション（その作業だけの規則）→ 頼む（system に Altair の決まりと AGENTS.md）

use crate::db::{Repo, Task};
use crate::opencode::{AGENT, Event, PLAN_AGENT, config};
use crate::server::{AppState, Shared};
use serde_json::json;
use std::path::{Path, PathBuf};

mod ahead;
mod batch;
pub mod claude;
pub mod deps;
mod flow;
pub use batch::{Part, split, start_batch};
pub use flow::{INTERPRET_HEAD, UPPER_MODEL, interpretation_of};
pub mod assist;
pub mod folder;
pub(crate) mod limits;
mod merge;
pub mod model;
pub mod multi;
pub mod question;
mod sched;
pub mod shots;
pub mod steps;
mod talk;
pub use claude::{Helper, hand_to, hand_to_claude};
pub use flow::{Next, answer_plan, last_assistant_text, next_after_check, plan_request, retry};
pub use limits::{
    ACTIVE, Why, interrupt, interrupt_orphans, last_why, limits, resume, run_started, spent_yen,
    tick, watch,
};
pub use merge::{
    Blocked, Prepared, approve as approve_merge, is_workflow, prepare as prepare_merge,
    push as push_merge,
};
pub use sched::{Start, next_offpeak, start_now, start_time, tick as sched_tick};
pub use talk::{OWNER_MARK, say, transcript};

/// AGENTS.md を system に入れる上限
const AGENTS_MD_MAX: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct EditRequest {
    pub repo_id: String,
    pub title: String,
    pub goal: String,
    /// None なら設定の 1 つの作業の上限
    pub limit_yen: Option<i64>,
    /// 時間の上限（分）。None なら設定の既定
    pub limit_min: Option<i64>,
    /// 始める時刻（M2-5）
    pub start: Start,
    /// 分けた作業の、前の作業（これが終わったら始める。batch.rs）
    pub after: Option<String>,
    /// この作業を頼んだ会話（会話から頼んだとき。2026-12-04）
    pub conversation_id: Option<String>,
    /// 持ち主が選んだモデル（準備したローカルのモデルだけ。None なら Altair が決める。2026-12-06）
    pub model: Option<String>,
}

/// 画面からは渡さない、頼み方の決まり（複数のリポジトリにまたがる作業。2026-12-06。multi.rs）
#[derive(Debug, Clone, Default)]
pub struct Extra {
    /// まとめた作業との結び
    pub link: Option<multi::Link>,
    /// 設定によらず計画を書かせる
    pub force_plan: bool,
    /// 計画を書かせない（もう承認した計画から作った作業）
    pub skip_plan: bool,
    /// すぐには始めず、順番待ちに置く（見張りが始める）
    pub hold: bool,
    /// リポジトリより厳しい送り先にそろえる（モデルの選び方に効く）
    pub destination: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum WorkError {
    /// 頼めない（画面にそのまま出す）
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    NotFound(String),
    /// 途中で失敗した（作業は「失敗」で残る）
    #[error("{0}")]
    Failed(String),
}

/// 作業の場所の名前に使う、リポジトリの短い名前（英数字と - _ だけ。Windows のパスの長さに備えて短く）
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(20)
        .collect();
    if s.is_empty() { "repo".into() } else { s }
}

/// 作業の ID の終わりの 8 文字（UUID v7 の終わりはでたらめなので、同じ時刻の作業でも重ならない）
fn short_id(id: &str) -> String {
    let hex: String = id.chars().filter(char::is_ascii_hexdigit).collect();
    hex[hex.len().saturating_sub(8)..].to_string()
}

/// モデルが外部か（M1 で使えるのは中継を通る DeepSeek・Moonshot だけ）
fn external_provider(provider: &str) -> bool {
    crate::relay::default_routes()
        .iter()
        .any(|r| r.provider == provider)
}

/// 長い文を上限のバイト数までで切る（文字の途中では切らない）
fn cut_text(text: &str, max: usize) -> String {
    text.chars()
        .scan(0usize, |n, c| {
            *n += c.len_utf8();
            (*n <= max).then_some(c)
        })
        .collect()
}

/// worktree を作る元：作業用ユーザーで動かすときは作業の場所の中の写し（`<作業の場所>\repos\<リポジトリの ID>`）、そうでなければ元のリポジトリ
/// 作業の worktree を、Altair が決めた git のフォルダーで扱う。作業用ユーザーの写しなら、config を確かめてから
pub(crate) fn worktree_of(
    app: &AppState,
    repo: &Repo,
    dir: &Path,
) -> Result<crate::git::Wt, String> {
    crate::git::worktree(&git_dir_of(app, repo)?, dir).map_err(|e| e.to_string())
}

/// リポジトリの共通の git のフォルダー（作業用ユーザーの写しなら、config を確かめてから写しそのもの）。
/// worktree とブランチを消したあとも、push したコミットはここに残る（push 済みの差分を手元で見る。2026-12-04）
pub(crate) fn git_dir_of(app: &AppState, repo: &Repo) -> Result<PathBuf, String> {
    let common = checked_source(app, repo)?;
    if app.mirror_root().is_some() {
        Ok(common)
    } else {
        crate::git::common_dir(&common).map_err(|e| e.to_string())
    }
}

/// 持ち主の Altair が git を動かすリポジトリ。作業用ユーザーの写しなら、config を書き換えられていないか確かめる
pub(crate) fn checked_source(app: &AppState, repo: &Repo) -> Result<PathBuf, String> {
    let path = source_repo(app, repo);
    if app.mirror_root().is_some() {
        crate::git::check_mirror_config(&path, &crate::git::mirror_origin(Path::new(&repo.path)))
            .map_err(|e| e.to_string())?;
    }
    Ok(path)
}

pub fn source_repo(app: &AppState, repo: &Repo) -> PathBuf {
    match app.mirror_root() {
        Some(root) => root.join(&repo.id),
        None => PathBuf::from(&repo.path),
    }
}

/// 頼むときの system（Altair の決まり、Ksan1333 の共通ルール、リポジトリの AGENTS.md）。
/// 共通ルールは 2026-12-01 にユーザーが「外部のモデルにも送る」と決めた（16 章）。push・タグ・Release は Altair が行うので、
/// 共通ルールのうちそれらの決まりはエージェントには当てはめない
pub fn system_text(
    repo: &Repo,
    worktree: &Path,
    branch: &str,
    common_rules: Option<&str>,
) -> String {
    let mut s = format!(
        "あなたは Altair から頼まれた作業をしています。\n\
         - 作業の場所は git の worktree「{}」（ブランチ {branch}）の中だけです。その外のファイルは書き換えないでください。\
         外を読むのは、下の「原因の調べ方」に書いた、原因を調べるための記録と DB だけです。\n\
         - 変更が終わったら git add と git commit をしてください。push・tag・Release はしません（Altair が確かめてから取り込みます）。\n\
         - .git の中（フック・設定）は書き換えないでください。\n\
         - ファイルを読む・探す・直すときは read・grep・glob・edit・write の道具を使い、シェルのコマンド（printf や echo の書き込み・\
         sed -i・od など）を使わないでください。シェルのコマンドは持ち主の承認が要り、待たせてしまいます。改行の形（CRLF）は edit の道具が\
         そのまま保つので、調べなくてかまいません。シェルは git と確認のコマンドを動かすときだけにします。\n\
         - 最初に、下に写した「持ち主の全プロジェクト共通のルール」と「このリポジトリの AGENTS.md」を読み、必ず従ってください。\
         計画もその決まりに沿って書きます。AGENTS.md が指す文書（仕様書など）が worktree の中にあれば、それも読んでください。\n\
         - 道具（node・pnpm・git など）が見つからない、ネットにつながらない、権限がないなど、作業の場所がおかしくて進めないときは、\
         自分で直そうとしないでください（権限を変える・設定ファイルを作る・道具を入れる・別の場所を探す、をしない）。\
         何が起きたかを短く書いて止まります。直すのは Altair と持ち主です。\n\
         - 頼みの意味が分からない・どちらにも取れるなど、持ち主に決めてもらわないと進めないときは、推測で進めず question の道具で聞いてください\
         （選択肢があれば添えます）。答えが返ってきたら続けます。\n",
        worktree.display()
    );
    // その場の状況（2026-12-07）：今日の日付。最近のコミット・ARCHITECTURE.md・地図は最後に付ける
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    s.push_str(&crate::codemap::today_line(now_ms));
    // 原因の調べ方（2026-12-03 ユーザーの希望「ログ・DB・画面を見る道具」）
    s.push_str(
        "- 原因の調べ方（不具合を直すとき）：いきなり直さず、①原因の候補を 2〜3 個挙げる ②それぞれをコード・テスト・記録で確かめる \
         ③確かめた結果で 1 つに絞る ④直す ⑤同じ不具合を見つけられるテストを足す、の順で進めます。\n\
           ・記録（ログ）と DB：置き場所を AGENTS.md・README から探します（持ち主のアプリは多くが %USERPROFILE%\\.ksanhub\\<アプリ名> の下）。\
         worktree の外にあるので、読むだけにし、read の道具で開きます（持ち主に承認を求めることになります）。DB は読み取り専用で開き、書き換えません。\
         記録や DB にある人の名前・鍵・合言葉は、報告やコミットに写しません。\n\
           ・画面：Altair が確認のコマンドのあと、変更に関係する画面だけを自動で撮って検査します。あなたは画面を撮る道具\
         （`node tools/ui-shots.mjs` など）を自分で実行しないでください。不具合の文字（OK・NG と理由）が返ってきたら直します。\
         あなたは画像そのものは見られないので、見た目は「画像では未確認」と報告に書きます。\n\
           ・確かめられなかったことは、直ったことにせず「未確認」と書きます。\n",
    );
    if !repo.check_command.trim().is_empty() {
        s.push_str(&format!(
            "- 確認のコマンドは `{}` です。終わる前に流して、通ることを確かめてください。\n",
            repo.check_command.trim()
        ));
    }
    if let Some(rules) = common_rules.map(str::trim).filter(|r| !r.is_empty()) {
        s.push_str(
            "\n# 持ち主の全プロジェクト共通のルール（AgentRules の AGENTS.md）\n\n\
             次はこの PC の持ち主が、すべてのエージェントに守ってほしい決まりです。ただし、commit のあとの push・タグ・Release・\
             GitHub Actions・インストール版の入れ替え・AWS への配置は Altair と持ち主が行うので、あなたはしません。\
             画面を直接操作すること、ほかのリポジトリやこの worktree の外のファイルに触れることもしません。\n\n",
        );
        s.push_str(&cut_text(rules, AGENTS_MD_MAX));
        s.push('\n');
    }
    // AGENTS.md がなければ CLAUDE.md（中身が「@AGENTS.md」だけのものは除く）
    let repo_rules = std::fs::read_to_string(worktree.join("AGENTS.md"))
        .ok()
        .or_else(|| {
            std::fs::read_to_string(worktree.join("CLAUDE.md"))
                .ok()
                .filter(|t| !t.trim().is_empty() && !t.trim().starts_with("@AGENTS.md"))
        });
    if let Some(text) = repo_rules {
        s.push_str("\n# このリポジトリの AGENTS.md\n\n");
        s.push_str(&cut_text(&text, AGENTS_MD_MAX));
    }
    // 最近のコミット・ARCHITECTURE.md・リポジトリの地図（どれもなければ何も足さない）
    s.push_str(&crate::codemap::context_text(worktree));
    s
}

/// 共通ルールを読む（場所が決まっていない・読めないときは None。送らずに続ける）
pub fn read_common_rules(path: Option<&Path>) -> Option<String> {
    let p = path?;
    match std::fs::read_to_string(p) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!(
                "共通ルール（{}）を読めません（送らずに続けます）: {e}",
                p.display()
            );
            None
        }
    }
}

/// 編集を頼む。worktree とセッションを作り、頼んだところで返る（終わりは出来事で知る）
pub async fn start_edit(app: &Shared, req: EditRequest) -> Result<Task, WorkError> {
    start_edit_with(app, req, Extra::default()).await
}

/// 編集を頼む（決まりつき）
pub async fn start_edit_with(
    app: &Shared,
    req: EditRequest,
    extra: Extra,
) -> Result<Task, WorkError> {
    let store = &app.store;
    let repo = store
        .repo(&req.repo_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("そのリポジトリは登録されていません".into()))?;
    if let Some(cid) = req.conversation_id.as_deref()
        && store.conversation(cid).map_err(fail)?.is_none()
    {
        return Err(WorkError::NotFound("その会話は見つかりません".into()));
    }
    let title = req.title.trim();
    let goal = req.goal.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return Err(WorkError::Refused(
            "題名は 1〜100 文字で入れてください".into(),
        ));
    }
    if goal.is_empty() || goal.chars().count() > 20_000 {
        return Err(WorkError::Refused(
            "頼むことは 1〜20,000 文字で入れてください".into(),
        ));
    }
    if let Some(why) = wrong_repo(&repo, goal, &store.repos().map_err(fail)?) {
        return Err(WorkError::Refused(why));
    }
    let settings = app.settings();
    // 作業のモデルは持ち主が選ばず、Altair が決める（2026-12-04 持ち主の決定）。計画も実装もふだんのモデル
    // （送り先が外へ出さない設定ならローカルのモデル）で、上のモデルを使うのは、確認に落ちたあとの承認つきのやり直し（3+2。flow::retry）だけ
    // ただし準備したローカルのモデル（0 円）は、持ち主が選べる（2026-12-06 持ち主の希望。model.rs）
    // 複数のリポジトリにまたがる作業は、いちばん厳しい送り先でモデルを選ぶ（2026-12-06。multi.rs）
    let model_repo = match extra.destination.as_deref() {
        Some(d) if multi::stricter(d, &repo.destination) => Repo {
            destination: d.to_string(),
            ..repo.clone()
        },
        _ => repo.clone(),
    };
    let (model, decision) = match req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        Some(m) => {
            let m = model::check_owner_model(app, &model_repo, m)?;
            let d = model::owner_decision(&m);
            (m, d)
        }
        None => task_model(app, &model_repo, crate::ai::router::Kind::Task)?,
    };
    if let Some(y) = req.limit_yen
        && !(1..=100_000).contains(&y)
    {
        return Err(WorkError::Refused(
            "上限は 1〜100,000 円で入れてください".into(),
        ));
    }
    if let Some(m) = req.limit_min
        && !(1..=24 * 60).contains(&m)
    {
        return Err(WorkError::Refused(
            "時間の上限は 1〜1,440 分で入れてください".into(),
        ));
    }
    // 始める時刻（今すぐでなければ順番待ちで置き、見張りが時刻に始める）。
    // 「今すぐ」は混む時間帯でも待たない（2026-12-02 ユーザーの希望。空き時間帯を待つのは「空き時間帯」を選んだときだけ）
    let at = start_time(req.start, crate::now_ms(), &settings.cn_holidays)
        .map_err(WorkError::Refused)?;
    // 同時に動かせる数を超えていたら、順番待ちにして空いたら始める（見張りの sched::tick）
    let full = at.is_none() && busy_count(app) >= usize::from(settings.max_running.clamp(1, 4));
    let at = if full { Some(crate::now_ms()) } else { at };
    // 分けた作業の 2 つ目からは、前の作業が終わるまで順番待ち
    let chained = req.after.is_some() || extra.hold;
    let at = if chained {
        Some(at.unwrap_or_else(crate::now_ms))
    } else {
        at
    };
    if at.is_none() && app.opencode().is_none() {
        return Err(WorkError::Refused(
            "OpenCode を使えません（Altair の起動を確かめてください）".into(),
        ));
    }
    // フォルダーを選んで頼んだ（仮の登録の）ときは、設定で計画を省いていても計画の承認を必ず通す（2026-12-06）
    let plan = (plan_needed(&settings, goal, &model)
        || folder::temp(app, &repo.id).is_some()
        || extra.force_plan)
        && !extra.skip_plan;
    let status = match (at, plan) {
        (Some(_), _) => "queued",
        // 計画を先に書かせる（設定の planFirst。既定は書かせる。短い頼みは省く）
        (None, true) => "planning",
        (None, false) => "running",
    };
    let task = store
        .insert_task(&Task {
            title: title.into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            goal: goal.into(),
            status: status.into(),
            model: model.clone(),
            limit_yen: Some(req.limit_yen.unwrap_or(i64::from(settings.budget.task_yen))),
            limit_min: Some(req.limit_min.unwrap_or(i64::from(settings.budget.task_min))),
            start_at_ms: at,
            conversation_id: req.conversation_id.clone(),
            result: if req.after.is_some() {
                "前の作業が終わって取り込まれたら始めます".to_string()
            } else if full {
                format!(
                    "同時に動かせるのは {} 本までなので、前の作業が終わったら始めます",
                    settings.max_running.clamp(1, 4)
                )
            } else {
                at.map(|t| sched::queued_text(t, req.start == Start::OffPeak))
                    .unwrap_or_default()
            },
            ..Default::default()
        })
        .map_err(fail)?;
    if let Some(link) = &extra.link {
        multi::record_link(app, &task.id, link);
    }
    crate::ai::record(app, &decision, Some(&task.id), None);
    crate::ai::events::record(
        app,
        &task.id,
        crate::ai::events::SELECTED,
        json!({ "model": model, "why": decision.why }),
        crate::now_ms(),
    );
    if let Some(t) = at {
        let _ = store.add_task_event(
            &task.id,
            "scheduled",
            &json!({ "atMs": t, "offPeak": req.start == Start::OffPeak }),
        );
        tracing::info!("作業 {} を予約しました", task.id);
        return Ok(task);
    }
    match launch(app, &task.id).await {
        Ok(()) => Ok(store.task(&task.id).map_err(fail)?.unwrap_or(task)),
        Err(message) => {
            tracing::warn!("作業 {} を始められません: {message}", task.id);
            let _ = store.set_task_status(&task.id, "failed", &[], Some(&message));
            let _ = store.add_task_event(&task.id, "failed", &json!({ "message": message }));
            Err(WorkError::Failed(message))
        }
    }
}

/// 頼む文に出てくるパス（`packages/shared` のように / を含むもの）
pub fn paths_in(goal: &str) -> Vec<String> {
    goal.split(|c: char| !(c.is_ascii_alphanumeric() || "/._-@".contains(c)))
        .map(|w| w.trim_matches(|c| c == '.' || c == '/'))
        .filter(|w| {
            w.contains('/') && w.chars().any(|c| c.is_ascii_alphabetic()) && !w.contains("//")
        })
        .map(str::to_string)
        .collect()
}

/// 頼む文のパスが選んだリポジトリになく、ほかの登録したリポジトリにあるなら、断る理由（お金を使う前に気づく）
pub fn wrong_repo(repo: &Repo, goal: &str, repos: &[Repo]) -> Option<String> {
    let paths = paths_in(goal);
    if paths.is_empty() || paths.iter().any(|p| Path::new(&repo.path).join(p).exists()) {
        return None;
    }
    let other = repos
        .iter()
        .find(|r| r.id != repo.id && paths.iter().any(|p| Path::new(&r.path).join(p).exists()))?;
    Some(format!(
        "「{}」は {} にはなく、{} にあります。リポジトリを {} にして頼んでください",
        paths[0], repo.name, other.name, other.name
    ))
}

/// 頼みがあいまいか（T1。モデルは使わず、言葉で決める）。あいまいな言い回しがあるか、
/// 引用を除いた頼みが 12 文字に満たないとき（「直して」「いい感じに」だけの頼みなど）
pub fn vague_goal(goal: &str) -> bool {
    const VAGUE: [&str; 9] = [
        "いい感じ",
        "いいかんじ",
        "適当に",
        "よしなに",
        "なんとか",
        "なんか",
        "うまいこと",
        "それっぽく",
        "おまかせ",
    ];
    let g = goal.trim();
    if g.is_empty() {
        return false;
    }
    VAGUE.iter().any(|w| g.contains(w)) || g.chars().filter(|c| !c.is_whitespace()).count() < 12
}

/// 計画の段を置くか（設定込み）。あいまいな頼みは、設定で聞くなら計画を省かない（計画の前に 1 問だけ聞かせるため）
pub fn plan_needed(s: &crate::settings::Settings, goal: &str, model: &str) -> bool {
    needs_plan(s.plan_first, goal, model) || (s.ask_first && vague_goal(goal))
}

/// 計画の段を置くか。設定で書かせないなら置かない。短い頼み（100 文字まで・2 行まで）は省く
/// （計画の呼び出しと承認の手間が 1 回ずつ減る）。ただし上のモデルを選んだときは、計画だけを上のモデルで書くので置く
pub fn needs_plan(plan_first: bool, goal: &str, model: &str) -> bool {
    if !plan_first {
        return false;
    }
    // 「」や "" で引いた文（書き換える前と後の文など）は、頼みの難しさに入れない
    let mut depth = 0i32;
    let own: String = goal
        .trim()
        .chars()
        .filter(|c| {
            match c {
                '「' | '『' | '“' => depth += 1,
                '」' | '』' | '”' => depth = (depth - 1).max(0),
                _ => return depth == 0,
            }
            false
        })
        .collect();
    let short = own.chars().count() <= SHORT_GOAL && goal.trim().lines().count() <= 2;
    !short || model != config::DEFAULT_MODEL
}

/// 計画を省く頼みの長さ（文字）
pub const SHORT_GOAL: usize = 100;

/// 作業の worktree を作ってモデルに頼む（今すぐ頼んだときと、予約の時刻が来たとき）
pub(crate) async fn launch(app: &Shared, id: &str) -> Result<(), String> {
    let task = app
        .store
        .task(id)
        .map_err(|e| e.to_string())?
        .ok_or("作業がありません")?;
    let repo = task
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .ok_or("リポジトリが登録されていません")?;
    let oc = app
        .opencode()
        .ok_or("OpenCode を使えません（Altair の起動を確かめてください）")?;
    let work_root = app.work_root().ok_or("作業の場所が決まっていません")?;
    let (provider, model_id) = task.model.split_once('/').unwrap_or_default();
    let (provider, model_id) = (provider.to_string(), model_id.to_string());
    prepare_and_prompt(app, &oc, &repo, &task, &work_root, (&provider, &model_id)).await
}

async fn prepare_and_prompt(
    app: &Shared,
    oc: &std::sync::Arc<crate::opencode::OpenCode>,
    repo: &Repo,
    task: &Task,
    work_root: &Path,
    model: (&str, &str),
) -> Result<(), String> {
    let short = short_id(&task.id);
    let wt: PathBuf = work_root.join(format!("{}-{short}", slug(&repo.name)));
    let branch = format!("altair/{short}");
    std::fs::create_dir_all(work_root).map_err(|e| format!("作業の場所を作れません: {e}"))?;
    let (src, mirror) = (PathBuf::from(&repo.path), source_repo(app, repo));
    let (default_branch, wt2, branch2) = (repo.default_branch.clone(), wt.clone(), branch.clone());
    let user = app.work_user();
    // 写しの更新と worktree 作りは 1 件ずつ（同時に頼んだ作業が、同じ写しの git をぶつけないように）
    let mirror_guard = MIRROR_LOCK.lock().await;
    let base = tokio::task::spawn_blocking(move || -> Result<String, String> {
        // 作業用ユーザーで動かすときは、作業の場所の中の写しを新しくしてから、そこから作る。
        // 写しの config と worktree の git のフォルダーは、作業用ユーザーが書き換えられないように閉じる（acl.rs）
        if mirror != src {
            if let (Some(u), Some(root)) = (user.as_deref(), mirror.parent()) {
                crate::acl::seal_mirrors_root(root, u)?;
            }
            crate::git::ensure_mirror(&src, &mirror).map_err(|e| e.to_string())?;
            if let Some(u) = user.as_deref() {
                crate::acl::seal_mirror(&mirror, u)?;
                // 前の版で閉じた worktree（作業用ユーザーの git が読めなくなっていた）も付け直す
                if let Err(e) = crate::acl::reseal_worktrees(&mirror, u) {
                    tracing::warn!("前の worktree の権限を直せません: {e}");
                }
            }
        }
        let base = crate::git::add_worktree(&mirror, &default_branch, &wt2, &branch2)
            .map_err(|e| e.to_string())?;
        if mirror != src
            && let (Some(u), Some(name)) = (user.as_deref(), wt2.file_name())
        {
            crate::acl::seal_worktree(&mirror, &name.to_string_lossy(), u)?;
        }
        Ok(base)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("worktree を作れません: {e}"))?;
    drop(mirror_guard);
    let dir = wt.to_string_lossy().into_owned();
    app.store
        .set_task_work(&task.id, &dir, &branch, &base, None)
        .map_err(|e| e.to_string())?;
    // 始めの決まった手順のうち Altair が回すもの（既定のブランチの最新を取り込む。2026-12-06。steps.rs）
    let (app2, id2) = (app.clone(), task.id.clone());
    let _ = tokio::task::spawn_blocking(move || steps::run_start_altair(&app2, &id2)).await;
    let base = app
        .store
        .task(&task.id)
        .ok()
        .flatten()
        .and_then(|t| t.base_commit)
        .unwrap_or(base);
    // 動いている OpenCode が、起こしたあとで準備したローカルのモデルを知らなければ、ほかにセッションを持つ作業がないときだけ起こし直す
    // （設定は起こすときに渡すため。止めるのは、この作業の依存の取得を始める前。2026-12-04 の見直し）
    if model.0 == "local" && !oc.offers_local(model.1) {
        if live_count(app) <= 1 {
            tracing::info!(
                "準備したローカルのモデル {} を見せるため、OpenCode を起こし直します",
                model.1
            );
            oc.stop().await;
        } else {
            return Err(format!(
                "ローカルのモデル {} は、OpenCode を起こしたあとに準備したので、まだ使えません。ほかの作業が終わってから頼み直してください",
                model.1
            ));
        }
    }
    // 依存の取得と作業の前の確かめ。計画のあいだは読むだけなので、計画と同時に進める（1 件 10〜40 秒縮む）。
    // 計画の承認のあと、実行の前にこれを待つ（flow::wait_env）
    if task.status == "planning" {
        let (app2, oc2, repo2, task2, wt2, base2, root2) = (
            app.clone(),
            oc.clone(),
            repo.clone(),
            task.clone(),
            wt.clone(),
            base.clone(),
            work_root.to_path_buf(),
        );
        tokio::spawn(async move {
            if let Err(e) = prepare_env(&app2, &oc2, &repo2, &task2, &wt2, &base2, &root2).await {
                env_failed(&app2, &task2.id, &e).await;
            }
        });
    } else {
        prepare_env(app, oc, repo, task, &wt, &base, work_root).await?;
    }
    // 複数のリポジトリにまたがる作業：ほかのリポジトリを読むだけの worktree で渡す（2026-12-06。multi.rs）
    let (app3, task3) = (app.clone(), task.clone());
    let reads = tokio::task::spawn_blocking(move || multi::read_worktrees(&app3, &task3))
        .await
        .unwrap_or_default();
    let mut rules = config::session_rules(&session_allow(repo));
    if let Some(a) = rules.as_array_mut() {
        a.extend(multi::read_rules(&reads));
    }
    let client = oc.ensure().await?;
    oc.watch(&dir).await?;
    let session = client
        .create_session(&dir, &task.title, AGENT, model, Some(rules))
        .await
        .map_err(|e| e.to_string())?;
    // 頼む前にセッションを作業に結びつける（最初の呼び出しから作業の金額に入れる）
    app.store
        .set_task_work(&task.id, &dir, &branch, &base, Some(&session))
        .map_err(|e| e.to_string())?;
    app.store
        .add_task_event(&task.id, "started", &json!({ "model": format!("{}/{}", model.0, model.1), "branch": branch, "worktree": dir, "planning": task.status == "planning" }))
        .map_err(|e| e.to_string())?;
    let rules = read_common_rules(app.common_rules().as_deref());
    let mut system = system_text(repo, &wt, &branch, rules.as_deref());
    system.push_str(&multi::read_text(&reads));
    // 先回りして文脈を集める（Issue #3）。git とファイルを読むだけで、変更はしない
    if let Ok(wt_git) = worktree_of(app, repo, &wt) {
        let ahead = ahead::collect(repo, &wt_git, &task.goal);
        if !ahead.files.is_empty() {
            system.push_str("\n\n");
            system.push_str(&ahead.text);
            system.push('\n');
            let _ = app.store.add_task_event(
                &task.id,
                "context.collected",
                &json!({ "files": ahead.files }),
            );
        }
    }
    // 関係しそうな記憶を添える（MEM-03。送り先が「ローカルだけ」なら添えない）
    if repo.destination != "local" {
        let used = crate::memory::related_to_work(
            app,
            &repo.name,
            &format!("{} {}", task.title, task.goal),
        );
        if let Some(block) = crate::memory::system_block(&used) {
            system.push_str("\n# 持ち主について覚えていること\n\n");
            system.push_str(&block);
            system.push('\n');
            let _ = app.store.add_task_event(
                &task.id,
                "memories.used",
                &json!({ "texts": used.iter().map(|m| m.text.clone()).collect::<Vec<_>>() }),
            );
        }
    }
    // 計画中なら、読むだけのエージェントに計画だけを書かせる。
    // 始めの決まった手順（エージェントに頼むもの）があれば先にそれを頼み、終わってから最初の頼みを送る（steps::advance）
    let (agent, text) = if let Some(step) = steps::take_start_agent(app, &task.id) {
        (AGENT, step)
    } else if task.status == "planning" {
        (
            PLAN_AGENT,
            plan_request(
                &task.goal,
                &repo.check_command,
                app.settings().ask_first && vague_goal(&task.goal),
            ),
        )
    } else {
        (AGENT, task.goal.clone())
    };
    // 計画は上のモデル（Claude の鍵があれば Sonnet 5.5）で書かせる（T3）
    let planned = (agent == PLAN_AGENT).then(|| flow::plan_model(app, task));
    let model = match planned.as_deref().and_then(|m| m.split_once('/')) {
        Some(pm) if planned.as_deref() != Some(task.model.as_str()) => {
            let _ = app.store.add_task_event(
                &task.id,
                "plan.model",
                &json!({ "model": planned, "from": task.model }),
            );
            pm
        }
        _ => model,
    };
    client
        .prompt_async(&session, &dir, &text, agent, model, Some(&system))
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!("作業 {} を頼みました（{}、{branch}）", task.id, repo.name);
    Ok(())
}

/// 依存を入れ、pnpm の版をそろえ、作業の前の確かめをする。終わったら（省いたときも）出来事 preflight が残る
#[allow(clippy::too_many_arguments)]
async fn prepare_env(
    app: &AppState,
    oc: &crate::opencode::OpenCode,
    repo: &Repo,
    task: &Task,
    wt: &Path,
    base: &str,
    work_root: &Path,
) -> Result<(), String> {
    let wt = wt.to_path_buf();
    // 依存を入れておく（確認のコマンドが動くように。エージェントのコマンドはネットに出られないので Altair が入れる）
    match deps::install(&wt).await {
        Ok(Some(secs)) => {
            tracing::info!("作業 {} の依存を入れました（{secs} 秒）", task.id);
            let _ = app
                .store
                .add_task_event(&task.id, "deps", &json!({ "secs": secs }));
        }
        Ok(None) => {}
        // 入れられなくても作業は始める（確認で落ちたら止めて聞く）
        Err(e) => {
            tracing::warn!("作業 {} の依存を入れられません: {e}", task.id);
            let _ = app
                .store
                .add_task_event(&task.id, "deps.failed", &json!({ "message": e }));
        }
    }
    // 作業用ユーザーで動かすときは、作業の場所の Rust に crate を取っておく（作業用ユーザーはネットに出ないので）
    if app.work_user().is_some()
        && let Some(rust) = work_root.parent().map(crate::opencode::work_layout::rust)
    {
        match deps::fetch_crates(&wt, &rust).await {
            Ok(Some(secs)) => {
                tracing::info!("作業 {} の crate を取りました（{secs} 秒）", task.id);
                let _ = app.store.add_task_event(
                    &task.id,
                    "deps",
                    &json!({ "secs": secs, "kind": "cargo" }),
                );
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("作業 {} の crate を取れません: {e}", task.id);
                let _ = app
                    .store
                    .add_task_event(&task.id, "deps.failed", &json!({ "message": e }));
            }
        }
    }
    // 作業用ユーザーで動かすときは、pnpm をリポジトリが指定する版にそろえる（依存を入れたあとなら、持ち主の置き場にその版がある）
    if app.work_user().is_some()
        && let Some(bin) = work_root
            .parent()
            .map(crate::opencode::work_layout::bin_dir)
    {
        match deps::match_pnpm(&wt, &bin) {
            Ok(true) => tracing::info!(
                "作業の場所の pnpm を {} にしました",
                deps::pnpm_version(&wt).unwrap_or_default()
            ),
            Ok(false) => {}
            Err(e) => tracing::warn!("作業の場所の pnpm をそろえられません: {e}"),
        }
    }
    preflight(app, oc, repo, task, &wt, base).await
}

/// 計画と同時に進めた確かめが通らなかった：計画を止めて失敗にする（お金は計画の分だけ）
async fn env_failed(app: &AppState, id: &str, message: &str) {
    tracing::warn!("作業 {id} の作業の場所の確かめが通りません: {message}");
    if app
        .store
        .set_task_status(id, "failed", &["planning", "plan"], Some(message))
        .unwrap_or(false)
    {
        let _ = app
            .store
            .add_task_event(id, "failed", &json!({ "message": message }));
        if let (Ok(Some(t)), Some(oc)) = (app.store.task(id), app.opencode())
            && let (Some(s), Some(d)) = (t.oc_session, t.worktree)
            && let Ok(c) = oc.ensure().await
        {
            let _ = c.abort(&s, &d).await;
        }
    }
}

/// 写しの更新と worktree 作りを 1 件ずつにする
static MIRROR_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// セッションで聞かずに許すコマンド：リポジトリで覚えたものと確認のコマンド
pub(crate) fn session_allow(repo: &Repo) -> Vec<String> {
    let mut allow = repo.allow_commands.clone();
    if !repo.check_command.trim().is_empty() {
        allow.push(repo.check_command.trim().to_string());
    }
    allow
}

/// 作業の前の健康診断で通った「リポジトリ:元のコミット」（同じ元なら 2 回目からは省く）
static PREFLIGHT_OK: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 健康診断で動かすコマンド：作業用ユーザーで git が使えるか（index を書く・commit できる形か）と、元のままで確認のコマンドが通るか
pub fn preflight_command(check: &str) -> String {
    let git = "git status --porcelain >/dev/null && git write-tree >/dev/null";
    if check.trim().is_empty() {
        git.to_string()
    } else {
        format!("{git} && {}", check.trim())
    }
}

/// 作業の前の健康診断（お金を使わない）。エージェントを起こす前に、作業の場所で git と確認のコマンドが通るかを確かめる。
/// 通らなければ、エージェントを起こさずに失敗にする（2026-12-01 に、壊れた場所でエージェントが 2 時間・0.66 ドル使って原因を探した）
async fn preflight(
    app: &AppState,
    oc: &crate::opencode::OpenCode,
    repo: &Repo,
    task: &Task,
    wt: &Path,
    base: &str,
) -> Result<(), String> {
    let key = format!("{}:{base}", repo.id);
    // 同じリポジトリの同じ元のコミットで前に通っていれば省く（Altair を起動し直しても DB の記録で分かる）
    let passed_before = PREFLIGHT_OK.lock().is_ok_and(|v| v.contains(&key))
        || app
            .store
            .tasks(Some("altair"), None)
            .unwrap_or_default()
            .iter()
            .any(|o| {
                o.id != task.id
                    && o.repo_id.as_deref() == Some(repo.id.as_str())
                    && o.base_commit.as_deref() == Some(base)
                    && app
                        .store
                        .task_events(&o.id)
                        .unwrap_or_default()
                        .iter()
                        .any(|(_, k, b)| k == "preflight" && b["passed"] == true)
            });
    if passed_before {
        let _ = app.store.add_task_event(
            &task.id,
            "preflight",
            &json!({ "passed": true, "cached": true }),
        );
        return Ok(());
    }
    let out = oc
        .run_check(wt, &preflight_command(&repo.check_command))
        .await?;
    let _ = app.store.add_task_event(
        &task.id,
        "preflight",
        &json!({ "passed": out.passed, "secs": out.secs, "tail": out.tail }),
    );
    if !out.passed {
        let env = flow::environment_problem(&out.tail);
        tracing::warn!("作業 {} の健康診断が通りません（{env:?}）", task.id);
        return Err(format!(
            "エージェントを起こす前の確かめで、作業の場所の git か確認のコマンド（{}）が、手を入れる前のコードのままで通りませんでした。エージェントにはコードを触らせていません（計画と同時に確かめたときは、計画の分だけお金を使っています）。Altair の作業の場所を直してから頼み直してください。\n\n{}",
            repo.check_command.trim(),
            out.tail
                .chars()
                .rev()
                .take(1200)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        ));
    }
    tracing::info!("作業 {} の健康診断が通りました（{} 秒）", task.id, out.secs);
    if let Ok(mut v) = PREFLIGHT_OK.lock() {
        v.push(key);
    }
    Ok(())
}

/// 上のモデルでのやり直しを勧めていて、まだ答えていないか（勧めてよい作業か＝送り先が「制限なし」も見る）
pub fn escalation_offered(app: &AppState, task_id: &str) -> bool {
    let Ok(Some(t)) = app.store.task(task_id) else {
        return false;
    };
    limits::upgradable(app, &t)
        && limits::escalation_pending(&app.store.task_events(task_id).unwrap_or_default())
}

/// 作業のモデルを決める（持ち主は選ばない。2026-12-04）。送り先が「制限なし」ならふだんのモデル、
/// 「ローカルだけ」「記録を残さない経路だけ」なら、作業に使えると確かめたローカルのモデル（窓が長い順）。
/// 返すのは「プロバイダー/モデル」と選んだわけ。段階 5 の Model Router に置き換えるまでの決まり
pub(crate) fn task_model(
    app: &AppState,
    repo: &Repo,
    kind: crate::ai::router::Kind,
) -> Result<(String, crate::ai::router::Decision), WorkError> {
    // Model Router（段階 5）：送り先・能力・料金・今月の残り・調子で決める。高いモデルは候補に入れない
    let local_only = repo.destination != "open";
    let d = crate::ai::route(app, kind, local_only, None, false);
    let Some(model) = d.chosen.clone() else {
        let detail = d
            .candidates
            .iter()
            .map(|c| format!("{}：{}", c.model, c.why))
            .collect::<Vec<_>>()
            .join("／");
        return Err(WorkError::Refused(if local_only {
            format!(
                "このリポジトリの送り先は外へ出さない設定なので、ローカルのモデルで作業します。作業に使えるローカルのモデル（道具を呼べて窓が 32k 以上）がまだありません。設定の「モデル」で Ollama のモデルを準備してください{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("（{detail}）")
                }
            )
        } else {
            format!("作業に使えるモデルがありません（{detail}）")
        }));
    };
    // 作業は、やり直しと同じ確かめ（送り先・料金・能力）をもう一度通す（ルーターと二重の守り）
    let model = if kind == crate::ai::router::Kind::Task {
        check_model(app, repo, &model)?
    } else {
        model
    };
    Ok((model, d))
}

/// 頼めるモデルか確かめる（送り先・使えるプロバイダー・料金表・能力）。返すのは「プロバイダー/モデル」
pub(crate) fn check_model(app: &AppState, repo: &Repo, model: &str) -> Result<String, WorkError> {
    let Some((provider, _)) = model.split_once('/') else {
        return Err(WorkError::Refused(
            "モデルは「プロバイダー/モデル」の形で選んでください".into(),
        ));
    };
    // ローカル（Ollama）は 0 円で、この PC から出ない
    let local = provider == "local";
    if !local && !external_provider(provider) {
        return Err(WorkError::Refused(format!(
            "{provider} のモデルはまだ使えません（使えるのは DeepSeek・Kimi と、準備したローカルのモデル）"
        )));
    }
    if !local && repo.destination != "open" {
        let why = if repo.destination == "local" {
            "「ローカルだけ」"
        } else {
            "「記録を残さない経路だけ」"
        };
        return Err(WorkError::Refused(format!(
            "このリポジトリの送り先は{why}なので、{provider} には頼めません（ローカルのモデルを使います。送り先は設定のリポジトリで変えられます）"
        )));
    }
    if !local && !crate::pricing::price_table(&app.settings().prices).contains_key(model) {
        return Err(WorkError::Refused(format!(
            "{model} は料金表にないので、使った額を数えられません。設定の料金表に足すと使えます"
        )));
    }
    // 能力（G-6）：作業には道具の呼び出しと窓の長さが要る。分からないものは使わない
    let table = crate::ai::models(app);
    let rejected = crate::ai::judge_in(
        &table,
        model,
        &crate::ai::capability::task_needs(repo.destination != "open"),
    );
    if !rejected.is_empty() {
        return Err(WorkError::Refused(format!(
            "{model} はこの作業に使えません（{}）",
            crate::ai::reasons(&rejected)
        )));
    }
    Ok(model.to_string())
}

fn fail(e: crate::Error) -> WorkError {
    WorkError::Failed(e.to_string())
}

/// OpenCode の出来事で作業の状態を進める（承認待ち・計画・確認・失敗）
pub(crate) fn on_event(app: &Shared, task_id: &str, ev: &Event) {
    let s = &app.store;
    let r = match ev.kind.as_str() {
        "permission.asked" => {
            limits::stop_if_too_many_approvals(app, task_id);
            s.set_task_status(task_id, "approval", &["running"], None)
        }
        "permission.replied" => s.set_task_status(task_id, "running", &["approval"], None),
        // エージェントが聞き返した（question の道具。2026-12-06）
        "question.asked" => question::on_asked(app, task_id),
        // モデルを替えるために止めたばかりなら、止めたことで出た出来事は見過ごす（model.rs）
        "session.error" | "session.idle" if model::switching(task_id, crate::now_ms()) => {
            tracing::info!(
                "作業 {task_id} はモデルを替えるために止めたので、{} を見過ごします",
                ev.kind
            );
            Ok(false)
        }
        "session.error" => {
            // お金の上限で中継が断ったのなら、失敗ではなく止めて聞く
            let why = s
                .task(task_id)
                .ok()
                .flatten()
                .and_then(|t| limits::money_why(app, &t, crate::now_ms()));
            if let Some(why) = why {
                Ok(limits::to_stuck(
                    app,
                    task_id,
                    why,
                    &["planning", "running", "approval"],
                ))
            } else {
                let message: String = ev.props["error"]["data"]["message"]
                    .as_str()
                    .unwrap_or("OpenCode が止まりました")
                    .chars()
                    .take(300)
                    .collect();
                s.set_task_status(
                    task_id,
                    "failed",
                    &["planning", "running", "approval"],
                    Some(&message),
                )
            }
        }
        "session.idle" => on_idle(app, task_id),
        _ => Ok(false),
    };
    if let Err(e) = r {
        tracing::error!("作業 {task_id} の状態を変えられません: {e}");
    }
}

/// モデルが手を止めた：計画中なら計画を取り出し、実行中なら確認に進む
fn on_idle(app: &Shared, task_id: &str) -> crate::Result<bool> {
    let s = &app.store;
    let Some(t) = s.task(task_id)? else {
        return Ok(false);
    };
    // 決まった手順（エージェントに頼んだもの）の終わりなら、それを片づけて先へ進める（2026-12-06。steps.rs）
    if steps::on_idle(app, &t) {
        return Ok(true);
    }
    match t.status.as_str() {
        "planning" => {
            tokio::spawn(flow::collect_plan(app.clone(), task_id.to_string()));
            Ok(true)
        }
        "running" | "approval" => {
            // 何も変えずに終わったら、完了ではなく失敗にする（2026-12-01：違うリポジトリに頼み、モデルが「ここにはない」と止まったのに完了になった）
            let unchanged = match (
                t.repo_id.as_deref().and_then(|r| s.repo(r).ok().flatten()),
                t.worktree.as_deref(),
                t.base_commit.as_deref(),
            ) {
                (Some(repo), Some(dir), Some(base)) => worktree_of(app, &repo, Path::new(dir))
                    .ok()
                    .and_then(|wt| crate::git::changed_files(&wt, base).ok())
                    .is_some_and(|f| f.is_empty()),
                _ => false,
            };
            if unchanged {
                // 0 円のモデルで動いていたなら、そう書く（2026-12-03：残高切れで小さいモデルに回ったのに、理由が見えなかった）
                // 実行を始めた（再開した）ときから見る（承認などで updated_ms は進むので、それより前の呼び出しを落とさない）
                let since = run_started(&s.task_events(task_id).unwrap_or_default(), t.created_ms);
                let calls = s.task_calls_since(task_id, since, 8).unwrap_or_default();
                let msg = match fallback_note(&t.model, &calls) {
                    Some(note) => format!(
                        "{note}が、何も変えずに終わりました。0 円のモデルでは作業をこなせないことがあります。いつものモデルが使えるようにしてから頼み直してください"
                    ),
                    None => "モデルは何も変えずに終わりました（頼んだ場所がこのリポジトリにない・もうできている、など）。作業の詳しい画面でモデルの返事を見て、頼み直してください".to_string(),
                };
                // 最後の発言が持ち主への質問なら、失敗にせず問いとして止めて聞く（2026-12-06。question.rs）
                tokio::spawn(question::finish_unchanged(
                    app.clone(),
                    task_id.to_string(),
                    msg,
                ));
                return Ok(true);
            }
            // 実装のあとの手順（確認のコマンドを含む）→ 終わりの手順 → 取り込み（steps.rs）。
            // 確認のコマンドがないリポジトリは、今までどおりモデルが終わったら終わり（Altair は確かめていないと書く）
            tokio::spawn(steps::advance(
                app.clone(),
                task_id.to_string(),
                steps::AFTER_IMPL.to_string(),
            ));
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// 作業のモデル（`deepseek/deepseek-flash`）ではなく 0 円のモデルが答えていたら、その説明。
/// calls は新しい順。最後に答えたモデルと、いつものモデルが断られた理由を見る
pub(crate) fn fallback_note(task_model: &str, calls: &[crate::db::CallRow]) -> Option<String> {
    let answered = |c: &crate::db::CallRow| c.status == "ok" || c.status == "uncounted";
    let ok_at = calls.iter().position(answered)?;
    let ok = &calls[ok_at];
    let used = format!("{}/{}", ok.provider, ok.model);
    if used == task_model {
        return None;
    }
    let own_provider = task_model.split('/').next().unwrap_or_default();
    let reason = calls[ok_at..]
        .iter()
        .find(|c| c.provider == own_provider && !answered(c))
        .map(|c| match c.note.as_deref().unwrap_or_default() {
            "" => c.status.clone(),
            note => crate::ai::events::reason_text(note),
        });
    Some(match reason {
        Some(r) => format!(
            "いつものモデル（{task_model}）が使えなかった（{r}）ので、0 円のモデル（{used}）で動かしました"
        ),
        None => {
            format!("いつものモデル（{task_model}）ではなく、0 円のモデル（{used}）で動かしました")
        }
    })
}

/// 止められる状態（計画中・計画の承認待ち・実行中・承認待ち・確認中・止めて聞いている）
/// モデルか確認のコマンドが動いている状態（同時に動かす数に数える。人の返事を待っているものは数えない）
const BUSY: &[&str] = &["planning", "running", "approval", "checking"];

/// いま動いている Altair の作業の数
pub fn busy_count(app: &AppState) -> usize {
    app.store
        .tasks(Some("altair"), None)
        .unwrap_or_default()
        .iter()
        .filter(|t| BUSY.contains(&t.status.as_str()))
        .count()
}

/// 終わっていない Altair の作業（OpenCode のセッションや作業の場所を使っている・使うかもしれない）の数。
/// OpenCode を起こし直してよいかに使う（人の返事を待っている作業も数える）
pub fn live_count(app: &AppState) -> usize {
    app.store
        .tasks(Some("altair"), None)
        .unwrap_or_default()
        .iter()
        .filter(|t| UNFINISHED.contains(&t.status.as_str()))
        .count()
}

/// 終わっていない状態（止められる状態と、取り込み中）
pub const UNFINISHED: &[&str] = &[
    "planning", "plan", "running", "approval", "checking", "stuck", "review", "merging",
];

pub const STOPPABLE: &[&str] = &[
    "planning", "plan", "running", "approval", "checking", "stuck", "review",
];
/// 捨てる前に止める状態（中断も含む）
const LIVE_OR_PAUSED: &[&str] = &[
    "planning",
    "plan",
    "running",
    "approval",
    "checking",
    "stuck",
    "review",
    "interrupted",
];

/// 止める（OpenCode のセッションを止め、作業を「止めた」にする）
pub async fn stop(app: &Shared, task_id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "止められるのは Altair の作業だけです".into(),
        ));
    }
    if !LIVE_OR_PAUSED.contains(&t.status.as_str()) {
        return Err(WorkError::Refused("動いていない作業です".into()));
    }
    if let (Some(oc), Some(session), Some(dir)) = (app.opencode(), &t.oc_session, &t.worktree)
        && let Ok(client) = oc.ensure().await
        && let Err(e) = client.abort(session, dir).await
    {
        tracing::warn!("作業 {task_id} のセッションを止められません: {e}");
    }
    app.store
        .set_task_status(task_id, "canceled", LIVE_OR_PAUSED, Some("止めました"))
        .map_err(fail)?;
    let _ = app.store.add_task_event(task_id, "stopped", &json!({}));
    app.store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

/// 捨てられない状態（Altair が確認のコマンド・取り込みを動かしている）
const NOT_DISCARDABLE: &[&str] = &["checking", "merging"];

fn not_discardable(status: &str) -> String {
    if status == "merging" {
        "取り込み（push）の途中なので捨てられません。終わってから捨ててください".into()
    } else {
        "確認のコマンドを動かしている途中なので捨てられません。終わってから捨ててください".into()
    }
}

/// 捨てる（止めてから worktree とブランチを消す。作業と使った金額の記録は残す）
pub async fn discard(app: &Shared, task_id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "捨てられるのは Altair の作業だけです".into(),
        ));
    }
    // Altair が確認のコマンドや push を動かしている間は消さない（push の途中で worktree が消える）
    if NOT_DISCARDABLE.contains(&t.status.as_str()) {
        return Err(WorkError::Refused(not_discardable(&t.status)));
    }
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| app.store.repo(id).ok().flatten());
    // 先に消せるかを決める。消えていないのに「捨てた」と言わない
    let target = match (repo, t.worktree.clone(), t.branch.clone()) {
        (Some(repo), Some(wt), Some(branch)) if Path::new(&wt).exists() => Some((
            checked_source(app, &repo).map_err(WorkError::Failed)?,
            wt,
            branch,
        )),
        (repo, Some(wt), branch) if Path::new(&wt).exists() => {
            let why = if repo.is_none() {
                "この作業のリポジトリが登録されていない"
            } else if branch.is_none() {
                "この作業のブランチの記録がない"
            } else {
                "worktree の場所を確かめられない"
            };
            return Err(WorkError::Refused(format!(
                "{why}ので、worktree（{wt}）を消せません。フォルダーを確かめてから手で消してください"
            )));
        }
        _ => None,
    };
    talk::snapshot(app, &t).await;
    // 聞き返しを待っていたら、OpenCode の問いを断る（2026-12-06）
    question::reject_pending(app, &t).await;
    // 格上げを聞いていたなら、選ばれなかったことを残す（G-7）
    if limits::escalation_pending(&app.store.task_events(task_id).unwrap_or_default()) {
        crate::ai::events::record(
            app,
            task_id,
            crate::ai::events::ESCALATION_REJECTED,
            json!({ "from": t.model, "choice": "やめる（捨てる）" }),
            crate::now_ms(),
        );
    }
    if LIVE_OR_PAUSED.contains(&t.status.as_str()) {
        stop(app, task_id).await?;
    }
    // 止めたあとの状態から「やめた」にする（その間に取り込みが始まっていたら消さない）。
    // push 済み（done）の作業は、捨てても「終わり」のまま（取り込んだ事実を書き換えず、更新時刻も動かさない）
    let now = app
        .store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if NOT_DISCARDABLE.contains(&now.status.as_str()) {
        return Err(WorkError::Refused(not_discardable(&now.status)));
    }
    if now.status != "done"
        && !app
            .store
            .set_task_status(task_id, "canceled", &[now.status.as_str()], None)
            .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "捨てる間に作業の状態が変わりました。もう一度試してください".into(),
        ));
    }
    let mut removed = false;
    if let Some((path, wt, branch)) = target {
        tokio::task::spawn_blocking(move || {
            crate::git::remove_worktree(&path, Path::new(&wt), &branch)
        })
        .await
        .map_err(|e| WorkError::Failed(e.to_string()))?
        .map_err(|e| WorkError::Failed(format!("worktree を消せません: {e}")))?;
        removed = true;
    }
    // 消したか、もとから場所がなかった参照は外す
    if t.worktree.is_some() {
        app.store.clear_task_worktree(task_id).map_err(fail)?;
    }
    let _ = app.store.add_task_event(
        task_id,
        "discarded",
        &json!({ "worktreeRemoved": removed, "after": t.status }),
    );
    app.store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

#[cfg(test)]
mod tests;
