use super::*;
use crate::db::{Store, add_task};
use crate::settings::Settings;

fn app() -> Shared {
    AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    )
}

fn ev(kind: &str, props: Value) -> Event {
    Event {
        directory: "C:/work/t1".into(),
        kind: kind.into(),
        props,
    }
}

#[test]
fn 起動の行から127の0の0の1のurlだけを読む() {
    assert_eq!(
        listening_url("opencode server listening on http://127.0.0.1:4096").as_deref(),
        Some("http://127.0.0.1:4096")
    );
    assert_eq!(
        listening_url("INFO listening on http://127.0.0.1:51234/ ok").as_deref(),
        Some("http://127.0.0.1:51234")
    );
    assert_eq!(listening_url("listening on http://0.0.0.0:4096"), None);
    assert_eq!(listening_url("listening on http://127.0.0.1:"), None);
    assert_eq!(listening_url("starting"), None);
}

#[test]
fn 承認の要求を作業に結びつけて記録し_答えが届いたら書く() {
    let st = app();
    add_task(&st.store, "t1", "[作業]", Some("ses_1"), None);
    let asked = json!({
        "id": "per_1", "sessionID": "ses_1", "permission": "bash", "patterns": ["node -e"],
        "metadata": { "command": "node -e 1", "output": "長い中身は書かない" }, "always": ["node *"],
    });
    handle_event(&st, &ev("permission.asked", asked.clone()));
    handle_event(&st, &ev("permission.asked", asked));
    let p = st.store.pending_approvals().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(
        (
            p[0].task_id.as_deref(),
            p[0].kind.as_str(),
            p[0].oc_session.as_deref()
        ),
        (Some("t1"), "bash", Some("ses_1"))
    );
    assert_eq!(
        p[0].body,
        json!({ "directory": "C:/work/t1", "patterns": ["node -e"], "command": "node -e 1" })
    );
    assert_eq!(st.store.task_events("t1").unwrap()[0].1, "approval.asked");

    handle_event(
        &st,
        &ev(
            "permission.replied",
            json!({ "sessionID": "ses_1", "requestID": "per_1", "reply": "reject" }),
        ),
    );
    let a = st.store.approval(p[0].id).unwrap().unwrap();
    assert_eq!(
        (a.status.as_str(), a.decided_by.as_deref()),
        ("rejected", Some("opencode"))
    );
}

#[test]
fn 作業に結びつかないセッションの承認も記録し_作業の終わりと失敗は作業の記録に書く() {
    let st = app();
    add_task(&st.store, "t1", "[作業]", Some("ses_1"), None);
    handle_event(
        &st,
        &ev(
            "permission.asked",
            json!({ "id": "per_9", "sessionID": "ses_other", "permission": "webfetch", "metadata": { "url": "https://example.com/" } }),
        ),
    );
    let p = st.store.pending_approvals().unwrap();
    assert_eq!(
        (p[0].task_id.as_deref(), p[0].body["url"].as_str()),
        (None, Some("https://example.com/"))
    );

    let error = json!({ "sessionID": "ses_1", "error": { "name": "APIError", "data": { "message": "上限に達しました", "statusCode": 402 } } });
    handle_event(&st, &ev("session.error", error));
    handle_event(&st, &ev("session.idle", json!({ "sessionID": "ses_1" })));
    handle_event(
        &st,
        &ev("session.idle", json!({ "sessionID": "ses_other" })),
    );
    let kinds: Vec<_> = st
        .store
        .task_events("t1")
        .unwrap()
        .into_iter()
        .map(|(_, k, b)| (k, b))
        .collect();
    assert_eq!(
        kinds[0],
        (
            "session.error".into(),
            json!({ "name": "APIError", "message": "上限に達しました" })
        )
    );
    assert_eq!(kinds[1].0, "session.idle");
    assert_eq!(kinds.len(), 2);
}

#[tokio::test]
async fn exeがなければ起こさず_理由を様子に出す() {
    let st = app();
    let dir = tempfile::tempdir().unwrap();
    let plan = LaunchPlan {
        bin: dir.path().join("nothing.exe"),
        root: dir.path().join("opencode"),
        shell: Some(dir.path().join("bash.exe")),
        bin_dir: None,
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    let oc = OpenCode::new(&st, plan);
    assert_eq!(oc.status(), Status::Stopped);
    let e = oc.ensure().await.unwrap_err();
    assert!(e.contains("見つかりません"), "{e}");
    assert!(matches!(oc.status(), Status::Failed { .. }));
    assert_eq!(
        serde_json::to_value(oc.status()).unwrap()["state"],
        "failed"
    );
}

#[test]
fn 作業用ユーザーで起こすときは作業の場所に写した_exe_とデータを使う() {
    let data = Path::new(r"C:\data\Altair");
    let work = Path::new(r"C:\AltairWork");
    let plan = LaunchPlan {
        bin: default_bin(data),
        root: data.join("opencode"),
        shell: None,
        bin_dir: default_bin(data).parent().map(Path::to_path_buf),
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    }
    .as_work_user("altair-work", work);
    assert_eq!(plan.run_as.as_deref(), Some("altair-work"));
    assert_eq!(
        plan.source_bin_dir,
        default_bin(data).parent().map(Path::to_path_buf)
    );
    assert_eq!(plan.bin_dir.as_deref(), Some(work.join("bin").as_path()));
    assert!(plan.bin.starts_with(work.join("bin")));
    assert_eq!(plan.root, work.join("opencode"));
    assert_eq!(work_layout::worktrees(work), work.join("wt"));
    assert_eq!(work_layout::mirrors(work), work.join("repos"));
}

#[tokio::test]
async fn 確認のコマンドを作業の場所で回し_終了コードと出力を返す() {
    let Some(shell) = env::git_bash_path() else {
        return;
    };
    let st = app();
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let plan = LaunchPlan {
        bin: dir.path().join("x"),
        root: dir.path().join("oc"),
        shell: Some(shell),
        bin_dir: None,
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    let oc = OpenCode::new(&st, plan);
    let ok = oc.run_check(&wt, "echo 通った; pwd").await.unwrap();
    assert!(ok.passed && ok.code == Some(0) && !ok.timed_out, "{ok:?}");
    assert!(
        ok.tail.contains("通った") && ok.tail.contains("/wt"),
        "{}",
        ok.tail
    );
    let ng = oc.run_check(&wt, "echo 落ちた >&2; exit 3").await.unwrap();
    assert!(!ng.passed && ng.code == Some(3));
    assert!(ng.tail.contains("落ちた"), "{}", ng.tail);
    // 台本は終わったら消す
    assert_eq!(
        std::fs::read_dir(dir.path().join("oc").join("checks"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn exe_の写しは変わったものだけ写す() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    std::fs::create_dir_all(from.join("sub")).unwrap();
    std::fs::write(from.join("opencode.exe"), "a").unwrap();
    std::fs::write(from.join("rg.exe"), "b").unwrap();
    assert_eq!(sync_bin(&from, &to).unwrap(), 2);
    assert_eq!(sync_bin(&from, &to).unwrap(), 0);
    std::fs::write(from.join("rg.exe"), "bb").unwrap();
    assert_eq!(sync_bin(&from, &to).unwrap(), 1);
    assert_eq!(std::fs::read_to_string(to.join("rg.exe")).unwrap(), "bb");
    assert!(!to.join("sub").exists());
}

#[tokio::test]
async fn 動いていないときの答えは_もう答えられないとして記録する() {
    let st = app();
    let dir = tempfile::tempdir().unwrap();
    let plan = LaunchPlan {
        bin: dir.path().join("x"),
        root: dir.path().into(),
        shell: None,
        bin_dir: None,
        providers: vec![],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    let oc = OpenCode::new(&st, plan);
    let id = st
        .store
        .add_approval(
            None,
            Some("s"),
            "per_1",
            "bash",
            &json!({ "directory": "/w" }),
        )
        .unwrap()
        .unwrap();
    let a = st.store.approval(id).unwrap().unwrap();
    assert_eq!(
        oc.reply(&a, Reply::Once, None, "この PC").await,
        Err(ReplyError::Gone)
    );
    assert_eq!(st.store.approval(id).unwrap().unwrap().status, "dropped");
    assert_eq!(
        oc.reply(&a, Reply::Reject, None, "この PC").await,
        Err(ReplyError::Decided)
    );
}

#[test]
fn 聞き返しの要求を問いとして記録し_作業を止めて聞く_答えが届いたら書く() {
    let st = app();
    add_task(&st.store, "t1", "[作業]", Some("ses_1"), None);
    st.store
        .set_task_status("t1", "running", &["todo", "running", "planning"], None)
        .unwrap();
    let asked = json!({
        "id": "que_1", "sessionID": "ses_1",
        "questions": [{ "question": "どの画面に足しますか", "header": "画面", "options": [{ "label": "設定", "description": "" }, { "label": "ホーム", "description": "" }] }],
        "tool": { "messageID": "m", "callID": "c" },
    });
    handle_event(&st, &ev("question.asked", asked.clone()));
    handle_event(&st, &ev("question.asked", asked));
    let p = st.store.pending_approvals().unwrap();
    assert_eq!(p.len(), 1, "同じ要求は 1 つだけ");
    assert_eq!(p[0].kind, "question");
    assert_eq!(p[0].body["text"], "どの画面に足しますか（設定・ホーム）");
    assert_eq!(p[0].body["from"], "running");
    assert_eq!(p[0].body["source"], "tool");
    let t = st.store.task("t1").unwrap().unwrap();
    assert_eq!(t.status, "stuck");
    assert!(t.result.contains("どの画面に足しますか"), "{}", t.result);
    let ev_kinds: Vec<String> = st
        .store
        .task_events("t1")
        .unwrap()
        .into_iter()
        .map(|(_, k, _)| k)
        .collect();
    assert!(ev_kinds.contains(&"question.asked".to_string()));
    assert_eq!(
        crate::work::last_why(&st, "t1").as_deref(),
        Some("question")
    );
    // 止めて聞いている知らせは question.asked で 1 回だけ（stuck では出さない）
    let n = crate::notify::from_event(
        1,
        "t1",
        "[作業]",
        "",
        "question.asked",
        &json!({ "question": "どれ？" }),
    )
    .unwrap();
    assert!(n.body.contains("どれ？"));
    assert!(
        crate::notify::from_event(
            2,
            "t1",
            "[作業]",
            "",
            "stuck",
            &json!({ "why": "question" })
        )
        .is_none()
    );

    handle_event(
        &st,
        &ev(
            "question.replied",
            json!({ "sessionID": "ses_1", "requestID": "que_1", "answers": [["設定"]] }),
        ),
    );
    assert_eq!(
        st.store.approval(p[0].id).unwrap().unwrap().status,
        "answered"
    );
}
