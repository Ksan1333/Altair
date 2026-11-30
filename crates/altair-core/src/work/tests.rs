use super::*;
use crate::db::{Store, sample_repo};
use crate::opencode::{LaunchPlan, OpenCode};
use crate::settings::Settings;

fn app_with(dir: &Path, destination: &str) -> (Shared, Repo) {
    let st = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, None);
    let repo_dir = crate::git::tests::sample_repo(dir);
    let repo = st.store.add_repo(&Repo { destination: destination.into(), ..sample_repo(&repo_dir.to_string_lossy()) }).unwrap();
    st.set_work_root(dir.join("work"));
    (st, repo)
}

fn req(repo: &Repo) -> EditRequest {
    EditRequest { repo_id: repo.id.clone(), title: "[題名]".into(), goal: "README を直す".into(), model: None, limit_yen: None }
}

#[tokio::test]
async fn 送り先がローカルだけのリポジトリは外部のモデルに頼まず_作業も作らない() {
    let dir = tempfile::tempdir().unwrap();
    for dest in ["local", "no_retention"] {
        let (st, repo) = app_with(dir.path(), dest);
        let e = start_edit(&st, req(&repo)).await.unwrap_err();
        assert!(matches!(&e, WorkError::Refused(m) if m.contains("deepseek")), "{e}");
        assert!(st.store.tasks(None, None).unwrap().is_empty());
        std::fs::remove_dir_all(dir.path().join("repo")).unwrap();
    }
}

#[tokio::test]
async fn 料金表にないモデル_知らないプロバイダー_長すぎる題名は断る() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    for (model, word) in [("deepseek/unknown", "料金表"), ("ollama/x", "まだ使えません"), ("flash", "プロバイダー/モデル")] {
        let e = start_edit(&st, EditRequest { model: Some(model.into()), ..req(&repo) }).await.unwrap_err();
        assert!(e.to_string().contains(word), "{model}: {e}");
    }
    let e = start_edit(&st, EditRequest { title: "x".repeat(101), ..req(&repo) }).await.unwrap_err();
    assert!(e.to_string().contains("題名"));
    let e = start_edit(&st, EditRequest { repo_id: "none".into(), ..req(&repo) }).await.unwrap_err();
    assert!(matches!(e, WorkError::NotFound(_)));
}

#[tokio::test]
async fn opencodeを起こせなければ作業は失敗で残り_worktreeは作ってある() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let plan = LaunchPlan {
        bin: dir.path().join("none.exe"),
        root: dir.path().join("oc"),
        shell: Some(dir.path().join("bash.exe")),
        bin_dir: None,
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(), run_as: None, source_bin_dir: None,
    };
    st.set_opencode(Some(OpenCode::new(&st, plan)));
    let e = start_edit(&st, req(&repo)).await.unwrap_err();
    assert!(matches!(&e, WorkError::Failed(m) if m.contains("見つかりません")), "{e}");
    let t = &st.store.tasks(None, None).unwrap()[0];
    assert_eq!((t.status.as_str(), t.limit_yen), ("failed", Some(300)));
    let wt = PathBuf::from(t.worktree.as_deref().unwrap());
    assert!(wt.join("README.md").is_file());
    assert!(t.branch.as_deref().unwrap().starts_with("altair/"));
    assert_eq!(st.store.task_events(&t.id).unwrap().last().unwrap().1, "failed");
    // 捨てると worktree とブランチを消し、作業は残る
    let t2 = discard(&st, &t.id).await.unwrap();
    assert!(!wt.exists());
    assert_eq!((t2.status.as_str(), t2.worktree), ("canceled", None));
}

#[test]
fn 作業の場所の名前は短く_重ならない() {
    assert_eq!(slug("Exit Interview!"), "ExitInterview");
    assert_eq!(slug("日本語"), "repo");
    assert_eq!(short_id("0193a4b2-7c1d-7e2f-8a9b-0c1d2e3f4a5b"), "2e3f4a5b");
}

#[test]
fn systemにaltairの決まりとagents_mdを入れる() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "# [リポジトリの決まり]\n").unwrap();
    let repo = sample_repo("C:/r");
    let s = system_text(&repo, dir.path(), "altair/12345678", None);
    assert!(s.contains("altair/12345678") && s.contains("push・tag・Release はしません") && s.contains("`npm run check`"));
    assert!(s.ends_with("# [リポジトリの決まり]\n"));
    assert!(!s.contains("共通のルール"));

    // 共通ルールは、Altair の決まりのあと・リポジトリの AGENTS.md の前に入れ、push などは Altair がすると添える
    let s = system_text(&repo, dir.path(), "altair/12345678", Some("# [共通ルールの見本]\n"));
    let (a, b) = (s.find("[共通ルールの見本]").unwrap(), s.find("[リポジトリの決まり]").unwrap());
    assert!(a < b);
    assert!(s.contains("Altair と持ち主が行うので、あなたはしません"));
    assert_eq!(read_common_rules(None), None);
    assert_eq!(read_common_rules(Some(&dir.path().join("none.md"))), None);
}

#[test]
fn 出来事で作業の状態を進める() {
    let st = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, None);
    let t = st.store.insert_task(&Task { title: "t".into(), assignee: "altair".into(), status: "running".into(), ..Default::default() }).unwrap();
    let ev = |kind: &str, props: serde_json::Value| Event { directory: "/w".into(), kind: kind.into(), props };
    on_event(&st, &t.id, &ev("permission.asked", json!({})));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "approval");
    on_event(&st, &t.id, &ev("permission.replied", json!({})));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "running");
    on_event(&st, &t.id, &ev("session.error", json!({ "error": { "data": { "message": "上限" } } })));
    on_event(&st, &t.id, &ev("session.idle", json!({})));
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!((got.status.as_str(), got.result.as_str()), ("failed", "上限"));
}

#[test]
fn 確認に続けて2回落ちたら止めて聞き_通れば数え直す() {
    assert_eq!(next_after_check(false, 0), (Next::Fix, 1));
    assert_eq!(next_after_check(false, 1), (Next::Stuck, 2));
    assert_eq!(next_after_check(true, 1), (Next::Done, 0));
}

#[test]
fn 計画は最後のモデルの文を取り出す() {
    let m = json!([
        { "info": { "role": "user" }, "parts": [{ "type": "text", "text": "頼み" }] },
        { "info": { "role": "assistant" }, "parts": [{ "type": "text", "text": "1. README.md を変える" }, { "type": "tool" }, { "type": "text", "text": "2. 確かめる" }] },
        { "info": { "role": "assistant" }, "parts": [{ "type": "step-finish" }] },
    ]);
    assert_eq!(last_assistant_text(&m), "1. README.md を変える\n2. 確かめる");
    assert_eq!(last_assistant_text(&json!([])), "");
    let p = plan_request(" README を直す ", "npm run check");
    assert!(p.contains("`npm run check` が通ること") && p.ends_with("README を直す") && p.contains("まだファイルは変えません"));
}

#[tokio::test]
async fn 計画の承認待ちでない作業には答えられず_止めて聞いていない作業はやり直せない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = st
        .store
        .insert_task(&Task { title: "t".into(), assignee: "altair".into(), repo_id: Some(repo.id.clone()), status: "running".into(), model: "deepseek/deepseek-flash".into(), ..Default::default() })
        .unwrap();
    assert!(matches!(answer_plan(&st, &t.id, true, None).await, Err(WorkError::Refused(_))));
    assert!(matches!(retry(&st, &t.id, None).await, Err(WorkError::Refused(_))));
    st.store.set_task_status(&t.id, "plan", &[], None).unwrap();
    // 直してほしい点を書かずに「直す」は断る
    let e = answer_plan(&st, &t.id, false, Some("  ")).await.unwrap_err();
    assert!(e.to_string().contains("直してほしい点"));
    // 止めて聞いている作業でも、料金表にないモデルではやり直さない
    st.store.set_task_status(&t.id, "stuck", &[], None).unwrap();
    let e = retry(&st, &t.id, Some("deepseek/unknown")).await.unwrap_err();
    assert!(e.to_string().contains("料金表"));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "stuck");
}

#[tokio::test]
async fn モデルが手を止めたら_計画中は計画を読み_実行中は確認に進む() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let ev = |kind: &str| Event { directory: "/w".into(), kind: kind.into(), props: json!({}) };
    let mk = |status: &str| {
        st.store.insert_task(&Task { title: "t".into(), assignee: "altair".into(), repo_id: Some(repo.id.clone()), status: status.into(), worktree: Some("/w".into()), oc_session: Some("s".into()), ..Default::default() }).unwrap()
    };
    // OpenCode がない（試験）ので、計画を読めず・確認を回せず失敗になる。状態が進んだことを見る
    let planning = mk("planning");
    on_event(&st, &planning.id, &ev("session.idle"));
    let running = mk("running");
    on_event(&st, &running.id, &ev("session.idle"));
    assert_eq!(st.store.task(&running.id).unwrap().unwrap().status, "checking");
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    for id in [&planning.id, &running.id] {
        let t = st.store.task(id).unwrap().unwrap();
        assert_eq!((t.status.as_str(), t.result.as_str()), ("failed", "OpenCode を使えません"), "{id}");
    }
    // 確認のコマンドがないリポジトリは、モデルが終わったら終わり
    let mut r = repo.clone();
    r.check_command = String::new();
    st.store.update_repo(&r).unwrap();
    let t = mk("running");
    on_event(&st, &t.id, &ev("session.idle"));
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(got.status, "done");
    assert!(got.result.contains("確かめていません"));
}

#[tokio::test]
async fn 作業用ユーザーで動かすときは写しからworktreeを作る() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    st.set_mirror_root(Some(dir.path().join("work-root").join("repos")));
    let plan = LaunchPlan {
        bin: dir.path().join("none.exe"),
        root: dir.path().join("oc"),
        shell: Some(dir.path().join("bash.exe")),
        bin_dir: None,
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
    };
    st.set_opencode(Some(OpenCode::new(&st, plan)));
    let _ = start_edit(&st, req(&repo)).await.unwrap_err();
    let t = &st.store.tasks(None, None).unwrap()[0];
    // 計画を先に書かせる設定（既定）なので、計画中で始めて失敗した
    assert_eq!(st.store.task_events(&t.id).unwrap().last().unwrap().1, "failed");
    let mirror = dir.path().join("work-root").join("repos").join(&repo.id);
    assert!(mirror.join("HEAD").is_file());
    // worktree の .git は写しを指す（元の clone は指さない）
    let gitfile = std::fs::read_to_string(PathBuf::from(t.worktree.as_deref().unwrap()).join(".git")).unwrap();
    assert!(gitfile.replace('\\', "/").contains("work-root/repos"), "{gitfile}");
    discard(&st, &t.id).await.unwrap();
}
