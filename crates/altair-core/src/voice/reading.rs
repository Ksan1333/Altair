//! 読み上げる前に、英語の言葉を読み仮名にする（2026-12-01 に「README がアールイーエーディーエムイーと読まれる」と言われた）。
//! VOICEVOX は辞書にない英語を 1 文字ずつ読むので、開発でよく出る言葉だけ置き換える。会話に残る文字はそのまま。
//! 大文字・小文字は区別せず、英数字の続きの途中（`READMEs` の README など）は置き換えない。

/// 言葉と読み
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

/// 読み上げ用の文にする：英数字のひと続き（`README.md` なら README と md）ごとに、表にあれば読みにする
pub fn for_speech(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(WORDS.iter().find(|(w, _)| w.eq_ignore_ascii_case(word)).map_or(word.as_str(), |(_, r)| r));
            word.clear();
        }
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    // 「リードミー.エムディー」の点は「ドット」と読ませる
    out.replace(".エムディー", " ドット エムディー")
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
