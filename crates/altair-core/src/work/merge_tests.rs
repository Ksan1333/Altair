//! 取り込みの試験。手元に bare の origin を作り、本物の git で rebase・push する

use super::*;
use crate::git::tests::sample_repo;
use std::path::Path;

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
        prepare(&r.w, "main", &r.base, "[題名]", "t1", false, false).unwrap(),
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
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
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
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
        Prepared::Ready { rebased: true }
    );
    let head = push(&r.w, "main").unwrap();
    assert_eq!(origin_head(&r), head);
    assert!(r.wt.join("other.txt").is_file() && r.wt.join("mine.txt").is_file());
    // rebase 後の基点（FETCH_HEAD）から見ると、上流の other.txt は成果に含まれない。
    let task_only = git::run_wt(&r.w, &["diff", "--name-only", "FETCH_HEAD", "HEAD"]).unwrap();
    assert_eq!(task_only.lines().collect::<Vec<_>>(), vec!["mine.txt"]);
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
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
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
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
        Prepared::Blocked(Blocked::Workflow(vec![".github/workflows/ci.yml".into()]))
    );
    // 持ち主が見て取り込むと決めたら通す
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", true, false).unwrap(),
        Prepared::Ready { rebased: false }
    );
    assert!(is_workflow(".GitHub/Workflows/x.yml") && !is_workflow("docs/.github/workflows/x.yml"));
}

#[tokio::test]
async fn 見てからのリポジトリは承認を待ち_push後に裏でworktreeとブランチを消す() {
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
    assert_ne!(origin_head(&r), before);
    // push のあと、裏で worktree とブランチを消す（2026-12-04 持ち主の決定。HEAD が push したコミットのままで変更がないので消す）
    let mut cleaned = None;
    for _ in 0..200 {
        let ev = st.store.task_events(&t.id).unwrap();
        if let Some((_, _, b)) = ev.iter().rev().find(|(_, k, _)| k == "cleaned") {
            cleaned = Some(b.clone());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let cleaned = cleaned.expect("後片付けの記録が出る");
    assert_eq!(cleaned["worktreeRemoved"], true, "{cleaned}");
    let saved = st.store.task(&t.id).unwrap().unwrap();
    assert!(saved.worktree.is_none());
    assert_eq!(saved.status, "done");
    assert!(!r.wt.exists());
    let remaining_branch = git::run(&repo_path, &["branch", "--list", "altair/m1"]).unwrap();
    assert!(
        remaining_branch.trim().is_empty(),
        "後片付けのあともブランチが残っています: {remaining_branch}"
    );
    // 消したあとに「捨てる」を押しても、終わりのままで push の結果の文も残る
    let discarded = super::super::discard(&st, &t.id).await.unwrap();
    assert_eq!(discarded.status, "done");
    assert!(
        discarded.result.contains("push しました"),
        "{}",
        discarded.result
    );
    let ev = st.store.task_events(&t.id).unwrap();
    let (_, _, body) = ev.iter().rev().find(|(_, k, _)| k == "discarded").unwrap();
    assert_eq!(body["worktreeRemoved"], false);
    assert_eq!(body["after"], "done");
    // もう一度は取り込めない
    assert!(matches!(
        approve(&st, &t.id).await,
        Err(WorkError::Refused(_))
    ));
}

#[test]
fn push済みでもheadが進んだか変更があればworktreeを消さない() {
    let r = repos();
    std::fs::write(r.wt.join("mine.txt"), "a\n").unwrap();
    commit(&r.wt, "足す");
    let head = git::run(&r.wt, &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(cleanup_blocker(&r.w, &head), None);
    // 追跡しているファイルの変更・git が知らないファイルがあれば残す
    std::fs::write(r.wt.join("mine.txt"), "b\n").unwrap();
    assert!(cleanup_blocker(&r.w, &head).is_some());
    git::run(&r.wt, &["checkout", "--", "mine.txt"]).unwrap();
    std::fs::write(r.wt.join("new.txt"), "x\n").unwrap();
    assert!(cleanup_blocker(&r.w, &head).is_some());
    std::fs::remove_file(r.wt.join("new.txt")).unwrap();
    // push のあとにコミットが進んでいたら残す
    std::fs::write(r.wt.join("later.txt"), "c\n").unwrap();
    commit(&r.wt, "あと");
    assert!(
        cleanup_blocker(&r.w, &head)
            .unwrap()
            .contains("push したコミットと違う")
    );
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
        prepare(&r.w, "main", &base, "t", "t1", false, false).unwrap(),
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
        prepare(&wt, "main", &base, "t", "t1", false, false).unwrap(),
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

/// 作業の履歴（origin の main から先）に merge のコミットがないか
fn linear(r: &Repos) -> bool {
    git::run_wt(&r.w, &["rev-list", "--merges", "FETCH_HEAD..HEAD"])
        .unwrap()
        .trim()
        .is_empty()
}

#[test]
fn 衝突したら印つきで残してエージェントに直させ_直したら1つにまとめて最新の上に置く() {
    let r = repos();
    std::fs::write(r.other.join("README.md"), "# ほかの人\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    std::fs::write(r.wt.join("README.md"), "# 作業\n").unwrap();
    commit(&r.wt, "作業の変更");
    std::fs::write(r.wt.join("mine.txt"), "m\n").unwrap();
    commit(&r.wt, "作業の変更 2");
    // 直させる形：最新を merge した途中で、印つきで残る
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Resolve(vec!["README.md".into()])
    );
    let text = std::fs::read_to_string(r.wt.join("README.md")).unwrap();
    assert!(
        text.contains("<<<<<<< ") && text.contains(">>>>>>> "),
        "{text}"
    );
    assert_eq!(conflict_markers(&r.w), vec!["README.md".to_string()]);
    // 印が残っている間は、もう一度取り込もうとしても、印ごとコミットしない
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Resolve(vec!["README.md".into()])
    );
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
        Prepared::Blocked(Blocked::Conflict(vec!["README.md".into()]))
    );
    // エージェントが直した（git は使わない）
    std::fs::write(r.wt.join("README.md"), "# ほかの人と作業\n").unwrap();
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Ready { rebased: false }
    );
    assert!(linear(&r), "merge のコミットを残さない");
    let parent = git::run_wt(&r.w, &["rev-parse", "HEAD^"]).unwrap();
    assert_eq!(
        parent.trim(),
        origin_head(&r),
        "最新の main の上の 1 つのコミット"
    );
    let msg = git::run_wt(&r.w, &["log", "-1", "--format=%B"]).unwrap();
    assert!(msg.starts_with("作業の変更（ほか 1 件）"), "{msg}");
    let head = push(&r.w, "main").unwrap();
    assert_eq!(origin_head(&r), head);
    assert_eq!(
        std::fs::read_to_string(r.wt.join("README.md")).unwrap(),
        "# ほかの人と作業\n"
    );
    assert!(r.wt.join("mine.txt").is_file());
}

#[test]
fn 直したあとでmainがまた進んでも_同じ衝突をくり返さない() {
    let r = repos();
    std::fs::write(r.other.join("README.md"), "# ほかの人\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    std::fs::write(r.wt.join("README.md"), "# 作業\n").unwrap();
    commit(&r.wt, "作業の変更");
    assert!(matches!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Resolve(_)
    ));
    std::fs::write(r.wt.join("README.md"), "# 合わせた\n").unwrap();
    // 直したものを Altair がコミットした（merge のコミット）あとで、ほかの人がさらに別のファイルを進めた
    git::run(&r.wt, &["add", "-A"]).unwrap();
    let mut a: Vec<&str> = WHO.to_vec();
    a.extend(["commit", "--quiet", "--no-edit"]);
    git::run(&r.wt, &a).unwrap();
    std::fs::write(r.other.join("other.txt"), "o\n").unwrap();
    commit(&r.other, "ほかの人の変更 2");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    // 前は rebase が merge を捨てて元のコミットを積み直し、README でまた衝突していた
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Ready { rebased: true }
    );
    assert!(linear(&r));
    assert_eq!(
        std::fs::read_to_string(r.wt.join("README.md"))
            .unwrap()
            .replace('\r', ""),
        "# 合わせた\n"
    );
    assert!(r.wt.join("other.txt").is_file());
    let head = push(&r.w, "main").unwrap();
    assert_eq!(origin_head(&r), head);
}

#[test]
fn コミットを1つずつ積むと衝突してもまとめれば通るなら_止めずに1つにまとめる() {
    let r = repos();
    let original = std::fs::read_to_string(r.wt.join("README.md")).unwrap();
    std::fs::write(r.other.join("README.md"), "# ほかの人\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    // 途中で README を変えて、あとで元に戻した（最後の形は README を変えていない）
    std::fs::write(r.wt.join("README.md"), "# 途中\n").unwrap();
    commit(&r.wt, "途中の変更");
    std::fs::write(r.wt.join("README.md"), &original).unwrap();
    std::fs::write(r.wt.join("mine.txt"), "m\n").unwrap();
    commit(&r.wt, "元に戻して別のファイル");
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
        Prepared::Ready { rebased: true }
    );
    assert!(linear(&r));
    assert_eq!(
        std::fs::read_to_string(r.wt.join("README.md"))
            .unwrap()
            .replace('\r', ""),
        "# ほかの人\n"
    );
    assert!(r.wt.join("mine.txt").is_file());
}

#[test]
fn 衝突を直させる頼みは_ファイルを並べてgitを使わせない() {
    let t = resolve_request("main", &["web/a.css".into(), "web/b.tsx".into()]);
    assert!(
        t.contains("- web/a.css") && t.contains("- web/b.tsx"),
        "{t}"
    );
    assert!(
        t.contains("git のコマンド") && t.contains("使わないでください"),
        "{t}"
    );
    assert!(t.contains("<<<<<<<"), "{t}");
}

#[test]
fn 印の出ない衝突は直させずに止め_途中の形で残さない() {
    let r = repos();
    // ほかの人は README を消し、作業は README を変えた（消した・変えたの衝突は印が出ない）
    git::run(&r.other, &["rm", "--quiet", "README.md"]).unwrap();
    commit(&r.other, "README を消す");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    std::fs::write(r.wt.join("README.md"), "# 作業\n").unwrap();
    commit(&r.wt, "作業の変更");
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Blocked(Blocked::Conflict(vec!["README.md".into()]))
    );
    assert!(!merging(&r.w), "merge の途中で残さない");
}

#[test]
fn エージェントが印ごとコミットしても_足した行の印を見つけてpushしない() {
    let r = repos();
    std::fs::write(r.other.join("README.md"), "# ほかの人\n").unwrap();
    commit(&r.other, "ほかの人の変更");
    git::run(&r.other, &["push", "--quiet", "origin", "main"]).unwrap();
    std::fs::write(r.wt.join("README.md"), "# 作業\n").unwrap();
    commit(&r.wt, "作業の変更");
    assert!(matches!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Resolve(_)
    ));
    // 決まりを破って、印を残したまま自分で merge をコミットした
    git::run(&r.wt, &["add", "-A"]).unwrap();
    let mut a: Vec<&str> = WHO.to_vec();
    a.extend(["commit", "--quiet", "--no-edit"]);
    git::run(&r.wt, &a).unwrap();
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, true).unwrap(),
        Prepared::Resolve(vec!["README.md".into()])
    );
    assert_eq!(
        prepare(&r.w, "main", &r.base, "t", "t1", false, false).unwrap(),
        Prepared::Blocked(Blocked::Conflict(vec!["README.md".into()]))
    );
}

#[test]
fn もとから印のような行があるファイルは_衝突の残りと数えない() {
    assert_eq!(
        marker_lines("a\n<<<<<<< HEAD\nb\n>>>>>>> x\n  <<<<<<< not\n"),
        2
    );
    assert_eq!(marker_lines("<<<<<<<<< too many\n"), 0);
}
