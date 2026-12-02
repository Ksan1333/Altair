//! アーティファクト（仕様書 5 章「アーティファクト」。2026-12-02 ユーザーの希望）。
//!
//! 会話の返事の中で、モデルが `<artifact title="…" kind="html|svg"> … </artifact>` と書いたものを取り出して残し、
//! 返事の文ではその場所を印（`⟦artifact:<id>:<版>⟧`）に置き換える。画面は印をカードにし、中身は別の窓（iframe）で動かす。
//! 中身はモデルが書いたものなので、本体とは切り離して動かす：見せる道（`/api/artifacts/{id}/{版}/view`）は
//! CSP の sandbox で持ち主の分からない場所（opaque origin）にし、通信も外の読み込みも許さない（[`VIEW_CSP`]）。

use crate::db::Store;

/// 開きの印の頭と、閉じの印
pub const OPEN: &str = "<artifact";
pub const CLOSE: &str = "</artifact>";
/// 1 つの中身の上限（バイト）。超えた分は捨てて、途中で切れたものとして残す
pub const MAX_BODY: usize = 400_000;
/// 1 つの返事で残す数
pub const MAX_PER_REPLY: usize = 3;
/// 題名の長さ（文字）
pub const TITLE_MAX: usize = 60;

/// 見せる道の CSP。スクリプトとスタイルは中に書いたものだけ。外へは通信も読み込みもしない。
/// sandbox（allow-same-origin なし）で、Altair の Cookie・API・画面には触れられない
pub const VIEW_CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts";

/// モデルへの決まり（会話の指示に足す）
pub const SYSTEM: &str = "- 画面の案・操作できる試作品・アイコン・図など「見て触るもの」を頼まれたら、返事の中にアーティファクトを書きます。形は次のとおりです（印は行の頭に書き、コードの囲み ``` で包みません）。\n\
<artifact title=\"短い題名\" kind=\"html\">\n\
（1 つで完結した HTML。CSS と JavaScript も中に書く）\n\
</artifact>\n\
- アイコン・ロゴ・図は kind=\"svg\" にし、viewBox を付けた SVG を 1 つだけ書きます。\n\
- アーティファクトは外のファイル・CDN・フォント・画像の URL を読み込めず、通信もできません。画像は SVG か data: で中に書きます。\n\
- 直すよう頼まれたら、同じ題名で全体を書き直します（一部だけを書きません）。別のものを作るときは別の題名にします。\n\
- 返事の文は短くし、アーティファクトの中身を文で繰り返しません。小さなコードの例や、ファイルに入れるコードはアーティファクトにしません。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Html,
    Svg,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Svg => "svg",
        }
    }
    pub fn parse(s: &str) -> Kind {
        if s == "svg" { Kind::Svg } else { Kind::Html }
    }
}

/// 返事から取り出した 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub title: String,
    pub kind: Kind,
    pub body: String,
    /// 閉じの印があり、上限で切っていない
    pub complete: bool,
}

/// 返事の切れはし
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Artifact(Block),
}

/// 返事を文とアーティファクトに分ける。閉じの印がなければ、最後までを中身にして「途中で切れた」とする。
/// 開きの印の `>` がない（印の途中で切れた）ものは捨てる。[`MAX_PER_REPLY`] を超えた分はそのまま文に残す
pub fn split(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut found = 0;
    while found < MAX_PER_REPLY {
        let Some(at) = find_open(rest) else { break };
        push_text(&mut out, &rest[..at]);
        let after = &rest[at..];
        let Some(gt) = after.find('>') else {
            // 開きの印の途中で切れた
            rest = "";
            break;
        };
        let attrs = &after[OPEN.len()..gt];
        let inner = &after[gt + 1..];
        let (body, complete, next) = match inner.find(CLOSE) {
            Some(end) => (&inner[..end], true, &inner[end + CLOSE.len()..]),
            None => (inner, false, ""),
        };
        let mut body = clean_body(body);
        let mut complete = complete;
        if body.len() > MAX_BODY {
            let mut cut = MAX_BODY;
            while !body.is_char_boundary(cut) {
                cut -= 1;
            }
            body.truncate(cut);
            complete = false;
        }
        let kind = match attr(attrs, "kind").as_deref() {
            Some(k) => Kind::parse(k.trim().to_ascii_lowercase().as_str()),
            None if body.trim_start().starts_with("<svg") => Kind::Svg,
            None => Kind::Html,
        };
        let title = title_of(attr(attrs, "title").as_deref().unwrap_or(""), kind);
        out.push(Piece::Artifact(Block { title, kind, body, complete }));
        found += 1;
        rest = next;
    }
    push_text(&mut out, rest);
    out
}

/// `<artifact` の後ろが空白か `>` のものだけを開きの印とみなす（`<artifacts>` などは文のまま）
fn find_open(s: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = s[from..].find(OPEN) {
        let at = from + i;
        match s[at + OPEN.len()..].chars().next() {
            Some(c) if c.is_whitespace() || c == '>' => return Some(at),
            None => return Some(at),
            _ => from = at + OPEN.len(),
        }
    }
    None
}

fn push_text(out: &mut Vec<Piece>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(Piece::Text(t)) = out.last_mut() {
        t.push_str(s);
    } else {
        out.push(Piece::Text(s.to_string()));
    }
}

/// 中身の前後の空行を除き、モデルがコードの囲み（```html …```）で包んでいれば外す
fn clean_body(body: &str) -> String {
    let t = body.trim_matches(|c| c == '\n' || c == '\r');
    let trimmed = t.trim();
    if trimmed.starts_with("```") {
        let inner = trimmed.split_once('\n').map(|x| x.1).unwrap_or("");
        let inner = inner.trim_end();
        let inner = inner.strip_suffix("```").unwrap_or(inner);
        return inner.trim_matches(|c| c == '\n' || c == '\r').to_string();
    }
    t.to_string()
}

/// 開きの印の属性を読む（`name="…"` か `name='…'`）
fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut s = attrs;
    while let Some(i) = s.find(name) {
        let before_ok = i == 0 || s[..i].ends_with(|c: char| c.is_whitespace());
        let after = s[i + name.len()..].trim_start();
        if before_ok && let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start();
            let quote = v.chars().next()?;
            if quote == '"' || quote == '\'' {
                let v = &v[1..];
                return v.find(quote).map(|end| v[..end].to_string());
            }
        }
        s = &s[i + name.len()..];
    }
    None
}

fn title_of(raw: &str, kind: Kind) -> String {
    let t: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = if t.is_empty() { if kind == Kind::Svg { "図".to_string() } else { "画面".to_string() } } else { t };
    t.chars().take(TITLE_MAX).collect()
}

/// 返事の文に残す印
pub fn marker(id: &str, version: i64) -> String {
    format!("⟦artifact:{id}:{version}⟧")
}

/// 文の中の印（場所・ID・版）
pub fn markers(text: &str) -> Vec<(std::ops::Range<usize>, String, i64)> {
    const HEAD: &str = "⟦artifact:";
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(HEAD) {
        let start = from + i;
        let body_at = start + HEAD.len();
        let Some(end) = text[body_at..].find('⟧') else { break };
        let inner = &text[body_at..body_at + end];
        let stop = body_at + end + '⟧'.len_utf8();
        if let Some((id, v)) = inner.rsplit_once(':')
            && let Ok(v) = v.parse::<i64>()
        {
            out.push((start..stop, id.to_string(), v));
        }
        from = stop;
    }
    out
}

/// 返事を残す前に：アーティファクトを取り出して DB に版を足し、文の中を印に置き換える。
/// 戻り値は（印に置き換えた文、足した（ID・版））
pub fn store_reply(store: &Store, conversation_id: &str, text: &str) -> crate::Result<(String, Vec<(String, i64)>)> {
    let pieces = split(text);
    if !pieces.iter().any(|p| matches!(p, Piece::Artifact(_))) {
        return Ok((text.to_string(), Vec::new()));
    }
    let mut out = String::new();
    let mut saved = Vec::new();
    for p in pieces {
        match p {
            Piece::Text(t) => out.push_str(&t),
            Piece::Artifact(b) => {
                let (a, v) = store.save_artifact(conversation_id, &b.title, b.kind.as_str(), &b.body, b.complete)?;
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&marker(&a.id, v));
                out.push('\n');
                saved.push((a.id, v));
            }
        }
    }
    Ok((out.trim().to_string(), saved))
}

/// モデルに渡す履歴の文：印を中身に戻す。同じアーティファクトは、履歴の中でいちばん後ろの印だけを中身にし、
/// 前のものは「書き直した」と短く書く（同じものを何度も送らない）。`seen` は後ろから見た ID を持つ
pub fn expand_for_model(store: &Store, text: &str, seen: &mut std::collections::HashSet<String>) -> String {
    let found = markers(text);
    if found.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut last = 0;
    // 後ろの印から順に「もう出したか」を決める
    let mut full = vec![false; found.len()];
    for (i, (_, id, _)) in found.iter().enumerate().rev() {
        full[i] = seen.insert(id.clone());
    }
    for (i, (range, id, v)) in found.iter().enumerate() {
        out.push_str(&text[last..range.start]);
        last = range.end;
        let Ok(Some(a)) = store.artifact(id) else {
            out.push_str("（アーティファクト。消されました）");
            continue;
        };
        if full[i]
            && let Ok(Some(body)) = store.artifact_body(id, *v)
        {
            out.push_str(&format!("<artifact title=\"{}\" kind=\"{}\">\n{}\n{CLOSE}", a.title.replace('"', "'"), a.kind, body));
        } else {
            out.push_str(&format!("（アーティファクト「{}」の版 {v}。あとで書き直した）", a.title));
        }
    }
    out.push_str(&text[last..]);
    out
}

/// 見せる文書。HTML の断片と SVG は、文字コード・幅・明るさ（端末に合わせる）を付けた文書に包む
pub fn view_document(kind: Kind, body: &str) -> String {
    const HEAD: &str = "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\">";
    match kind {
        Kind::Svg => format!(
            "{HEAD}<style>html,body{{height:100%;margin:0}}body{{display:grid;place-items:center}}body>svg{{width:min(72vw,72vh);height:auto;max-height:90vh}}</style></head><body>{body}</body></html>"
        ),
        Kind::Html => {
            let head = body.trim_start().get(..64).unwrap_or(body.trim_start()).to_ascii_lowercase();
            if head.starts_with("<!doctype") || head.starts_with("<html") {
                body.to_string()
            } else {
                format!("{HEAD}</head><body>{body}</body></html>")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arts(v: &[Piece]) -> Vec<&Block> {
        v.iter()
            .filter_map(|p| match p {
                Piece::Artifact(b) => Some(b),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn 返事を文とアーティファクトに分け_題名と種類を読む() {
        let t = "案です。\n<artifact title=\"ログイン画面\" kind=\"html\">\n<button>入る</button>\n</artifact>\n色は変えられます。";
        let p = split(t);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0], Piece::Text("案です。\n".into()));
        assert_eq!(p[1], Piece::Artifact(Block { title: "ログイン画面".into(), kind: Kind::Html, body: "<button>入る</button>".into(), complete: true }));
        assert_eq!(p[2], Piece::Text("\n色は変えられます。".into()));
        // 種類がなくても中身が svg なら svg。題名がなければ決まりの名前
        let p = split("<artifact title='星'><svg viewBox=\"0 0 1 1\"/></artifact>");
        assert_eq!(arts(&p)[0].kind, Kind::Svg);
        assert_eq!(arts(&p)[0].title, "星");
        assert_eq!(arts(&split("<artifact>\n<p>x</p></artifact>"))[0].title, "画面");
    }

    #[test]
    fn 閉じがなければ途中で切れたものとし_開きの印の途中なら捨てる() {
        let p = split("どうぞ。<artifact title=\"a\">\n<div>途中");
        assert_eq!(arts(&p)[0].body, "<div>途中");
        assert!(!arts(&p)[0].complete);
        assert_eq!(split("どうぞ。<artifact title=\"a"), vec![Piece::Text("どうぞ。".into())]);
    }

    #[test]
    fn コードの囲みで包んでいれば外し_似た言葉は印にしない() {
        let p = split("<artifact title=\"a\" kind=\"html\">\n```html\n<p>x</p>\n```\n</artifact>");
        assert_eq!(arts(&p)[0].body, "<p>x</p>");
        let t = "<artifacts> という言葉と <artifactory>";
        assert_eq!(split(t), vec![Piece::Text(t.into())]);
    }

    #[test]
    fn 一つの返事で残すのは三つまでで_大きすぎる中身は切る() {
        let one = "<artifact title=\"a\">x</artifact>";
        let p = split(&one.repeat(4));
        assert_eq!(arts(&p).len(), 3);
        assert_eq!(p.last(), Some(&Piece::Text(one.into())));
        let big = format!("<artifact title=\"a\">{}</artifact>", "あ".repeat(MAX_BODY));
        let p = split(&big);
        assert!(arts(&p)[0].body.len() <= MAX_BODY);
        assert!(!arts(&p)[0].complete);
    }

    #[test]
    fn 印を読み書きできる() {
        let t = format!("前{}後{}", marker("abc", 2), marker("d-e", 10));
        let m = markers(&t);
        assert_eq!(m.iter().map(|(_, id, v)| (id.as_str(), *v)).collect::<Vec<_>>(), [("abc", 2), ("d-e", 10)]);
        assert_eq!(&t[m[0].0.clone()], "⟦artifact:abc:2⟧");
        assert!(markers("⟦artifact:abc⟧ ⟦artifact:x:y⟧ ⟦artifact:z:1").is_empty());
    }

    #[test]
    fn 残すと文は印になり_履歴ではいちばん後ろだけ中身に戻す() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("案", "pc").unwrap();
        let (t1, saved1) = store_reply(&s, &c.id, "一つ目です。<artifact title=\"画面\">v1</artifact>").unwrap();
        let (t2, saved2) = store_reply(&s, &c.id, "直しました。\n<artifact title=\"画面\">v2</artifact>").unwrap();
        assert_eq!(saved1[0].0, saved2[0].0, "同じ題名は同じもの");
        assert_eq!((saved1[0].1, saved2[0].1), (1, 2));
        assert_eq!(t1, format!("一つ目です。\n{}", marker(&saved1[0].0, 1)));
        // アーティファクトがなければそのまま
        assert_eq!(store_reply(&s, &c.id, "ふつうの返事").unwrap(), ("ふつうの返事".to_string(), vec![]));
        // 履歴は後ろから見る
        let mut seen = std::collections::HashSet::new();
        let e2 = expand_for_model(&s, &t2, &mut seen);
        let e1 = expand_for_model(&s, &t1, &mut seen);
        assert_eq!(e2, "直しました。\n<artifact title=\"画面\" kind=\"html\">\nv2\n</artifact>");
        assert_eq!(e1, "一つ目です。\n（アーティファクト「画面」の版 1。あとで書き直した）");
    }

    #[test]
    fn 見せる文書は断片とsvgを包み_文書はそのまま() {
        assert!(view_document(Kind::Html, "<p>x</p>").starts_with("<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\">"));
        assert!(view_document(Kind::Html, "<p>x</p>").contains("color-scheme"));
        let full = "  <!DOCTYPE html><html><body>x</body></html>";
        assert_eq!(view_document(Kind::Html, full), full);
        assert!(view_document(Kind::Svg, "<svg/>").contains("<body><svg/></body>"));
        assert!(VIEW_CSP.contains("sandbox allow-scripts") && VIEW_CSP.contains("connect-src 'none'") && !VIEW_CSP.contains("allow-same-origin"));
    }
}
