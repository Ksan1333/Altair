//! 読み上げる前に、英語の言葉を読み仮名にする（2026-12-01 に「README がアールイーエーディーエムイーと読まれる」と言われた）。
//! VOICEVOX は辞書にない英語を 1 文字ずつ読むので、開発でよく出る言葉だけ置き換える。会話に残る文字はそのまま。
//! 大文字・小文字は区別せず、英数字の続きの途中（`READMEs` の README など）は置き換えない。

use regex::Regex;
use std::sync::OnceLock;

/// 言葉と読み（長いものから合わせる）
const WORDS: &[(&str, &str)] = &[
    ("CHANGELOG", "チェンジログ"),
    ("README", "リードミー"),
    ("GitHub", "ギットハブ"),
    ("OpenCode", "オープンコード"),
    ("DeepSeek", "ディープシーク"),
    ("VOICEVOX", "ボイスボックス"),
    ("Tailscale", "テイルスケール"),
    ("Markdown", "マークダウン"),
    ("TypeScript", "タイプスクリプト"),
    ("JavaScript", "ジャバスクリプト"),
    ("worktree", "ワークツリー"),
    ("Release", "リリース"),
    ("commit", "コミット"),
    ("branch", "ブランチ"),
    ("merge", "マージ"),
    ("push", "プッシュ"),
    ("pull", "プル"),
    ("clone", "クローン"),
    ("Altair", "アルタイル"),
    ("Vega", "ベガ"),
    ("Basho", "バショウ"),
    ("Kimi", "キミ"),
    ("Claude", "クロード"),
    ("Windows", "ウィンドウズ"),
    ("Rust", "ラスト"),
    ("React", "リアクト"),
    ("Node", "ノード"),
    ("check", "チェック"),
    ("test", "テスト"),
    ("build", "ビルド"),
    ("install", "インストール"),
    ("version", "バージョン"),
    ("docs", "ドックス"),
    ("src", "ソース"),
    ("git", "ギット"),
    ("pnpm", "ピーエヌピーエム"),
    ("npm", "エヌピーエム"),
    ("json", "ジェイソン"),
    ("md", "エムディー"),
];

fn table() -> &'static (Regex, Vec<(String, &'static str)>) {
    static T: OnceLock<(Regex, Vec<(String, &'static str)>)> = OnceLock::new();
    T.get_or_init(|| {
        let mut words: Vec<&(&str, &str)> = WORDS.iter().collect();
        words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        let alt = words.iter().map(|(w, _)| regex::escape(w)).collect::<Vec<_>>().join("|");
        // 前後が英数字でないときだけ（ASCII の英数字で区切る。日本語の文字とは続いていてよい）
        let re = Regex::new(&format!(r"(?i)(^|[^A-Za-z0-9])({alt})($|[^A-Za-z0-9])")).expect("読みの表");
        (re, words.iter().map(|(w, r)| (w.to_lowercase(), *r)).collect())
    })
}

/// 読み上げ用の文にする
pub fn for_speech(text: &str) -> String {
    let (re, words) = table();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    // 区切りの文字を分け合う並び（「README.md」）でも続けて合わせるよう、1 つずつ探す
    while let Some(c) = re.captures_at(text, at) {
        let m = c.get(2).expect("言葉");
        out.push_str(&text[at..m.start()]);
        let w = m.as_str().to_lowercase();
        out.push_str(words.iter().find(|(k, _)| *k == w).map_or(m.as_str(), |(_, r)| r));
        at = m.end();
    }
    out.push_str(&text[at..]);
    // 「リードミー.エムディー」の点は「ドット」と読ませる
    out.replace("ー.エムディー", "ー ドット エムディー").replace(".エムディー", " ドット エムディー")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn よく出る英語を読みにする() {
        assert_eq!(for_speech("README に一文を足します"), "リードミー に一文を足します");
        assert_eq!(for_speech("Basho の readme を直す"), "バショウ の リードミー を直す");
        assert_eq!(for_speech("README.md を編集"), "リードミー ドット エムディー を編集");
        assert_eq!(for_speech("pnpm --version を実行してよいですか？"), "ピーエヌピーエム --バージョン を実行してよいですか？");
        assert_eq!(for_speech("GitHub に push しました"), "ギットハブ に プッシュ しました");
    }

    #[test]
    fn 言葉の途中や知らない英語はそのまま() {
        assert_eq!(for_speech("READMEs と testing"), "READMEs と testing");
        assert_eq!(for_speech("sample-app を直す"), "sample-app を直す");
        assert_eq!(for_speech("今日はいい天気"), "今日はいい天気");
    }
}
