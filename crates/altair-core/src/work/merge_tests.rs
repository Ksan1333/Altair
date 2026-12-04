//! 取り込みの試験。手元に bare の origin を作り、本物の git で rebase・push する

use super::*;
use crate::git::tests::sample_repo;

const WHO: [&str; 4] = [
    "-c",
    "user.name=altair-test",
    "-c",
    "user.email=altair-test@example.invalid",
];

fn commit(dir: &Path, msg: &str) {
    let mut a: Vec<&str> = WHO.to_vec();
    a.extend(["commit", "--quiet", "-am", msg]);
    git::run(dir, &["add", "-A"]).unwrap();
    git::run(dir, &a).unwrap();
}

/// origin（bare）・元の clone・作業の worktree・ほかの人の clone を作る
struct Repos {
    _dir: tempfile::TempDir,
    origin: PathBuf,
    wt: PathBuf,
    w: git::Wt,
    other: PathBuf,
    base: String,
}

fn repos() -> Repos {
    let dir = tempfile::tempdir().unwrap();
    let repo = sample_repo(dir.path());
    let origin = dir.path().join("origin.git");
    git::run(
        dir.path(),
        &[
            "clone",
            "--quiet",
            "--bare",
            &repo.to_string_lossy(),
            &origin.to_string_lossy(),
        ],
    )
    .unwrap();
    git::run(
        &repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    )
    .unwrap();
    git::run(&repo, &["fetch", "--quiet", "origin"]).unwrap();
    let wt = dir.path().join("wt");
    let base = git::add_worktree(&repo, "main", &wt, "altair/m1").unwrap();
    let other = dir.path().join("other");
    git::run(
        dir.path(),
        &[
            "clone",
            "--quiet",
            &origin.to_string_lossy(),
            &other.to_string_lossy(),
        ],
    )
    .unwrap();
    let w = git::worktree(&git::common_dir(&repo).unwrap(), &wt).unwrap();
    Repos {
        _dir: dir,
        origin,
        wt,
        w,
        other,
        base,
    }
}

fn origin_head(r: &Repos) -> String {
    git::run(&r.origin, &["rev-parse", "refs/heads/main"])
        .unwrap()
        .trim()
        .to_string()
}

#[test]
fn コミットしてpushし_originとそろう() {
    let r = repos();
    // モデルがコミットしなかった変更は Altair がコミットする
    std::fs::write(r.wt.join("new.txt"), "a\n").unwrap();
    assert_eq!(
        prepare(&r.w, "main", &r.base, "[題名]", "t1", false).unwrap(),
        Prepared::Ready { rebased: false }
    );
    assert!(
        git::run(&r.wt, &["status", "--porcelain"])
            .unwrap()
            .trim()
            .is_empty()
    );
    let head = push(&r.w, "main").unwrap();
    assert_eq!(origin_head(&r), head);
}

#[test]
fn 変更がなければ取り込まない() {
    let r = repos();
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false).unwrap(),
        Prepared::Nothing
    );
}

#[test]
fn originが進んでいたらrebaseしてからpushする() {
    let r = repos();
    std::fs::write(r.other.join("other.txt"), "o\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    std::fs::write(r.wt.join("mine.txt"), "m\n").unwrap();
    commit(&r.wt, "作業の変更");
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false).unwrap(),
        Prepared::Ready { rebased: true }
    );
    let head = push(&r.w, "main").unwrap();
    assert_eq!(origin_head(&r), head);
    assert!(r.wt.join("other.txt").is_file() && r.wt.join("mine.txt").is_file());
}

#[test]
fn 衝突したらrebaseをやめて止める() {
    let r = repos();
    std::fs::write(r.other.join("README.md"), "# ほかの人\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    let before = origin_head(&r);
    std::fs::write(r.wt.join("README.md"), "# 作業\n").unwrap();
    commit(&r.wt, "作業の変更");
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false).unwrap(),
        Prepared::Blocked(Blocked::Conflict(vec!["README.md".into()]))
    );
    // rebase の途中で残さない
    assert!(
        git::run(&r.wt, &["status", "--porcelain"])
            .unwrap()
            .trim()
            .is_empty()
    );
    assert_eq!(origin_head(&r), before);
}

#[test]
fn ワークフローが変わっていたらpushしない() {
    let r = repos();
    std::fs::create_dir_all(r.wt.join(".github").join("workflows")).unwrap();
    std::fs::write(r.wt.join(".github/workflows/ci.yml"), "on: push\n").unwrap();
    commit(&r.wt, "ワークフロー");
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false).unwrap(),
        Prepared::Blocked(Blocked::Workflow(vec![".github/workflows/ci.yml".into()]))
    );
    // 持ち主が見て取り込むと決めたら通す
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", true).unwrap(),
        Prepared::Ready { rebased: false }
    );
    assert!(is_workflow(".GitHub/Workflows/x.yml") && !is_workflow("docs/.github/workflows/x.yml"));
}

#[tokio::test]
async fn 見てからのリポジトリは承認を待ち_push後もworktreeを保持する() {
    use crate::db::Store;
    use crate::settings::Settings;
    let r = repos();
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let repo_path = r.wt.parent().unwrap().join("repo");
    let repo = st
        .store
        .add_repo(&Repo {
            push_mode: "review".into(),
            needs_release: true,
            check_command: String::new(),
            ..crate::db::sample_repo(&repo_path.to_string_lossy())
        })
        .unwrap();
    std::fs::write(r.wt.join("new.txt"), "a\n").unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: "checking".into(),
            worktree: Some(r.wt.to_string_lossy().into_owned()),
            branch: Some("altair/m1".into()),
            base_commit: Some(r.base.clone()),
            ..Default::default()
        })
        .unwrap();
    let before = origin_head(&r);
    start(&st, &t.id).await;
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "review");
    assert_eq!(origin_head(&r), before, "見てからなので、まだ push しない");
    let done = approve(&st, &t.id).await.unwrap();
    assert_eq!(done.status, "done", "{}", done.result);
    assert!(
        done.result.contains("push しました")
            && done.result.contains("Release はまだ")
            && done.result.contains("古くなっています"),
        "{}",
        done.result
    );
    // 後片付けは終わりにしてから裏で行う
    for _ in 0..200 {
        if st
            .store
            .task_events(&t.id)
            .unwrap()
            .iter()
            .any(|(_, k, _)| k == "cleaned")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let saved = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(saved.worktree.as_deref(), Some(r.wt.to_string_lossy().as_ref()));
    assert!(r.wt.exists());
    let cleanup_event = st
        .store
        .task_events(&t.id)
        .unwrap()
        .into_iter()
        .find(|(_, kind, _)| kind == "cleaned")
        .unwrap();
    assert_eq!(cleanup_event.2["worktreeRemoved"], false);
    assert!(cleanup_event.2["reason"].as_str().is_some());
    assert_ne!(origin_head(&r), before);
    // もう一度は取り込めない
    assert!(matches!(
        approve(&st, &t.id).await,
        Err(WorkError::Refused(_))
    ));
}

#[tokio::test]
async fn push後でも無視ファイルがあれば自動整理せずworktree参照を残す() {
    use crate::db::Store;
    use crate::settings::Settings;
    let r = repos();
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let repo_path = r.wt.parent().unwrap().join("repo");
    let repo = st
        .store
        .add_repo(&Repo {
            check_command: String::new(),
            ..crate::db::sample_repo(&repo_path.to_string_lossy())
        })
        .unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "整理の安全確認".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: "done".into(),
            worktree: Some(r.wt.to_string_lossy().into_owned()),
            branch: Some("altair/m1".into()),
            base_commit: Some(r.base.clone()),
            ..Default::default()
        })
        .unwrap();
    std::fs::write(repo_path.join(".git").join("info").join("exclude"), "*.cache\n").unwrap();
    std::fs::write(r.wt.join("leftover.cache"), "ユーザーのファイル").unwrap();

    clean_up(&st, &t, repo, r.wt.clone()).await;

    let saved = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(saved.worktree.as_deref(), Some(r.wt.to_string_lossy().as_ref()));
    assert!(r.wt.join("leftover.cache").exists());
    let event = st.store.task_events(&t.id).unwrap();
    let cleaned = event.iter().find(|(_, kind, _)| kind == "cleaned").unwrap();
    assert_eq!(cleaned.2["worktreeRemoved"], false);
    assert!(cleaned.2["reason"].as_str().is_some());
}

#[test]
fn ワークフローを名前を変えて外へ出しても拾う() {
    let r = repos();
    std::fs::create_dir_all(r.wt.join(".github").join("workflows")).unwrap();
    std::fs::write(
        r.wt.join(".github/workflows/ci.yml"),
        "on: push\njobs: {}\n",
    )
    .unwrap();
    commit(&r.wt, "ワークフロー");
    git::run(&r.wt, &["push", "--quiet", "origin", "HEAD:main"]).unwrap();
    let base = git::run(&r.wt, &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    git::run(&r.wt, &["mv", ".github/workflows/ci.yml", "old-ci.yml"]).unwrap();
    commit(&r.wt, "外へ出す");
    assert!(matches!(
        prepare(&r.w, "main", &base, "t", "t1", false).unwrap(),
        Prepared::Blocked(Blocked::Workflow(_))
    ));
}

#[tokio::test]
async fn 見てからのリポジトリで止めて聞いた取り込みのやり直しは_承認待ちを通る() {
    use crate::db::Store;
    use crate::settings::Settings;
    let r = repos();
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let repo_path = r.wt.parent().unwrap().join("repo");
    let repo = st
        .store
        .add_repo(&Repo {
            push_mode: "review".into(),
            check_command: String::new(),
            ..crate::db::sample_repo(&repo_path.to_string_lossy())
        })
        .unwrap();
    std::fs::write(r.wt.join("new.txt"), "a\n").unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: "stuck".into(),
            worktree: Some(r.wt.to_string_lossy().into_owned()),
            branch: Some("altair/m1".into()),
            base_commit: Some(r.base.clone()),
            ..Default::default()
        })
        .unwrap();
    st.store
        .add_task_event(&t.id, "stuck", &json!({ "why": "push" }))
        .unwrap();
    let before = origin_head(&r);
    let got = approve(&st, &t.id).await.unwrap();
    assert_eq!(got.status, "review", "{}", got.result);
    assert_eq!(
        origin_head(&r),
        before,
        "差分を見る段を飛ばして push しない"
    );
    // 確認から来たものでなければ、取り込みに進めない
    st.store.set_task_status(&t.id, "stuck", &[], None).unwrap();
    start(&st, &t.id).await;
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "stuck");
}

#[test]
fn originがなければ止める() {
    let dir = tempfile::tempdir().unwrap();
    let repo = sample_repo(dir.path());
    let wt = dir.path().join("wt");
    let base = git::add_worktree(&repo, "main", &wt, "altair/m1").unwrap();
    std::fs::write(wt.join("x.txt"), "x").unwrap();
    let wt = git::worktree(&git::common_dir(&repo).unwrap(), &wt).unwrap();
    assert!(matches!(
        prepare(&wt, "main", &base, "t", "t1", false).unwrap(),
        Prepared::Blocked(Blocked::Push(_))
    ));
}

#[test]
fn テストと文書だけなら聞かずに取り込み_コードやワークフローが混じれば聞く() {
    let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(safe_change(&p(&["README.md", "docs/spec.md"])));
    assert!(safe_change(&p(&[
        "packages/shared/src/timeline.test.ts",
        "apps/app/src/lib/__tests__/x.ts",
        "crates/a/tests/it.rs"
    ])));
    assert!(!safe_change(&p(&[
        "packages/shared/src/timeline.ts",
        "packages/shared/src/timeline.test.ts"
    ])));
    assert!(!safe_change(&p(&[".github/workflows/test.md"])));
    assert!(!safe_change(&p(&["package.json"])));
    assert!(!safe_change(&[]));
}

#[test]
fn 何をしたかは最初の_commit_の件名で_ほかは件数にする() {
    assert_eq!(summary_of(""), "");
    assert_eq!(summary_of("境目のテストを足す\n"), "境目のテストを足す");
    assert_eq!(
        summary_of("直す\n境目のテストを足す\n"),
        "境目のテストを足す（ほか 1 件）"
    );
}

#[tokio::test]
async fn 見てからでもテストと文書だけなら聞かずに取り込み_何をしたかを残す() {
    use crate::db::Store;
    use crate::settings::Settings;
    let r = repos();
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings {
            auto_merge_safe: true,
            ..Settings::default()
        },
        None,
        None,
    );
    let repo_path = r.wt.parent().unwrap().join("repo");
    let repo = st
        .store
        .add_repo(&Repo {
            push_mode: "review".into(),
            check_command: String::new(),
            ..crate::db::sample_repo(&repo_path.to_string_lossy())
        })
        .unwrap();
    std::fs::write(r.wt.join("notes.md"), "a\n").unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: "checking".into(),
            worktree: Some(r.wt.to_string_lossy().into_owned()),
            branch: Some("altair/m1".into()),
            base_commit: Some(r.base.clone()),
            ..Default::default()
        })
        .unwrap();
    let before = origin_head(&r);
    start(&st, &t.id).await;
    let done = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(done.status, "done", "{}", done.result);
    assert_ne!(origin_head(&r), before);
    let events = st.store.task_events(&t.id).unwrap();
    assert!(events.iter().any(|(_, k, _)| k == "merge.auto"));
    let merged = events.iter().find(|(_, k, _)| k == "merged").unwrap();
    assert!(
        !merged.2["summary"].as_str().unwrap_or_default().is_empty(),
        "{}",
        merged.2
    );
}

#[test]
fn 変えた量を数える() {
    assert_eq!(
        super::numstat_sum("3\t1\ta.rs\n-\t-\tlogo.png\n10\t0\tb.md\n"),
        (3, 13, 1)
    );
    assert_eq!(super::numstat_sum(""), (0, 0, 0));
}
