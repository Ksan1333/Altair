//! 返事を読み上げる区切りに分ける（VOICE-03：1 文目ができたら読み始める）。
//!
//! - 流れてくる返事から、作業の提案の印（`[[作業|…]]`）を抜く（画面にも声にも出さない。[`MarkerFilter`]）
//! - 「。」「！」「？」と改行で区切る。1 文目だけは読点（、）でも区切って早く読み始める（M3-0：読点までなら約 0.4 秒）
//! - コードの囲み（```）は読まず、「コードは画面に出しました」と 1 度だけ言う。アーティファクト（`<artifact …>…</artifact>`）も同じ。記号や URL は読まない

/// 作業の提案の印の始まりと終わり
pub const MARK_OPEN: &str = "[[";
pub const MARK_CLOSE: &str = "]]";

/// 流れてくる返事から印を抜き、見せてよい文字だけを返す
#[derive(Debug, Default)]
pub struct MarkerFilter {
    held: String,
    marker: Option<String>,
}

impl MarkerFilter {
    /// 続きを足し、見せてよい分を返す（印になりそうなところは、決まるまで持っておく）
    pub fn push(&mut self, delta: &str) -> String {
        self.held.push_str(delta);
        let mut out = String::new();
        loop {
            if let Some(open) = self.held.find(MARK_OPEN) {
                out.push_str(&self.held[..open]);
                let after = &self.held[open + MARK_OPEN.len()..];
                match after.find(MARK_CLOSE) {
                    Some(close) => {
                        if self.marker.is_none() {
                            self.marker = Some(after[..close].trim().to_string());
                        }
                        self.held = after[close + MARK_CLOSE.len()..].to_string();
                    }
                    None => {
                        self.held = self.held[open..].to_string();
                        return out;
                    }
                }
            } else {
                // 終わりの「[」1 つは、印の始まりかもしれないので持っておく
                let keep = if self.held.ends_with('[') { 1 } else { 0 };
                let cut = self.held.len() - keep;
                out.push_str(&self.held[..cut]);
                self.held = self.held[cut..].to_string();
                return out;
            }
        }
    }

    /// 終わり：残り（閉じなかった印は捨てる）と、見つけた印の中身
    pub fn finish(mut self) -> (String, Option<String>) {
        let rest = if self.held.starts_with(MARK_OPEN) {
            String::new()
        } else {
            std::mem::take(&mut self.held)
        };
        (rest, self.marker)
    }
}

/// 読み上げの区切りを作る
#[derive(Debug, Default)]
pub struct Splitter {
    buf: String,
    sent: usize,
    /// 読まない囲み（コード・アーティファクト）の中なら、その囲みの番号
    inside: Option<usize>,
    /// 囲みごとに、もう「画面に出しました」と言ったか
    said: [bool; 2],
}

const ENDS: [char; 6] = ['。', '！', '？', '!', '?', '\n'];

/// 読まない囲み：開き・閉じ・代わりに 1 度だけ言うこと。開きの行（```rust・<artifact title="…">）の残りも中身として捨てる
const BLOCKS: [(&str, &str, &str); 2] = [
    ("```", "```", "コードは画面に出しました。"),
    (
        "<artifact",
        "</artifact>",
        "アーティファクトは画面に出しました。",
    ),
];

/// buf の終わりが pat の頭と重なる長さ（閉じかけ・開きかけの印を残す）
fn partial_tail(buf: &str, pat: &str) -> usize {
    (1..pat.len())
        .rev()
        .find(|&k| buf.ends_with(&pat[..k]))
        .unwrap_or(0)
}

impl Splitter {
    /// 見せてよい文字の続きを足し、読める区切りを返す
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buf.push_str(text);
        let mut out = Vec::new();
        loop {
            // 囲みの中は、閉じるまで読まない
            if let Some(b) = self.inside {
                let close = BLOCKS[b].1;
                match self.buf.find(close) {
                    Some(i) => {
                        self.buf.drain(..i + close.len());
                        self.inside = None;
                        continue;
                    }
                    None => {
                        let keep = partial_tail(&self.buf, close);
                        let cut = self.buf.len() - keep;
                        self.buf.drain(..cut);
                        return out;
                    }
                }
            }
            let block_at = BLOCKS
                .iter()
                .enumerate()
                .filter_map(|(n, (open, ..))| self.buf.find(open).map(|i| (i, n)))
                .min();
            let first = self.sent == 0;
            let end_at = self
                .buf
                .char_indices()
                .find(|&(i, c)| {
                    ENDS.contains(&c)
                        || (first && (c == '、' || c == ',') && self.buf[..i].chars().count() >= 3)
                })
                .map(|(i, c)| i + c.len_utf8());
            match (block_at, end_at) {
                (Some((c, n)), e) if e.is_none_or(|e| c < e) => {
                    let open = BLOCKS[n].0;
                    let before: String = self.buf.drain(..c + open.len()).collect();
                    self.emit(&before[..before.len() - open.len()], &mut out);
                    self.inside = Some(n);
                    if !self.said[n] {
                        self.said[n] = true;
                        out.push(BLOCKS[n].2.into());
                        self.sent += 1;
                    }
                }
                (_, Some(e)) => {
                    let piece: String = self.buf.drain(..e).collect();
                    self.emit(&piece, &mut out);
                }
                _ => {
                    // 文の終わりがまだない（囲みの開きかけ「`」「<arti」もここで待つ）
                    return out;
                }
            }
        }
    }

    /// 返事が終わった：残りを返す
    pub fn finish(mut self) -> Vec<String> {
        let mut out = Vec::new();
        if self.inside.is_none() {
            let rest = std::mem::take(&mut self.buf);
            self.emit(&rest, &mut out);
        }
        out
    }

    fn emit(&mut self, piece: &str, out: &mut Vec<String>) {
        let s = speakable(piece);
        if !s.is_empty() {
            out.push(s);
            self.sent += 1;
        }
    }
}

/// 声に出す形にする：Markdown の記号・URL・インラインのコードの印を除き、空白をまとめる。読む字がなければ空
pub fn speakable(s: &str) -> String {
    let mut words = Vec::new();
    for w in s.split_whitespace() {
        if w.starts_with("http://") || w.starts_with("https://") {
            words.push("リンク".to_string());
        } else {
            words.push(
                w.chars()
                    .filter(|c| !matches!(c, '*' | '#' | '`' | '>' | '_' | '|' | '~'))
                    .collect(),
            );
        }
    }
    let joined = words
        .into_iter()
        .filter(|w: &String| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let joined = joined
        .trim_start_matches(['-', '・', ' '])
        .trim()
        .to_string();
    if joined.chars().any(char::is_alphanumeric) {
        joined
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(deltas: &[&str]) -> (Vec<String>, String, Option<String>) {
        let mut f = MarkerFilter::default();
        let mut s = Splitter::default();
        let mut shown = String::new();
        let mut spoken = Vec::new();
        for d in deltas {
            let v = f.push(d);
            shown.push_str(&v);
            spoken.extend(s.push(&v));
        }
        let (rest, marker) = f.finish();
        shown.push_str(&rest);
        spoken.extend(s.push(&rest));
        spoken.extend(s.finish());
        (spoken, shown, marker)
    }

    #[test]
    fn 一文目は読点でも区切り_あとは文で区切る() {
        let (spoken, shown, _) = run(&[
            "分かり",
            "ました、今日",
            "の作業は三件です。",
            "テストは、まだです",
            "。最後",
        ]);
        assert_eq!(
            spoken,
            vec![
                "分かりました、",
                "今日の作業は三件です。",
                "テストは、まだです。",
                "最後"
            ]
        );
        assert_eq!(
            shown,
            "分かりました、今日の作業は三件です。テストは、まだです。最後"
        );
    }

    #[test]
    fn 短すぎる読点では区切らない() {
        let (spoken, ..) = run(&["はい、そうです。"]);
        assert_eq!(spoken, vec!["はい、そうです。"]);
    }

    #[test]
    fn 作業の印は画面にも声にも出さず_中身を取り出す() {
        let (spoken, shown, marker) = run(&[
            "説明書を直す作業にしますか？",
            "\n[",
            "[作業|sample",
            "-app|説明書|README を短く]",
            "]",
        ]);
        assert_eq!(spoken, vec!["説明書を直す作業にしますか？"]);
        assert_eq!(shown, "説明書を直す作業にしますか？\n");
        assert_eq!(
            marker.as_deref(),
            Some("作業|sample-app|説明書|README を短く")
        );
        // 閉じなかった印は捨てる。「[」1 つはふつうの字
        let (_, shown, marker) = run(&["配列は [1] です。[[作業|途中"]);
        assert_eq!((shown.as_str(), marker), ("配列は [1] です。", None));
    }

    #[test]
    fn コードは読まずに一度だけ断る() {
        let (spoken, ..) = run(&[
            "こう書きます。\n``",
            "`rust\nfn main() {}\n",
            "```\n",
            "```\nlet a = 1;\n```\n終わりです。",
        ]);
        assert_eq!(
            spoken,
            vec![
                "こう書きます。",
                "コードは画面に出しました。",
                "終わりです。"
            ]
        );
    }

    #[test]
    fn 記号と_url_は読まない() {
        assert_eq!(
            speakable("**大事**な点は `npm run check` です"),
            "大事な点は npm run check です"
        );
        assert_eq!(
            speakable("- 詳しくは https://example.invalid/a を見て"),
            "詳しくは リンク を見て"
        );
        assert_eq!(speakable("---\n"), "");
    }

    #[test]
    fn アーティファクトの中は読まず_切れ目で分かれても閉じまで飛ばす() {
        let (spoken, ..) = run(&[
            "案を作りました。\n<arti",
            "fact title=\"画面\" kind=\"html\">\n<p>本文。</p>\n</arti",
            "fact>\n色は変えられます。",
        ]);
        assert_eq!(
            spoken,
            vec![
                "案を作りました。",
                "アーティファクトは画面に出しました。",
                "色は変えられます。"
            ]
        );
        // 閉じないまま終わったら、中身は読まない
        let (spoken, ..) = run(&["どうぞ。<artifact title=\"a\">\n<p>途中。"]);
        assert_eq!(
            spoken,
            vec!["どうぞ。", "アーティファクトは画面に出しました。"]
        );
    }
}
