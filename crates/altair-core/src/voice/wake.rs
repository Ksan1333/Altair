//! 呼びかけ（VOICE-06。2026-12-01 ユーザー決定で M3 に入れた）。
//! PC のマイクの声を区切りごとに whisper で文字にし、先頭が「アルタイル」なら話しかけられたとみなす。
//! 起動語のモデルは学習させない（日本語の既製のものがなく、whisper で十分速いため）。
//! 呼びかけでない区切りは、文字にしたらすぐ捨てる（記録も、外へ送ることもしない）。

/// 名前の聞き取られ方（カタカナにして、空白と句読点を除いたあとで比べる）
const NAMES: [&str; 8] = [
    "アルタイル",
    "アルタイール",
    "アルタイア",
    "アルタイヤ",
    "アルテア",
    "アルタイ",
    "ALTAIR",
    "或るタイル",
];
/// 名前の前に付けてよい呼びかけ
const CALLS: [&str; 7] = ["ネエ", "ネー", "ネェ", "オイ", "ヘイ", "HEY", "ハイ"];

/// 持ち主が足した呼びかけの言葉（設定の「呼びかけの言葉」。2026-12-03 ユーザーの希望「反応しやすい言葉で呼びかけたい」）。
/// 比べる用の形（カタカナ・大文字）で持つ
/// （もとの名前の仲間を使うか, 足した言葉, 呼び方）。試験では、ほかの試験と混ざらないようスレッドごとに持つ
#[cfg(not(test))]
static CONF: std::sync::RwLock<(bool, Vec<String>, String)> =
    std::sync::RwLock::new((true, Vec::new(), String::new()));
#[cfg(test)]
thread_local! {
    static CONF: std::cell::RefCell<(bool, Vec<String>, String)> = const { std::cell::RefCell::new((true, Vec::new(), String::new())) };
}

#[cfg(not(test))]
fn conf() -> (bool, Vec<String>, String) {
    CONF.read().unwrap_or_else(|e| e.into_inner()).clone()
}
#[cfg(not(test))]
fn set_conf(c: (bool, Vec<String>, String)) {
    *CONF.write().unwrap_or_else(|e| e.into_inner()) = c;
}
#[cfg(test)]
fn conf() -> (bool, Vec<String>, String) {
    CONF.with(|c| c.borrow().clone())
}
#[cfg(test)]
fn set_conf(c: (bool, Vec<String>, String)) {
    CONF.with(|x| *x.borrow_mut() = c);
}

/// 足した呼びかけの言葉を入れ替える（2 文字より短いものは、ふだんの言葉で呼んだことになりやすいので使わない）
pub fn set_extra_names(words: &[String]) {
    let list: Vec<String> = words
        .iter()
        .map(|w| norm(w))
        .filter(|w| w.chars().count() >= 3)
        .collect();
    let (family, _, name) = conf();
    set_conf((family, list, name));
}

/// 呼び方（設定の「呼び方」。2026-12-03 ユーザーの希望「アルテアという呼び方に。設定から変えられるように」）と、
/// 録音して覚えた聞こえ方を入れる。呼び方が「アルタイル」「アルテア」など、もとの名前の仲間なら、仲間の聞き違いも認める。
/// ほかの呼び方にしたら、もとの名前では応えない。
/// 1 音違いの聞き違いは、設定した呼び方を基準に比べる（2026-12-04：既定を「アルテア」に変えたのに
/// 聞き違いは「アルタイル」としか比べておらず、呼んでも反応しづらかった）
pub fn set_names(name: &str, words: &[String]) {
    let n = norm(name);
    let family = n.chars().count() < 3 || NAMES.contains(&n.as_str());
    let mut list: Vec<String> = words
        .iter()
        .map(|w| norm(w))
        .filter(|w| w.chars().count() >= 3)
        .collect();
    if !family {
        list.insert(0, n.clone());
    }
    set_conf((family, list, if family { n } else { String::new() }));
}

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
    let (family, extra, name) = conf();
    let builtin: &[&str] = if family { &NAMES } else { &[] };
    let exact = builtin
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str))
        .filter(|n| rest.starts_with(*n))
        .map(|n| n.chars().count())
        .max();
    // 1 音だけ違う聞き違い（「アルタイム」「アルカイル」など）も名前とみなす。ア で始まるものだけ（2026-12-01：呼んでも認識しないと言われた）
    let head: Vec<char> = rest.chars().take(6).collect();
    let fuzzy = if family {
        sounds_like_name(
            rest,
            if name.is_empty() {
                "アルタイル"
            } else {
                &name
            },
        )
    } else {
        None
    };
    // 一覧の名前に当たればそちら（「アルタイ起きてる？」の「起」を名前に含めない）。ただし 1 音違いの 5 文字がカタカナで終わる
    // ときは、そちらが長い名前（「アルタイム」を「アルタイ」＋「ム」にしない）
    let name_len = match (exact, fuzzy) {
        (Some(e), Some(f))
            if e < f && head.get(f - 1).is_some_and(|c| ('ァ'..='ヶ').contains(c)) =>
        {
            f
        }
        (Some(e), _) => e,
        (None, f) => f?,
    };
    let used = skipped + name_len;
    // 元の文の、名前のあとから（句読点・空白を除いて）
    let from = pos.get(used).copied().unwrap_or(chars.len());
    // 名前のすぐあとに助詞が続く（「アルタイルが編集した」「アルタイルの設定」）なら、呼びかけではなく文の中の名前。
    // 文の途中で区切られたとき、名前を落として「が編集した」だけを頼みにしていた（2026-12-01）
    // 間（読点・空白）を挟まず、名前のすぐ次の文字を見る
    let right_after = pos
        .get(used.wrapping_sub(1))
        .map(|&i| i + 1)
        .unwrap_or(chars.len());
    if skipped == 0
        && let Some(&next) = chars.get(right_after)
        && "がのをにはもとでへやかカガノヲニハモトデヘヤ".contains(next)
    {
        return Some(heard.trim().to_string());
    }
    let tail: String = chars[from..].iter().collect();
    let tail = tail
        .trim_start_matches(|c: char| c.is_whitespace() || "、。，．,.!?！？".contains(c))
        .trim_end();
    Some(tail.to_string())
}

/// 日本語の「ル」は舌を弾く音で、whisper が「ド・ダ・デ・ナ」と聞くことが多い（2026-12-02 の記録：「あなただいる」「アドタイド」
/// 「あだたいで」と聞き取られて認めなかった）。ラ行・ダ行・ナ行を同じ音、タとダを同じ音とみなす
fn same_sound(a: char, b: char) -> bool {
    const R: &str = "ラリルレロダヂヅデドナニヌネノ";
    // チ：「アルチャイル」と聞き取られた（2026-12-02）
    const T: &str = "タダトドチ";
    a == b || (R.contains(a) && R.contains(b)) || (T.contains(a) && T.contains(b))
}

/// 先頭が「name」と聞き違えた形か。そうなら名前に当たる長さを返す。
/// name の 1 文字目で始まり、似た音を同じとみなして 1 音までの違いのもの（足す・消す・替える）。
/// 4 文字の名前（「アルテア」など）は、消す・足すを許すとふだんの言葉に当たりやすいので、同じ長さで 1 音だけ違うものだけ認める
fn sounds_like_name(rest: &str, name_s: &str) -> Option<usize> {
    let name: Vec<char> = name_s.chars().collect();
    if name.len() < 4 {
        return None;
    }
    // 小さい ャュョ などは前の音に付くので、比べるときは数えない（「アルチャイル」を「アルチイル」として比べる）。返す長さは元の文字で
    let all: Vec<char> = rest.chars().take(8).collect();
    if all.first() != Some(&name[0]) {
        return None;
    }
    let small = |c: &char| "ャュョァィゥェォ".contains(*c);
    let mut head = Vec::new();
    let mut at = Vec::new();
    for (i, c) in all.iter().enumerate() {
        if !small(c) {
            head.push(*c);
            at.push(i);
        }
        if head.len() == 6 {
            break;
        }
    }
    // 名前の n 音目までに当たる元の文字の数（後ろに付く小さい字も含める）
    let len_of = |n: usize| {
        let mut end = at.get(n - 1).map_or(all.len(), |i| i + 1);
        while all.get(end).is_some_and(small) {
            end += 1;
        }
        end
    };
    let (lo, hi) = if name.len() <= 4 {
        (name.len(), name.len())
    } else {
        (name.len() - 1, head.len())
    };
    if head.len() < lo {
        return None;
    }
    (lo..=hi.min(head.len()))
        .map(|n| (edit_distance_by(&head[..n], &name, same_sound), n))
        .filter(|(d, _)| *d <= 1)
        .min_by_key(|(d, n)| (*d, std::cmp::Reverse(*n)))
        .map(|(_, n)| len_of(n))
}

/// 文字の並びの違い（足す・消す・替えるの回数）
fn edit_distance(a: &[char], b: &[char]) -> usize {
    edit_distance_by(a, b, |x, y| x == y)
}

fn edit_distance_by(a: &[char], b: &[char], same: impl Fn(char, char) -> bool) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(!same(*ca, *cb)))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 呼びかけとは認めなかったが、名前に近い言葉で始まるなら、その頭（8 文字まで）を返す。
/// 呼んでも認識しないときに、何と聞き取ったかを記録で見るため（文の残りは記録しない）
pub fn near_wake(heard: &str) -> Option<String> {
    let h = norm(heard);
    let head: Vec<char> = h.chars().take(6).collect();
    let name = ['ア', 'ル', 'タ', 'イ', 'ル'];
    let close = (3..=6).any(|n| n <= head.len() && edit_distance(&head[..n], &name) <= 2)
        || h.contains("タイル")
        || h.starts_with("アル");
    close.then(|| heard.trim().chars().take(8).collect())
}

/// 記録用：聞こえた言葉が、設定中の名前のどれかにどれだけ近いか（2 音まで）。
/// 呼びかけの判定には使わない（判定は [`wake_split`]）。ふだんの言葉を近いと数えないよう、頭の音が違うものは比べない
pub fn wake_distance(heard: &str) -> Option<usize> {
    let h = norm(heard);
    let hc: Vec<char> = h.chars().collect();
    if hc.is_empty() {
        return None;
    }
    let (family, extra, name) = conf();
    let mut names: Vec<String> = Vec::new();
    if family {
        names.extend(NAMES.iter().map(|n| (*n).to_string()));
    }
    if !name.is_empty() {
        names.push(name);
    }
    names.extend(extra);
    let mut best: Option<usize> = None;
    for n in names {
        let nc: Vec<char> = n.chars().collect();
        if nc.is_empty() {
            continue;
        }
        if h == n {
            return Some(0);
        }
        if !same_sound(hc[0], nc[0]) {
            continue;
        }
        // 足す・消す・替えるの 1 音を許す
        let d = edit_distance_by(&hc, &nc, same_sound);
        best = Some(best.map_or(d, |b| b.min(d)));
    }
    best.filter(|d| *d <= 2)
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
/// 聞こえた文の頭 6 文字が読み上げた文の中にあるか、聞こえた文の 2 文字の並びの半分以上が読み上げた文にあれば自分の声とみなす
/// （スピーカー越しの声は 1 文字聞き違えることが多い。「その作業で」→「この作業で」。2026-12-01）
pub fn is_echo(heard: &str, said: &str) -> bool {
    let h = norm(heard);
    let s = norm(said);
    if h.is_empty() || s.is_empty() {
        return false;
    }
    // 2 文字までは、言った文にたまたま同じ字があるだけで当たるので、自分の声とはみなさない（2026-12-01：
    // 「このコマンドを実行してよいですか？」への 1 文字の返事を、「コマンド」の「ン」と同じとみなして捨てていた）
    let hc: Vec<char> = h.chars().collect();
    if hc.len() < 3 {
        return false;
    }
    let head: String = h.chars().take(6).collect();
    if s.contains(&head) {
        return true;
    }
    let pairs: Vec<String> = hc.windows(2).map(|w| w.iter().collect()).collect();
    let hit = pairs.iter().filter(|p| s.contains(p.as_str())).count();
    hit * 2 >= pairs.len()
}

/// 名前を呼ばずに割り込むときに、止める言葉として受け付けるもの（短くても割り込む）
const STOP_WORDS: &[&str] = &[
    "マッテ",
    "待ッテ",
    "ストップ",
    "止メテ",
    "トメテ",
    "ヤメテ",
    "チョット",
    "違ウ",
    "チガウ",
    "ネエ",
    "ネエネエ",
];

/// 名前を呼ばない割り込みとして受け付けるか（2026-12-01：スピーカーから出た Altair の声や物音を whisper が「ごめん」「ごちそう」
/// 「うん」のような短い言葉に聞き違え、割り込んで頼みにしていた）。
/// 自分の声と重なるもの・聞き取りの確からしさが低いもの（`avg_logprob` が -0.5 より低い）は捨てる。
/// 短い言葉（6 文字未満）は、止める言葉で始まるときだけ受け付ける
pub fn barge_ok(heard: &str, said: &str, avg_logprob: Option<f32>) -> bool {
    let h = norm(heard);
    if h.is_empty() || is_echo(heard, said) {
        return false;
    }
    if avg_logprob.is_some_and(|lp| lp < -0.5) {
        return false;
    }
    h.chars().count() >= 6 || STOP_WORDS.iter().any(|w| h.starts_with(*w))
}

/// whisper が無音や物音から作りがちな文（字幕の決まり文句）
const HALLUCINATIONS: &[&str] = &[
    "ゴ視聴アリガトウゴザイマシタ",
    "ゴ視聴アリガトウ",
    "チャンネル登録",
    "字幕",
    "オヤスミナサイ",
];

/// 聞き取った文を、話しかけではなく物音・聞き違いとして捨てるか（2026-12-01：「ごちそう」「ごめん」「あるたいで」が会話に入り、
/// 雑談の返事が作業の提案を出し直した）。
/// - whisper の決まり文句
/// - 続けて聞いたときに、前に Altair が言ったことを拾っただけのもの
/// - 「はい・いいえ」でない短い言葉（4 文字まで）で、確からしさが低いもの（`min_logprob` が -0.6 より低い）
pub fn is_noise(
    heard: &str,
    prev_said: &str,
    logprob: Option<f32>,
    follow: bool,
    answer: bool,
) -> bool {
    let h = norm(heard);
    if h.is_empty() {
        return true;
    }
    if HALLUCINATIONS.iter().any(|w| h.starts_with(&norm(w))) {
        return true;
    }
    if follow && is_echo(heard, prev_said) {
        return true;
    }
    !answer && h.chars().count() <= 4 && logprob.is_some_and(|lp| lp < -0.6)
}

#[cfg(test)]
mod tests {
    #[test]
    fn 物音と聞き違いは捨て_はいと話しかけは残す() {
        // 1〜2 文字の返事は、言った文に同じ字があっても自分の声とみなさない
        assert!(!is_echo("ん", "このコマンド を実行してよいですか？"));
        assert!(!is_noise(
            "うん",
            "このコマンド を実行してよいですか？",
            Some(-0.07),
            true,
            true
        ));
        assert!(is_echo(
            "実行してよいですか",
            "このコマンド を実行してよいですか？"
        ));
        use super::is_noise;
        assert!(is_noise(
            "ご視聴ありがとうございました",
            "",
            None,
            false,
            false
        ));
        assert!(is_noise("ごちそう", "", Some(-0.9), true, false));
        assert!(
            !is_noise("ごちそう", "", Some(-0.1), true, false),
            "確からしければ残す"
        );
        assert!(
            !is_noise("はい", "", Some(-0.9), true, true),
            "はい・いいえは短くても残す"
        );
        assert!(
            is_noise(
                "計画ができました",
                "計画ができました。この計画で進めてよいですか？",
                Some(-0.1),
                true,
                false
            ),
            "続けて聞いたときの自分の声"
        );
        assert!(!is_noise(
            "明日の天気を教えて",
            "計画ができました。",
            Some(-0.3),
            true,
            false
        ));
    }

    use super::*;

    #[test]
    fn 記録用に名前までの距離を測る() {
        set_names("", &[]);
        assert_eq!(wake_distance("アルタイル"), Some(0));
        assert_eq!(wake_distance("あるたいむ"), Some(1));
        assert_eq!(wake_distance("今日の天気"), None);
    }

    #[test]
    fn 読み上げた文を拾っただけなら自分の声とみなす() {
        let said = "アルタイルです。明日の東京は晴れで、最高気温は 15 度です。";
        assert!(is_echo("あるたいるです 明日の東京は", said));
        assert!(is_echo("最高気温は15度です", said));
        assert!(!is_echo("アルタイル、ちょっと待って", said));
        assert!(!is_echo("アルタイル", ""));
        // 1 文字聞き違えても自分の声
        assert!(is_echo(
            "この作業でよければ回しますが",
            "README に一文を足すんですね。その作業でよければ回しますが、作業として頼んでいいですか。"
        ));
    }

    #[test]
    fn 名前なしの割り込みは_長い文か止める言葉だけ() {
        let said = "README に一文を足すんですね。その作業でよければ回しますが、作業として頼んでいいですか。";
        // 聞き違いの短い言葉は捨てる
        for w in ["ごめん", "ごちそう", "うん", "いいね", "はい"] {
            assert!(!barge_ok(w, said, Some(-0.1)), "{w}");
        }
        assert!(barge_ok("待って", said, Some(-0.1)));
        assert!(barge_ok("ちょっと待って", said, None));
        assert!(barge_ok("ストップ", said, Some(-0.2)));
        assert!(barge_ok(
            "その君にファイルを編集してもらいたい",
            said,
            Some(-0.02)
        ));
        // 自分の声・確からしさが低いものは捨てる
        assert!(!barge_ok("この作業でよければ回しますが", said, Some(-0.1)));
        assert!(!barge_ok(
            "その君にファイルを編集してもらいたい",
            said,
            Some(-0.8)
        ));
    }

    #[test]
    fn 先頭の名前で呼びかけを見分け_続きを取り出す() {
        assert_eq!(wake_split("アルタイル").as_deref(), Some(""));
        // 1 音違いも名前とみなす。ア で始まらないものや 2 音違いは認めない
        assert_eq!(
            wake_split("あるたいむ、明日の天気").as_deref(),
            Some("明日の天気")
        );
        assert_eq!(wake_split("アルカイル").as_deref(), Some(""));
        assert_eq!(wake_split("カルタイル"), None);
        // 「ル」を ド・ダ・ナ と聞き違えたもの（2026-12-02 の記録）
        assert_eq!(wake_split("あなただいる").as_deref(), Some(""));
        assert_eq!(
            wake_split("アドタイド、明日の天気").as_deref(),
            Some("明日の天気")
        );
        assert_eq!(wake_split("あだたいで").as_deref(), Some(""));
        // ふつうの言葉は呼びかけにしない
        assert_eq!(wake_split("あなたは誰"), None);
        assert_eq!(wake_split("あなた、大丈夫"), None);
        assert_eq!(wake_split("あと大事なこと"), None);
        assert_eq!(wake_split("アルバイト"), None);
        // 近い言葉は頭だけ記録に出す
        assert_eq!(near_wake("歩いる。今日は").as_deref(), None);
        assert_eq!(
            near_wake("あるタイヤで明日の").as_deref(),
            Some(
                "あるタイヤで明日の"
                    .chars()
                    .take(8)
                    .collect::<String>()
                    .as_str()
            )
        );
        assert_eq!(near_wake("今日の天気"), None);
        assert_eq!(wake_split("アルタイル。").as_deref(), Some(""));
        assert_eq!(
            wake_split("アルタイル、明日の東京の天気は？").as_deref(),
            Some("明日の東京の天気は？")
        );
        assert_eq!(
            wake_split("あるたいる 今日の予定を教えて").as_deref(),
            Some("今日の予定を教えて")
        );
        assert_eq!(
            wake_split("ねえ、アルタイル。調子はどう?").as_deref(),
            Some("調子はどう?")
        );
        assert_eq!(
            wake_split("Altair, what time is it?").as_deref(),
            Some("what time is it?")
        );
        assert_eq!(
            wake_split("アルタイ、起きてる？").as_deref(),
            Some("起きてる？")
        );
    }

    #[test]
    fn 名前のすぐあとに助詞が続けば_名前ごと頼みにする() {
        // 文の途中で区切られた続き。名前を落とさない
        assert_eq!(
            wake_split("アルタイルが編集したっていうことを記述してほしい").as_deref(),
            Some("アルタイルが編集したっていうことを記述してほしい")
        );
        assert_eq!(
            wake_split("アルタイルの設定を開いて").as_deref(),
            Some("アルタイルの設定を開いて")
        );
        // 読点や間があれば呼びかけ
        assert_eq!(
            wake_split("アルタイル、の設定を開いて").as_deref(),
            Some("の設定を開いて")
        );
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

#[cfg(test)]
mod more_tests {
    use super::*;

    #[test]
    fn 小さい字を挟んだ聞き違いと_足した呼びかけの言葉() {
        // 2026-12-02 の記録で認めなかったもの
        assert_eq!(
            wake_split("アルチャイル、明日の予定は？").as_deref(),
            Some("明日の予定は？")
        );
        assert_eq!(wake_split("アルチャイル").as_deref(), Some(""));
        // ふだんの言葉は呼びかけにしない
        assert_eq!(wake_split("ありがとう"), None);
        // 足した言葉（短すぎるものは使わない）
        set_extra_names(&["ポラリス".into(), "ね".into()]);
        assert_eq!(
            wake_split("ポラリス、天気を教えて").as_deref(),
            Some("天気を教えて")
        );
        assert_eq!(wake_split("ねえ、ポラリス").as_deref(), Some(""));
        assert_eq!(wake_split("ね、それで"), None);
        set_extra_names(&[]);
        assert_eq!(wake_split("ポラリス、天気を教えて"), None);
        // 呼び方：アルテアは、もとの名前の仲間（アルタイルでも応える）
        set_names("アルテア", &[]);
        assert_eq!(
            wake_split("アルテア、いま何時？").as_deref(),
            Some("いま何時？")
        );
        assert_eq!(wake_split("アルタイル").as_deref(), Some(""));
        // 聞き違いは、設定した呼び方（アルテア）を基準に比べる（2026-12-04）
        assert_eq!(
            wake_split("アルデア、明日の天気").as_deref(),
            Some("明日の天気")
        );
        assert_eq!(wake_split("アルテヤ").as_deref(), Some(""));
        assert_eq!(wake_split("アルティア").as_deref(), Some(""));
        // 呼び方に寄っていない言葉は呼びかけにしない
        assert_eq!(wake_split("ありがとう"), None);
        assert_eq!(wake_split("アルバイト"), None);
        // ほかの呼び方にしたら、もとの名前では応えず、録音して覚えた聞こえ方でも応える
        set_names("シリウス", &["知り薄".into()]);
        assert_eq!(
            wake_split("シリウス、いま何時？").as_deref(),
            Some("いま何時？")
        );
        assert_eq!(
            wake_split("知り薄、いま何時？").as_deref(),
            Some("いま何時？")
        );
        assert_eq!(wake_split("アルタイル、いま何時？"), None);
        set_names("", &[]);
        assert_eq!(wake_split("アルタイル").as_deref(), Some(""));
    }
}
