//! 窓の明るさとタイトルバーの色を、見た目の設定に合わせる（仕様書 10 章。Windows 11 の DWMWA_CAPTION_COLOR。
//! Windows 10 では効かず、既定の色のまま）。色の値は altair_core::look（tokens.css と突き合わせてある）。

use altair_core::look::caption_colors;
use altair_core::settings::{Look, Theme};

pub fn apply(w: &tauri::WebviewWindow, look: &Look) {
    // 「Windows に合わせる」は窓の明るさを決めない（画面の prefers-color-scheme も Windows に従う）
    let _ = w.set_theme(match look.theme {
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::Light => Some(tauri::Theme::Light),
        Theme::System => None,
    });
    let dark = match look.theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => w.theme().map_or(true, |t| t == tauri::Theme::Dark),
    };
    let (caption, text) = caption_colors(dark, look.home);
    set_caption_colors(w, caption, text);
}

#[cfg(windows)]
fn set_caption_colors(w: &tauri::WebviewWindow, caption: u32, text: u32) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
    };
    let Ok(hwnd) = w.hwnd() else { return };
    for (attr, rgb) in [(DWMWA_CAPTION_COLOR, caption), (DWMWA_TEXT_COLOR, text)] {
        // COLORREF は 0x00BBGGRR
        let colorref: u32 = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF);
        // 失敗しても（Windows 10 など）既定の色のままにする
        unsafe {
            DwmSetWindowAttribute(
                hwnd.0 as _,
                attr as _,
                (&colorref as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
fn set_caption_colors(_w: &tauri::WebviewWindow, _caption: u32, _text: u32) {}
