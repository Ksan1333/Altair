//! 1 つの頼みで、複数のリポジトリにまたがる変更をする（2026-12-06 持ち主の希望）。
//!
//! - 頼む画面でリポジトリを複数選び、主のリポジトリを 1 つ決める。まず主のリポジトリで「まとめた作業」（親）を作り、
//!   計画のエージェントにリポジトリごとに何を変えるかを分けて書かせる（最後に JSON）。ほかのリポジトリは読むだけの worktree で渡す
//! - 持ち主が計画を承認したら、リポジトリごとの作業（子。今の作業と同じ：worktree・確認のコマンド・取り込みはそれぞれの決まり）を作り、
//!   分けた作業と同じ鎖（task_chain）で順に結ぶ。前の作業が取り込めて（done）から次を始める（batch::ready）
//! - 子のエージェントは、自分の担当の worktree だけを書ける。ほかのリポジトリは、読むだけの worktree（`<作業の場所>\read\<作業 ID>\<名前>`）
//!   を external_directory で読ませ、edit は断る
//! - 送り先は、選んだリポジトリのうちいちばん厳しいものにそろえる（1 つでも「ローカルだけ」なら全部ローカルのモデル）
//! - どれかが失敗・止めて聞いたら、まとめた作業も「止めて聞いています」にし、あとの作業は始めない（＝まだ取り込んでいないものは取り込まない）

use super::{EditRequest, Repo, Start, Task, WorkError, fail};
use crate::server::{AppState, Shared};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// 1 つの頼みで選べるリポジトリの数
pub const REPOS_MAX: usize = 5;
pub const PARENT: &str = "parent";
pub const PART: &str = "part";
const LINK: &str = "multi.link";
const CHILDREN: &str = "multi.children";

/// まとめた作業と、その中の作業を結ぶ印（出来事 multi.link に残す）
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Link {
    pub group: String,
    /// parent（まとめた作業）・part（リポジトリごとの作業）
    pub role: String,
    /// 選んだリポジトリ（主が先頭）
    pub repos: Vec<String>,
    /// 読むだけで渡すリポジトリ
    pub read: Vec<String>,
    /// そろえた送り先（いちばん厳しいもの）
    pub destination: String,
    /// まとめた作業（part のとき）
    pub parent: String,
}

/// 送り先の厳しさ（大きいほど厳しい）
fn rank(d: &str) -> u8 {
    match d {
        "local" => 2,
        "no_retention" => 1,
        _ => 0,
    }
}

/// いちばん厳しい送り先
pub fn strictest<'a>(dests: impl IntoIterator<Item = &'a str>) -> String {
    dests
        .into_iter()
        .max_by_key(|d| rank(d))
        .unwrap_or("open")
        .to_string()
}

/// a は b より厳しいか
pub fn stricter(a: &str, b: &str) -> bool {
    rank(a) > rank(b)
}

/// 計画のエージェントに渡す頼み（持ち主の頼みに、リポジトリの一覧と書き方を足す）
pub fn group_goal(goal: &str, repos: &[Repo]) -> String {
    let mut s = format!(
        "{}\n\n# 複数のリポジトリにまたがる作業（Altair から）\n\nこの頼みは次のリポジトリにまたがります。最初が主のリポジトリ（いまの作業の場所）です。ほかのリポジトリは、読むだけの写しのパスで読めます（書き換えない）。\n",
        goal.trim()
    );
    for (i, r) in repos.iter().enumerate() {
        s.push_str(&format!(
            "- {}{}（既定のブランチ {}、確認のコマンド {}）\n",
            r.name,
            if i == 0 { "（主）" } else { "" },
            r.default_branch,
            if r.check_command.trim().is_empty() {
                "なし"
            } else {
                r.check_command.trim()
            }
        ));
    }
    s.push_str(
        "\n計画では、リポジトリごとに何を変えるかを分けて書いてください。変えないリポジトリは書かなくて構いません。\
取り込む順（使われる側 → 使う側。例：ライブラリ → 使う側）に並べ、計画の最後に次の形の JSON を ```json で 1 つだけ書いてください：\n\
{\"parts\":[{\"repo\":\"リポジトリの名前\",\"title\":\"20 文字までの題名\",\"goal\":\"そのリポジトリで頼む中身（何を・どこを・どうなれば完了か）\"}]}\n",
    );
    s
}

/// 分けた作業（リポジトリごと）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub repo: String,
    pub title: String,
    pub goal: String,
}

/// 計画の JSON から、リポジトリごとの作業を読む（名前は大文字と小文字を区別しない。選んだリポジトリだけ）
pub fn parse_plan(plan: &str, repos: &[Repo]) -> Result<Vec<(Repo, Part)>, String> {
    let body = plan
        .rfind("```json")
        .map(|i| &plan[i + 7..])
        .map(|s| s.split("```").next().unwrap_or(s))
        .unwrap_or(plan);
    let start = body
        .find('{')
        .ok_or("計画に、リポジトリごとの作業の JSON がありません")?;
    let end = body
        .rfind('}')
        .ok_or("計画に、リポジトリごとの作業の JSON がありません")?;
    let v: Value = serde_json::from_str(&body[start..=end])
        .map_err(|_| "計画の JSON を読めませんでした".to_string())?;
    let mut out = Vec::new();
    for p in v["parts"].as_array().into_iter().flatten() {
        let name = p["repo"].as_str().unwrap_or_default().trim();
        let goal = p["goal"].as_str().unwrap_or_default().trim();
        if goal.is_empty() {
            continue;
        }
        let repo = repos
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("計画のリポジトリ「{name}」は、選んだリポジトリにありません"))?;
        let title: String = p["title"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(100)
            .collect();
        out.push((
            repo.clone(),
            Part {
                repo: repo.name.clone(),
                title: if title.is_empty() {
                    goal.chars().take(20).collect()
                } else {
                    title
                },
                goal: goal.to_string(),
            },
        ));
    }
    if out.is_empty() {
        return Err("計画に、リポジトリごとの作業がありません".into());
    }
    if out.len() > super::batch::PARTS_MAX {
        return Err(format!(
            "リポジトリごとの作業は {} 個までにしてください",
            super::batch::PARTS_MAX
        ));
    }
    Ok(out)
}

/// その作業の印（なければ None）
pub fn link_of(app: &AppState, task_id: &str) -> Option<Link> {
    app.store
        .task_events(task_id)
        .ok()?
        .into_iter()
        .rev()
        .find(|(_, k, _)| k == LINK)
        .and_then(|(_, _, b)| serde_json::from_value(b).ok())
}

pub fn is_parent(app: &AppState, task_id: &str) -> bool {
    link_of(app, task_id).is_some_and(|l| l.role == PARENT)
}

pub fn record_link(app: &AppState, task_id: &str, link: &Link) {
    let _ = app.store.add_task_event(
        task_id,
        LINK,
        &serde_json::to_value(link).unwrap_or_default(),
    );
}

/// 頼む中身（画面から）
pub struct MultiRequest {
    /// 選んだリポジトリ（主を含む）
    pub repos: Vec<String>,
    pub primary: String,
    pub title: String,
    pub goal: String,
    pub limit_yen: Option<i64>,
    pub limit_min: Option<i64>,
    pub conversation_id: Option<String>,
    pub model: Option<String>,
}

/// 選んだリポジトリを確かめる（主が先頭の並びにする）
pub fn checked_repos(
    app: &AppState,
    primary: &str,
    ids: &[String],
) -> Result<Vec<Repo>, WorkError> {
    let mut order: Vec<String> = vec![primary.to_string()];
    for id in ids {
        if !order.contains(id) {
            order.push(id.clone());
        }
    }
    if order.len() < 2 {
        return Err(WorkError::Refused(
            "リポジトリを 2 つ以上選んでください".into(),
        ));
    }
    if order.len() > REPOS_MAX {
        return Err(WorkError::Refused(format!(
            "リポジトリは {REPOS_MAX} つまでにしてください"
        )));
    }
    order
        .iter()
        .map(|id| {
            app.store
                .repo(id)
                .map_err(fail)?
                .ok_or_else(|| WorkError::NotFound("選んだリポジトリが登録されていません".into()))
        })
        .collect()
}

/// まとめた作業（親）を頼む。計画は必ず書かせる
pub async fn start(app: &Shared, req: MultiRequest) -> Result<Task, WorkError> {
    let repos = checked_repos(app, &req.primary, &req.repos)?;
    let destination = strictest(repos.iter().map(|r| r.destination.as_str()));
    let link = Link {
        group: crate::new_id(),
        role: PARENT.into(),
        repos: repos.iter().map(|r| r.id.clone()).collect(),
        read: repos.iter().skip(1).map(|r| r.id.clone()).collect(),
        destination: destination.clone(),
        parent: String::new(),
    };
    tracing::info!(
        "{} つのリポジトリにまたがる作業を頼まれました（送り先 {destination}）",
        repos.len()
    );
    super::start_edit_with(
        app,
        EditRequest {
            repo_id: repos[0].id.clone(),
            title: req.title,
            goal: group_goal(&req.goal, &repos),
            limit_yen: req.limit_yen,
            limit_min: req.limit_min,
            start: Start::Now,
            after: None,
            conversation_id: req.conversation_id,
            model: req.model,
        },
        super::Extra {
            link: Some(link),
            force_plan: true,
            ..Default::default()
        },
    )
    .await
}

/// 計画を承認した：リポジトリごとの作業を作って順に結び、まとめた作業は「分けた」で終える
pub async fn approve_parent(app: &Shared, parent: &Task) -> Result<Vec<Task>, WorkError> {
    let link = link_of(app, &parent.id)
        .ok_or_else(|| WorkError::Refused("まとめた作業ではありません".into()))?;
    let repos: Vec<Repo> = link
        .repos
        .iter()
        .filter_map(|id| app.store.repo(id).ok().flatten())
        .collect();
    let parts = parse_plan(&parent.plan, &repos).map_err(|e| {
        WorkError::Refused(format!(
            "{e}。「直してほしい」で、リポジトリごとの JSON を書くように頼んでください"
        ))
    })?;
    let children = create_children(app, parent, &link, &parts).await?;
    finish_parent(app, parent, &children).await;
    Ok(children)
}

/// リポジトリごとの作業を、順番待ちで作って鎖で結ぶ（見張りが 1 つ目から順に始める）
pub async fn create_children(
    app: &Shared,
    parent: &Task,
    link: &Link,
    parts: &[(Repo, Part)],
) -> Result<Vec<Task>, WorkError> {
    let total = parts.len() as i64;
    let mut out: Vec<Task> = Vec::new();
    for (i, (repo, p)) in parts.iter().enumerate() {
        let after = out.last().map(|t| t.id.clone());
        let goal = format!(
            "{}\n\n（まとめた作業「{}」の {}/{total} 個目。ほかのリポジトリは読むだけで、書き換えるのはこのリポジトリだけです）",
            p.goal,
            parent.title,
            i + 1
        );
        let t = super::start_edit_with(
            app,
            EditRequest {
                repo_id: repo.id.clone(),
                title: p.title.clone(),
                goal,
                limit_yen: parent.limit_yen,
                limit_min: parent.limit_min,
                start: Start::Now,
                after: after.clone(),
                conversation_id: parent.conversation_id.clone(),
                model: None,
            },
            super::Extra {
                link: Some(Link {
                    group: link.group.clone(),
                    role: PART.into(),
                    repos: link.repos.clone(),
                    read: link
                        .repos
                        .iter()
                        .filter(|r| **r != repo.id)
                        .cloned()
                        .collect(),
                    destination: link.destination.clone(),
                    parent: parent.id.clone(),
                }),
                skip_plan: true,
                hold: true,
                destination: Some(link.destination.clone()),
                ..Default::default()
            },
        )
        .await;
        let t = match t {
            Ok(t) => t,
            Err(e) if out.is_empty() => return Err(e),
            Err(e) => {
                tracing::warn!(
                    "リポジトリごとの作業の {} 個目を置けませんでした: {e:?}",
                    i + 1
                );
                break;
            }
        };
        app.store
            .add_task_chain(
                &t.id,
                &crate::db::Chain {
                    after_id: after,
                    batch_id: link.group.clone(),
                    seq: i as i64 + 1,
                    total,
                },
            )
            .map_err(fail)?;
        out.push(t);
    }
    Ok(out)
}

async fn finish_parent(app: &Shared, parent: &Task, children: &[Task]) {
    let ids: Vec<&str> = children.iter().map(|t| t.id.as_str()).collect();
    let _ = app
        .store
        .add_task_event(&parent.id, CHILDREN, &json!({ "ids": ids }));
    // まとめた作業の worktree は使わないので片づける（計画を読むためだけに作った）
    if let (Some(repo), Some(wt), Some(branch)) = (
        parent
            .repo_id
            .as_deref()
            .and_then(|r| app.store.repo(r).ok().flatten()),
        parent.worktree.clone(),
        parent.branch.clone(),
    ) && let Ok(src) = super::checked_source(app, &repo)
    {
        let _ = tokio::task::spawn_blocking(move || {
            crate::git::remove_worktree(&src, Path::new(&wt), &branch)
        })
        .await;
    }
    let _ = app.store.set_task_status(
        &parent.id,
        "done",
        &["plan"],
        Some(&format!(
            "リポジトリごとに {} 個の作業に分けました。前の作業が取り込めてから、次を始めます",
            children.len()
        )),
    );
    tracing::info!(
        "まとめた作業 {} を {} 個に分けました",
        parent.id,
        children.len()
    );
}

/// まとめた作業の様子（画面に出す）。children の状態から決める
pub fn group_state(statuses: &[&str]) -> &'static str {
    if statuses
        .iter()
        .any(|s| matches!(*s, "failed" | "stuck" | "canceled" | "interrupted"))
    {
        "stuck"
    } else if !statuses.is_empty() && statuses.iter().all(|s| *s == "done") {
        "done"
    } else {
        "running"
    }
}

/// まとめた作業の中身（画面に出す）。親なら子の並び、子なら親と順番
pub fn view(app: &AppState, task_id: &str) -> Option<Value> {
    let link = link_of(app, task_id)?;
    if link.role == PARENT {
        let ids: Vec<String> = app
            .store
            .task_events(task_id)
            .ok()?
            .into_iter()
            .rev()
            .find(|(_, k, _)| k == CHILDREN)
            .and_then(|(_, _, b)| serde_json::from_value(b["ids"].clone()).ok())
            .unwrap_or_default();
        let children: Vec<Task> = ids
            .iter()
            .filter_map(|id| app.store.task(id).ok().flatten())
            .collect();
        let statuses: Vec<&str> = children.iter().map(|t| t.status.as_str()).collect();
        let repos: Vec<String> = link
            .repos
            .iter()
            .filter_map(|id| app.store.repo(id).ok().flatten().map(|r| r.name))
            .collect();
        Some(json!({
            "role": PARENT,
            "repos": repos,
            "destination": link.destination,
            "state": if children.is_empty() { "planning" } else { group_state(&statuses) },
            "children": children.iter().map(|t| json!({
                "id": t.id,
                "title": t.title,
                "status": t.status,
                "repoName": t.repo_id.as_deref().and_then(|r| app.store.repo(r).ok().flatten()).map(|r| r.name),
            })).collect::<Vec<_>>(),
        }))
    } else {
        let parent = app.store.task(&link.parent).ok().flatten();
        Some(json!({
            "role": PART,
            "parentId": link.parent,
            "parentTitle": parent.map(|p| p.title),
            "destination": link.destination,
        }))
    }
}

/// 読むだけの worktree の置き場（`<作業の場所>\read\<作業 ID>`）
fn read_root(app: &AppState, task_id: &str) -> Option<PathBuf> {
    Some(app.work_root()?.join("read").join(task_id))
}

/// 読むだけの worktree を作る（ほかのリポジトリの既定のブランチの今の中身。--detach なのでブランチは作らない）。
/// 前に作って、作業がもう終わったものは先に片づける。作れたもの（名前・パス）を返す
pub fn read_worktrees(app: &AppState, task: &Task) -> Vec<(String, PathBuf)> {
    prune_reads(app);
    let Some(link) = link_of(app, &task.id) else {
        return Vec::new();
    };
    let Some(root) = read_root(app, &task.id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for id in &link.read {
        let Some(repo) = app.store.repo(id).ok().flatten() else {
            continue;
        };
        let src = super::source_repo(app, &repo);
        if src != Path::new(&repo.path)
            && let Err(e) = crate::git::ensure_mirror(Path::new(&repo.path), &src)
        {
            tracing::warn!("{} の写しを新しくできません: {e}", repo.name);
        }
        let dir = root.join(super::slug(&repo.name));
        if dir.exists() {
            out.push((repo.name.clone(), dir));
            continue;
        }
        let _ = std::fs::create_dir_all(&root);
        let d = dir.to_string_lossy().into_owned();
        match crate::git::run(
            &src,
            &["worktree", "add", "--detach", &d, &repo.default_branch],
        ) {
            Ok(_) => out.push((repo.name.clone(), dir)),
            Err(e) => tracing::warn!("{} の読むだけの worktree を作れません: {e}", repo.name),
        }
    }
    out
}

/// 終わった作業の、読むだけの worktree を片づける（作業の場所の read の中だけ）
pub fn prune_reads(app: &AppState) {
    let Some(base) = app.work_root().map(|w| w.join("read")) else {
        return;
    };
    let Ok(rd) = std::fs::read_dir(&base) else {
        return;
    };
    for e in rd.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let done = app.store.task(&id).ok().flatten().is_none_or(|t| {
            !super::limits::ACTIVE.contains(&t.status.as_str())
                && t.status != "queued"
                && t.status != "plan"
                && t.status != "stuck"
                && t.status != "review"
        });
        if done && e.path().starts_with(&base) {
            let _ = std::fs::remove_dir_all(e.path());
            if let Some(link) = link_of(app, &id) {
                for r in link
                    .read
                    .iter()
                    .filter_map(|r| app.store.repo(r).ok().flatten())
                {
                    let _ = crate::git::run(&super::source_repo(app, &r), &["worktree", "prune"]);
                }
            }
        }
    }
}

/// エージェントに足す決まり：読むだけの worktree は読めて、書けない
pub fn read_rules(paths: &[(String, PathBuf)]) -> Vec<Value> {
    let mut out = Vec::new();
    for (_, p) in paths {
        let pat = format!("{}/**", p.to_string_lossy().replace('\\', "/"));
        out.push(json!({ "permission": "external_directory", "pattern": pat, "action": "allow" }));
        out.push(json!({ "permission": "edit", "pattern": pat, "action": "deny" }));
    }
    out
}

/// system に足す文
pub fn read_text(paths: &[(String, PathBuf)]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    let mut s = "\n\n# 読むだけのリポジトリ（複数のリポジトリにまたがる作業）\n\nほかのリポジトリは、次の場所で読めます。読むだけで、書き換えません（書き換えるのは、いまの作業の場所だけです）。\n".to_string();
    for (name, p) in paths {
        s.push_str(&format!("- {name}: {}\n", p.display()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str, dest: &str) -> Repo {
        Repo {
            id: format!("id-{name}"),
            name: name.into(),
            path: format!(r"C:\sample\{name}"),
            default_branch: "main".into(),
            check_command: "npm run check".into(),
            allow_commands: vec![],
            push_mode: "review".into(),
            destination: dest.into(),
            show_diff: true,
            needs_release: false,
            server_paths: vec![],
            created_ms: 0,
            updated_ms: 0,
        }
    }

    #[test]
    fn 送り先はいちばん厳しいものに揃う() {
        assert_eq!(strictest(["open", "local", "open"]), "local");
        assert_eq!(strictest(["open", "no_retention"]), "no_retention");
        assert_eq!(strictest(["open", "open"]), "open");
        assert!(stricter("local", "open") && !stricter("open", "local"));
    }

    #[test]
    fn 計画からリポジトリごとの作業を読む() {
        let repos = vec![repo("sample-lib", "open"), repo("sample-app", "open")];
        let plan = "## sample-lib\n関数を足す\n## sample-app\n使う\n\n```json\n{\"parts\":[{\"repo\":\"sample-lib\",\"title\":\"関数を足す\",\"goal\":\"format を足す\"},{\"repo\":\"Sample-App\",\"title\":\"\",\"goal\":\"format を使う\"}]}\n```\n";
        let parts = parse_plan(plan, &repos).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0.name, "sample-lib");
        assert_eq!(
            parts[1].0.name, "sample-app",
            "名前の大文字と小文字は区別しない"
        );
        assert_eq!(parts[1].1.title, "format を使う", "題名がなければ中身から");
        let bad = "```json\n{\"parts\":[{\"repo\":\"other\",\"title\":\"x\",\"goal\":\"y\"}]}\n```";
        assert!(parse_plan(bad, &repos).unwrap_err().contains("other"));
        assert!(parse_plan("JSON なし", &repos).is_err());
    }

    #[test]
    fn 計画の頼みにリポジトリの一覧と書き方が入る() {
        let g = group_goal(
            "日付の書式をそろえる",
            &[repo("sample-lib", "open"), repo("sample-app", "local")],
        );
        assert!(g.starts_with("日付の書式をそろえる"));
        assert!(g.contains("sample-lib（主）") && g.contains("sample-app"));
        assert!(g.contains("```json") && g.contains("使われる側 → 使う側"));
    }

    #[test]
    fn まとめた作業の様子() {
        assert_eq!(group_state(&["done", "running", "queued"]), "running");
        assert_eq!(group_state(&["done", "failed", "queued"]), "stuck");
        assert_eq!(group_state(&["done", "stuck"]), "stuck");
        assert_eq!(group_state(&["done", "done"]), "done");
    }

    #[test]
    fn 読むだけの決まりは読めて書けない() {
        let r = read_rules(&[(
            "sample-lib".into(),
            PathBuf::from(r"C:\w\read\t\sample-lib"),
        )]);
        assert_eq!(r[0]["permission"], "external_directory");
        assert_eq!(r[0]["action"], "allow");
        assert_eq!(r[1]["permission"], "edit");
        assert_eq!(r[1]["action"], "deny");
        assert_eq!(r[1]["pattern"], "C:/w/read/t/sample-lib/**");
    }
}
