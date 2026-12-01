//! 呼びかけ（VOICE-06。2026-12-01 ユーザー決定で M3 に入れた）。
//! PC のマイクの声を区切りごとに whisper で文字にし、先頭が「アルタイル」なら話しかけられたとみなす。
//! 起動語のモデルは学習させない（日本語の既製のものがなく、whisper で十分速いため）。
//! 呼びかけでない区切りは、文字にしたらすぐ捨てる（記録も、外へ送ることもしない）。

/// 名前の聞き取られ方（カタカナにして、空白と句読点を除いたあとで比べる）
const NAMES: [&str; 8] = ["アルタイル", "アルタイール", "アルタイア", "アルタイヤ", "アルテア", "アルタイ", "ALTAIR", "或るタイル"];
/// 名前の前に付けてよい呼びかけ
const CALLS: [&str; 7] = ["ネエ", "ネー", "ネェ", "オイ", "ヘイ", "HEY", "ハイ"];

/// 呼びかけなら、名前のあとに続けて言ったこと（なければ空）を返す。呼びかけでなければ None
pub fn wake_split(heard: &str) -> Option<String> {
    let chars: Vec<char> = heard.chars().collect();
    // 比べる用の文字（カタカナ・大文字）と、元の文字の位置
    let mut norm = String::new();
    let mut pos = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if c.is_whitespace() || "、。，．,.!?！？「」『』…〜~-".contains(*c) {
            continue;
        }
        let k = match *c {
            'ぁ'..='ゖ' => char::from_u32(*c as u32 + 0x60).unwrap_or(*c),
            'a'..='z' => c.to_ascii_uppercase(),
            _ => *c,
        };
        norm.push(k);
        pos.push(i);
    }
    let mut rest = norm.as_str();
    let mut skipped = 0;
    for call in CALLS {
        if let Some(r) = rest.strip_prefix(call) {
            skipped += call.chars().count();
            rest = r;
            break;
        }
    }
    let name = NAMES.iter().filter(|n| rest.starts_with(*n)).max_by_key(|n| n.chars().count())?;
    let used = skipped + name.chars().count();
    // 元の文の、名前のあとから（句読点・空白を除いて）
    let from = pos.get(used).copied().unwrap_or(chars.len());
    // 名前のすぐあとに助詞が続く（「アルタイルが編集した」「アルタイルの設定」）なら、呼びかけではなく文の中の名前。
    // 文の途中で区切られたとき、名前を落として「が編集した」だけを頼みにしていた（2026-12-01）
    // 間（読点・空白）を挟まず、名前のすぐ次の文字を見る
    let right_after = pos.get(used.wrapping_sub(1)).map(|&i| i + 1).unwrap_or(chars.len());
    if skipped == 0
        && let Some(&next) = chars.get(right_after)
        && "がのをにはもとでへやかカガノヲニハモトデヘヤ".contains(next)
    {
        return Some(heard.trim().to_string());
    }
    let tail: String = chars[from..].iter().collect();
    let tail = tail.trim_start_matches(|c: char| c.is_whitespace() || "、。，．,.!?！？".contains(c)).trim_end();
    Some(tail.to_string())
}

/// 比べる用の形（カタカナ・大文字にし、空白と句読点を除く）
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !(c.is_whitespace() || "、。，．,.!?！？「」『』…〜~-・".contains(*c)))
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            'a'..='z' => c.to_ascii_uppercase(),
            _ => c,
        })
        .collect()
}

/// 読み上げの途中に聞こえた声が、Altair が自分で言ったことを拾っただけか（スピーカーの音がマイクに入る）。
/// 聞こえた文の頭 6 文字が、読み上げた文の中にあれば自分の声とみなす
pub fn is_echo(heard: &str, said: &str) -> bool {
    let h = norm(heard);
    let s = norm(said);
    if h.is_empty() || s.is_empty() {
        return false;
    }
    let head: String = h.chars().take(6).collect();
    s.contains(&head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 読み上げた文を拾っただけなら自分の声とみなす() {
        let said = "アルタイルです。明日の東京は晴れで、最高気温は 15 度です。";
        assert!(is_echo("あるたいるです 明日の東京は", said));
        assert!(is_echo("最高気温は15度です", said));
        assert!(!is_echo("アルタイル、ちょっと待って", said));
        assert!(!is_echo("アルタイル", ""));
    }

    #[test]
    fn 先頭の名前で呼びかけを見分け_続きを取り出す() {
        assert_eq!(wake_split("アルタイル").as_deref(), Some(""));
        assert_eq!(wake_split("アルタイル。").as_deref(), Some(""));
        assert_eq!(wake_split("アルタイル、明日の東京の天気は？").as_deref(), Some("明日の東京の天気は？"));
        assert_eq!(wake_split("あるたいる 今日の予定を教えて").as_deref(), Some("今日の予定を教えて"));
        assert_eq!(wake_split("ねえ、アルタイル。調子はどう?").as_deref(), Some("調子はどう?"));
        assert_eq!(wake_split("Altair, what time is it?").as_deref(), Some("what time is it?"));
        assert_eq!(wake_split("アルタイ、起きてる？").as_deref(), Some("起きてる？"));
    }

    #[test]
    fn 名前のすぐあとに助詞が続けば_名前ごと頼みにする() {
        // 文の途中で区切られた続き。名前を落とさない
        assert_eq!(wake_split("アルタイルが編集したっていうことを記述してほしい").as_deref(), Some("アルタイルが編集したっていうことを記述してほしい"));
        assert_eq!(wake_split("アルタイルの設定を開いて").as_deref(), Some("アルタイルの設定を開いて"));
        // 読点や間があれば呼びかけ
        assert_eq!(wake_split("アルタイル、の設定を開いて").as_deref(), Some("の設定を開いて"));
        assert_eq!(wake_split("アルタイル 天気").as_deref(), Some("天気"));
    }

    #[test]
    fn 名前が先頭にない話し声は呼びかけではない() {
        assert_eq!(wake_split("今日の天気は？"), None);
        assert_eq!(wake_split("昨日アルタイルの話をした"), None);
        assert_eq!(wake_split(""), None);
        assert_eq!(wake_split("ある日のこと"), None);
    }
}
