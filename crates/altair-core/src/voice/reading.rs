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

/// 言葉の読み（表にあれば）
pub fn reading_of(word: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .find(|(w, _)| w.eq_ignore_ascii_case(word))
        .map(|(_, r)| *r)
}

/// コマンドとみなす頭の語（2 語以上続いたら「このコマンド」と読む）
const COMMANDS: &[&str] = &[
    "npm",
    "pnpm",
    "npx",
    "corepack",
    "git",
    "gh",
    "cargo",
    "node",
    "yarn",
    "python",
    "pip",
    "dotnet",
    "make",
    "bash",
    "sh",
    "cmd",
    "powershell",
    "rustup",
    "tauri",
];

/// ファイルの名前・道のりか（`README.md`・`src/App.tsx`。`v1.2` のような数字だけの拡張子は除く）
fn is_file(tok: &str) -> bool {
    let tok = tok.trim_matches(|c: char| {
        !c.is_ascii_alphanumeric() && c != '/' && c != '\\' && c != '.' && c != '_' && c != '-'
    });
    if tok.contains('/') || tok.contains('\\') {
        return tok.chars().any(|c| c.is_ascii_alphabetic());
    }
    match tok.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

/// ASCII のひと続きを読み替える：コマンドなら「このコマンド」、ファイルなら「このファイル」
fn name_run(run: &str, out: &mut String) {
    let words: Vec<&str> = run.split_whitespace().collect();
    if words.len() >= 2 && COMMANDS.contains(&words[0].to_ascii_lowercase().as_str()) {
        let lead = &run[..run.len() - run.trim_start().len()];
        let tail = &run[run.trim_end().len()..];
        out.push_str(lead);
        out.push_str("このコマンド");
        out.push_str(tail);
        return;
    }
    let mut first = true;
    for part in run.split(' ') {
        if !first {
            out.push(' ');
        }
        first = false;
        out.push_str(if is_file(part) {
            "このファイル"
        } else {
            part
        });
    }
}

/// 読み上げではファイル名・コマンドを言わない（2026-12-01 に「ファイル名やコマンド名をいちいち読み上げる。
/// このコマンド・このファイルと読み替えて」と言われた）。`…` で囲んだものも同じ。全文は字幕と会話に出る
pub fn name_out(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            name_run(&std::mem::take(&mut run), &mut out);
            let inner: String = chars.by_ref().take_while(|&d| d != '`').collect();
            out.push_str(if is_file(inner.trim()) {
                "このファイル"
            } else if inner.trim().is_empty() {
                ""
            } else {
                "このコマンド"
            });
        } else if c.is_ascii() && (c.is_ascii_graphic() || c == ' ') {
            run.push(c);
        } else {
            name_run(&std::mem::take(&mut run), &mut out);
            out.push(c);
        }
    }
    name_run(&run, &mut out);
    out
}

/// モデルが英語の名前のすぐ後ろに付けた《読み》を使う（2026-12-03 ユーザーの希望「英語の読み方が変」。表にない製品名などのため）。
/// 「Keychron《キークロン》」は「キークロン」に、「Keychron K2《キークロン ケーツー》」のように空白を挟んだ名前もまとめて置き換える。
/// 読みの前が英数字でなければ、《》だけを外して読みを残す
pub fn apply_ruby(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('《') {
        let Some(close_rel) = rest[open..].find('》') else {
            break;
        };
        let close = open + close_rel;
        let reading = &rest[open + '《'.len_utf8()..close];
        let before = &rest[..open];
        // 読みの前の英数字の名前（空白・記号 . - + を挟んでもよい）を探す
        let trimmed = before.trim_end();
        let start = trimmed
            .char_indices()
            .rev()
            .take_while(|(_, c)| {
                c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '-' | '+' | '&')
            })
            .last()
            .map_or(trimmed.len(), |(i, _)| i);
        let name = trimmed[start..].trim_start();
        let name_at = trimmed.len() - name.len();
        if name.chars().any(|c| c.is_ascii_alphabetic()) && reading.chars().count() <= 40 {
            out.push_str(&before[..name_at]);
        } else {
            out.push_str(before);
        }
        out.push_str(reading);
        rest = &rest[close + '》'.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// 読み上げ用の文にする：ファイル名・コマンドを言い換え、英数字のひと続き（`README` など）ごとに、表にあれば読みにする
pub fn for_speech(text: &str) -> String {
    let text = name_out(&apply_ruby(text));
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(
                WORDS
                    .iter()
                    .find(|(w, _)| w.eq_ignore_ascii_case(word))
                    .map_or(word.as_str(), |(_, r)| r),
            );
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
        assert_eq!(
            for_speech("README に一文を足します"),
            "リードミー に一文を足します"
        );
        assert_eq!(
            for_speech("Basho の readme を直す"),
            "バショウ の リードミー を直す"
        );
        assert_eq!(for_speech("pnpm を使います"), "ピーエヌピーエム を使います");
        assert_eq!(
            for_speech("GitHub に push しました"),
            "ギットハブ に プッシュ しました"
        );
    }

    #[test]
    fn ファイル名とコマンドは_このファイル_このコマンドと読む() {
        assert_eq!(for_speech("README.md を編集"), "このファイル を編集");
        assert_eq!(
            for_speech("docs/spec.md と src\\App.tsx を直します"),
            "このファイル と このファイル を直します"
        );
        assert_eq!(
            for_speech("pnpm --version を実行してよいですか？"),
            "このコマンド を実行してよいですか？"
        );
        assert_eq!(
            for_speech("`npm run check` が通りました"),
            "このコマンド が通りました"
        );
        assert_eq!(for_speech("`App.tsx`を開きます"), "このファイルを開きます");
        // 版や数字はファイルにしない
        assert_eq!(for_speech("v1.2 にしました"), "v1.2 にしました");
    }

    #[test]
    fn モデルが付けた読みを使う() {
        assert_eq!(
            apply_ruby("Keychron《キークロン》 K2 がおすすめ"),
            "キークロン K2 がおすすめ"
        );
        assert_eq!(
            apply_ruby(
                "では Keychron K2《キークロン ケーツー》と HHKB《エイチエイチケービー》です"
            ),
            "では キークロン ケーツーと エイチエイチケービーです"
        );
        assert_eq!(apply_ruby("日本語《にほんご》"), "日本語にほんご");
        assert_eq!(apply_ruby("閉じない《読み"), "閉じない《読み");
        assert_eq!(for_speech("Lofree《ローフリー》 Flow"), "ローフリー Flow");
    }

    #[test]
    fn 言葉の途中や知らない英語はそのまま() {
        assert_eq!(for_speech("READMEs と testing"), "READMEs と testing");
        assert_eq!(for_speech("sample-app を直す"), "sample-app を直す");
        assert_eq!(for_speech("今日はいい天気"), "今日はいい天気");
    }
}
