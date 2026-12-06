use super::*;
use crate::db::{Store, sample_repo};
use crate::opencode::{LaunchPlan, OpenCode};
use crate::settings::Settings;

fn app_with(dir: &Path, destination: &str) -> (Shared, Repo) {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let repo_dir = crate::git::tests::sample_repo(dir);
    let repo = st
        .store
        .add_repo(&Repo {
            destination: destination.into(),
            ..sample_repo(&repo_dir.to_string_lossy())
        })
        .unwrap();
    st.set_work_root(dir.join("work"));
    (st, repo)
}

fn req(repo: &Repo) -> EditRequest {
    EditRequest {
        repo_id: repo.id.clone(),
        title: "[題名]".into(),
        goal: "README を直す".into(),
        limit_yen: None,
        limit_min: None,
        start: Start::Now,
        after: None,
        conversation_id: None,
        model: None,
    }
}

#[tokio::test]
async fn 予約した作業は順番待ちで置き_時刻が来たら始め_止めるとやめる() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let later = crate::now_ms() + 3_600_000;
    // OpenCode がなくても予約はできる（worktree はまだ作らない）
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(later),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (t.status.as_str(), t.start_at_ms, t.worktree.as_deref()),
        ("queued", Some(later), None)
    );
    assert!(t.result.contains("に始めます"), "{}", t.result);
    // 時刻の前は始めない
    assert_eq!(sched_tick(&st, later - 1).await, 0);
    // 時刻が来たら始める（ここでは OpenCode がないので失敗になる）
    assert_eq!(sched_tick(&st, later).await, 1);
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(got.status, "failed", "{}", got.result);
    assert!(matches!(
        start_now(&st, &t.id).await,
        Err(WorkError::Refused(_))
    ));
    // 順番待ちを止めるとやめる
    let t2 = start_edit(
        &st,
        EditRequest {
            start: Start::At(later),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(interrupt(&st, &t2.id).await.unwrap().status, "canceled");
    // 8 日先は断る
    let e = start_edit(
        &st,
        EditRequest {
            start: Start::At(crate::now_ms() + 8 * 86_400_000),
            ..req(&repo)
        },
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("7 日"));
}

#[tokio::test]
async fn 今すぐは空き時間帯に回さず予約にしない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    // OpenCode がなくても、「今すぐ」は順番待ち（予約）にせず、その場で断る。
    // 前の版は混む時間帯（平日 10〜13 時・15〜19 時）だと空き時間帯まで待つ予約にしていた（2026-12-02 修正）
    let e = start_edit(&st, req(&repo)).await.unwrap_err();
    assert!(
        matches!(&e, WorkError::Refused(m) if m.contains("OpenCode")),
        "{e}"
    );
    assert!(
        st.store.tasks(None, None).unwrap().is_empty(),
        "予約を作らない"
    );
}

#[tokio::test]
async fn 送り先がローカルだけのリポジトリは外部のモデルに頼まず_作業も作らない() {
    let dir = tempfile::tempdir().unwrap();
    for dest in ["local", "no_retention"] {
        let (st, repo) = app_with(dir.path(), dest);
        // 作業に使えるローカルのモデルがなければ、外のモデルにも頼まず断る
        let e = start_edit(&st, req(&repo)).await.unwrap_err();
        assert!(
            matches!(&e, WorkError::Refused(m) if m.contains("ローカルのモデル")),
            "{e}"
        );
        assert!(st.store.tasks(None, None).unwrap().is_empty());
        // 外のモデルは、名指ししても（やり直しの道でも）使わない
        let e = super::check_model(&st, &repo, "deepseek/deepseek-flash").unwrap_err();
        assert!(e.to_string().contains("deepseek"), "{e}");
        std::fs::remove_dir_all(dir.path().join("repo")).unwrap();
    }
}

#[tokio::test]
async fn 送り先がローカルだけなら準備したローカルのモデルで作業を作り_選んだわけを残す() {
    use crate::ai::capability::{Fact, ModelCaps, Source};
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "local");
    // 窓の足りないもの（Ollama の既定 4096）と、準備した派生モデル（道具を試して通った・32k）
    for (id, ctx, tools) in [
        ("local/qwen3:8b", 4096, Source::Provider),
        ("local/altair-qwen3_8b:32k", 32_768, Source::Probe),
    ] {
        let m = ModelCaps {
            tool_calling: Fact::known(true, tools, Some(1)),
            context_tokens: Fact::known(ctx, Source::Provider, Some(1)),
            ..ModelCaps::new(id)
        };
        st.store.put_model_caps(&m, tools, 1).unwrap();
    }
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(crate::now_ms() + 3_600_000),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(t.model, "local/altair-qwen3_8b:32k");
    let ev = st.store.task_events(&t.id).unwrap();
    let (_, _, b) = ev
        .iter()
        .find(|(_, k, _)| k == "model.selected")
        .expect("選んだわけを残す");
    assert_eq!(b["model"], "local/altair-qwen3_8b:32k");
    assert!(b["why"].as_str().unwrap().contains("ローカル"));
    // 窓の足りないローカルのモデルは、名指ししても作業に使わない
    let e = super::check_model(&st, &repo, "local/qwen3:8b").unwrap_err();
    assert!(e.to_string().contains("窓の長さ"), "{e}");
}

#[tokio::test]
async fn 料金表にないモデル_知らないプロバイダー_長すぎる題名は断る() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    // 作業のモデルは選べない（2026-12-04）が、承認つきのやり直し（retry）で渡すモデルは同じ確かめを通る
    for (model, word) in [
        ("deepseek/unknown", "料金表"),
        ("ollama/x", "まだ使えません"),
        ("flash", "プロバイダー/モデル"),
    ] {
        let e = super::check_model(&st, &repo, model).unwrap_err();
        assert!(e.to_string().contains(word), "{model}: {e}");
    }
    let e = start_edit(
        &st,
        EditRequest {
            title: "x".repeat(101),
            ..req(&repo)
        },
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("題名"));
    let e = start_edit(
        &st,
        EditRequest {
            repo_id: "none".into(),
            ..req(&repo)
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(e, WorkError::NotFound(_)));
}

#[tokio::test]
async fn 会話から頼んだ作業は会話を覚え_無い会話は断る() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let conv = st.store.add_conversation("会話", "pc").unwrap();
    let later = crate::now_ms() + 3_600_000;
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(later),
            conversation_id: Some(conv.id.clone()),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(t.conversation_id.as_deref(), Some(conv.id.as_str()));
    assert_eq!(
        st.store.tasks_for_conversation(&conv.id, 20).unwrap()[0].id,
        t.id
    );
    let e = start_edit(
        &st,
        EditRequest {
            start: Start::At(later),
            conversation_id: Some("none".into()),
            ..req(&repo)
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(e, WorkError::NotFound(m) if m.contains("会話")));
}

#[tokio::test]
async fn 会話で頼んだ作業への一言は_一つならその作業に_いくつかなら聞き返す() {
    let dir = tempfile::tempdir().unwrap();
    let (st, _repo) = app_with(dir.path(), "open");
    let conv = st.store.add_conversation("会話", "pc").unwrap();
    // 会話も id も無ければ、どの作業か聞き返す
    let e = super::assist::say_target(&st, "", None, false).unwrap_err();
    assert!(e.contains("どの作業"), "{e}");
    // 会話にまだ作業が無ければ断る
    let e = super::assist::say_target(&st, "", Some(&conv.id), false).unwrap_err();
    assert!(e.contains("動いている作業はありません"), "{e}");
    let one = st
        .store
        .insert_task(&Task {
            title: "[一つの作業]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            conversation_id: Some(conv.id.clone()),
            ..Default::default()
        })
        .unwrap();
    // 動いている作業が 1 つだけなら、そこへ送る
    assert_eq!(
        super::assist::say_target(&st, "", Some(&conv.id), false)
            .unwrap()
            .id,
        one.id
    );
    // 終わった作業は数えない
    st.store
        .insert_task(&Task {
            title: "[終わった作業]".into(),
            assignee: "altair".into(),
            status: "done".into(),
            conversation_id: Some(conv.id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        super::assist::say_target(&st, "", Some(&conv.id), false)
            .unwrap()
            .id,
        one.id
    );
    // 動いている作業が 2 つなら、どれか聞き返す（候補を出す）
    st.store
        .insert_task(&Task {
            title: "[もう一つの作業]".into(),
            assignee: "altair".into(),
            status: "plan".into(),
            conversation_id: Some(conv.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let e = super::assist::say_target(&st, "", Some(&conv.id), false).unwrap_err();
    assert!(
        e.contains("いくつか") && e.contains("[一つの作業]") && e.contains("[もう一つの作業]"),
        "{e}"
    );
    // id を書けば、その作業に送る（会話の外の作業でも）
    let other = st
        .store
        .insert_task(&Task {
            title: "[会話の外]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        super::assist::say_target(&st, &other.id, None, false)
            .unwrap()
            .id,
        other.id
    );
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
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    st.set_opencode(Some(OpenCode::new(&st, plan)));
    let e = start_edit(&st, req(&repo)).await.unwrap_err();
    assert!(
        matches!(&e, WorkError::Failed(m) if m.contains("見つかりません")),
        "{e}"
    );
    let t = &st.store.tasks(None, None).unwrap()[0];
    assert_eq!((t.status.as_str(), t.limit_yen), ("failed", Some(30)));
    let wt = PathBuf::from(t.worktree.as_deref().unwrap());
    assert!(wt.join("README.md").is_file());
    assert!(t.branch.as_deref().unwrap().starts_with("altair/"));
    assert_eq!(
        st.store.task_events(&t.id).unwrap().last().unwrap().1,
        "failed"
    );
    // 止まった作業は Antigravity にも回せる（T6。記録だけ）
    hand_to(&st, &t.id, "[端末名]", Helper::Agy).await.unwrap();
    assert_eq!(
        st.store.task_events(&t.id).unwrap().last().unwrap().1,
        "agy.opened"
    );
    // 止まった作業は Claude に回せる（試験では起動せず、記録だけ）。worktree がなければ・自分の TODO は断る（M4-3）
    hand_to_claude(&st, &t.id, "[端末名]").await.unwrap();
    let ev = st.store.task_events(&t.id).unwrap();
    let last = ev.last().unwrap();
    assert_eq!(
        (last.1.as_str(), last.2["name"].as_str()),
        ("claude.opened", Some("Altair 題名"))
    );
    let todo = st
        .store
        .insert_task(&Task {
            title: "[TODO]".into(),
            assignee: "me".into(),
            status: "todo".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        hand_to_claude(&st, &todo.id, "x").await,
        Err(WorkError::Refused(_))
    ));
    // 捨てると worktree とブランチを消し、作業は残る
    let t2 = discard(&st, &t.id).await.unwrap();
    assert!(!wt.exists());
    assert_eq!((t2.status.as_str(), t2.worktree), ("canceled", None));
}

#[tokio::test]
async fn 送り先がローカルだけのリポジトリの作業は_claude_に回さない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "local");
    let wt = dir.path().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            status: "stuck".into(),
            repo_id: Some(repo.id.clone()),
            worktree: Some(wt.to_string_lossy().into()),
            ..Default::default()
        })
        .unwrap();
    let e = hand_to_claude(&st, &t.id, "x").await.unwrap_err();
    assert!(
        matches!(&e, WorkError::Refused(m) if m.contains("ローカルだけ")),
        "{e}"
    );
    // Antigravity にも回さない（T6）
    let e = hand_to(&st, &t.id, "x", Helper::Agy).await.unwrap_err();
    assert!(
        matches!(&e, WorkError::Refused(m) if m.contains("ローカルだけ") && m.contains("Antigravity")),
        "{e}"
    );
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
    assert!(
        s.contains("altair/12345678")
            && s.contains("push・tag・Release はしません")
            && s.contains("`npm run check`")
    );
    assert!(s.contains("# このリポジトリの AGENTS.md\n\n# [リポジトリの決まり]\n"));
    assert!(!s.contains("# 持ち主の全プロジェクト共通のルール"));
    // その場の状況（2026-12-07）：頭に今日の日付、AGENTS.md のあとにリポジトリの地図
    assert!(s.contains("（日本時間）"));
    let (rules, map) = (
        s.find("# [リポジトリの決まり]").unwrap(),
        s.find("# このリポジトリの地図").unwrap(),
    );
    assert!(rules < map && s.ends_with("- `AGENTS.md`: [リポジトリの決まり]\n\n"));
    // AGENTS.md を必ず読んで従うよう、頭で頼む（2026-12-01 ユーザーの希望）
    assert!(s.contains("必ず従ってください"));
    // AGENTS.md がなければ CLAUDE.md を使う（「@AGENTS.md」だけのものは使わない）
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
    assert!(!system_text(&repo, other.path(), "b", None).contains("# このリポジトリの AGENTS.md"));
    std::fs::write(other.path().join("CLAUDE.md"), "# [CLAUDE の決まり]\n").unwrap();
    assert!(
        system_text(&repo, other.path(), "b", None)
            .contains("# このリポジトリの AGENTS.md\n\n# [CLAUDE の決まり]\n")
    );

    // 共通ルールは、Altair の決まりのあと・リポジトリの AGENTS.md の前に入れ、push などは Altair がすると添える
    let s = system_text(
        &repo,
        dir.path(),
        "altair/12345678",
        Some("# [共通ルールの見本]\n"),
    );
    let (a, b) = (
        s.find("[共通ルールの見本]").unwrap(),
        s.find("[リポジトリの決まり]").unwrap(),
    );
    assert!(a < b);
    assert!(s.contains("Altair と持ち主が行うので、あなたはしません"));
    assert_eq!(read_common_rules(None), None);
    assert_eq!(read_common_rules(Some(&dir.path().join("none.md"))), None);
}

#[test]
fn systemに画面の撮影はエージェントにさせない決まりを入れる() {
    let dir = tempfile::tempdir().unwrap();
    let repo = sample_repo("C:/r");
    let s = system_text(&repo, dir.path(), "altair/12345678", None);
    // 2026-12-04 から、画面を撮るのは確認のコマンドのあとの Altair。モデルは撮影をくり返さない
    assert!(s.contains("変更に関係する画面だけを自動で撮って検査"));
    assert!(s.contains("自分で実行しないでください"));
    assert!(s.contains("画像では未確認"));
    assert!(!s.contains("同じ撮影をくり返さない"));
}

#[test]
fn 画面の不具合は文字だけをモデルに渡す() {
    let s = flow::shots_fix_request(&[
        "pc-work-detail: 文字「説明」のコントラストが 3:1（4.5:1 以上にする）".into(),
        "pc-work-detail: 押せる所「保存」の高さが 40px（48px 以上にする）".into(),
    ]);
    assert!(s.contains("pc-work-detail"));
    assert!(s.contains("コントラスト"));
    assert!(s.contains("48px"));
    assert!(s.contains("git commit"));
    assert!(s.contains("撮影の道具を実行しないでください"));
}

#[test]
fn 出来事で作業の状態を進める() {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let t = st
        .store
        .insert_task(&Task {
            title: "t".into(),
            assignee: "altair".into(),
            status: "running".into(),
            ..Default::default()
        })
        .unwrap();
    let ev = |kind: &str, props: serde_json::Value| Event {
        directory: "/w".into(),
        kind: kind.into(),
        props,
    };
    on_event(&st, &t.id, &ev("permission.asked", json!({})));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "approval");
    on_event(&st, &t.id, &ev("permission.replied", json!({})));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "running");
    on_event(
        &st,
        &t.id,
        &ev(
            "session.error",
            json!({ "error": { "data": { "message": "上限" } } }),
        ),
    );
    on_event(&st, &t.id, &ev("session.idle", json!({})));
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(
        (got.status.as_str(), got.result.as_str()),
        ("failed", "上限")
    );
}

#[test]
fn 確認に続けて3回落ちたら止めて聞き_通れば数え直す() {
    // ふだんのモデルは 3 回で止めて聞く
    assert_eq!(next_after_check(false, 0, false), (Next::Fix, 1));
    assert_eq!(next_after_check(false, 1, false), (Next::Fix, 2));
    assert_eq!(next_after_check(false, 2, false), (Next::Stuck, 3));
    // 承認して上のモデルに替えたら、そこから 2 回で止めて聞く（3+2）
    assert_eq!(next_after_check(false, 0, true), (Next::Fix, 1));
    assert_eq!(next_after_check(false, 1, true), (Next::Stuck, 2));
    // 通れば数え直す
    assert_eq!(next_after_check(true, 2, false), (Next::Done, 0));
    assert_eq!(next_after_check(true, 1, true), (Next::Done, 0));
    // 作業の場所のせいで落ちたら、直させずに止めて聞く
    assert_eq!(
        flow::environment_problem(
            "'pnpm' は、内部コマンドまたは外部コマンド、操作可能なプログラム…"
        ),
        Some("tool")
    );
    assert_eq!(
        flow::environment_problem("Failed to fetch metadata … tcp connect error: (os error 10061)"),
        Some("network")
    );
    assert_eq!(
        flow::environment_problem("fatal: failed to read …/commondir: Permission denied"),
        Some("permission")
    );
    assert_eq!(
        flow::environment_problem("src/a.ts(3,1): error TS2304: Cannot find name 'x'."),
        None
    );
}

#[test]
fn 計画は最後のモデルの文を取り出す() {
    let m = json!([
        { "info": { "role": "user" }, "parts": [{ "type": "text", "text": "頼み" }] },
        { "info": { "role": "assistant" }, "parts": [{ "type": "text", "text": "1. README.md を変える" }, { "type": "tool" }, { "type": "text", "text": "2. 確かめる" }] },
        { "info": { "role": "assistant" }, "parts": [{ "type": "step-finish" }] },
    ]);
    assert_eq!(
        last_assistant_text(&m),
        "1. README.md を変える\n2. 確かめる"
    );
    assert_eq!(last_assistant_text(&json!([])), "");
    let p = plan_request(" README を直す ", "npm run check", false);
    assert!(
        p.contains("`npm run check` が通ること")
            && p.ends_with("README を直す")
            && p.contains("まだファイルは変えません")
    );
}

#[tokio::test]
async fn 計画の承認待ちでない作業には答えられず_止めて聞いていない作業はやり直せない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = st
        .store
        .insert_task(&Task {
            title: "t".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: "running".into(),
            model: "deepseek/deepseek-flash".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        answer_plan(&st, &t.id, true, None).await,
        Err(WorkError::Refused(_))
    ));
    assert!(matches!(
        retry(&st, &t.id, None).await,
        Err(WorkError::Refused(_))
    ));
    st.store.set_task_status(&t.id, "plan", &[], None).unwrap();
    // 直してほしい点を書かずに「直す」は断る
    let e = answer_plan(&st, &t.id, false, Some("  "))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("直してほしい点"));
    // 止めて聞いている作業でも、勧めていないモデルではやり直さない（同じモデルか勧めた上のモデルだけ。2026-12-04）
    st.store.set_task_status(&t.id, "stuck", &[], None).unwrap();
    for m in ["deepseek/unknown", "moonshotai/kimi-k3.1-pro"] {
        let e = retry(&st, &t.id, Some(m)).await.unwrap_err();
        assert!(e.to_string().contains("同じモデル"), "{m}: {e}");
    }
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "stuck");
}

#[tokio::test]
async fn モデルが手を止めたら_計画中は計画を読み_実行中は確認に進む() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let ev = |kind: &str| Event {
        directory: "/w".into(),
        kind: kind.into(),
        props: json!({}),
    };
    let mk = |status: &str| {
        st.store
            .insert_task(&Task {
                title: "t".into(),
                assignee: "altair".into(),
                repo_id: Some(repo.id.clone()),
                status: status.into(),
                worktree: Some("/w".into()),
                oc_session: Some("s".into()),
                ..Default::default()
            })
            .unwrap()
    };
    // OpenCode がない（試験）ので、計画を読めず・確認を回せず失敗になる。状態が進んだことを見る
    let planning = mk("planning");
    on_event(&st, &planning.id, &ev("session.idle"));
    let running = mk("running");
    on_event(&st, &running.id, &ev("session.idle"));
    // 実装のあとの手順（steps.rs）が裏で確認のコマンドへ進める（2026-12-06）
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    for id in [&planning.id, &running.id] {
        let t = st.store.task(id).unwrap().unwrap();
        assert_eq!(
            (t.status.as_str(), t.result.as_str()),
            ("failed", "OpenCode を使えません"),
            "{id}"
        );
    }
    // 確認のコマンドがないリポジトリは、モデルが終わったら終わり
    let mut r = repo.clone();
    r.check_command = String::new();
    st.store.update_repo(&r).unwrap();
    // 終わりの手順（エージェントに頼むもの）は外しておく（OpenCode がないので頼めない）
    st.update_settings(|s| {
        for x in s.steps.list.iter_mut().filter(|x| x.kind == "agent") {
            x.enabled = false;
        }
    })
    .unwrap();
    let t = mk("running");
    on_event(&st, &t.id, &ev("session.idle"));
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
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
        rust_home: None,
    };
    st.set_opencode(Some(OpenCode::new(&st, plan)));
    let _ = start_edit(&st, req(&repo)).await.unwrap_err();
    let t = &st.store.tasks(None, None).unwrap()[0];
    // 計画を先に書かせる設定（既定）なので、計画中で始めて失敗した
    assert_eq!(
        st.store.task_events(&t.id).unwrap().last().unwrap().1,
        "failed"
    );
    let mirror = dir.path().join("work-root").join("repos").join(&repo.id);
    assert!(mirror.join("HEAD").is_file());
    // worktree の .git は写しを指す（元の clone は指さない）
    let gitfile =
        std::fs::read_to_string(PathBuf::from(t.worktree.as_deref().unwrap()).join(".git"))
            .unwrap();
    assert!(
        gitfile.replace('\\', "/").contains("work-root/repos"),
        "{gitfile}"
    );
    discard(&st, &t.id).await.unwrap();
}

/// 上限と中断の試験の作業（worktree とセッションがあるふり）
fn active_task(st: &Shared, repo: &Repo, status: &str) -> Task {
    st.store
        .insert_task(&Task {
            title: "t".into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            status: status.into(),
            model: "deepseek/deepseek-flash".into(),
            limit_yen: Some(100),
            limit_min: Some(60),
            worktree: Some("/w".into()),
            oc_session: Some("s".into()),
            ..Default::default()
        })
        .unwrap()
}

#[test]
fn 時間はモデルが最後に動き出した時刻から数える() {
    let ev = |at: i64, k: &str| (at, k.to_string(), json!(null));
    let events = [
        ev(10, "started"),
        ev(20, "plan.ready"),
        ev(50, "plan.approved"),
        ev(70, "check"),
    ];
    assert_eq!(run_started(&events, 0), 50);
    assert_eq!(run_started(&[], 7), 7);
}

#[tokio::test]
async fn 時間の上限を超えたら止めて聞き_作業がなければスリープを許す() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let now = crate::now_ms();
    let old = active_task(&st, &repo, "running");
    st.store
        .add_task_event(&old.id, "started", &json!({}))
        .unwrap();
    st.store
        .conn()
        .execute(
            "UPDATE task_events SET at_ms = ?2 WHERE task_id = ?1",
            rusqlite::params![old.id, now - 61 * 60_000],
        )
        .unwrap();
    let fresh = active_task(&st, &repo, "running");
    st.store
        .add_task_event(&fresh.id, "started", &json!({}))
        .unwrap();
    assert!(tick(&st, now).await, "まだ動いている作業がある");
    let got = st.store.task(&old.id).unwrap().unwrap();
    assert_eq!(got.status, "stuck");
    assert!(got.result.contains("60 分"));
    assert_eq!(last_why(&st, &old.id).as_deref(), Some("time"));
    assert_eq!(st.store.task(&fresh.id).unwrap().unwrap().status, "running");
    // 時間で止めたものは「やり直す」ではなく「続ける」。上限を延ばさないと…は時間なので続けられる（OpenCode がない試験では頼めずに中断へ戻る）
    assert!(matches!(
        retry(&st, &old.id, None).await,
        Err(WorkError::Refused(_))
    ));
    let e = resume(&st, &old.id, None, Some(120)).await.unwrap_err();
    assert!(matches!(e, WorkError::Failed(_)), "{e}");
    let got = st.store.task(&old.id).unwrap().unwrap();
    assert_eq!(
        (got.status.as_str(), got.limit_min),
        ("interrupted", Some(120))
    );
    st.store
        .set_task_status(&fresh.id, "done", &[], None)
        .unwrap();
    assert!(!tick(&st, now).await, "動いている作業がない");
    // 確認と取り込み（Altair の仕事）は時間に数えない。スリープはさせない
    for status in ["checking", "merging"] {
        let t = active_task(&st, &repo, status);
        st.store
            .conn()
            .execute(
                "UPDATE tasks SET created_ms = ?2 WHERE id = ?1",
                rusqlite::params![t.id, now - 300 * 60_000],
            )
            .unwrap();
        assert!(tick(&st, now).await);
        assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, status);
        assert!(
            matches!(interrupt(&st, &t.id).await, Err(WorkError::Refused(_)))
                == (status == "merging"),
            "取り込み中は止めない"
        );
        st.store.set_task_status(&t.id, "done", &[], None).unwrap();
    }
}

#[tokio::test]
async fn お金の上限で止まったら失敗ではなく止めて聞き_上げないと続けられない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = active_task(&st, &repo, "running");
    // 100 円の上限に対して 1 ドル（159 円）使った
    st.store
        .conn()
        .execute("UPDATE tasks SET spent_usd = 1.0 WHERE id = ?1", [&t.id])
        .unwrap();
    let ev = Event {
        directory: "/w".into(),
        kind: "session.error".into(),
        props: json!({ "error": { "data": { "message": "x" } } }),
    };
    on_event(&st, &t.id, &ev);
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(got.status, "stuck");
    assert!(got.result.contains("100 円"));
    assert_eq!(last_why(&st, &t.id).as_deref(), Some("money"));
    let e = resume(&st, &t.id, None, None).await.unwrap_err();
    assert!(e.to_string().contains("上限を上げて"), "{e}");
    let e = resume(&st, &t.id, Some(0), None).await.unwrap_err();
    assert!(e.to_string().contains("1〜100,000"));
    // 上げれば頼みに行く（OpenCode がない試験では頼めず、中断で残る）
    assert!(matches!(
        resume(&st, &t.id, Some(500), None).await,
        Err(WorkError::Failed(_))
    ));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().limit_yen, Some(500));
}

#[tokio::test]
async fn 止めると中断になり_起動したら動いていた作業も中断にする() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let a = active_task(&st, &repo, "running");
    let got = interrupt(&st, &a.id).await.unwrap();
    assert_eq!(got.status, "interrupted");
    let last = st.store.task_events(&a.id).unwrap().pop().unwrap();
    assert_eq!(
        (last.1.as_str(), last.2["from"].as_str()),
        ("interrupted", Some("running"))
    );
    assert!(matches!(
        interrupt(&st, &a.id).await,
        Err(WorkError::Refused(_))
    ));

    let b = active_task(&st, &repo, "checking");
    let c = active_task(&st, &repo, "plan");
    assert_eq!(interrupt_orphans(&st), 1);
    assert_eq!(st.store.task(&b.id).unwrap().unwrap().status, "interrupted");
    // 持ち主の答えを待っている作業は、そのまま待つ
    assert_eq!(st.store.task(&c.id).unwrap().unwrap().status, "plan");
    // 中断した計画の承認待ちは、頼まずに承認待ちに戻る
    interrupt(&st, &c.id).await.unwrap();
    assert_eq!(resume(&st, &c.id, None, None).await.unwrap().status, "plan");
    // 捨てると止めました
    let d = discard(&st, &a.id).await.unwrap();
    assert_eq!(d.status, "canceled");
    // 取り込みの途中で止まり、worktree のフォルダーがもうないものは、再開しない（push は済んでいるかもしれない）
    let m = active_task(&st, &repo, "merging");
    assert!(!std::path::Path::new(m.worktree.as_deref().unwrap()).exists());
    interrupt_orphans(&st);
    let Err(WorkError::Refused(why)) = resume(&st, &m.id, None, None).await else {
        panic!("再開してしまった")
    };
    assert!(why.contains("push は済んでいるかもしれません"), "{why}");
    assert_eq!(st.store.task(&m.id).unwrap().unwrap().status, "interrupted");
}

#[test]
fn 作業の前の確かめは_git_の書き込みと確認のコマンドを続けて動かす() {
    let c = super::preflight_command("npm run check");
    assert!(
        c.starts_with("git status")
            && c.contains("git write-tree")
            && c.ends_with("&& npm run check")
    );
    assert!(!super::preflight_command("  ").contains("&&  "));
}

#[test]
fn 短い頼みは計画を省き_上のモデルなら計画だけ書かせる() {
    use crate::opencode::config::DEFAULT_MODEL;
    assert!(!super::needs_plan(
        true,
        "README の末尾に 1 行足す",
        DEFAULT_MODEL
    ));
    assert!(super::needs_plan(
        true,
        "README の末尾に 1 行足す",
        "deepseek/deepseek-v4-pro"
    ));
    assert!(super::needs_plan(
        true,
        &"長い頼み".repeat(40),
        DEFAULT_MODEL
    ));
    assert!(super::needs_plan(
        true,
        "1 行目\n2 行目\n3 行目",
        DEFAULT_MODEL
    ));
    assert!(!super::needs_plan(
        false,
        &"長い頼み".repeat(40),
        "deepseek/deepseek-v4-pro"
    ));
}

#[test]
fn 文書だけの変更は確認を省けるが_文書を見る確認なら省かない() {
    use super::flow::{checks_docs, docs_only};
    assert!(docs_only(&["README.md".into(), "docs/a.TXT".into()]));
    assert!(!docs_only(&["README.md".into(), "src/a.ts".into()]));
    assert!(!docs_only(&[]));
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("package.json"),
        r#"{"scripts":{"check":"tsc"}}"#,
    )
    .unwrap();
    assert!(!checks_docs(d.path(), "npm run check"));
    assert!(checks_docs(d.path(), "npx prettier --check ."));
    std::fs::create_dir_all(d.path().join("apps/web")).unwrap();
    std::fs::write(d.path().join("apps/web/.prettierrc"), "{}").unwrap();
    assert!(checks_docs(d.path(), "npm run check"));
    let r = tempfile::tempdir().unwrap();
    std::fs::write(r.path().join("Cargo.toml"), "").unwrap();
    assert!(
        checks_docs(r.path(), "cargo test"),
        "Rust は README を doc テストにできる"
    );
}

#[test]
fn 引き継ぎには頼みと様子と確認の出力と次を書く() {
    let s = super::flow::handoff_text(
        "README を直す",
        "元からの commit:\nabc 直した",
        Some("error: x"),
        "直してください",
    );
    assert!(
        s.contains("README を直す")
            && s.contains("abc 直した")
            && s.contains("error: x")
            && s.ends_with("直してください")
    );
    assert!(!super::flow::handoff_text("a", "b", Some("  "), "c").contains("確認のコマンドの出力"));
}

#[test]
fn 頼む文のパスがほかのリポジトリにだけあれば断る() {
    assert_eq!(
        super::paths_in("packages/shared の timeline.ts で、a/b.ts を直す。https://x"),
        vec!["packages/shared", "a/b.ts"]
    );
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::create_dir_all(b.path().join("packages/shared")).unwrap();
    let repo = |id: &str, name: &str, p: &std::path::Path| crate::db::Repo {
        id: id.into(),
        name: name.into(),
        path: p.to_string_lossy().into(),
        default_branch: "main".into(),
        check_command: String::new(),
        allow_commands: vec![],
        push_mode: "review".into(),
        destination: "open".into(),
        show_diff: true,
        needs_release: false,
        server_paths: vec![],
        created_ms: 0,
        updated_ms: 0,
    };
    let (ra, rb) = (repo("a", "Rules", a.path()), repo("b", "App", b.path()));
    let all = [ra.clone(), rb.clone()];
    let why = super::wrong_repo(&ra, "packages/shared のテストを足して", &all).unwrap();
    assert!(why.contains("App にあります"), "{why}");
    assert_eq!(
        super::wrong_repo(&rb, "packages/shared のテストを足して", &all),
        None
    );
    assert_eq!(
        super::wrong_repo(&ra, "README を直して", &all),
        None,
        "パスがなければ断らない"
    );
    assert_eq!(
        super::wrong_repo(&ra, "new/dir を作って", &all),
        None,
        "どこにもないなら新しく作るのかもしれない"
    );
}

#[test]
fn 引いた文は計画を省くかの長さに数えない() {
    use crate::opencode::config::DEFAULT_MODEL;
    let goal = format!(
        "apps/app の説明「{}」を「{}」に変えてください。",
        "あ".repeat(60),
        "い".repeat(60)
    );
    assert!(!super::needs_plan(true, &goal, DEFAULT_MODEL));
    assert!(super::needs_plan(
        true,
        &"説明を直す".repeat(30),
        DEFAULT_MODEL
    ));
}

#[test]
fn 確認の出力から関係のない_npm_の警告を除く() {
    let s = "npm warn Unknown env config \"manage-package-manager-versions\". This will stop working\n> check\nok";
    assert_eq!(crate::opencode::check::strip_noise(s), "> check\nok");
}

#[tokio::test]
async fn 同時に動かせる数を超えたら順番待ちにし_空いたら始める() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let busy = |status: &str| Task {
        title: "[動いている]".into(),
        assignee: "altair".into(),
        repo_id: Some(repo.id.clone()),
        status: status.into(),
        ..Default::default()
    };
    let a = st.store.insert_task(&busy("running")).unwrap();
    st.store.insert_task(&busy("checking")).unwrap();
    // 人の返事を待っているものは数えない
    st.store.insert_task(&busy("review")).unwrap();
    assert_eq!(busy_count(&st), 2);
    let t = start_edit(&st, req(&repo)).await.unwrap();
    assert_eq!(t.status, "queued");
    assert!(t.result.contains("2 本まで"), "{}", t.result);
    // 空いていなければ始めない
    assert_eq!(sched_tick(&st, crate::now_ms()).await, 0);
    // 1 つ終われば始める（ここでは OpenCode がないので失敗になる）
    st.store
        .set_task_status(&a.id, "done", &["running"], None)
        .unwrap();
    assert_eq!(sched_tick(&st, crate::now_ms()).await, 1);
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "failed");
}

#[test]
fn 計画の_1_行目から解釈を取り出す() {
    use super::{INTERPRET_HEAD, interpretation_of};
    assert_eq!(
        interpretation_of("解釈：設定の画面に書き出しのボタンを足す。\n1. 変えるファイル")
            .as_deref(),
        Some("設定の画面に書き出しのボタンを足す。")
    );
    assert_eq!(
        interpretation_of("## 0. **解釈：** ログの日付を直す\n").as_deref(),
        Some("ログの日付を直す")
    );
    assert_eq!(
        interpretation_of("# 計画\n\n解釈: 一覧を並べ替える\n").as_deref(),
        Some("一覧を並べ替える")
    );
    assert_eq!(interpretation_of("1. 変えるファイル\n2. 手順"), None);
    // 計画を頼む文に、解釈の頭・読むもの・質問の書き場所がある
    let p = super::plan_request("ボタンを足す", "npm run check", false);
    assert!(p.contains(INTERPRET_HEAD) && p.contains("AGENTS.md") && p.contains("質問"));
    assert!(!p.contains("question の道具"));
    // あいまいな頼みは、計画の前に 1 問だけ聞かせる
    assert!(super::plan_request("いい感じに", "", true).starts_with(super::flow::ASK_FIRST));
}

#[test]
fn あいまいな頼みは計画を省かず_先に聞く() {
    use crate::settings::Settings;
    assert!(super::vague_goal("直して"));
    assert!(super::vague_goal(
        "ホームの見た目をいい感じにしてほしい。色も含めて全体的に"
    ));
    assert!(!super::vague_goal(
        "設定の画面に、データを書き出すボタンを足す"
    ));
    let mut s = Settings {
        plan_first: false,
        ..Default::default()
    };
    // 計画を省く設定でも、あいまいな頼みは聞くために計画を置く
    assert!(super::plan_needed(
        &s,
        "直して",
        crate::opencode::config::DEFAULT_MODEL
    ));
    assert!(!super::plan_needed(
        &s,
        "設定の画面に、データを書き出すボタンを足す",
        crate::opencode::config::DEFAULT_MODEL
    ));
    // 聞く設定を切れば、今までどおり
    s.ask_first = false;
    assert!(!super::plan_needed(
        &s,
        "直して",
        crate::opencode::config::DEFAULT_MODEL
    ));
}

#[tokio::test]
async fn 計画を書く頼みも_承認なしに上のモデルへ切り替えない() {
    // 2026-12-04 持ち主の決定：作業のモデルは選べず、計画もふだんのモデルで書く。上のモデルは承認つきのやり直しだけ
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let later = crate::now_ms() + 3_600_000;
    let long = "設定の画面に書き出しのボタンを足して、押したら設定を JSON で保存できるようにする。\n保存先は選べるようにし、失敗したら理由を出す。\nテストも足す。";
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(later),
            goal: long.into(),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(t.model, crate::opencode::config::DEFAULT_MODEL);
}

#[tokio::test]
async fn 分けた作業は_前の作業が終わってから始める() {
    use crate::work::{Part, start_batch};
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    // 同時に動かせる数を埋めておく（OpenCode なしで 1 つ目も順番待ちになる）
    st.update_settings(|s| s.max_running = 1).unwrap();
    st.store
        .insert_task(&Task {
            title: "[動いている作業]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            ..Default::default()
        })
        .unwrap();
    let parts = vec![
        Part {
            title: "[1 つ目]".into(),
            goal: "README を直す".into(),
        },
        Part {
            title: "[2 つ目]".into(),
            goal: "CHANGELOG を直す".into(),
        },
    ];
    let tasks = start_batch(
        &st,
        &repo.id,
        &parts,
        Some("元の頼み"),
        (Some(500), Some(60)),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(tasks.len(), 2);
    assert!(
        tasks
            .iter()
            .all(|t| t.limit_yen == Some(500) && t.limit_min == Some(60)),
        "上限は分けた作業すべてに付く"
    );
    assert!(tasks.iter().all(|t| t.status == "queued"));
    let c1 = st.store.task_chain(&tasks[0].id).unwrap().unwrap();
    let c2 = st.store.task_chain(&tasks[1].id).unwrap().unwrap();
    assert_eq!((c1.seq, c1.total, c1.after_id.clone()), (1, 2, None));
    assert_eq!(
        (c2.seq, c2.batch_id == c1.batch_id, c2.after_id.as_deref()),
        (2, true, Some(tasks[0].id.as_str()))
    );
    assert_eq!(
        st.store.batch_original(&c1.batch_id).unwrap().as_deref(),
        Some("元の頼み"),
        "分ける前の頼みを残す"
    );
    assert!(
        tasks[1].result.contains("前の作業が終わって"),
        "{}",
        tasks[1].result
    );
    // 前の作業が終わるまで、2 つ目は始めてよいことにならない
    assert!(super::batch::ready(&st, &tasks[0].id));
    assert!(!super::batch::ready(&st, &tasks[1].id));
    st.store
        .set_task_status(&tasks[0].id, "failed", &[], None)
        .unwrap();
    assert!(
        !super::batch::ready(&st, &tasks[1].id),
        "失敗したら次は始めない"
    );
    st.store
        .set_task_status(&tasks[0].id, "done", &[], None)
        .unwrap();
    assert!(super::batch::ready(&st, &tasks[1].id));
    // 数が多すぎる・空は断る
    assert!(
        start_batch(&st, &repo.id, &[], None, (None, None), None, None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn 話しかけられない状態と長さは断り_写したやりとりは読める() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let add = |status: &str| {
        st.store
            .insert_task(&Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: status.into(),
                repo_id: Some(repo.id.clone()),
                ..Default::default()
            })
            .unwrap()
    };
    let done = add("done");
    let msg = |r: Result<Task, WorkError>| match r {
        Err(WorkError::Refused(m)) => m,
        other => panic!("断るはず: {other:?}"),
    };
    assert!(msg(super::say(&st, &done.id, "直して").await).contains("終わった作業"));
    assert!(msg(super::say(&st, &done.id, "  ").await).contains("1〜"));
    assert!(
        msg(super::say(&st, &add("checking").id, "直して").await).contains("確認・取り込みの途中")
    );
    assert!(msg(super::say(&st, &add("queued").id, "直して").await).contains("今すぐ始める"));
    // 失敗した作業でも、worktree がなければ続けられない
    assert!(msg(super::say(&st, &add("failed").id, "続けて").await).contains("worktree"));
    // 自分のタスクには話しかけない
    let mine = st
        .store
        .insert_task(&Task {
            title: "[自分]".into(),
            assignee: "me".into(),
            status: "todo".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(msg(super::say(&st, &mine.id, "やる").await).contains("Altair の作業だけ"));
    // 写したやりとりは、セッションの古い順に、替わったところの印を挟んで読める
    st.store
        .save_transcript(
            &done.id,
            "s1",
            r#"[{"at":1,"who":"model","kind":"text","text":"前"}]"#,
        )
        .unwrap();
    st.store
        .save_transcript(
            &done.id,
            "s2",
            r#"[{"at":5,"who":"model","kind":"text","text":"後"}]"#,
        )
        .unwrap();
    st.store
        .save_transcript(
            &done.id,
            "s1",
            r#"[{"at":1,"who":"model","kind":"text","text":"前（更新）"}]"#,
        )
        .unwrap();
    let (list, live) = super::transcript(&st, &done.id).await.unwrap();
    assert!(!live);
    let texts: Vec<&str> = list.iter().map(|e| e["text"].as_str().unwrap()).collect();
    assert_eq!(texts.len(), 3);
    assert_eq!((texts[0], texts[2]), ("前（更新）", "後"));
    assert_eq!(list[1]["kind"], "note");
}

#[tokio::test]
async fn 会話の道具は作業を一覧し_ローカルだけのリポジトリの作業は外のモデルの会話に見せない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let other = tempfile::tempdir().unwrap();
    let local_dir = crate::git::tests::sample_repo(other.path());
    let local = st
        .store
        .add_repo(&Repo {
            name: "[仕事]".into(),
            destination: "local".into(),
            ..sample_repo(&local_dir.to_string_lossy())
        })
        .unwrap();
    let open = st
        .store
        .insert_task(&Task {
            title: "[一覧の画面]".into(),
            assignee: "altair".into(),
            status: "plan".into(),
            repo_id: Some(repo.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let work = st
        .store
        .insert_task(&Task {
            title: "[現場の直し]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            repo_id: Some(local.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let run = |name: &'static str, args: serde_json::Value, local_chat: bool| {
        let st = st.clone();
        async move {
            serde_json::from_str::<serde_json::Value>(
                &super::assist::run(&st, name, &args.to_string(), local_chat, None)
                    .await
                    .unwrap(),
            )
            .unwrap()
        }
    };
    let list = run(super::assist::LIST, json!({}), false).await;
    let ids: Vec<&str> = list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![open.id.as_str()]);
    assert_eq!(list["tasks"][0]["status"], "計画の承認待ち");
    let list = run(super::assist::LIST, json!({}), true).await;
    assert_eq!(list["tasks"].as_array().unwrap().len(), 2);
    // 見えない作業には話しかけられない
    let r = run(
        super::assist::SAY,
        json!({ "task_id": work.id, "text": "直して" }),
        false,
    )
    .await;
    assert!(
        r["error"].as_str().unwrap().contains("見つかりません"),
        "{r}"
    );
    // 終わった作業への一言は、作業の側で断る（理由をモデルに返す）
    st.store
        .set_task_status(&open.id, "done", &[], None)
        .unwrap();
    let r = run(
        super::assist::SAY,
        json!({ "task_id": &open.id[..8], "text": "直して" }),
        false,
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("終わった作業"), "{r}");
    assert!(
        super::assist::run(&st, "web_search", "{}", false, None)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn 時間の見張りは古い失敗やpush済みのworktreeとdbの参照を残す() {
    // 2026-12-04 から、worktree を消すのは持ち主の「捨てる」だけ（見張りは消さない）。
    // 見張りのうち worktree に触れうるのは時間の見張り（limits::tick）だけ。ほか（知らせ・予約・記憶）は worktree を消す道を持たない
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let old = crate::now_ms() - 10 * 24 * 60 * 60 * 1000;
    let mut kept = Vec::new();
    for (status, name) in [
        ("failed", "old-failed"),
        ("canceled", "old-canceled"),
        ("done", "old-done"),
    ] {
        let wt = dir.path().join(name);
        let branch = format!("altair/{name}");
        let base =
            crate::git::add_worktree(Path::new(&repo.path), &repo.default_branch, &wt, &branch)
                .unwrap();
        std::fs::write(wt.join("keep.txt"), "持ち主が確認する内容").unwrap();
        let t = st
            .store
            .insert_task(&Task {
                title: format!("[{name}]"),
                assignee: "altair".into(),
                status: status.into(),
                repo_id: Some(repo.id.clone()),
                worktree: Some(wt.to_string_lossy().into_owned()),
                branch: Some(branch.clone()),
                base_commit: Some(base),
                updated_ms: old,
                ..Default::default()
            })
            .unwrap();
        kept.push((t.id, wt, branch));
    }
    // リポジトリが引けない古い作業も、参照を外さない
    let orphan_wt = dir.path().join("orphan");
    std::fs::create_dir_all(&orphan_wt).unwrap();
    let orphan = st
        .store
        .insert_task(&Task {
            title: "[参照元のない作業]".into(),
            assignee: "altair".into(),
            status: "failed".into(),
            worktree: Some(orphan_wt.to_string_lossy().into_owned()),
            updated_ms: old,
            ..Default::default()
        })
        .unwrap();
    super::limits::tick(&st, crate::now_ms()).await;
    for (id, wt, branch) in kept {
        let saved = st.store.task(&id).unwrap().unwrap();
        assert_eq!(
            saved.worktree.as_deref(),
            Some(wt.to_string_lossy().as_ref())
        );
        assert!(wt.join("keep.txt").exists());
        assert_eq!(
            crate::git::run(&wt, &["branch", "--show-current"])
                .unwrap()
                .trim(),
            branch
        );
    }
    assert!(
        st.store
            .task(&orphan.id)
            .unwrap()
            .unwrap()
            .worktree
            .is_some()
    );
    assert!(orphan_wt.exists());
}

#[tokio::test]
async fn リポジトリが引けない作業はworktreeを消したと言わずに断る() {
    let dir = tempfile::tempdir().unwrap();
    let (st, _repo) = app_with(dir.path(), "open");
    let wt = dir.path().join("orphan");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join("keep.txt"), "残す").unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[参照元のない作業]".into(),
            assignee: "altair".into(),
            status: "failed".into(),
            worktree: Some(wt.to_string_lossy().into_owned()),
            branch: Some("altair/orphan".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        discard(&st, &t.id).await,
        Err(WorkError::Refused(_))
    ));
    let saved = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(saved.status, "failed", "捨てていないので状態を変えない");
    assert!(saved.worktree.is_some());
    assert!(wt.join("keep.txt").exists());
    // フォルダーがもうなければ、参照だけの作業として捨てられる
    std::fs::remove_dir_all(&wt).unwrap();
    let gone = discard(&st, &t.id).await.unwrap();
    assert_eq!(gone.status, "canceled");
}

#[tokio::test]
async fn 失敗した作業を捨てるとworktreeとブランチを消してやめたにする() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let wt = dir.path().join("failed-wt");
    let base = crate::git::add_worktree(
        Path::new(&repo.path),
        &repo.default_branch,
        &wt,
        "altair/f1",
    )
    .unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[失敗した作業]".into(),
            assignee: "altair".into(),
            status: "failed".into(),
            repo_id: Some(repo.id.clone()),
            worktree: Some(wt.to_string_lossy().into_owned()),
            branch: Some("altair/f1".into()),
            base_commit: Some(base),
            ..Default::default()
        })
        .unwrap();
    let got = discard(&st, &t.id).await.unwrap();
    assert_eq!(got.status, "canceled");
    assert!(got.worktree.is_none());
    assert!(!wt.exists());
    let left = crate::git::run(Path::new(&repo.path), &["branch", "--list", "altair/f1"]).unwrap();
    assert!(left.trim().is_empty(), "{left}");
}

#[tokio::test]
async fn 取り込みや確認の途中は捨てずに断り_worktreeも状態も変えない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    for (i, status) in ["merging", "checking"].into_iter().enumerate() {
        let branch = format!("altair/busy{i}");
        let wt = dir.path().join(format!("busy{i}"));
        let base =
            crate::git::add_worktree(Path::new(&repo.path), &repo.default_branch, &wt, &branch)
                .unwrap();
        let t = st
            .store
            .insert_task(&Task {
                title: "[途中の作業]".into(),
                assignee: "altair".into(),
                status: status.into(),
                repo_id: Some(repo.id.clone()),
                worktree: Some(wt.to_string_lossy().into_owned()),
                branch: Some(branch),
                base_commit: Some(base),
                ..Default::default()
            })
            .unwrap();
        assert!(
            matches!(discard(&st, &t.id).await, Err(WorkError::Refused(_))),
            "{status}"
        );
        let saved = st.store.task(&t.id).unwrap().unwrap();
        assert_eq!(saved.status, status);
        assert!(saved.worktree.is_some() && wt.exists());
    }
}

#[tokio::test]
async fn ブランチの記録がなくworktreeがあれば捨てたことにしない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let wt = dir.path().join("nobranch");
    std::fs::create_dir_all(&wt).unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[ブランチのない作業]".into(),
            assignee: "altair".into(),
            status: "failed".into(),
            repo_id: Some(repo.id.clone()),
            worktree: Some(wt.to_string_lossy().into_owned()),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        discard(&st, &t.id).await,
        Err(WorkError::Refused(_))
    ));
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "failed");
    assert!(wt.exists());
}

#[tokio::test]
async fn 格上げを聞いたことと答えを出来事に残し_外へ出さないリポジトリでは勧めない() {
    use crate::ai::events::{ESCALATION_APPROVED, ESCALATION_REJECTED, ESCALATION_REQUESTED};
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let mk = |model: &str| {
        st.store
            .insert_task(&Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: "checking".into(),
                repo_id: Some(repo.id.clone()),
                model: model.into(),
                ..Default::default()
            })
            .unwrap()
    };
    let kinds = |id: &str| -> Vec<String> {
        st.store
            .task_events(id)
            .unwrap()
            .into_iter()
            .map(|(_, k, _)| k)
            .filter(|k| k.starts_with("model.escalation"))
            .collect()
    };
    // ふだんのモデルで 3 回落ちた → 上のモデルを勧めて聞く（料金も残す）
    let a = mk(crate::opencode::config::DEFAULT_MODEL);
    assert!(super::limits::to_stuck(
        &st,
        &a.id,
        super::Why::Check,
        &["checking"]
    ));
    assert_eq!(kinds(&a.id), vec![ESCALATION_REQUESTED]);
    let ev = st.store.task_events(&a.id).unwrap();
    let (_, _, b) = ev
        .iter()
        .find(|(_, k, _)| k == ESCALATION_REQUESTED)
        .unwrap();
    assert_eq!(b["to"], super::UPPER_MODEL);
    assert!(b["price"].as_str().unwrap().contains("円"), "{b}");
    // 承認した（OpenCode がないので続きは失敗するが、答えは残る）
    let _ = retry(&st, &a.id, Some(super::UPPER_MODEL)).await;
    assert_eq!(
        kinds(&a.id),
        vec![ESCALATION_REQUESTED, ESCALATION_APPROVED]
    );
    // 同じモデルでやり直すのは「選ばなかった」
    let b2 = mk(crate::opencode::config::DEFAULT_MODEL);
    assert!(super::limits::to_stuck(
        &st,
        &b2.id,
        super::Why::Check,
        &["checking"]
    ));
    let _ = retry(&st, &b2.id, None).await;
    assert_eq!(
        kinds(&b2.id),
        vec![ESCALATION_REQUESTED, ESCALATION_REJECTED]
    );
    // 上のモデルで落ちたら、もう勧めない
    let c = mk(super::UPPER_MODEL);
    assert!(super::limits::to_stuck(
        &st,
        &c.id,
        super::Why::Check,
        &["checking"]
    ));
    assert!(kinds(&c.id).is_empty());
    // 外へ出さないリポジトリ（ローカルのモデル）では外の上のモデルを勧めず、やり直しでも選べない
    let (st2, local_repo) = app_with(&dir.path().join("l"), "local");
    let d = st2
        .store
        .insert_task(&Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "checking".into(),
            repo_id: Some(local_repo.id.clone()),
            model: "local/altair-qwen3_8b:32k".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(super::limits::to_stuck(
        &st2,
        &d.id,
        super::Why::Check,
        &["checking"]
    ));
    let saved = st2.store.task(&d.id).unwrap().unwrap();
    assert!(saved.result.contains("切り替えません"), "{}", saved.result);
    assert!(
        !st2.store
            .task_events(&d.id)
            .unwrap()
            .iter()
            .any(|(_, k, _)| k == ESCALATION_REQUESTED)
    );
    let e = retry(&st2, &d.id, Some(super::UPPER_MODEL))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("同じモデル"), "{e}");
}

#[tokio::test]
async fn モデルの出来事はやりとりのタブにaltairの注として並ぶ() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = st
        .store
        .insert_task(&Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "done".into(),
            repo_id: Some(repo.id.clone()),
            ..Default::default()
        })
        .unwrap();
    crate::ai::events::record(
        &st,
        &t.id,
        crate::ai::events::FALLBACK,
        crate::ai::events::fallback_body("deepseek/deepseek-flash", "local/x", "http_429"),
        1,
    );
    st.store
        .add_task_event(&t.id, "stuck", &json!({ "why": "check" }))
        .unwrap();
    let (list, _) = super::talk::transcript(&st, &t.id).await.unwrap();
    let notes: Vec<&str> = list
        .iter()
        .filter(|e| e["who"] == "altair" && e["kind"] == "note")
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("混雑") && notes[0].contains("local/x"));
}

#[tokio::test]
async fn 計画を承認してもローカルのモデルを外のふだんのモデルに替えない() {
    // 2026-12-04 の本物の Ollama での確かめで、承認のあと DeepSeek に替わり、作業の中身が外へ送られていた
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "local");
    let t = st
        .store
        .insert_task(&Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "plan".into(),
            repo_id: Some(repo.id.clone()),
            model: "local/altair-qwen3_8b:32k".into(),
            plan: "1. 変える".into(),
            ..Default::default()
        })
        .unwrap();
    // OpenCode がないので続きは失敗するが、モデルは替えない
    let _ = answer_plan(&st, &t.id, true, None).await;
    assert_eq!(
        st.store.task(&t.id).unwrap().unwrap().model,
        "local/altair-qwen3_8b:32k"
    );
    assert!(
        !st.store
            .task_events(&t.id)
            .unwrap()
            .iter()
            .any(|(_, k, _)| k == "model.switch")
    );
}

#[tokio::test]
async fn 作業のモデルはルーターが決めて判断を残し_ふだんのモデルが使えなければ準備したローカルにする()
 {
    use crate::ai::capability::{Fact, ModelCaps, Source};
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let later = || EditRequest {
        start: Start::At(crate::now_ms() + 3_600_000),
        ..req(&repo)
    };
    // ふだん：ふだんのモデル。判断が残る
    let t = start_edit(&st, later()).await.unwrap();
    assert_eq!(t.model, crate::opencode::config::DEFAULT_MODEL);
    let rows = st.store.routing_decisions(10).unwrap();
    assert_eq!(rows[0].0, "task");
    assert_eq!(
        rows[0].1.as_deref(),
        Some(crate::opencode::config::DEFAULT_MODEL)
    );
    // DeepSeek が残高切れ（中継の直近の記録）で、使えるローカルのモデルもない → 頼めない（わけを出す）
    st.store
        .record_usage(&crate::db::UsageRecord {
            at_ms: crate::now_ms(),
            provider: "deepseek".into(),
            model: "deepseek-flash".into(),
            status: "error",
            note: Some("balance".into()),
            ..Default::default()
        })
        .unwrap();
    let e = start_edit(&st, later()).await.unwrap_err();
    assert!(e.to_string().contains("残高切れ"), "{e}");
    // 準備したローカルのモデルがあれば、そちらで作る（わけも残す）
    let m = ModelCaps {
        tool_calling: Fact::known(true, Source::Probe, Some(1)),
        context_tokens: Fact::known(32_768, Source::Provider, Some(1)),
        ..ModelCaps::new("local/altair-q:32k")
    };
    st.store.put_model_caps(&m, Source::Probe, 1).unwrap();
    let t = start_edit(&st, later()).await.unwrap();
    assert_eq!(t.model, "local/altair-q:32k");
    let ev = st.store.task_events(&t.id).unwrap();
    let (_, _, b) = ev.iter().find(|(_, k, _)| k == "model.selected").unwrap();
    assert!(
        b["why"]
            .as_str()
            .unwrap()
            .contains("ふだんのモデルが使えない"),
        "{b}"
    );
}

#[tokio::test]
async fn ゼロ円だけの設定なら送り先が制限なしでも準備したローカルで作業する() {
    use crate::ai::capability::{Fact, ModelCaps, Source};
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let later = || EditRequest {
        start: Start::At(crate::now_ms() + 3_600_000),
        ..req(&repo)
    };
    // ふだんは有料のふだんのモデルで作業する
    let t = start_edit(&st, later()).await.unwrap();
    assert_eq!(t.model, crate::opencode::config::DEFAULT_MODEL);
    // 0 円だけの設定にすると、送り先が「制限なし」でも準備したローカルで作業する
    st.update_settings(|s| s.free_only = true).unwrap();
    let m = ModelCaps {
        tool_calling: Fact::known(true, Source::Probe, Some(1)),
        context_tokens: Fact::known(32_768, Source::Provider, Some(1)),
        ..ModelCaps::new("local/altair-q:32k")
    };
    st.store.put_model_caps(&m, Source::Probe, 1).unwrap();
    let t = start_edit(&st, later()).await.unwrap();
    assert_eq!(t.model, "local/altair-q:32k");
    let rows = st.store.routing_decisions(10).unwrap();
    assert_eq!(rows[0].1.as_deref(), Some("local/altair-q:32k"));
    assert!(rows[0].2.contains("ローカルのモデル"), "{}", rows[0].2);
}

#[tokio::test]
async fn 今月の上限に達したら有料のモデルでは作業を作らない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    st.update_settings(|s| s.budget.monthly_yen = 0).unwrap();
    let e = start_edit(
        &st,
        EditRequest {
            start: Start::At(crate::now_ms() + 3_600_000),
            ..req(&repo)
        },
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("今月の上限"), "{e}");
    assert!(st.store.tasks(None, None).unwrap().is_empty());
}

fn call(provider: &str, model: &str, status: &str, note: Option<&str>) -> crate::db::CallRow {
    crate::db::CallRow {
        provider: provider.into(),
        model: model.into(),
        status: status.into(),
        note: note.map(Into::into),
    }
}

#[test]
fn ゼロ円のモデルで動いたら失敗の文に理由を書く() {
    // 新しい順：DeepSeek が残高切れで断り、ローカルが答えた
    let calls = vec![
        call("local", "free-local", "ok", None),
        call("deepseek", "deepseek-flash", "error", Some("balance")),
    ];
    let note = fallback_note("deepseek/deepseek-flash", &calls).unwrap();
    assert!(note.contains("残高切れ"), "{note}");
    assert!(note.contains("local/free-local"), "{note}");
}

#[test]
fn いつものモデルが答えていれば失敗の文は変えない() {
    let calls = vec![
        call("deepseek", "deepseek-flash", "ok", None),
        call("deepseek", "deepseek-flash", "error", Some("http_429")),
    ];
    assert_eq!(fallback_note("deepseek/deepseek-flash", &calls), None);
    assert_eq!(fallback_note("deepseek/deepseek-flash", &[]), None);
}

/// 準備したローカルのモデル（道具を試して通った・窓 32k）と、窓の足りない元のモデルを入れる
fn put_local_models(st: &Shared) {
    use crate::ai::capability::{Fact, ModelCaps, Source};
    for (id, ctx) in [
        ("local/qwen3:8b", 4096),
        ("local/altair-qwen3_8b:32k", 32_768),
        ("local/altair-qwen3_14b:32k", 32_768),
    ] {
        let m = ModelCaps {
            tool_calling: Fact::known(true, Source::Probe, Some(1)),
            context_tokens: Fact::known(ctx, Source::Provider, Some(1)),
            ..ModelCaps::new(id)
        };
        st.store.put_model_caps(&m, Source::Probe, 1).unwrap();
    }
}

#[tokio::test]
async fn 持ち主は準備したローカルのモデルとレベルを選んで作業を頼め_有料と窓の足りないものは選べない()
 {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    put_local_models(&st);
    let later = |model: Option<&str>| EditRequest {
        start: Start::At(crate::now_ms() + 3_600_000),
        model: model.map(str::to_string),
        ..req(&repo)
    };
    // 選ばなければ今までどおり Altair が決める（送り先が制限なしならふだんのモデル）
    let t = start_edit(&st, later(None)).await.unwrap();
    assert_eq!(t.model, crate::opencode::config::DEFAULT_MODEL);
    // ローカルのモデルの大きさ（レベル）を選べる。選んだわけを残す
    for m in ["local/altair-qwen3_8b:32k", "local/altair-qwen3_14b:32k"] {
        let t = start_edit(&st, later(Some(m))).await.unwrap();
        assert_eq!(t.model, m);
        let ev = st.store.task_events(&t.id).unwrap();
        let (_, _, b) = ev.iter().find(|(_, k, _)| k == "model.selected").unwrap();
        assert!(b["why"].as_str().unwrap().contains("持ち主が選んだ"), "{b}");
    }
    // 有料のモデルは持ち主が選べない（Altair が決める）
    let e = start_edit(&st, later(Some("deepseek/deepseek-flash")))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("ローカルのモデル"), "{e}");
    // 窓の足りないローカルのモデル（準備していない元のモデル）は選べない
    let e = start_edit(&st, later(Some("local/qwen3:8b")))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("窓の長さ"), "{e}");
}

#[tokio::test]
async fn 作業の途中でモデルを替えられ_自動に戻せ_終わった作業は替えない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    put_local_models(&st);
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(crate::now_ms() + 3_600_000),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    // 有料のふだんのモデル → ローカルの小さいモデル → 大きいモデル（レベルを上げる）
    for m in ["local/altair-qwen3_8b:32k", "local/altair-qwen3_14b:32k"] {
        let got = model::change(&st, &t.id, Some(m)).await.unwrap();
        assert_eq!(got.model, m);
    }
    let ev = st.store.task_events(&t.id).unwrap();
    let switched: Vec<_> = ev
        .iter()
        .filter(|(_, k, b)| k == "model.selected" && b["switched"] == true)
        .collect();
    assert_eq!(switched.len(), 2);
    assert_eq!(switched[1].2["from"], "local/altair-qwen3_8b:32k");
    // 自動に戻すと Altair が決め直す
    let got = model::change(&st, &t.id, None).await.unwrap();
    assert_eq!(got.model, crate::opencode::config::DEFAULT_MODEL);
    // 有料のモデルは名指しできない
    assert!(
        model::change(&st, &t.id, Some("deepseek/deepseek-pro"))
            .await
            .is_err()
    );
    // 終わった作業・確認の途中は替えない
    for status in ["done", "checking"] {
        st.store
            .set_task_status(&t.id, status, &["queued", "done"], None)
            .unwrap();
        let e = model::change(&st, &t.id, Some("local/altair-qwen3_8b:32k"))
            .await
            .unwrap_err();
        assert!(matches!(e, WorkError::Refused(_)), "{e}");
    }
}

#[tokio::test]
async fn 送り先がローカルだけの作業は自動に戻してもローカルのモデルのまま() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "local");
    put_local_models(&st);
    let t = start_edit(
        &st,
        EditRequest {
            start: Start::At(crate::now_ms() + 3_600_000),
            model: Some("local/altair-qwen3_14b:32k".into()),
            ..req(&repo)
        },
    )
    .await
    .unwrap();
    assert_eq!(t.model, "local/altair-qwen3_14b:32k");
    let got = model::change(&st, &t.id, None).await.unwrap();
    assert!(got.model.starts_with("local/"), "{}", got.model);
}

fn running_task(st: &Shared, repo: &Repo) -> Task {
    st.store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            repo_id: Some(repo.id.clone()),
            ..Default::default()
        })
        .unwrap()
}

#[tokio::test]
async fn 道具の問いで止まり_答えを返すと元の状態に戻って続く() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = running_task(&st, &repo);
    let body = json!({ "directory": "/w", "questions": [{ "question": "どれ？", "options": [] }], "text": "どれ？", "source": "tool", "from": "running" });
    let aid = st
        .store
        .add_approval(Some(&t.id), None, "que_1", question::KIND, &body)
        .unwrap()
        .unwrap();
    st.store
        .add_task_event(
            &t.id,
            "question.asked",
            &json!({ "approvalId": aid, "source": "tool" }),
        )
        .unwrap();
    assert!(question::on_asked(&st, &t.id).unwrap());
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "stuck");
    // OpenCode がなければ答えを返せず、問いは待っている形のまま（答え直せる）
    let e = question::answer(&st, &t.id, "A にして", "この PC")
        .await
        .unwrap_err();
    assert!(matches!(e, WorkError::Failed(_)), "{e}");
    assert!(question::pending(&st, &t.id).is_some());
    // OpenCode に返せたあと：実行中に戻り、答えを残す
    let a = question::pending(&st, &t.id).unwrap();
    st.store
        .decide_approval(a.id, "answered", "この PC")
        .unwrap();
    let got = question::replied(&st, &t.id, &a, "A にして", "この PC").unwrap();
    assert_eq!(got.status, "running");
    let ev = st.store.task_events(&t.id).unwrap();
    assert!(
        ev.iter()
            .any(|(_, k, b)| k == "question.answered" && b["text"] == "A にして")
    );
    // 計画中に聞かれたものは計画中に戻す
    let t2 = running_task(&st, &repo);
    st.store
        .set_task_status(&t2.id, "stuck", &["running"], None)
        .unwrap();
    let a2 = crate::db::Approval {
        body: json!({ "from": "planning" }),
        ..a
    };
    assert_eq!(
        question::replied(&st, &t2.id, &a2, "x", "x")
            .unwrap()
            .status,
        "planning"
    );
    // 何も聞いていない作業には答えられない
    assert!(question::answer(&st, &t2.id, "x", "x").await.is_err());
}

#[tokio::test]
async fn 何も変えずに終わっても最後が質問なら失敗にせず問いにする() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = running_task(&st, &repo);
    question::settle_unchanged(
        &st,
        &t.id,
        "調べました。\n\nREADME と docs のどちらに書きますか？",
        "失敗の文",
    );
    let got = st.store.task(&t.id).unwrap().unwrap();
    assert_eq!(got.status, "stuck", "{}", got.result);
    assert!(got.result.contains("どちらに書きますか"));
    let a = question::pending(&st, &t.id).unwrap();
    assert_eq!(a.body["source"], "text");
    let ev = st.store.task_events(&t.id).unwrap();
    assert!(ev.iter().any(|(_, k, _)| k == "question.asked"));
    // 答えで続けられない（worktree・セッションがない）なら、問いは待っている形に戻す
    assert!(
        question::answer(&st, &t.id, "README に", "この PC")
            .await
            .is_err()
    );
    assert!(question::pending(&st, &t.id).is_some());
    // 質問でなければ今までどおり失敗
    let t2 = running_task(&st, &repo);
    question::settle_unchanged(&st, &t2.id, "直す場所はありませんでした。", "失敗の文");
    let got = st.store.task(&t2.id).unwrap().unwrap();
    assert_eq!(
        (got.status.as_str(), got.result.as_str()),
        ("failed", "失敗の文")
    );
}

#[tokio::test]
async fn 問いの答えを待つあいだは時間の上限を数えない() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let t = running_task(&st, &repo);
    let now = crate::now_ms();
    let min = 60_000;
    // 40 分前に始め、35 分前から 1 分前まで問いの答えを待っていた（動いていたのは 6 分）。上限は 30 分
    for (at, kind, body) in [
        (now - 40 * min, "started", json!({})),
        (
            now - 35 * min,
            "question.asked",
            json!({ "source": "tool" }),
        ),
        (now - min, "question.answered", json!({})),
    ] {
        st.store
            .conn()
            .execute(
                "INSERT INTO task_events (task_id, at_ms, kind, body) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![t.id, at, kind, body.to_string()],
            )
            .unwrap();
    }
    limits::tick(&st, now).await;
    assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "running");
    // 待っていなければ上限で止めて聞く
    let t2 = running_task(&st, &repo);
    st.store
        .conn()
        .execute(
            "INSERT INTO task_events (task_id, at_ms, kind, body) VALUES (?1, ?2, 'started', '{}')",
            rusqlite::params![t2.id, now - 40 * min],
        )
        .unwrap();
    limits::tick(&st, now).await;
    assert_eq!(st.store.task(&t2.id).unwrap().unwrap().status, "stuck");
}

#[tokio::test]
async fn 複数のリポジトリの計画を承認すると_順に結んだ作業を作り_送り先はいちばん厳しいものに揃う()
{
    use crate::ai::capability::{Fact, ModelCaps, Source};
    let dir = tempfile::tempdir().unwrap();
    let (st, app_repo) = app_with(dir.path(), "open");
    let lib_dir = crate::git::tests::sample_repo(&dir.path().join("lib"));
    let lib = st
        .store
        .add_repo(&Repo {
            name: "sample-lib".into(),
            destination: "local".into(),
            ..sample_repo(&lib_dir.to_string_lossy())
        })
        .unwrap();
    let m = ModelCaps {
        tool_calling: Fact::known(true, Source::Probe, Some(1)),
        context_tokens: Fact::known(32_768, Source::Provider, Some(1)),
        ..ModelCaps::new("local/altair-qwen3_8b:32k")
    };
    st.store.put_model_caps(&m, Source::Probe, 1).unwrap();
    let plan = format!(
        "## sample-lib\n足す\n## {}\n使う\n```json\n{{\"parts\":[{{\"repo\":\"sample-lib\",\"title\":\"関数を足す\",\"goal\":\"format を足す\"}},{{\"repo\":\"{}\",\"title\":\"使う\",\"goal\":\"format を使う\"}}]}}\n```",
        app_repo.name, app_repo.name
    );
    let parent = st
        .store
        .insert_task(&Task {
            title: "日付をそろえる".into(),
            assignee: "altair".into(),
            repo_id: Some(app_repo.id.clone()),
            status: "plan".into(),
            plan,
            ..Default::default()
        })
        .unwrap();
    multi::record_link(
        &st,
        &parent.id,
        &multi::Link {
            group: "g1".into(),
            role: multi::PARENT.into(),
            repos: vec![app_repo.id.clone(), lib.id.clone()],
            read: vec![lib.id.clone()],
            destination: multi::strictest([
                app_repo.destination.as_str(),
                lib.destination.as_str(),
            ]),
            parent: String::new(),
        },
    );
    let parent = st.store.task(&parent.id).unwrap().unwrap();
    let kids = multi::approve_parent(&st, &parent).await.unwrap();
    assert_eq!(kids.len(), 2);
    // 計画の順（使われる側 → 使う側）
    assert_eq!(kids[0].repo_id.as_deref(), Some(lib.id.as_str()));
    assert_eq!(kids[1].repo_id.as_deref(), Some(app_repo.id.as_str()));
    for k in &kids {
        assert_eq!(k.status, "queued", "見張りが順に始める");
        assert!(
            k.model.starts_with("local/"),
            "制限なしのリポジトリもローカルのモデル：{}",
            k.model
        );
        let l = multi::link_of(&st, &k.id).unwrap();
        assert_eq!(
            (l.role.as_str(), l.parent.as_str()),
            (multi::PART, parent.id.as_str())
        );
        assert!(
            !l.read.contains(k.repo_id.as_ref().unwrap()),
            "自分のリポジトリは読むだけにしない"
        );
    }
    assert_eq!(
        st.store
            .task_chain(&kids[1].id)
            .unwrap()
            .unwrap()
            .after_id
            .as_deref(),
        Some(kids[0].id.as_str())
    );
    assert_eq!(st.store.task(&parent.id).unwrap().unwrap().status, "done");
    // 順どおり：1 つ目が終わるまで 2 つ目は始めない。1 つ目が失敗したら 2 つ目は始めず（取り込まない）、まとめた作業も止めて聞く
    assert!(batch::ready(&st, &kids[0].id));
    assert!(!batch::ready(&st, &kids[1].id));
    st.store
        .set_task_status(&kids[0].id, "failed", &[], Some("x"))
        .unwrap();
    assert!(!batch::ready(&st, &kids[1].id));
    assert_eq!(multi::view(&st, &parent.id).unwrap()["state"], "stuck");
    st.store
        .set_task_status(&kids[0].id, "done", &[], None)
        .unwrap();
    assert!(batch::ready(&st, &kids[1].id));
    assert_eq!(multi::view(&st, &parent.id).unwrap()["state"], "running");
}

#[test]
fn 計画は_claude_の鍵があれば_sonnet_で書き_実行は作業のモデルのまま() {
    let dir = tempfile::tempdir().unwrap();
    let (st, repo) = app_with(dir.path(), "open");
    let task = |model: &str, repo_id: &str| Task {
        model: model.into(),
        repo_id: Some(repo_id.into()),
        ..Default::default()
    };
    let flash = task("deepseek/deepseek-flash", &repo.id);
    // 鍵がなければ、計画も作業のモデルのまま。格上げの先は DeepSeek V4 Pro
    assert_eq!(
        super::flow::plan_model(&st, &flash),
        "deepseek/deepseek-flash"
    );
    assert_eq!(super::flow::upper_model(&st), super::UPPER_MODEL);
    st.keys()
        .write(&crate::keys::target("anthropic"), "fake-anthropic-key")
        .unwrap();
    // 鍵があれば計画は Sonnet 5.5、格上げの先も Sonnet 5.5（格上げは今どおり承認つき）
    assert_eq!(
        super::flow::plan_model(&st, &flash),
        super::flow::CLAUDE_UPPER
    );
    assert_eq!(super::flow::upper_model(&st), super::flow::CLAUDE_UPPER);
    assert!(
        super::flow::is_upper(super::flow::CLAUDE_UPPER)
            && super::flow::is_upper(super::UPPER_MODEL)
    );
    // ローカルのモデルの作業と、外へ出さないリポジトリは Claude に送らない
    assert_eq!(
        super::flow::plan_model(&st, &task("local/altair-qwen3_8b:32k", &repo.id)),
        "local/altair-qwen3_8b:32k"
    );
    let closed = st
        .store
        .add_repo(&Repo {
            destination: "local".into(),
            ..sample_repo(&dir.path().join("other").to_string_lossy())
        })
        .unwrap();
    assert_eq!(
        super::flow::plan_model(&st, &task("deepseek/deepseek-flash", &closed.id)),
        "deepseek/deepseek-flash"
    );
    // Claude は料金表と能力の表にあり、作業のモデルとして選べる
    assert_eq!(
        check_model(&st, &repo, super::flow::CLAUDE_UPPER).unwrap(),
        super::flow::CLAUDE_UPPER
    );
}
