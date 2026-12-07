//! 見た目の決まりのうち、画面（CSS）の外で使うもの。値は `docs/design/tokens.css` と同じ（テストで突き合わせる）。

use crate::settings::{HomeLook, Theme};

/// タイトルバーの地と文字の色（0xRRGGBB）。地は画面の `--bg`、文字は `--text`（仕様書 10 章：タイトルバーの色は地の色に合わせる）
pub fn caption_colors(dark: bool, home: HomeLook) -> (u32, u32) {
    match (dark, home) {
        (true, _) => (0x0D1322, 0xE9EDF5),
        (false, HomeLook::Sky) => (0xECEFF5, 0x141B2D),
        (false, HomeLook::Simple) => (0xF5F7FB, 0x141B2D),
    }
}

/// 色の組（昼の星図・青焼きの星図）を選んでいるときの地と文字の色。今の夜空・昼の空なら None（caption_colors を使う）
pub fn palette_caption_colors(theme: Theme) -> Option<(u32, u32)> {
    match theme {
        Theme::Chart => Some((0xF5F7FB, 0x141B2D)),
        Theme::Blueprint => Some((0x1D4A86, 0xF4F8FD)),
        _ => None,
    }
}

/// 見た目の設定と Windows の明るさから、タイトルバー（窓の地）の色を決める
pub fn window_colors(theme: Theme, system_dark: bool, home: HomeLook) -> (u32, u32) {
    palette_caption_colors(theme)
        .unwrap_or_else(|| caption_colors(theme.fixed_dark().unwrap_or(system_dark), home))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: &str = include_str!("../../../docs/design/tokens.css");

    /// tokens.css の `selector { ... }` の中の `name: #RRGGBB;` を読む
    fn token(selector: &str, name: &str) -> u32 {
        let start = TOKENS
            .find(&format!("{selector} {{"))
            .unwrap_or_else(|| panic!("{selector} がない"));
        let block = &TOKENS[start..];
        let block = &block[..block.find('}').unwrap()];
        let line = block
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{name}:")))
            .unwrap_or_else(|| panic!("{selector} の {name} がない"));
        let hex = line.split('#').nth(1).unwrap().trim().trim_end_matches(';');
        u32::from_str_radix(hex, 16).unwrap()
    }

    #[test]
    fn タイトルバーの色は_tokens_css_の地と文字と同じ() {
        for (style, home) in [("sky", HomeLook::Sky), ("simple", HomeLook::Simple)] {
            for (theme, dark) in [("dark", true), ("light", false)] {
                let selector = format!(r#"[data-style="{style}"][data-theme="{theme}"]"#);
                assert_eq!(
                    caption_colors(dark, home),
                    (token(&selector, "--bg"), token(&selector, "--text")),
                    "{selector}"
                );
            }
        }
    }

    #[test]
    fn 昼の星図と青焼きのタイトルバーの色も_tokens_css_と同じ() {
        for (palette, theme) in [("chart", Theme::Chart), ("blueprint", Theme::Blueprint)] {
            let selector = format!(r#"[data-palette="{palette}"][data-theme]"#);
            assert_eq!(
                palette_caption_colors(theme),
                Some((token(&selector, "--bg"), token(&selector, "--text"))),
                "{selector}"
            );
        }
        assert_eq!(
            window_colors(Theme::Dark, false, HomeLook::Sky),
            caption_colors(true, HomeLook::Sky)
        );
        assert_eq!(
            window_colors(Theme::System, false, HomeLook::Sky),
            caption_colors(false, HomeLook::Sky)
        );
        assert_eq!(
            window_colors(Theme::Blueprint, false, HomeLook::Sky),
            (0x1D4A86, 0xF4F8FD)
        );
    }
}
