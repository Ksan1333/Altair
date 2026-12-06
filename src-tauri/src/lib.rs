//! Altair の PC アプリ。本体（altair-core）の内蔵サーバーとモデルへの中継を動かし、窓（WebView2）とタスクトレイを出す（仕様書 10・14 章）。
//!
//! - 窓は `http://127.0.0.1:<ポート>/` を開くだけ（Vega と同じ画面）。起動ごとに作る鍵を Cookie（`altair_owner`）で窓にだけ渡す
//! - 窓を閉じてもトレイに残る。終わるのはトレイの「終了」だけ
//! - `--hidden` で起動すると窓を出さない（ログインしたときの起動）。二重には起動しない（2 つ目は、動いている方の窓を出して終わる）
//! - 起動できないとき（DB が壊れている・ポートが使われているなど）は、理由を出して終わる。DB には何も書かない

mod caption;
mod other_audio;
mod voice;
mod webview_data;

use altair_core::db::Store;
use altair_core::opencode;
use altair_core::relay::{self, RelayConfig, RunningRelay};
use altair_core::server::window::WindowAction;
use altair_core::server::{self, AppState, RunningServer, Shared};
use altair_core::settings::{Look, Settings};
use altair_core::{home, log};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const TRAY: &str = "main";

struct Ctx {
    server: Mutex<Option<RunningServer>>,
    /// モデルへの中継（`127.0.0.1` の空いている番号。OpenCode のプロバイダーの宛先）
    relay: Mutex<Option<RunningRelay>>,
    state: Shared,
    owner_key: String,
    port: u16,
    webview_dir: PathBuf,
}

pub fn run() {
    let hidden = std::env::args().any(|a| a == "--hidden");
    let app = tauri::Builder::default()
        // 2 つ目を起動したら、動いている方の窓を出す。この呼び出しは 2 つ目のプロセスから同期で届いた知らせの
        // 処理の中で来て、そこでは WebView2 の窓を作れない（MediaRelay で分かった）。いったん返してから出す
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            let h = app.clone();
            let _ = app.run_on_main_thread(move || open_main(&h));
        }))
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            let started = Instant::now();
            let user_home = app.path().home_dir()?;
            let data_dir = home::data_dir(&user_home);
            if let Err(e) = log::init(&data_dir.join("logs")) {
                eprintln!("記録を始められません（記録なしで動きます）: {e}");
            }
            let ctx = match start_core(&data_dir, &user_home) {
                Ok(c) => c,
                Err(message) => {
                    tracing::error!("起動できません: {message}");
                    fatal(&format!("Altair を起動できません。\n\n{message}"));
                    std::process::exit(1);
                }
            };
            let handle = app.handle().clone();
            ctx.state.on_look_changed(move |look| {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if let Some(w) = h.get_webview_window(webview_data::MAIN) {
                        caption::apply(&w, &look);
                    }
                });
            });
            // 知らせ（M2-4）：PC には Windows の通知で出す。中身は題名と 1 行だけ
            let handle = app.handle().clone();
            ctx.state.on_toast(move |n| {
                use tauri_plugin_notification::NotificationExt;
                if let Err(e) = handle
                    .notification()
                    .builder()
                    .title(&n.title)
                    .body(&n.body)
                    .show()
                {
                    tracing::warn!("Windows の通知を出せません: {e}");
                }
            });
            let handle = app.handle().clone();
            ctx.state
                .on_window(move |action| window_action(&handle, action));
            // 最新にしたあと、手伝いの台本が入れ替えて起動し直す（selfupdate.rs）
            let quit = app.handle().clone();
            ctx.state.on_quit(move || quit.exit(0));
            let state = ctx.state.clone();
            app.manage(ctx);
            build_tray(app.handle())?;
            // 声（M3）：ホットキー・録音・再生
            voice::setup(app.handle(), &state)?;
            // BGM：ほかのアプリが音を出したら止める
            other_audio::watch(app.handle());
            tracing::info!(
                "Altair {} を起動しました（トレイまで {} ms）",
                altair_core::VERSION,
                started.elapsed().as_millis()
            );
            if !hidden {
                show_main(app.handle())?;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Altair を起動できません");

    app.run(|app, event| match event {
        // 窓を閉じただけなら終わらない（トレイに残る）。トレイの「終了」は code が Some で来る
        tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        // 「Windows に合わせる」の間に Windows の明るさが変わったら、タイトルバーの色をそろえ直す
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::ThemeChanged(_),
            ..
        } => {
            if let (Some(w), Some(ctx)) = (app.get_webview_window(&label), app.try_state::<Ctx>()) {
                caption::apply(&w, &ctx.state.settings().look);
            }
        }
        // 最小化したか・戻ったかを画面に知らせる（BGM を止める・流し直す。WebView2 は最小化しても document.hidden に
        // ならないことがあるため）。最小化すると Windows は大きさ 0 の Resized を送る
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Resized(_),
            ..
        } => {
            if let Some(w) = app.get_webview_window(&label) {
                let shown = !w.is_minimized().unwrap_or(false) && w.is_visible().unwrap_or(true);
                let _ = w.eval(format!(
                    "window.dispatchEvent(new CustomEvent('altair:shown',{{detail:{shown}}}))"
                ));
            }
        }
        tauri::RunEvent::Exit => stop_server(app),
        _ => {}
    });
}

/// 設定と DB を開き、内蔵サーバーを始める。だめなら、利用者に見せる理由を返す
fn start_core(data_dir: &Path, user_home: &Path) -> Result<Ctx, String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("データの場所を作れません（{}）: {e}", data_dir.display()))?;
    let settings_path = data_dir.join(home::SETTINGS_FILE);
    let settings = Settings::load(&settings_path).map_err(|e| {
        format!(
            "設定のファイルを読めません（{}）: {e}",
            settings_path.display()
        )
    })?;
    let db_path = data_dir.join(home::DB_FILE);
    let store = Store::open(&db_path).map_err(|e| format!("{e}\n\n{}", db_path.display()))?;
    let owner_key = server::auth::new_secret();
    let port = settings.port;
    let state = AppState::new(
        store,
        settings,
        Some(settings_path),
        Some(owner_key.clone()),
    );
    let running = tauri::async_runtime::block_on(server::start(state.clone(), port)).map_err(|e| {
        format!("内蔵サーバーを 127.0.0.1:{port} で始められません。ほかのアプリがこの番号を使っているかもしれません（設定の port で変えられます）。\n\n{e}")
    })?;
    let relay =
        tauri::async_runtime::block_on(relay::start(state.clone(), RelayConfig::production()))
            .map_err(|e| format!("モデルへの中継を始められません。\n\n{e}"))?;
    state.set_chat_link(Some(relay.chat_link()));
    // OpenCode は使うときに起こす（ここでは起こし方を決めるだけ）
    let s = state.settings();
    // 作業用ユーザーが決まっていれば、そのユーザーで作業の場所の中で起こす（16 章。決まっていなければ持ち主のまま）
    let work_root_for_user = std::path::PathBuf::from(s.work_root.trim());
    let work_user = (!s.work_user.trim().is_empty() && work_root_for_user.is_absolute())
        .then(|| (s.work_user.trim(), work_root_for_user.as_path()));
    let plan = opencode::LaunchPlan::production(
        data_dir,
        &s.opencode_path,
        s.opencode_allow_net,
        &relay,
        work_user,
    );
    state.set_opencode(Some(opencode::OpenCode::new(&state, plan)));
    state.set_mirror_root(work_user.map(|(_, w)| opencode::work_layout::mirrors(w)));
    state.set_work_user(work_user.map(|(u, _)| u.to_string()));
    state.set_work_root(match work_user {
        Some((_, w)) => opencode::work_layout::worktrees(w),
        None => home::work_root(user_home),
    });
    // 前の実行が消せずに残した作業の一時フォルダーを、起動のときに片づける（2026-12-05）
    if let Some((_, work)) = work_user {
        opencode::clean_old_temp(&opencode::work_layout::temp(work));
    }
    // 作業のとき外部のモデルにも共通ルールを渡す（2026-12-01 ユーザー決定。ないときは送らずに続ける）
    state.set_common_rules(Some(home::common_rules(user_home)));
    // KsanHub の catalog.json を読むためのホームのフォルダー
    state.set_home(Some(user_home.to_path_buf()));
    // 前に動いていた作業は、OpenCode も止まっているので中断にする。見張り（時間の上限・作業中はスリープさせない）を始める
    altair_core::work::interrupt_orphans(&state);
    match state.store.prune_allow_commands() {
        Ok(0) => {}
        Ok(n) => tracing::info!("覚えてはいけなかった「今後も許す」を {n} 個消しました"),
        Err(e) => tracing::warn!("「今後も許す」を確かめられません: {e}"),
    }
    tauri::async_runtime::spawn(altair_core::work::watch(
        std::sync::Arc::downgrade(&state),
        altair_core::power::KeepAwake::start(),
    ));
    // 声の部品（whisper.cpp・VOICEVOX）は使うときに起こし、5 分使わなければ止める
    state.voice().engines.set_dir(Some(data_dir.join("voice")));
    tauri::async_runtime::spawn(altair_core::voice::watch(std::sync::Arc::downgrade(&state)));
    // 「起こしたままにする」なら、起動したときから起こしておく
    let v = state.settings().voice;
    if v.enabled && v.keep_warm {
        let st = state.clone();
        tauri::async_runtime::spawn(async move { st.voice().engines.warm(v.gpu).await });
    }
    // Vega からの要求は、Tailscale の自分のログインのときだけ受ける（読めるまでは受けない）
    tauri::async_runtime::spawn(altair_core::tailscale::watch_login(
        std::sync::Arc::downgrade(&state),
    ));
    Ok(Ctx {
        server: Mutex::new(Some(running)),
        relay: Mutex::new(Some(relay)),
        state,
        owner_key,
        port,
        webview_dir: webview_data::dir(data_dir),
    })
}

/// 窓を出す。出せなかったら記録に書く（トレイ・二重起動から呼ぶとき用）
fn open_main(app: &AppHandle) {
    if let Err(e) = show_main(app) {
        tracing::error!("窓を出せません: {e}");
    }
}

/// 窓を出す（なければ作る）
fn show_main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(webview_data::MAIN) {
        w.show()?;
        w.unminimize()?;
        w.set_focus()?;
        return Ok(());
    }
    let ctx = app.state::<Ctx>();
    let look: Look = ctx.state.settings().look;
    let w = webview_data::create_main(
        app,
        ctx.port,
        &ctx.owner_key,
        ctx.webview_dir.clone(),
        &look,
    )?;
    caption::apply(&w, &look);
    Ok(())
}

/// 画面のいちばん上の帯からの窓の操作。戻り値は、操作のあと最大化しているか
fn window_action(app: &AppHandle, action: WindowAction) -> bool {
    let Some(w) = app.get_webview_window(webview_data::MAIN) else {
        return false;
    };
    let done = match action {
        WindowAction::State => Ok(()),
        WindowAction::Minimize => w.minimize(),
        WindowAction::ToggleMaximize => match w.is_maximized() {
            Ok(true) => w.unmaximize(),
            _ => w.maximize(),
        },
        // 閉じても Altair はトレイに残る（RunEvent::ExitRequested で止める）
        WindowAction::Close => w.close(),
        WindowAction::Drag => w.start_dragging(),
    };
    if let Err(e) = done {
        tracing::warn!("窓を操作できません（{action:?}）: {e}");
    }
    w.is_maximized().unwrap_or(false)
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Altair を開く", true, None::<&str>)?;
    // 呼びかけを待っている間はマイクを開いているので、トレイから 1 回で切れるようにする（仕様書 5 章のプライバシー）
    let wake = CheckMenuItem::with_id(app, "wake", "呼びかけを待つ", true, false, None::<&str>)?;
    app.manage(voice::WakeItem(wake.clone()));
    let quit = MenuItem::with_id(app, "quit", "終了", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &wake, &sep, &quit])?;
    TrayIconBuilder::with_id(TRAY)
        .icon(tauri::image::Image::from_bytes(include_bytes!(
            "../icons/32x32.png"
        ))?)
        .tooltip("Altair")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_main(app),
            "wake" => voice::toggle_wake_from_tray(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn stop_server(app: &AppHandle) {
    let Some(ctx) = app.try_state::<Ctx>() else {
        return;
    };
    tauri::async_runtime::block_on(ctx.state.voice().engines.stop_all());
    // Deneb（統合した完全ローカルの会話）が起こした Ollama も止める
    ctx.state.deneb_shutdown();
    // 先に OpenCode（とその子）を止め、次に中継を止める（流している途中の答えは少しだけ待つ）
    if let Some(oc) = ctx.state.opencode() {
        tauri::async_runtime::block_on(oc.stop());
        ctx.state.set_opencode(None);
    }
    let relay = ctx.relay.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(r) = relay {
        tauri::async_runtime::block_on(r.stop());
    }
    let server = ctx.server.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(s) = server {
        tauri::async_runtime::block_on(s.stop());
    }
    tracing::info!("Altair を終了しました");
}

/// 起動できないときの知らせ（窓もトレイもまだない）
fn fatal(message: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let (text, title) = (wide(message), wide("Altair"));
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("{message}");
}
