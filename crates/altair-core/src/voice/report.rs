//! 声の記録（`logs/altair.<日付>.log`）から、反応しなかった例を原因別に数える。
//!
//! 新しい記録（`声の判定:` / `声の答え:`）と、2026-12-05 より前の `声:` の行の両方を読む。
//! 集計はローカルだけで行い、記録を外へ送らない。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// 集計の原因
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// 呼びかけに近いが、名前とは認めなかった
    WakeNearMiss,
    /// 名前とまったく違った
    WakeMiss,
    /// 聞き取れなかった（空）
    WakeEmpty,
    /// 自分の声・物音として捨てた
    WakeNoise,
    /// 名前なしの割り込みを却下した
    BargeRejected,
    /// 問いへの答えが「はい・いいえ」ではなかった
    AnswerOther,
    /// 答えが空だった
    AnswerEmpty,
    /// 問いへの答えを物音として捨てた
    AnswerNoise,
    /// 答えを聞き取るための録音を始めなかった
    NoListen,
    /// 読み上げ終わりから聞き取り開始までが遅かった
    ListenSlow,
    /// 呼びかけに一致した（正常）
    WakeMatched,
    /// 「はい」と答えた（正常）
    AnswerYes,
    /// 「いいえ」と答えた（正常）
    AnswerNo,
}

impl Cause {
    pub fn label(self) -> &'static str {
        match self {
            Cause::WakeNearMiss => "呼びかけ: 近いが不一致",
            Cause::WakeMiss => "呼びかけ: 不一致",
            Cause::WakeEmpty => "呼びかけ: 空",
            Cause::WakeNoise => "呼びかけ: 自分の声・物音",
            Cause::BargeRejected => "割り込み: 却下",
            Cause::AnswerOther => "答え: どれでもない",
            Cause::AnswerEmpty => "答え: 空",
            Cause::AnswerNoise => "答え: 物音として捨てた",
            Cause::NoListen => "答え: 聞き取りを始めなかった",
            Cause::ListenSlow => "答え: 聞き取り開始が遅い",
            Cause::WakeMatched => "呼びかけ: 一致（正常）",
            Cause::AnswerYes => "答え: はい（正常）",
            Cause::AnswerNo => "答え: いいえ（正常）",
        }
    }

    /// 反応として正しかったもの（正常）。集計の「いちばん多い原因」から外す
    pub fn is_normal(self) -> bool {
        matches!(self, Cause::WakeMatched | Cause::AnswerYes | Cause::AnswerNo)
    }
}

/// 集計の結果
#[derive(Debug, Default)]
pub struct Summary {
    /// 読んだ行の数
    pub lines: usize,
    /// 記録として数えた行の数
    pub total: usize,
    /// 原因ごとの件数
    pub by_cause: BTreeMap<Cause, usize>,
    /// 原因ごとの例（先頭 5 件。各行 160 文字まで）
    pub examples: BTreeMap<Cause, Vec<String>>,
}

/// 1 行を原因に分ける。分からなければ None
pub fn parse(line: &str, slow_ms: i64) -> Option<Cause> {
    if let Some((_, rest)) = line.split_once("声の判定:") {
        let result = field(rest, "結果=")?;
        return Some(match result.as_str() {
            "一致" | "聞き違い" => Cause::WakeMatched,
            "近いが不一致" => Cause::WakeNearMiss,
            "不一致" => Cause::WakeMiss,
            "空" => Cause::WakeEmpty,
            "自分の声" | "物音" => Cause::WakeNoise,
            "割り込み却下" => Cause::BargeRejected,
            _ => return None,
        });
    }
    if let Some((_, rest)) = line.split_once("声の答え:") {
        let result = field(rest, "結果=")?;
        let cause = match result.as_str() {
            "はい" => Cause::AnswerYes,
            "いいえ" => Cause::AnswerNo,
            "どれでもない" => Cause::AnswerOther,
            _ => return None,
        };
        if number_field(rest, "聞き取りまで=").is_some_and(|ms| ms > slow_ms) {
            return Some(Cause::ListenSlow);
        }
        return Some(cause);
    }
    // 2026-12-05 より前の記録
    if line.contains("呼びかけに近い言葉を聞きましたが、認めませんでした") {
        return Some(Cause::WakeNearMiss);
    }
    if line.contains("途中の声を割り込みにしませんでした") {
        return Some(Cause::BargeRejected);
    }
    if line.contains("途中の音は言葉ではなかったので") {
        return Some(Cause::WakeNoise);
    }
    if line.contains("聞き違いか物音とみなして捨てました") {
        return Some(if line.contains("問い待ち=true") {
            Cause::AnswerNoise
        } else {
            Cause::WakeNoise
        });
    }
    if line.contains("答えを聞きましたが空でした") {
        return Some(Cause::AnswerEmpty);
    }
    if line.contains("問いかけへの答えを聞きません")
        || line.contains("答えを聞きません")
        || line.contains("聞き取りを始めませんでした")
        || line.contains("やりとりが続いていたので、知らせを読み上げませんでした")
    {
        return Some(Cause::NoListen);
    }
    None
}

fn field(s: &str, key: &str) -> Option<String> {
    let (_, rest) = s.split_once(key)?;
    let word = rest.split_whitespace().next()?;
    Some(word.trim_matches('"').to_string())
}

fn number_field(s: &str, key: &str) -> Option<i64> {
    let (_, rest) = s.split_once(key)?;
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse().ok()
}

/// 行をまとめる。`slow_ms` より聞き取り開始が遅い答えは「遅い」に数える
pub fn summarize(lines: &[String], slow_ms: i64) -> Summary {
    let mut s = Summary {
        lines: lines.len(),
        ..Default::default()
    };
    for line in lines {
        let Some(cause) = parse(line, slow_ms) else {
            continue;
        };
        s.total += 1;
        *s.by_cause.entry(cause).or_default() += 1;
        let examples = s.examples.entry(cause).or_default();
        if examples.len() < 5 {
            examples.push(line.chars().take(160).collect());
        }
    }
    s
}

/// 集計を Markdown の表にする
pub fn markdown(s: &Summary) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "### 反応しなかった例の集計");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- 読んだ行: {} / 記録として数えた行: {}",
        s.lines, s.total
    );
    let top = s
        .by_cause
        .iter()
        .filter(|(cause, n)| !cause.is_normal() && **n > 0)
        .max_by_key(|(_, n)| **n);
    match top {
        Some((cause, n)) => {
            let _ = writeln!(
                out,
                "- いちばん多い原因: {}（{} 件）",
                cause.label(),
                n
            );
        }
        None => {
            let _ = writeln!(out, "- 反応しなかった記録はありません");
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "| 原因 | 件数 | 例 |");
    let _ = writeln!(out, "| --- | ---: | --- |");
    for (cause, n) in &s.by_cause {
        let example = s
            .examples
            .get(cause)
            .and_then(|v| v.first())
            .map(String::as_str)
            .unwrap_or("")
            .replace('|', "\\|");
        let _ = writeln!(out, "| {} | {} | `{}` |", cause.label(), n, example);
    }
    out
}

/// 結果文書の節の目印
pub const BEGIN: &str = "<!-- voice-report: 始まり -->";
/// 結果文書の節の終わりの目印
pub const END: &str = "<!-- voice-report: 終わり -->";

/// 結果文書の目印の間を差し替える（目印が無ければ末尾に足す。何度しても増えない）
pub fn with_section(old: &str, md: &str) -> String {
    let md = if md.ends_with('\n') {
        md.to_string()
    } else {
        format!("{md}\n")
    };
    let body = format!("{BEGIN}\n{md}{END}");
    match (old.find(BEGIN), old.find(END)) {
        (Some(a), Some(b)) if b >= a => {
            format!("{}{}{}", &old[..a], body, &old[b + END.len()..])
        }
        _ => {
            let mut out = old.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
            out.push_str(&body);
            out.push('\n');
            out
        }
    }
}

/// 結果文書の目印の間を差し替える
pub fn write_section(path: &Path, md: &str) -> std::io::Result<()> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, with_section(&old, md))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    fn count(s: &Summary, c: Cause) -> usize {
        s.by_cause.get(&c).copied().unwrap_or(0)
    }

    #[test]
    fn 呼びかけと答えの記録を数える() {
        let ls = lines(&[
            "声の判定: 経路=wake 結果=一致 文字=\"アルタイル\" 距離=Some(0)",
            "声の判定: 経路=wake 結果=近いが不一致 文字=\"あるタイヤ\" 距離=Some(2)",
            "声の判定: 経路=wake 結果=不一致 文字数=5 距離=None",
            "声の判定: 経路=wake 結果=割り込み却下 文字=\"ごめん\" 距離=None",
            "声の判定: 経路=wake 結果=物音 文字数=4 距離=None",
            "声の答え: 結果=どれでもない 問い=plan 有効=true 聞き取りまで=120ms",
            "声の答え: 結果=はい 問い=plan 有効=true 聞き取りまで=120ms",
            "声の答え: 結果=はい 問い=command 有効=true 聞き取りまで=1200ms",
            "声: 聞き違いか物音とみなして捨てました（2 文字・確からしさ Some(-0.9)・問い待ち=true）",
            "声: 問いかけへの答えを聞きません（読み上げ=true 声=true 問いかけ=true 続けて=false）",
        ]);
        let s = summarize(&ls, 1000);
        assert_eq!((s.lines, s.total), (10, 10));
        assert_eq!(count(&s, Cause::WakeMatched), 1);
        assert_eq!(count(&s, Cause::WakeNearMiss), 1);
        assert_eq!(count(&s, Cause::WakeMiss), 1);
        assert_eq!(count(&s, Cause::BargeRejected), 1);
        assert_eq!(count(&s, Cause::WakeNoise), 1);
        assert_eq!(count(&s, Cause::AnswerOther), 1);
        assert_eq!(count(&s, Cause::AnswerYes), 1);
        assert_eq!(count(&s, Cause::AnswerNoise), 1);
        assert_eq!(count(&s, Cause::NoListen), 1);
        assert_eq!(count(&s, Cause::ListenSlow), 1);
    }

    #[test]
    fn いちばん多い原因を書く() {
        let ls = lines(&[
            "声の判定: 経路=wake 結果=不一致 文字数=5 距離=None",
            "声の判定: 経路=wake 結果=不一致 文字数=5 距離=None",
            "声の判定: 経路=wake 結果=近いが不一致 文字=\"あるタイヤ\" 距離=Some(2)",
            "声の判定: 経路=wake 結果=一致 文字=\"アルタイル\" 距離=Some(0)",
        ]);
        let md = markdown(&summarize(&ls, 1000));
        assert!(md.contains("いちばん多い原因: 呼びかけ: 不一致（2 件）"));
    }

    #[test]
    fn 反応しなかった記録がなければそう書く() {
        let ls = lines(&["声の判定: 経路=wake 結果=一致 文字=\"アルタイル\" 距離=Some(0)"]);
        let md = markdown(&summarize(&ls, 1000));
        assert!(md.contains("反応しなかった記録はありません"));
    }

    #[test]
    fn 集計の節を置き換える() {
        let old = "# 結果\n\n<!-- voice-report: 始まり -->\n古い\n<!-- voice-report: 終わり -->\n\nおわり\n";
        let once = with_section(old, "新しい\n");
        let twice = with_section(&once, "新しい\n");
        assert_eq!(once, twice);
        assert!(once.contains("新しい"));
        assert!(!once.contains("古い"));
        assert!(once.contains("# 結果"));
        assert!(once.contains("おわり"));
    }
}
