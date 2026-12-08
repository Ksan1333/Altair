//! アーティファクト（仕様書 5 章「アーティファクト」。2026-12-02 ユーザーの希望）。
//!
//! 会話の返事の中で、モデルが `<artifact title="…" kind="html|svg"> … </artifact>` と書いたものを取り出して残し、
//! 返事の文ではその場所を印（`⟦artifact:<id>:<版>⟧`）に置き換える。画面は印をカードにし、中身は別の窓（iframe）で動かす。
//! 中身はモデルが書いたものなので、本体とは切り離して動かす：見せる道（`/api/artifacts/{id}/{版}/view`）は
//! CSP の sandbox で持ち主の分からない場所（opaque origin）にし、通信も外の読み込みも許さない（[`view_csp`]）。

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

/// Altair が配る、アーティファクトの中で使えるライブラリの道（`web/public/artifact-libs/`。`tools/artifact-libs.mjs` が
/// node_modules から作る）。中身はオープンソースのライブラリだけで、持ち主のデータは入らない
pub const LIB_PATH: &str = "/artifact-libs/";

/// 見せる道の CSP。スクリプトは中に書いたものと、Altair が配るライブラリ（[`LIB_PATH`]）だけ。外へは通信も読み込みもしない。
/// sandbox（allow-same-origin なし）で、Altair の Cookie・API・画面には触れられない。React の部品は JSX をその場で
/// JavaScript に変えて動かすので 'unsafe-eval' を許す（sandbox と connect-src 'none' の中だけ）。
/// `host` は頼みの Host（PC は 127.0.0.1:番号、Vega は tailscale の名前）。ライブラリの道だけを許すために使う
pub fn view_csp(host: &str) -> String {
    let host: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(*c))
        .collect();
    let libs = if host.is_empty() {
        String::new()
    } else {
        format!(" http://{host}{LIB_PATH} https://{host}{LIB_PATH}")
    };
    format!(
        "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'{libs}; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts"
    )
}

/// モデルへの決まり（会話の指示に足す）
pub const SYSTEM: &str = "- 画面の案・操作できる試作品・アイコン・図・まとまった文書など「見て触るもの」を頼まれたら、返事の中にアーティファクトを書きます。形は次のとおりです（印は行の頭に書き、コードの囲み ``` で包みません）。\n\
<artifact title=\"短い題名\" kind=\"html\">\n\
（中身）\n\
</artifact>\n\
- kind は次から選びます。\n\
  - html：1 つで完結した HTML（CSS と JavaScript も中に書く）。\n\
  - react：React の部品 1 つ（JSX・TypeScript 可）。`import { useState } from \"react\"` のように読み込み、`export default function App()` を書きます。見た目は Tailwind の class（className）で書けます。使えるのは react・react-dom と chart.js（`import Chart from \"chart.js/auto\"`）だけです。アイコンは中に SVG で描きます。\n\
  - svg：アイコン・ロゴ・図。viewBox を付けた SVG を 1 つだけ。\n\
  - markdown：読み物・手順書・まとめ（Markdown。```mermaid の囲みは図になります）。\n\
  - mermaid：流れ図・順序図などの Mermaid の図だけ。\n\
- html でも Tailwind の class と Chart.js（グローバルの Chart）、class=\"mermaid\" の図が使えます（Altair が中に用意します）。\n\
- アーティファクトは外のファイル・CDN・フォント・画像の URL を読み込めず、通信もできません。画像は SVG か data: で中に書きます。\n\
- 直すよう頼まれたら、変えるところが少ないときは mode=\"edit\" を付け、変える所だけを次の形で書きます（前の中身にそのまま 1 か所だけある文を「前」に書く。いくつ並べてもよい）。\n\
<artifact title=\"同じ題名\" mode=\"edit\">\n\
<<<<<<< 前\n\
（今の中身の一部をそのまま）\n\
=======\n\
（書き換えた後）\n\
>>>>>>> 後\n\
</artifact>\n\
- 変える所が多いときは、同じ題名で全体を書き直します。別のものを作るときは別の題名にします。\n\
- 「直しました」「変えておきました」と言うのは、その返事の中でアーティファクトを書いたときだけです。書かずに直したことにしてはいけません。\n\
- 返事の文は短くし、アーティファクトの中身を文で繰り返しません。小さなコードの例や、ファイルに入れるコードはアーティファクトにしません。\n\
- おすすめのランキング・比べた結果・まとめなど、見出し・箇条書き・表で足りるものはアーティファクトにせず、返事の中に Markdown で書きます。アーティファクトにするのは、操作できるもの・図・長い文書（目安 3000 字より長い）だけです。\n\
- 持ち主がずっと使う小さなアプリ（記録をためる・設定を覚えるもの）は、保存に localStorage を使わず、window.altair があるときだけ await window.altair.load()（保存した 1 つのオブジェクトを返す）と await window.altair.save(obj) を使います。window.altair がないとき（会話の中の試し）は、変数の中だけで動かします。持ち主は「アプリとして保存」でアプリの画面に並べられます。\n\
- HTML には Altair の見た目（暗い地・BIZ UDPゴシック・差し色）が下敷きで入っています。色・書体は自分で決めず、CSS 変数（--bg・--surface・--line・--border・--text・--sub・--accent・--on-accent・--good・--bad、余白 --space-1〜6、角 --radius-control・--radius-surface）と、素の button・input・select・table と class（card・primary・sub・big・row）を使います。色コード・グラデーション・影・別の書体は書きません。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Html,
    Svg,
    React,
    Markdown,
    Mermaid,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Svg => "svg",
            Kind::React => "react",
            Kind::Markdown => "markdown",
            Kind::Mermaid => "mermaid",
        }
    }
    pub fn parse(s: &str) -> Kind {
        match s {
            "svg" => Kind::Svg,
            "react" | "jsx" | "tsx" => Kind::React,
            "markdown" | "md" => Kind::Markdown,
            "mermaid" => Kind::Mermaid,
            _ => Kind::Html,
        }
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
    /// 一部だけ直す（mode="edit"。中身は「前／後」の組）
    pub edit: bool,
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
        let edit = attr(attrs, "mode").is_some_and(|m| m.trim().eq_ignore_ascii_case("edit"));
        out.push(Piece::Artifact(Block {
            title,
            kind,
            body,
            complete,
            edit,
        }));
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
    let t = if t.is_empty() {
        match kind {
            Kind::Svg | Kind::Mermaid => "図".to_string(),
            Kind::Markdown => "文書".to_string(),
            _ => "画面".to_string(),
        }
    } else {
        t
    };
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
        let Some(end) = text[body_at..].find('⟧') else {
            break;
        };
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
pub fn store_reply(
    store: &Store,
    conversation_id: &str,
    text: &str,
) -> crate::Result<(String, Vec<(String, i64)>)> {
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
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                // 一部だけ直す：同じ題名のいちばん新しい版に当てて、全体を新しい版にする
                let saved_one = if b.edit {
                    let base = store.latest_artifact_by_title(conversation_id, &b.title)?;
                    let applied = match (&base, b.complete) {
                        (None, _) => Err(format!(
                            "「{}」というアーティファクトがこの会話にありません",
                            b.title
                        )),
                        (Some(_), false) => Err("書き換えが途中で切れました".to_string()),
                        (Some((_, _, body)), true) => apply_edits(body, &b.body),
                    };
                    // 元がないときは applied がすでに Err
                    match (base, applied) {
                        (Some((a, _, _)), Ok(body)) => Some(store.save_artifact(
                            conversation_id,
                            &b.title,
                            &a.kind,
                            &body,
                            true,
                        )?),
                        (_, applied) => {
                            let why = applied.err().unwrap_or_default();
                            out.push_str(&format!("（アーティファクト「{}」を一部だけ直せませんでした：{why}。全体を書き直すよう頼んでください）\n", b.title));
                            None
                        }
                    }
                } else {
                    Some(store.save_artifact(
                        conversation_id,
                        &b.title,
                        b.kind.as_str(),
                        &b.body,
                        b.complete,
                    )?)
                };
                let Some((a, v)) = saved_one else { continue };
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
pub fn expand_for_model(
    store: &Store,
    text: &str,
    seen: &mut std::collections::HashSet<String>,
) -> String {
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
            out.push_str(&format!(
                "<artifact title=\"{}\" kind=\"{}\">\n{}\n{CLOSE}",
                a.title.replace('"', "'"),
                a.kind,
                body
            ));
        } else {
            out.push_str(&format!(
                "（アーティファクト「{}」の版 {v}。あとで書き直した）",
                a.title
            ));
        }
    }
    out.push_str(&text[last..]);
    out
}

/// 一部だけ直す：`<<<<<<< 前` … `=======` … `>>>>>>> 後` の組を順に当てる。「前」は今の中身にちょうど 1 か所だけあること
pub fn apply_edits(base: &str, edits: &str) -> Result<String, String> {
    const BEFORE: &str = "<<<<<<<";
    const MID: &str = "=======";
    const AFTER: &str = ">>>>>>>";
    let lines: Vec<&str> = edits.lines().collect();
    let mut out = base.replace("\r\n", "\n");
    let mut i = 0;
    let mut n = 0;
    while i < lines.len() {
        if !lines[i].trim_start().starts_with(BEFORE) {
            i += 1;
            continue;
        }
        let mid = (i + 1..lines.len())
            .find(|&j| lines[j].trim() == MID)
            .ok_or("「=======」がありません")?;
        let end = (mid + 1..lines.len())
            .find(|&j| lines[j].trim_start().starts_with(AFTER))
            .ok_or("「>>>>>>> 後」がありません")?;
        let old = lines[i + 1..mid].join("\n");
        let new = lines[mid + 1..end].join("\n");
        if old.trim().is_empty() {
            return Err("「前」が空です".into());
        }
        match out.matches(old.as_str()).count() {
            0 => return Err(format!("{} 番目の「前」が今の中身に見つかりません", n + 1)),
            1 => out = out.replacen(old.as_str(), &new, 1),
            _ => {
                return Err(format!(
                    "{} 番目の「前」が今の中身に 2 か所以上あります",
                    n + 1
                ));
            }
        }
        n += 1;
        i = end + 1;
    }
    if n == 0 {
        return Err("書き換える所（<<<<<<< 前）がありません".into());
    }
    Ok(out)
}

/// 中で使うライブラリ
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Libs {
    pub tailwind: bool,
    pub chart: bool,
    pub marked: bool,
    pub mermaid: bool,
    pub react: bool,
}

/// class の中に Tailwind の名前が 3 つ以上あれば Tailwind を使っているとみなす
fn uses_tailwind(body: &str) -> bool {
    const HINTS: [&str; 24] = [
        "flex", "grid", "hidden", "block", "items-", "justify-", "gap-", "p-", "px-", "py-", "pt-",
        "pb-", "m-", "mx-", "my-", "mt-", "mb-", "w-", "h-", "text-", "bg-", "rounded", "shadow",
        "border",
    ];
    let mut hits = 0;
    for key in ["class=\"", "className=\"", "className={`", "class='"] {
        let mut s = body;
        while let Some(i) = s.find(key) {
            let rest = &s[i + key.len()..];
            let end = rest.find(['"', '\'', '`']).unwrap_or(rest.len());
            for tok in rest[..end].split_whitespace() {
                let t = tok.rsplit(':').next().unwrap_or(tok);
                if HINTS.iter().any(|h| {
                    if h.ends_with('-') {
                        t.starts_with(h)
                    } else {
                        t == *h || t.starts_with(&format!("{h}-"))
                    }
                }) {
                    hits += 1;
                }
            }
            if hits >= 3 {
                return true;
            }
            s = &rest[end..];
        }
    }
    false
}

/// 種類と中身から、中に用意するライブラリを決める
pub fn libs_for(kind: Kind, body: &str) -> Libs {
    let chart = body.contains("new Chart(") || body.contains("chart.js");
    match kind {
        Kind::Svg => Libs::default(),
        Kind::React => Libs {
            react: true,
            tailwind: true,
            chart,
            ..Libs::default()
        },
        Kind::Markdown => Libs {
            marked: true,
            mermaid: body.contains("```mermaid"),
            ..Libs::default()
        },
        Kind::Mermaid => Libs {
            mermaid: true,
            ..Libs::default()
        },
        Kind::Html => Libs {
            tailwind: uses_tailwind(body),
            chart,
            mermaid: body.contains("class=\"mermaid\""),
            ..Libs::default()
        },
    }
}

fn lib_tags(l: Libs) -> String {
    let mut s = String::new();
    for (on, name) in [
        (l.tailwind, "tailwind"),
        (l.chart, "chart"),
        (l.marked, "marked"),
        (l.mermaid, "mermaid"),
        (l.react, "react"),
    ] {
        if on {
            s.push_str(&format!("<script src=\"{LIB_PATH}{name}.js\"></script>"));
        }
    }
    s
}

/// 中身を `<script>` の中の JavaScript の文字列にする（`</script>` で切れないように `</` を書き換える）
fn js_string(body: &str) -> String {
    serde_json::to_string(body)
        .unwrap_or_else(|_| "\"\"".into())
        .replace("</", "<\\/")
}

/// 見せる文書。HTML の断片と SVG は、文字コード・幅・明るさ（端末に合わせる）を付けた文書に包む。
/// React・Markdown・Mermaid は Altair が配るライブラリで描く文書にする
pub fn view_document(kind: Kind, body: &str) -> String {
    const HEAD: &str = "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\">";
    const ERR: &str = "<style>.altair-error{font:13px/1.6 monospace;white-space:pre-wrap;color:#c42b1c;padding:16px}</style>";
    let libs = lib_tags(libs_for(kind, body));
    match kind {
        Kind::Svg => format!(
            "{HEAD}<style>html,body{{height:100%;margin:0}}body{{display:grid;place-items:center}}body>svg{{width:min(72vw,72vh);height:auto;max-height:90vh}}</style></head><body>{body}</body></html>"
        ),
        Kind::Html => {
            let head = body
                .trim_start()
                .get(..64)
                .unwrap_or(body.trim_start())
                .to_ascii_lowercase();
            if head.starts_with("<!doctype") || head.starts_with("<html") {
                if libs.is_empty() {
                    return body.to_string();
                }
                // ライブラリは <head> のすぐ後ろ（中のスクリプトより先）に入れる
                let lower = body.to_ascii_lowercase();
                match lower
                    .find("<head")
                    .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
                {
                    Some(at) => format!("{}{libs}{}", &body[..at], &body[at..]),
                    None => format!("{libs}{body}"),
                }
            } else {
                format!("{HEAD}{libs}</head><body>{body}</body></html>")
            }
        }
        Kind::React => format!(
            "{HEAD}{libs}{ERR}<style>body{{margin:0}}</style></head><body><div id=\"root\"></div><script>AltairArtifact.run({})</script></body></html>",
            js_string(body)
        ),
        Kind::Markdown => format!(
            "{HEAD}{libs}<style>body{{max-width:760px;margin:0 auto;padding:24px;font:15px/1.8 \"BIZ UDPGothic\",sans-serif}}pre{{padding:12px;overflow:auto;border-radius:6px;background:color-mix(in srgb,currentColor 8%,transparent)}}code{{font-family:\"Cascadia Mono\",monospace;font-size:13px}}table{{border-collapse:collapse}}th,td{{border:1px solid color-mix(in srgb,currentColor 30%,transparent);padding:4px 8px}}img{{max-width:100%}}</style></head><body><main id=\"md\"></main><script>\
const src={};const md=document.getElementById('md');md.innerHTML=marked.parse(src);\
if(window.mermaid){{const dark=matchMedia('(prefers-color-scheme: dark)').matches;mermaid.initialize({{startOnLoad:false,theme:dark?'dark':'default'}});\
md.querySelectorAll('code.language-mermaid').forEach(c=>{{const d=document.createElement('div');d.className='mermaid';d.textContent=c.textContent;c.parentElement.replaceWith(d)}});mermaid.run();}}\
</script></body></html>",
            js_string(body)
        ),
        Kind::Mermaid => format!(
            "{HEAD}{libs}{ERR}<style>body{{margin:0;padding:16px;display:grid;place-items:center;min-height:90vh}}</style></head><body><div id=\"d\" class=\"mermaid\"></div><script>\
const d=document.getElementById('d');d.textContent={};const dark=matchMedia('(prefers-color-scheme: dark)').matches;\
mermaid.initialize({{startOnLoad:false,theme:dark?'dark':'default'}});mermaid.run({{nodes:[d]}}).catch(e=>{{d.className='altair-error';d.textContent='図を描けませんでした：'+(e&&e.message||e)}});\
</script></body></html>",
            js_string(body)
        ),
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
        assert_eq!(
            p[1],
            Piece::Artifact(Block {
                title: "ログイン画面".into(),
                kind: Kind::Html,
                body: "<button>入る</button>".into(),
                complete: true,
                edit: false
            })
        );
        assert_eq!(p[2], Piece::Text("\n色は変えられます。".into()));
        // 種類がなくても中身が svg なら svg。題名がなければ決まりの名前
        let p = split("<artifact title='星'><svg viewBox=\"0 0 1 1\"/></artifact>");
        assert_eq!(arts(&p)[0].kind, Kind::Svg);
        assert_eq!(arts(&p)[0].title, "星");
        assert_eq!(
            arts(&split("<artifact>\n<p>x</p></artifact>"))[0].title,
            "画面"
        );
    }

    #[test]
    fn 閉じがなければ途中で切れたものとし_開きの印の途中なら捨てる() {
        let p = split("どうぞ。<artifact title=\"a\">\n<div>途中");
        assert_eq!(arts(&p)[0].body, "<div>途中");
        assert!(!arts(&p)[0].complete);
        assert_eq!(
            split("どうぞ。<artifact title=\"a"),
            vec![Piece::Text("どうぞ。".into())]
        );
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
        assert_eq!(
            m.iter()
                .map(|(_, id, v)| (id.as_str(), *v))
                .collect::<Vec<_>>(),
            [("abc", 2), ("d-e", 10)]
        );
        assert_eq!(&t[m[0].0.clone()], "⟦artifact:abc:2⟧");
        assert!(markers("⟦artifact:abc⟧ ⟦artifact:x:y⟧ ⟦artifact:z:1").is_empty());
    }

    #[test]
    fn 残すと文は印になり_履歴ではいちばん後ろだけ中身に戻す() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("案", "pc").unwrap();
        let (t1, saved1) = store_reply(
            &s,
            &c.id,
            "一つ目です。<artifact title=\"画面\">v1</artifact>",
        )
        .unwrap();
        let (t2, saved2) = store_reply(
            &s,
            &c.id,
            "直しました。\n<artifact title=\"画面\">v2</artifact>",
        )
        .unwrap();
        assert_eq!(saved1[0].0, saved2[0].0, "同じ題名は同じもの");
        assert_eq!((saved1[0].1, saved2[0].1), (1, 2));
        assert_eq!(t1, format!("一つ目です。\n{}", marker(&saved1[0].0, 1)));
        // アーティファクトがなければそのまま
        assert_eq!(
            store_reply(&s, &c.id, "ふつうの返事").unwrap(),
            ("ふつうの返事".to_string(), vec![])
        );
        // 履歴は後ろから見る
        let mut seen = std::collections::HashSet::new();
        let e2 = expand_for_model(&s, &t2, &mut seen);
        let e1 = expand_for_model(&s, &t1, &mut seen);
        assert_eq!(
            e2,
            "直しました。\n<artifact title=\"画面\" kind=\"html\">\nv2\n</artifact>"
        );
        assert_eq!(
            e1,
            "一つ目です。\n（アーティファクト「画面」の版 1。あとで書き直した）"
        );
    }

    #[test]
    fn 見せる文書は断片とsvgを包み_文書はそのまま() {
        assert!(
            view_document(Kind::Html, "<p>x</p>")
                .starts_with("<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\">")
        );
        assert!(view_document(Kind::Html, "<p>x</p>").contains("color-scheme"));
        let full = "  <!DOCTYPE html><html><body>x</body></html>";
        assert_eq!(view_document(Kind::Html, full), full);
        assert!(view_document(Kind::Svg, "<svg/>").contains("<body><svg/></body>"));
        let csp = view_csp("127.0.0.1:8790");
        assert!(
            csp.contains("sandbox allow-scripts")
                && csp.contains("connect-src 'none'")
                && !csp.contains("allow-same-origin")
        );
        assert!(csp.contains(
            "http://127.0.0.1:8790/artifact-libs/ https://127.0.0.1:8790/artifact-libs/"
        ));
        // Host に変な文字があっても CSP を壊さない
        assert!(!view_csp("a; script-src *").contains("script-src *"));
    }

    #[test]
    fn 種類ごとに使うライブラリを決めて文書に入れる() {
        assert_eq!(Kind::parse("tsx"), Kind::React);
        assert_eq!(Kind::parse("md"), Kind::Markdown);
        assert_eq!(
            libs_for(Kind::Html, "<div class=\"flex gap-2 p-4\">x</div>"),
            Libs {
                tailwind: true,
                ..Libs::default()
            }
        );
        assert_eq!(
            libs_for(Kind::Html, "<div class=\"card\">x</div>"),
            Libs::default()
        );
        assert!(
            libs_for(
                Kind::Html,
                "<canvas></canvas><script>new Chart(c,{})</script>"
            )
            .chart
        );
        assert_eq!(
            libs_for(Kind::React, "export default function App(){}"),
            Libs {
                react: true,
                tailwind: true,
                ..Libs::default()
            }
        );
        assert_eq!(
            libs_for(
                Kind::Markdown,
                "# a
```mermaid
graph TD
```"
            ),
            Libs {
                marked: true,
                mermaid: true,
                ..Libs::default()
            }
        );
        // React の中身は JavaScript の文字列にして渡す（</script> で切れない）
        let doc = view_document(
            Kind::React,
            "const s = \"</script>\";
export default function App(){ return <p>{s}</p> }",
        );
        assert!(
            doc.contains("<script src=\"/artifact-libs/react.js\"></script>")
                && doc.contains("AltairArtifact.run(")
        );
        assert!(!doc.contains("\"</script>\""));
        // 完結した HTML でも、ライブラリは <head> のすぐ後ろに入れる
        let doc = view_document(
            Kind::Html,
            "<!doctype html><html><head><title>t</title></head><body><div class=\"flex p-2 text-sm\"></div></body></html>",
        );
        assert!(doc.contains("<head><script src=\"/artifact-libs/tailwind.js\"></script><title>"));
        assert!(
            view_document(
                Kind::Mermaid,
                "graph TD
A-->B"
            )
            .contains("mermaid.js")
        );
    }

    #[test]
    fn 一部だけ直す組を当て_見つからない_重なるときは断る() {
        let base = "<h1>題</h1>
<p>本文</p>
<p>本文</p>
<button>押す</button>";
        let e = "<<<<<<< 前
<h1>題</h1>
=======
<h1>新しい題</h1>
>>>>>>> 後
<<<<<<< 前
<button>押す</button>
=======
<button>保存</button>
>>>>>>> 後";
        assert_eq!(
            apply_edits(base, e).unwrap(),
            "<h1>新しい題</h1>
<p>本文</p>
<p>本文</p>
<button>保存</button>"
        );
        assert!(
            apply_edits(
                base,
                "<<<<<<< 前
<p>本文</p>
=======
x
>>>>>>> 後"
            )
            .unwrap_err()
            .contains("2 か所以上")
        );
        assert!(
            apply_edits(
                base,
                "<<<<<<< 前
ない
=======
x
>>>>>>> 後"
            )
            .unwrap_err()
            .contains("見つかりません")
        );
        assert!(apply_edits(base, "全部書き直し").is_err());
    }

    #[test]
    fn 一部だけ直すと新しい版になり_元がなければ文で知らせる() {
        let s = Store::open_in_memory().unwrap();
        let c = s.add_conversation("試し", "pc").unwrap();
        store_reply(
            &s,
            &c.id,
            "<artifact title=\"画面\" kind=\"react\">
export default function App(){ return <p>古い</p> }
</artifact>",
        )
        .unwrap();
        let (t, saved) = store_reply(
            &s,
            &c.id,
            "直しました。
<artifact title=\"画面\" mode=\"edit\">
<<<<<<< 前
<p>古い</p>
=======
<p>新しい</p>
>>>>>>> 後
</artifact>",
        )
        .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].1, 2);
        assert!(t.contains(&marker(&saved[0].0, 2)));
        let a = s.artifact(&saved[0].0).unwrap().unwrap();
        assert_eq!(a.kind, "react", "種類は元のまま");
        assert_eq!(
            s.artifact_body(&a.id, 2).unwrap().unwrap(),
            "export default function App(){ return <p>新しい</p> }"
        );
        let (t, saved) = store_reply(
            &s,
            &c.id,
            "<artifact title=\"ない\" mode=\"edit\">
<<<<<<< 前
x
=======
y
>>>>>>> 後
</artifact>",
        )
        .unwrap();
        assert!(saved.is_empty());
        assert!(t.contains("一部だけ直せませんでした"));
    }
}
