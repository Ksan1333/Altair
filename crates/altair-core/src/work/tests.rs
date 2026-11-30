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
