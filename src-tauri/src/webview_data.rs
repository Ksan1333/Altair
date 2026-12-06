//! 窓（WebView2）のデータの場所と、窓の作り方（共通ルールの「WebView2 のデータは `.ksanhub\<アプリ名>\webview`」）。
//! 窓は内蔵サーバーの画面を開き、ポートは設定で変わるので、tauri.conf.json には書かずに MediaRelay と同じくコードで作る。

use altair_core::pc_window;
use altair_core::settings::{Look, Theme};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const MAIN: &str = "main";

/// WebView2 のデータの場所
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("webview")
}

/// 窓を作る。鍵は自分のサーバーの画面にだけ渡し、ほかの場所へは移らない
pub fn create_main(
    app: &AppHandle,
    port: u16,
    owner_key: &str,
    data_dir: PathBuf,
    look: &Look,
) -> tauri::Result<WebviewWindow> {
    let url: tauri::Url = format!("{}/", pc_window::origin(port))
        .parse()
        .expect("正しい URL");
    let dark = !matches!(look.theme, Theme::Light);
    let (bg, _) = altair_core::look::caption_colors(dark, look.home);
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::External(url))
        .title("Altair")
        .inner_size(1280.0, 800.0)
        .min_inner_size(960.0, 600.0)
        // Windows のタイトルバーは出さず、画面のいちばん上の帯を窓の帯にする（Kiln・MediaShelf と同じ）。
        // 縁をつかんで大きさを変えるのと、Windows 11 の影・角の丸みは Tauri がそのまま付ける
        .decorations(false)
        .shadow(true)
        // 画面を読むまでの地の色（白く光らないように）
        .background_color(tauri::window::Color((bg >> 16) as u8, (bg >> 8) as u8, bg as u8, 255))
        .data_directory(data_dir)
        // 窓を開いたら、触らなくても宇宙の BGM を流せるようにする（設定で切れる）。この引数を渡すと wry の既定の
        // 引数が消えるので、既定の --disable-features も一緒に渡す
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required")
        .initialization_script(pc_window::owner_cookie_script(port, owner_key))
        .on_navigation(move |u| pc_window::allowed_navigation(u.scheme(), u.host_str(), u.port(), port))
        // 新しい窓で開くリンク（鍵のサイト・アプリの URL など）は、窓の中では開かず、既定のブラウザーで開く（https だけ）
        .on_new_window(|u, _| {
            let url = u.to_string();
            if altair_core::ksanhub::url_is_safe(&url)
                && let Err(e) = altair_core::ksanhub::open_target(&altair_core::ksanhub::LaunchTarget::Url(url))
            {
                tracing::warn!("リンクを開けません: {e}");
            }
            tauri::webview::NewWindowResponse::Deny
        })
        .build()
}
