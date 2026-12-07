//! アプリの設定。DB の settings テーブルに JSON 1 件で保存する（Kiln と同じ形）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    #[default]
    Ollama,
    Llamacpp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    #[default]
    System,
    /// 昼の星図（明るい。2026-12-07 に Altair と一緒に足した）
    Chart,
    /// 青焼きの星図（暗い。2026-12-07）
    Blueprint,
}

/// 会話の見た目（設定の「見た目」）。星図は会話の分岐を左の帯に星で描く。シンプルは会話の一覧と本文だけ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Sky,
    Simple,
}

/// アプリのアイコン（B・A・C）。起動中の窓のアイコン・画面の中のロゴ・差し色が変わる。exe とショートカットは B のまま
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppIcon {
    #[default]
    B,
    A,
    C,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub engine_kind: EngineKind,
    pub engine_url: String,
    /// Deneb の起動時に Ollama が動いていなければ起動する
    pub engine_autostart: bool,
    /// 明るさ（Windows に合わせる・暗い・明るい）
    pub theme: Theme,
    pub layout: Layout,
    pub icon: AppIcon,
    /// 手入力の VRAM 容量（GB）。自動検出できないときに使う。0 なら未入力
    pub vram_gb_manual: f64,
    /// モデルを VRAM に残す時間（Ollama の keep_alive）。Kiln・Basho と GPU を分け合うので変えられるように
    pub keep_alive: String,
    /// Kiln へ渡す JSON の置き場（空なら既定の場所）
    pub kiln_outbox: String,
    /// 最後に使ったモデル（新しい会話の初期値）
    pub last_model: String,
    /// メモリを使う（全体の切り替え）。オフなら会話へ渡さず、新しく覚えもしない
    pub memory_enabled: bool,
    /// 会話から自動で覚える
    pub memory_auto: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine_kind: EngineKind::Ollama,
            engine_url: "http://127.0.0.1:11434".into(),
            engine_autostart: true,
            theme: Theme::System,
            layout: Layout::Sky,
            icon: AppIcon::B,
            vram_gb_manual: 0.0,
            keep_alive: "5m".into(),
            kiln_outbox: String::new(),
            last_model: String::new(),
            memory_enabled: true,
            memory_auto: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 前の版の設定は見た目を既定で読む() {
        // 1.2.0 までの設定には layout・icon がない
        let old = r#"{"engineKind":"ollama","engineUrl":"http://127.0.0.1:11434","theme":"dark","lastModel":"qwen3:8b"}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((s.theme, s.layout, s.icon), (Theme::Dark, Layout::Sky, AppIcon::B));
        let blue: Settings = serde_json::from_str(r#"{"theme":"blueprint"}"#).unwrap();
        assert_eq!(blue.theme, Theme::Blueprint);
        assert_eq!(s.last_model, "qwen3:8b");
    }

    #[test]
    fn 見た目を書いて読み戻せる() {
        let s = Settings { layout: Layout::Simple, icon: AppIcon::C, ..Default::default() };
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!((json["layout"].as_str(), json["icon"].as_str()), (Some("simple"), Some("c")));
        assert_eq!(serde_json::from_value::<Settings>(json).unwrap(), s);
    }
}
