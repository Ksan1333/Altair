//! 窓なしで内蔵サーバーだけを動かす（画面をヘッドレスのブラウザーで確かめるとき用）。
//!
//!   cargo run -p altair-core --example dev_server -- <データのフォルダー> [ポート] [--sample]
//!
//! データは渡したフォルダーに置く（本物のデータの場所は使わない）。ポートを省くか 0 なら空いている番号。
//! 始まったら `{"port": …, "ownerKey": "…"}` を 1 行出す。ownerKey はこの起動だけの持ち主の鍵で、
//! ブラウザーの Cookie（`altair_owner`）に入れると PC の窓と同じに扱われる。止めるときはプロセスを終わらせる。
//!
//! `--sample` を付けると、画面を撮るための架空のデータ（作業・承認待ち・TODO・支出）を入れる。
//! 空のフォルダーにだけ入れる（2 回目は入れない）。
//!
//! 声（M3）を試すとき：`--voice <声の部品の場所>` で本物の whisper-server と VOICEVOX を使い、声を入れる。
//! 返事を作るモデルは `--upstream <偽の上流の URL>`（`http://127.0.0.1:` のものだけ。鍵もお金も使わない）か、
//! `--real-deepseek`（本物の中継。資格情報マネージャーの altair.deepseek を使い、お金がかかる）。

use altair_core::db::{Repo, Store, Task, UsageRecord};
use altair_core::home::{DB_FILE, SETTINGS_FILE};
use altair_core::pricing::Usage;
use altair_core::server::{self, AppState, auth};
use altair_core::settings::Settings;
use serde_json::json;
use std::path::PathBuf;


#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sample = args.iter().any(|a| a == "--sample");
    let real = args.iter().any(|a| a == "--real-deepseek");
    let value_of = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let voice_dir = value_of("--voice");
    let upstream = value_of("--upstream");
    let mut rest = args
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            !a.starts_with("--")
                && !(*i > 0 && matches!(args[i - 1].as_str(), "--voice" | "--upstream"))
        })
        .map(|(_, a)| a);
    let dir = PathBuf::from(rest.next().ok_or("データのフォルダーを渡してください")?);
    let port: u16 = match rest.next() {
        Some(p) => p.parse()?,
        None => 0,
    };
    std::fs::create_dir_all(&dir)?;
    let fresh = !dir.join(DB_FILE).exists();
    let store = Store::open(&dir.join(DB_FILE))?;
    let settings_path = dir.join(SETTINGS_FILE);
    let settings = Settings::load(&settings_path)?;
    let key = auth::new_secret();
    let mut out = json!({ "ownerKey": key });
    if sample && fresh {
        fill_sample(&store, settings.yen_per_usd)?;
    }
    let state = AppState::new(store, settings, Some(settings_path), Some(key.clone()));
    // Deneb も渡したフォルダーの中に作る（本物の Deneb のデータは開かない）
    state.use_deneb_dir(dir.join("deneb"));
    // 試し撮りでは本物の資格情報マネージャーに触れない（見本では架空の鍵が 1 つ入っている形）
    let keys = std::sync::Arc::new(altair_core::keys::MemoryStore::default());
    if sample {
        use altair_core::keys::KeyStore;
        keys.write("altair.deepseek", "sample-not-a-real-key")?;
    }
    state.set_keys(keys);
    if sample {
        if let Some(r) = state
            .store
            .repos()?
            .into_iter()
            .find(|r| r.name.ends_with("（フォルダーの写し）"))
        {
            state.update_settings(|s| {
                s.temp_repos.insert(
                    r.id.clone(),
                    altair_core::settings::TempRepo {
                        kind: "copy".into(),
                        source: r"D:\work\sample-site".into(),
                        copy_dir: String::new(),
                    },
                );
            })?;
        }
        // 「Altair を最新にする」が押せる形を撮るため、架空のホームに Altair の clone の形だけ置く（git は動かさない）
        let clone = dir
            .join("home")
            .join("Documents")
            .join("Claude")
            .join("Altair");
        std::fs::create_dir_all(clone.join(".git"))?;
        std::fs::create_dir_all(clone.join("src-tauri"))?;
        std::fs::write(
            clone.join("src-tauri").join("tauri.conf.json"),
            r#"{"identifier": "com.ksan1333.altair"}"#,
        )?;
        // 「Release する」の中身を撮るため、版と CHANGELOG の形だけ置く（2026-12-06。git も gh も動かさない）
        std::fs::write(
            clone.join("package.json"),
            "{
  \"name\": \"altair\",
  \"version\": \"0.4.0\"
}
",
        )?;
        std::fs::write(
            clone.join("CHANGELOG.md"),
            "# Changelog

## [Unreleased]

### Added

- 作業のモデルに、準備したローカルのモデルを選べるようにした。
- エージェントの聞き返しを受けて、答えたら続けるようにした。

### Fixed

- 一覧の並びを直した。

## [0.4.0] - 2026-12-02

- 前の版
",
        )?;
        // アプリの画面（KsanHub と同じ見せ方）を撮るための、架空の KsanHub の一覧
        let hub = dir.join("home").join("Documents").join("Claude").join("KsanHub");
        std::fs::create_dir_all(&hub)?;
        std::fs::write(
            hub.join("catalog.json"),
            r##"{"groups":[{"id":"tauri","title":"Tauri（Rust）"},{"id":"pages","title":"Web（GitHub Pages）"}],
"apps":[
 {"id":"sample-notes","name":"見本ノート","tagline":"架空のメモのアプリ。見出しで分けて書ける","kind":"nsis","group":"tauri","color":"#3F7FB8","launch":"%NOPE%\\sample.exe","features":["見出しごとに折りたたむ","全文を探す"],"stack":["Tauri 2","React"],"spec":{"env":"Windows 11","need":"なし"},"details":["データはこの PC に置く"]},
 {"id":"sample-map","name":"見本の地図","tagline":"架空の地図のサイト","kind":"pages","group":"pages","color":"#2E8B57","url":"https://example.com/","features":["見るだけ"]}],
"ended":[{"id":"sample-old","name":"見本の古いアプリ","status":"終了","version":"v1.0.0","endedOn":"2026-12-01","color":"#5D6472","tagline":"架空の終わったアプリ"}]}"##,
        )?;
        state.set_home(Some(dir.join("home")));
    }
    if let Some(dir) = &voice_dir {
        state.voice().engines.set_dir(Some(PathBuf::from(dir)));
        state.update_settings(|s| s.voice.enabled = true)?;
    }
    // 返事を作るモデルへの中継（声と会話を試すとき）
    let _relay = if let Some(up) = &upstream {
        if !up.starts_with("http://127.0.0.1:") {
            return Err("--upstream は http://127.0.0.1: のものだけにしてください（本物の API へは --real-deepseek）".into());
        }
        let routes = vec![altair_core::relay::Route {
            provider: "deepseek".into(),
            upstream: up.clone(),
            credential: "probe.deepseek".into(),
        }];
        let keys: altair_core::relay::KeySource =
            std::sync::Arc::new(|_: &str| Some("fake-upstream-key".to_string()));
        let r = altair_core::relay::start(
            state.clone(),
            altair_core::relay::RelayConfig { routes, keys },
        )
        .await?;
        state.set_chat_link(Some(r.chat_link()));
        Some(r)
    } else if real {
        let r =
            altair_core::relay::start(state.clone(), altair_core::relay::RelayConfig::production())
                .await?;
        state.set_chat_link(Some(r.chat_link()));
        Some(r)
    } else {
        None
    };
    let voice_state = state.clone();
    let running = server::start(state, port).await?;
    out["port"] = json!(running.port());
    println!("{out}");
    if voice_dir.is_none() {
        std::future::pending::<()>().await;
    }
    // 声の部品を使うときは、標準入力が閉じたら（道具が終わったら）部品を止めて終わる
    tokio::task::spawn_blocking(|| {
        let mut sink = String::new();
        while std::io::stdin()
            .read_line(&mut sink)
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            sink.clear();
        }
    })
    .await?;
    voice_state.voice().engines.stop_all().await;
    Ok(())
}

/// 架空の見本（名前は sample-*。実在の人・端末・リポジトリの名前は使わない）
fn fill_sample(s: &Store, rate: f64) -> Result<(), Box<dyn std::error::Error>> {
    let now = altair_core::now_ms();
    let min = 60_000;
    // ローカルのモデル（架空の Ollama の読み取り）：既定の窓のままの元のモデルと、作業用に準備した派生モデル
    {
        use altair_core::ai::capability::{Fact, ModelCaps, Source};
        for (id, ctx, tools) in [
            ("local/sample-coder:7b", 4096, Source::Provider),
            ("local/altair-sample-coder-7b:32k", 32_768, Source::Probe),
            ("local/altair-sample-coder-14b:32k", 32_768, Source::Probe),
        ] {
            let m = ModelCaps {
                tool_calling: Fact::known(true, tools, Some(now)),
                vision: Fact::known(false, Source::Provider, Some(now)),
                context_tokens: Fact::known(ctx, Source::Provider, Some(now)),
                ..ModelCaps::new(id)
            };
            s.put_model_caps(&m, tools, now)?;
        }
    }
    let repo = |name: &str| -> Result<Repo, Box<dyn std::error::Error>> {
        Ok(s.add_repo(&Repo {
            id: String::new(),
            name: name.into(),
            path: format!(r"C:\sample\{name}"),
            default_branch: "main".into(),
            check_command: "npm run check".into(),
            allow_commands: vec![],
            push_mode: "review".into(),
            destination: "open".into(),
            show_diff: true,
            needs_release: false,
            server_paths: vec![],
            created_ms: 0,
            updated_ms: 0,
        })?)
    };
    let (app, tool, web) = (
        repo("sample-app")?,
        repo("sample-tool")?,
        repo("sample-web")?,
    );
    let task = |title: &str,
                repo: &Repo,
                status: &str,
                ago_min: i64,
                limit: i64|
     -> Result<Task, Box<dyn std::error::Error>> {
        let t = s.insert_task(&Task {
            title: title.into(),
            assignee: "altair".into(),
            repo_id: Some(repo.id.clone()),
            goal: format!("{title}。終わったら npm run check が通ること。"),
            status: status.into(),
            model: "deepseek/deepseek-flash".into(),
            limit_yen: Some(limit),
            ..Default::default()
        })?;
        let branch = format!("altair/{}", &t.id[t.id.len() - 8..]);
        s.conn().execute(
            "UPDATE tasks SET created_ms = ?2, updated_ms = ?3, branch = ?4 WHERE id = ?1",
            rusqlite::params![
                t.id,
                now - ago_min * min,
                now - ago_min.min(3) * min,
                branch
            ],
        )?;
        s.add_task_event(&t.id, "started", &json!({}))?;
        s.conn().execute(
            "UPDATE task_events SET at_ms = ?2 WHERE task_id = ?1",
            rusqlite::params![t.id, now - ago_min * min],
        )?;
        Ok(t)
    };
    let a = task("設定画面に書き出しボタンを足す", &app, "approval", 18, 300)?;
    let b = task("ログの日付の書式をそろえる", &tool, "running", 41, 300)?;
    let c = task("README の手順を直す", &web, "queued", 2, 100)?;
    // 空き時間帯の予約（M2-5）：3 時間後に始める
    let at = now + 3 * 3_600_000;
    s.add_task_event(&c.id, "scheduled", &json!({ "atMs": at, "offPeak": true }))?;
    s.conn().execute(
        "UPDATE tasks SET start_at_ms = ?1, result = ?2 WHERE id = ?3",
        rusqlite::params![
            at,
            format!(
                "空き時間帯（{} 時ごろ）に始めます",
                (at / 3_600_000 + 9) % 24
            ),
            c.id
        ],
    )?;
    let d = task("依存の更新を調べる", &app, "done", 170, 300)?;
    s.conn().execute(
        "UPDATE tasks SET updated_ms = ?2, result = 'モデルが終わりました' WHERE id = ?1",
        rusqlite::params![d.id, now - 48 * min],
    )?;
    s.add_task_event(&d.id, "session.idle", &json!(null))?;
    // 計画の承認待ちと、確認に続けて 2 回落ちて止めて聞いている作業（M2-1）
    let p = task("一覧に並べ替えを足す", &web, "plan", 6, 300)?;
    s.set_task_plan(
        &p.id,
        "解釈：一覧の頭の行を押すと、名前・日付・大きさで並べ替えられるようにする（押すたびに昇順・降順が替わる）。\n\n## 計画（まだファイルは変更しません）\n\n### 1. 変えるファイル\n- `src/list.ts`（並べ替えの関数を足す）\n- `src/list.test.ts`（並べ替えの試験を足す）\n\n\
         ### 2. 手順\n1. 名前・日付・大きさで並べ替える関数を作る\n   ```\n   sortBy(items, \"date\")\n   ```\n2. 一覧の頭の行を押すと並びが変わるようにする\n\n\
         ### 3. 確かめ方\n- `npm run check` が通ること\n\n### 4. 気になること\n同じ名前のときの順は、**日付の新しい順**にします。",
    )?;
    s.add_task_event(&p.id, "plan.ready", &json!({ "chars": 180 }))?;
    let k = task("古い設定を読めるようにする", &tool, "stuck", 64, 300)?;
    for (i, code) in [1, 1].iter().enumerate() {
        s.add_task_event(
            &k.id,
            "check",
            &json!({ "command": "npm run check", "passed": false, "code": code, "timedOut": false, "secs": 38 + i,
                     "tail": "> sample-tool@0.1.0 check\n> vitest run\n\n FAIL  src/config.test.ts > 古い設定を読む\nAssertionError: expected undefined to be 'dark'\n\n Tests  1 failed | 41 passed (42)" }),
        )?;
    }
    s.set_check_fails(&k.id, 2)?;
    s.conn().execute(
        "UPDATE tasks SET result = '確認のコマンドが続けて 2 回落ちました。上のモデルでやり直すか、やめる（捨てる）かを選んでください', worktree = 'C:/sample/wt' WHERE id = ?1",
        rusqlite::params![k.id],
    )?;
    // 金額の上限で止めて聞いている作業（M2-2）
    let mny = task("依存を新しくする", &app, "stuck", 95, 300)?;
    s.add_task_event(&mny.id, "stuck", &json!({ "why": "money" }))?;
    s.conn().execute(
        "UPDATE tasks SET spent_usd = 1.95, worktree = 'C:/sample/wt2', \
         result = '1 つの作業の上限（300 円）に達したので止めました。上限を上げて続けるか、やめるかを選んでください' WHERE id = ?1",
        rusqlite::params![mny.id],
    )?;
    // 取り込みの承認待ち（見てから）と、ワークフローが変わっていて止めて聞いている作業（M2-3）
    let rv = task("ボタンの文言をそろえる", &web, "review", 30, 300)?;
    s.add_task_event(&rv.id, "check", &json!({ "command": "npm run check", "passed": true, "code": 0, "timedOut": false, "secs": 41, "tail": "" }))?;
    s.add_task_event(&rv.id, "merge.start", &json!({}))?;
    s.add_task_event(&rv.id, "merge.review", &json!({}))?;
    // 変えた量（作業の一覧の「変えた行」。2026-12-03）
    s.add_task_event(
        &rv.id,
        "stat",
        &json!({ "files": 4, "added": 128, "removed": 37 }),
    )?;
    s.conn().execute("UPDATE tasks SET result = '確認が通りました。差分を見て、取り込むか決めてください' WHERE id = ?1", rusqlite::params![rv.id])?;
    {
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfz0AEAAQIAQEAfgUQAAAAAElFTkSuQmCC").map_err(std::io::Error::other)?;
        s.replace_task_shots(
            &rv.id,
            &[
                ("pc-work-detail", "work-detail", "pc", &png),
                ("vega-work-detail", "work-detail", "vega", &png),
            ],
        )?;
    }
    // 作業のやりとり（2026-12-02）。モデルの文・考えたこと・道具の使い方・持ち主の一言
    let at = now - 40 * 60_000;
    let talk = json!([
        { "at": at, "who": "altair", "kind": "text", "text": "次の作業をしてください。\nボタンの文言を「保存する」「やめる」にそろえる。終わったら npm run check を流して git commit まで。" },
        { "at": at + 20_000, "who": "model", "kind": "think", "text": "まずボタンの文言がどこにあるか探す。settings と form の 2 か所にありそう。" },
        { "at": at + 30_000, "who": "model", "kind": "tool", "tool": "grep", "status": "completed", "text": "探しました：保存" },
        { "at": at + 40_000, "who": "model", "kind": "tool", "tool": "read", "status": "completed", "text": "読みました：web/src/screens/Settings.tsx" },
        { "at": at + 50_000, "who": "model", "kind": "tool", "tool": "read", "status": "completed", "text": "読みました：web/src/components/Form.tsx" },
        { "at": at + 60_000, "who": "model", "kind": "tool", "tool": "edit", "status": "completed", "text": "書き換えました：web/src/screens/Settings.tsx" },
        { "at": at + 70_000, "who": "model", "kind": "tool", "tool": "edit", "status": "completed", "text": "書き換えました：web/src/components/Form.tsx" },
        { "at": at + 80_000, "who": "model", "kind": "text", "text": "ボタンの文言を 2 か所そろえました。\n\n- 設定：「保存」→「保存する」\n- 入力欄：「キャンセル」→「やめる」" },
        { "at": at + 600_000, "who": "owner", "kind": "text", "text": "確認の画面のボタンもそろえて" },
        { "at": at + 620_000, "who": "model", "kind": "tool", "tool": "read", "status": "completed", "text": "読みました：web/src/components/Confirm.tsx" },
        { "at": at + 630_000, "who": "model", "kind": "tool", "tool": "bash", "status": "error", "text": "コマンドを動かしました：npm run check", "detail": "src/components/Confirm.tsx(12,7): error TS2322: Type 'number' is not assignable to type 'string'." },
        { "at": at + 650_000, "who": "model", "kind": "tool", "tool": "edit", "status": "completed", "text": "書き換えました：web/src/components/Confirm.tsx" },
        { "at": at + 700_000, "who": "model", "kind": "tool", "tool": "bash", "status": "completed", "text": "コマンドを動かしました：npm run check" },
        { "at": at + 720_000, "who": "model", "kind": "text", "text": "確認の画面も「やめる」にそろえ、型の間違いを直しました。`npm run check` は通っています。" }
    ]);
    s.save_transcript(&rv.id, "ses_sample", &talk.to_string())?;
    // 取り込み待ちが 2 件以上あると、一覧に「まとめて取り込む」が出る
    let rv2 = task("設定の説明を足す", &web, "review", 20, 300)?;
    s.add_task_event(
        &rv2.id,
        "merge.review",
        &json!({ "summary": "設定の説明を足す" }),
    )?;
    s.add_task_event(
        &rv2.id,
        "stat",
        &json!({ "files": 1, "added": 12, "removed": 0 }),
    )?;
    let wf = task("テストを毎回流す", &tool, "stuck", 50, 300)?;
    s.add_task_event(&wf.id, "merge.start", &json!({}))?;
    s.add_task_event(&wf.id, "stuck", &json!({ "why": "workflow" }))?;
    s.conn().execute(
        "UPDATE tasks SET worktree = 'C:/sample/wt3', \
         result = 'GitHub Actions のワークフロー（.github/workflows/test.yml）が変わっているので push しません（共通ルール）。中身を見て決めてください' WHERE id = ?1",
        rusqlite::params![wf.id],
    )?;
    // エージェントの聞き返しで止まっている作業（2026-12-06）
    let qs = task("一覧に絞り込みを足す", &app, "stuck", 12, 300)?;
    let q_body = json!({
        "directory": "C:/sample/wt4",
        "questions": [{ "question": "絞り込みはどの画面に足しますか", "header": "画面", "options": [{ "label": "作業の一覧", "description": "" }, { "label": "会話の一覧", "description": "" }] }],
        "text": "絞り込みはどの画面に足しますか（作業の一覧・会話の一覧）",
        "source": "tool",
        "from": "running",
    });
    let q_id = s.add_approval(Some(&qs.id), None, "sample-question-1", "question", &q_body)?;
    s.add_task_event(
        &qs.id,
        "question.asked",
        &json!({ "approvalId": q_id, "question": q_body["text"], "source": "tool" }),
    )?;
    s.add_task_event(&qs.id, "stuck", &json!({ "why": "question" }))?;
    s.conn().execute(
        "UPDATE tasks SET worktree = 'C:/sample/wt4', result = ?2 WHERE id = ?1",
        rusqlite::params![
            qs.id,
            format!(
                "エージェントが聞いています：{}",
                q_body["text"].as_str().unwrap_or_default()
            )
        ],
    )?;
    // 複数のリポジトリにまたがる作業（2026-12-06）：まとめた作業と、リポジトリごとの作業（1 つ目は取り込み済み、2 つ目は止めて聞いている）
    let gp = task("日付の書式を全体でそろえる", &app, "done", 30, 300)?;
    let g1 = task("書式の関数を足す", &tool, "done", 25, 300)?;
    let g2 = task("書式の関数を使う", &app, "stuck", 10, 300)?;
    let g3 = task("画面の日付を直す", &web, "queued", 9, 300)?;
    let link = |role: &str, parent: &str| json!({ "group": "sample-group", "role": role, "repos": [app.id, tool.id, web.id], "read": [], "destination": "open", "parent": parent });
    s.add_task_event(&gp.id, "multi.link", &link("parent", ""))?;
    s.add_task_event(
        &gp.id,
        "multi.children",
        &json!({ "ids": [g1.id, g2.id, g3.id] }),
    )?;
    for g in [&g1, &g2, &g3] {
        s.add_task_event(&g.id, "multi.link", &link("part", &gp.id))?;
    }
    s.add_task_event(&g2.id, "stuck", &json!({ "why": "check" }))?;
    s.conn().execute(
        "UPDATE tasks SET result = 'リポジトリごとに 3 個の作業に分けました。前の作業が取り込めてから、次を始めます' WHERE id = ?1",
        rusqlite::params![gp.id],
    )?;
    // フォルダーの写しで作業し、反映を待っている作業（2026-12-06。仮の登録は main で設定に書く）
    let site = repo("sample-site（フォルダーの写し）")?;
    let fr = task("見出しの色を直す", &site, "review", 7, 100)?;
    s.conn().execute(
        "UPDATE tasks SET worktree = 'C:/sample/wt5', result = '確認が通りました。差分を見て「反映する」を押すと、元のフォルダーに書き戻します（書き戻す前に元を控えに取ります）' WHERE id = ?1",
        rusqlite::params![fr.id],
    )?;
    // 知らせの履歴（M2-4）
    let min = 60_000;
    s.add_notice(
        now - 300 * min,
        "result",
        "終わりました：ボタンの色をそろえる",
        "push しました（3f2a9c1）",
        "s1",
        false,
        "",
        "summarized",
    )?;
    // 先回りの知らせ（架空。M4-2）
    s.add_notice(
        now - 260 * min,
        "summary",
        "朝のまとめ",
        "夜の知らせ 1 件・終わった作業 2・承認待ち 1・昨日 38 円（今月 4012 円）・Release まだ 1",
        "s5",
        false,
        "#/notices",
        "sent",
    )?;
    s.add_notice(
        now - 250 * min,
        "release",
        "Release がまだです：sample-app",
        "v1.2.0 のあとに commit が 4 個あります（いちばん古いのは 5 日前）",
        "s6",
        false,
        "#/work",
        "sent",
    )?;
    s.add_notice(
        now - 240 * min,
        "tidy",
        "片づけ忘れ：sample-tool",
        "commit していない変更 2 ファイルが 3 日以上そのままです",
        "s7",
        false,
        "#/work",
        "sent",
    )?;
    s.add_notice(
        now - 200 * min,
        "budget",
        "月の予算の 80% を超えました",
        "今月 4012 円 / 5000 円",
        "s2",
        false,
        "#/spend",
        "sent",
    )?;
    s.add_notice(
        now - 40 * min,
        "result",
        "止めて聞いています：テストを毎回流す",
        "GitHub Actions のワークフローが変わっています",
        "s3",
        true,
        &format!("#/work/{}", wf.id),
        "sent",
    )?;
    s.add_notice(
        now - 3 * min,
        "approval",
        "取り込みの承認待ち：ボタンの文言をそろえる",
        "確認が通りました。取り込むか決めてください",
        "s4",
        true,
        &format!("#/work/{}", rv.id),
        "sent",
    )?;
    s.read_all_notices(now - 100 * min)?;
    s.conn().execute(
        "UPDATE notifications SET read_ms = NULL WHERE key IN ('s3', 's4', 's6')",
        [],
    )?;
    s.add_approval(
        Some(&a.id),
        None,
        "sample-request-1",
        "bash",
        &json!({
            "command": "npm install date-fns",
            "patterns": ["npm install date-fns"],
            "danger": altair_core::opencode::config::danger_of("npm install date-fns"),
        }),
    )?;
    s.conn().execute(
        "UPDATE approvals SET created_ms = ?1",
        rusqlite::params![now - 2 * min],
    )?;
    s.add_task_event(&a.id, "approval.asked", &json!({ "kind": "bash" }))?;
    s.conn().execute(
        "UPDATE task_events SET at_ms = ?2 WHERE task_id = ?1 AND kind = 'approval.asked'",
        rusqlite::params![a.id, now - 2 * min],
    )?;

    // 支出（円で 1,284 円ほど。今日は 152 円）
    let use_ = |at: i64, task: Option<&Task>, provider: &str, model: &str, yen: f64| {
        s.record_usage(&UsageRecord {
            at_ms: at,
            provider: provider.into(),
            model: model.into(),
            task_id: task.map(|t| t.id.clone()),
            conversation_id: None,
            oc_session: None,
            usage: Usage {
                prompt: 52_000,
                hit: 48_000,
                miss: 4_000,
                cache_write: 0,
                output: 1_800,
                reasoning: 0,
            },
            peak: false,
            usd: yen / rate,
            status: "ok",
            note: None,
            ms: 4_000,
        })
    };
    use_(now - 10 * min, Some(&a), "deepseek", "deepseek-flash", 38.0)?;
    use_(
        now - 20 * min,
        Some(&b),
        "deepseek",
        "deepseek-flash",
        112.0,
    )?;
    use_(now - 30 * min, None, "deepseek", "deepseek-flash", 2.0)?;
    // Claude 財布（T4）：計画に 1 回（Sonnet 5.5）
    s.record_usage(&UsageRecord {
        at_ms: now - 40 * min,
        provider: "anthropic".into(),
        model: "claude-sonnet-5-5".into(),
        task_id: Some(b.id.clone()),
        usd: 34.0 / rate,
        status: "ok",
        note: Some("plan".into()),
        ..Default::default()
    })?;
    let day = 86_400_000;
    let start_of_month = {
        let (y, m) = altair_core::clock::month_jst(now);
        altair_core::clock::month_range_jst(y, m).0
    };
    let past_days = ((now - start_of_month) / day).max(1);
    for i in 1..=past_days.min(10) {
        use_(now - i * day, Some(&d), "deepseek", "deepseek-flash", 87.9)?;
    }
    use_(now - 2 * day, None, "moonshotai", "kimi-k3.1-pro", 253.0)?;
    s.add_subscription("[契約の名前]", 3_000, start_of_month, None)?;

    // 自分の TODO（今日が期限 2 件）
    let end_of_day = start_of_day_jst(now) + day - min;
    for title in [
        "sample-app 1.4.0 の Release ノートを書く",
        "sample-tool の issue #12 に返事をする",
    ] {
        s.insert_task(&Task {
            title: title.into(),
            assignee: "me".into(),
            status: "todo".into(),
            due_ms: Some(end_of_day),
            ..Default::default()
        })?;
    }
    // 会話（架空）
    let conv = s.add_conversation("ログの日付の書式について", "vega")?;
    // この会話から頼んだ作業（2026-12-04）：会話の流れに作業のカードを出す
    s.conn().execute(
        "UPDATE tasks SET conversation_id = ?1 WHERE id IN (?2, ?3)",
        rusqlite::params![conv.id, p.id, rv.id],
    )?;
    s.add_message(
        &conv.id,
        "user",
        "ログの日付の書式は ISO 8601 とローカルの書き方のどちらがいい？",
        None,
        None,
        "ok",
    )?;
    let first = s.add_message(
        &conv.id,
        "assistant",
        "機械が読むなら ISO 8601（2026-11-30T09:00:00+09:00）が向いています。人が読む画面だけ、表示のときにローカルの書き方へ直すのがおすすめです。",
        Some("deepseek/deepseek-flash"),
        Some(0.4 / rate),
        "ok",
    )?;
    s.add_message(
        &conv.id,
        "user",
        "sample-tool のログを ISO 8601 にそろえて",
        None,
        None,
        "ok",
    )?;
    let second = s.add_message(
        &conv.id,
        "assistant",
        "コードを直す頼みなので、「作業にする」から sample-tool の作業として頼んでください。",
        Some("deepseek/deepseek-flash"),
        Some(0.2 / rate),
        "ok",
    )?;
    // この会話で使った量（カレンダーの会話の列に「トークン・円」で出す）
    s.record_usage(&UsageRecord {
        at_ms: now - 3 * min,
        provider: "deepseek".into(),
        model: "deepseek-flash".into(),
        task_id: None,
        conversation_id: Some(conv.id.clone()),
        oc_session: None,
        usage: Usage {
            prompt: 3_200,
            hit: 2_800,
            miss: 400,
            cache_write: 0,
            output: 260,
            reasoning: 0,
        },
        peak: false,
        usd: 0.4 / rate,
        status: "ok",
        ..Default::default()
    })?;
    // 記憶（架空。M4）
    use altair_core::db::NewMemory;
    let m1 = s.add_memory(NewMemory {
        kind: "preference",
        text: "返事は短めがいい",
        source: "manual",
        ..Default::default()
    })?;
    s.update_memory(m1.id, None, None, Some(true))?;
    let m2 = s.add_memory(NewMemory {
        kind: "decision",
        text: "ログの日時は ISO 8601 で書く",
        source: "auto",
        conversation_id: Some(&conv.id),
        message_id: Some(first.id),
    })?;
    s.add_memory(NewMemory {
        kind: "project",
        text: "sample-tool は Release の要らないリポジトリ",
        source: "manual",
        ..Default::default()
    })?;
    s.add_memory(NewMemory {
        kind: "fact",
        text: "平日の昼は仕事で PC を見られない",
        source: "auto",
        ..Default::default()
    })?;
    s.link_used_memories(second.id, &[m1.id, m2.id])?;
    let rel = s.add_conversation("Release ノートの見出し", "pc")?;
    // ファイルを付けたひとこと（架空。2026-12-02）
    let with_file = altair_core::chat::with_files(
        "この見出しを短くして",
        &[altair_core::chat::Attached { data: None, name: "RELEASE_NOTES.md".into(), text: "# sample-app 1.2.0\n\n## 変わったこと\n- 設定の画面に書き出しボタンを足した\n- 一覧を並べ替えられるようにした\n".into() }],
    )
    .map_err(std::io::Error::other)?;
    s.add_message(&rel.id, "user", &with_file, None, None, "ok")?;
    s.add_message(
        &rel.id,
        "assistant",
        "「1.2.0：書き出しと並べ替え」はどうでしょう。",
        Some("deepseek/deepseek-flash"),
        Some(0.0001),
        "ok",
    )?;
    // 画像を付けたひとこと（架空。1×1 の PNG を引き伸ばして出す。2026-12-03）
    {
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfz0AEAAQIAQEAfgUQAAAAAElFTkSuQmCC").map_err(std::io::Error::other)?;
        let seen = s.add_conversation("エラーの画面の写し", "pc")?;
        let up = s.add_upload(&seen.id, "エラーの画面.png", "image/png", &png)?;
        s.add_message(
            &seen.id,
            "user",
            &format!(
                "このエラーは何？\n\n{}",
                altair_core::upload::marker(&up, "エラーの画面.png")
            ),
            None,
            None,
            "ok",
        )?;
        s.add_message(
            &seen.id,
            "assistant",
            "[架空の返事] 設定ファイルが見つからないというエラーです。",
            Some("moonshotai/kimi-k3.1-pro"),
            Some(0.002),
            "ok",
        )?;
    }
    // 調べた返事（架空。出典はふだん閉じておく。2026-12-03）
    let found = s.add_conversation("テンキー付きのキーボード", "pc")?;
    s.add_message(
        &found.id,
        "user",
        "テンキー付きで静かなキーボードを見比べて",
        None,
        None,
        "ok",
    )?;
    s.add_message(
        &found.id,
        "assistant",
        &format!(
            "静かさで選ぶなら、メンブレンの[製品A]か、静音軸の[製品B]です。{}\n- [比べた記事] https://example.com/keyboards\n- [製品Aの説明] https://example.com/a",
            altair_core::search::SOURCES_HEAD
        ),
        Some("deepseek/deepseek-flash"),
        Some(0.0002),
        "ok",
    )?;
    // アーティファクトの会話（架空。ピン止めしておく。2026-12-02）
    let art = s.add_conversation("設定画面の案", "pc")?;
    s.add_message(
        &art.id,
        "user",
        "sample-app の設定画面の案を、スイッチを押せる形で作って",
        None,
        None,
        "ok",
    )?;
    let v1 = r#"<style>body{font-family:"BIZ UDPGothic",sans-serif;margin:24px}h1{font-size:20px}label{display:flex;justify-content:space-between;align-items:center;padding:12px 0;border-bottom:1px solid #8884;max-width:420px}</style>
<h1>sample-app の設定</h1>
<label>夜は知らせない <input type="checkbox" checked></label>
<label>自動で更新する <input type="checkbox"></label>"#;
    let (a, n) = s.save_artifact(&art.id, "設定画面の案", "html", v1, true)?;
    let m = s.add_message(
        &art.id,
        "assistant",
        &format!(
            "スイッチを押して試せます。\n{}",
            altair_core::artifact::marker(&a.id, n)
        ),
        Some("deepseek/deepseek-flash"),
        Some(0.3 / rate),
        "ok",
    )?;
    s.set_artifact_message(&a.id, n, m.id)?;
    s.add_message(
        &art.id,
        "user",
        "押したら下に「保存しました」と出して",
        None,
        None,
        "ok",
    )?;
    let v2 = format!(
        "{v1}\n<p id=\"msg\" role=\"status\"></p>\n<script>for (const c of document.querySelectorAll('input')) c.addEventListener('change', () => {{ document.getElementById('msg').textContent = '保存しました'; }});</script>"
    );
    let (a, n) = s.save_artifact(&art.id, "設定画面の案", "html", &v2, true)?;
    let icon = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#2B5CB0"/><path d="M18 40l10-16l8 12l6-8l6 12" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="46" cy="18" r="5" fill="#FAC775"/></svg>"##;
    let (b, bn) = s.save_artifact(&art.id, "アイコンの案", "svg", icon, true)?;
    let m = s.add_message(
        &art.id,
        "assistant",
        &format!(
            "直しました。アイコンの案も付けます。\n{}\n{}",
            altair_core::artifact::marker(&a.id, n),
            altair_core::artifact::marker(&b.id, bn)
        ),
        Some("deepseek/deepseek-flash"),
        Some(0.4 / rate),
        "ok",
    )?;
    s.set_artifact_message(&a.id, n, m.id)?;
    s.set_artifact_message(&b.id, bn, m.id)?;
    s.pin_conversation(&art.id, true)?;
    // 新しい種類のアーティファクト（React・Tailwind・グラフ・文書・図。架空。2026-12-02）
    let kinds = s.add_conversation("描き方の見本", "pc")?;
    s.add_message(
        &kinds.id,
        "user",
        "数え札と、手順の文書と、流れの図を作って",
        None,
        None,
        "ok",
    )?;
    let react = r#"import { useState } from "react";
import Chart from "chart.js/auto";
import { useEffect, useRef } from "react";

export default function App() {
  const [n, setN] = useState(3);
  const ref = useRef(null);
  useEffect(() => {
    const c = new Chart(ref.current, { type: "bar", data: { labels: ["月", "火", "水"], datasets: [{ label: "回数", data: [n, n + 2, n + 1] }] }, options: { animation: false } });
    return () => c.destroy();
  }, [n]);
  return (
    <div className="p-6 max-w-md mx-auto space-y-4">
      <h1 className="text-xl font-bold text-slate-800">数え札</h1>
      <button id="inc" className="px-4 py-2 rounded-lg bg-blue-600 text-white" onClick={() => setN(n + 1)}>{n} 回</button>
      <canvas ref={ref} height="160"></canvas>
    </div>
  );
}"#;
    let md = "# sample-app の手順\n\n1. 取ってくる\n2. **確かめる**\n3. 出す\n\n```mermaid\nflowchart LR\n  A[取る] --> B[確かめる] --> C[出す]\n```\n";
    let flow = "sequenceDiagram\n  participant P as PC\n  participant V as Vega\n  V->>P: 話す\n  P-->>V: 返事\n";
    let mut marks = Vec::new();
    let mut saved = Vec::new();
    for (title, kind, body) in [
        ("数え札", "react", react),
        ("手順", "markdown", md),
        ("流れ", "mermaid", flow),
    ] {
        let (a, n) = s.save_artifact(&kinds.id, title, kind, body, true)?;
        marks.push(altair_core::artifact::marker(&a.id, n));
        saved.push((a.id, n));
    }
    let m = s.add_message(
        &kinds.id,
        "assistant",
        &format!("3 つ作りました。\n{}", marks.join("\n")),
        Some("deepseek/deepseek-flash"),
        Some(0.5 / rate),
        "ok",
    )?;
    for (id, n) in saved {
        s.set_artifact_message(&id, n, m.id)?;
    }
    Ok(())
}

fn start_of_day_jst(ms: i64) -> i64 {
    let jst = 9 * 3_600_000;
    (ms + jst).div_euclid(86_400_000) * 86_400_000 - jst
}
