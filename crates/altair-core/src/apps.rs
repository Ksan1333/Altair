//! 会話から KsanHub のアプリの一覧を見る・名前で開く道具（2026-12-05）。
//!
//! 開く対象は catalog.json にある値だけ（crate::ksanhub）。モデルや画面から送られた
//! パス・URL・コマンドは使わない。名前は表記ゆれ（大文字小文字・全角半角・カタカナ/ひらがな・
//! 部分名・頭文字）を吸収して照合し、候補が 2 つ以上なら開かずに聞き返す。

use crate::ksanhub::{CatalogApp, LaunchTarget};
use crate::server::AppState;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub const LIST: &str = "apps_list";
pub const OPEN: &str = "app_open";

/// 会話の指示に足す文
pub const SYSTEM_LINE: &str = "- KsanHub のアプリの一覧を聞かれたら、道具 apps_list で確かめてから答えます。アプリを開くように頼まれたら、道具 app_open に一覧の名前を渡します（exe のパス・URL・コマンドは渡しません）。開くのは持ち主がはっきり頼んだときだけで、結果に candidates があれば、開かずにどれを開くか聞き返します。一覧にない名前は開きません。Vega から頼まれたときも、Altair は PC 側でアプリを開きます。";

pub fn tool_specs() -> Vec<Value> {
    vec![
        json!({ "type": "function", "function": {
            "name": LIST,
            "description": "KsanHub のアプリの一覧を見る。名前・説明・種類・この PC に入っているかが分かる。",
            "parameters": { "type": "object", "properties": {} }
        } }),
        json!({ "type": "function", "function": {
            "name": OPEN,
            "description": "KsanHub の一覧にあるアプリを名前で開く。一覧にない名前や、同じくらい近い名前が複数あるときは開かない（候補を返すので、どれか聞き返す）。",
            "parameters": { "type": "object", "properties": {
                "name": { "type": "string", "description": "開くアプリの名前（一覧の名前。exe のパスや URL は渡さない）" }
            }, "required": ["name"] }
        } }),
    ]
}

/// 名前から 1 つに絞れたか
#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    Found(CatalogApp),
    /// 同じくらい近い名前が複数
    Ambiguous(Vec<CatalogApp>),
    NotFound,
    /// catalog.json が読めないなど、照合する前につまずいた
    Unavailable(String),
}

/// 名前でアプリを 1 つに絞る（起動はしない）
pub fn resolve(home: &Path, vars: &BTreeMap<String, String>, query: &str) -> Resolution {
    let (apps, reason) = crate::ksanhub::list(home, vars);
    if let Some(r) = reason {
        return Resolution::Unavailable(r);
    }
    let q = query.trim();
    if q.is_empty() || looks_like_path(q) {
        return Resolution::NotFound;
    }
    let found = match_apps(&apps, q);
    let mut it = found.into_iter();
    match (it.next(), it.next()) {
        (Some(a), None) => Resolution::Found(a),
        (Some(a), Some(b)) => {
            let mut rest = vec![a, b];
            rest.extend(it);
            Resolution::Ambiguous(rest)
        }
        _ => Resolution::NotFound,
    }
}

/// 会話の道具を動かす（LIST・OPEN 以外は呼ばない）
pub fn tool_run(app: &AppState, name: &str, arguments: &str) -> String {
    let Some(home) = app.home() else {
        return json!({ "error": "ホームのフォルダーが分かりません" }).to_string();
    };
    let vars = crate::ksanhub::env_vars();
    if name == LIST {
        let (apps, reason) = crate::ksanhub::list(&home, &vars);
        return json!({ "apps": apps, "reason": reason }).to_string();
    }
    if name != OPEN {
        return json!({ "error": "その道具はありません" }).to_string();
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let res = resolve(&home, &vars, args["name"].as_str().unwrap_or_default());
    if let Resolution::Found(app) = &res {
        // Altair 自身は HTTP の口と同じく開かない
        if app.id == "altair" {
            return json!({ "error": "Altair 自身は Altair からは開けません" }).to_string();
        }
        let Some(target) = crate::ksanhub::launch_target(&home, &vars, &app.id) else {
            return json!({ "error": "そのアプリは入っていないか、開けません" }).to_string();
        };
        if let LaunchTarget::Url(url) = &target
            && !crate::ksanhub::url_is_safe(url)
        {
            return json!({ "error": "この URL は開けません" }).to_string();
        }
        return match crate::ksanhub::open_target(&target) {
            Ok(()) => {
                tracing::info!("会話からアプリ {} を開きました", app.id);
                json!({ "ok": true, "app": brief(app) }).to_string()
            }
            Err(e) => json!({ "error": e }).to_string(),
        };
    }
    refusal(res).to_string()
}

fn brief(app: &CatalogApp) -> Value {
    json!({
        "id": app.id,
        "name": app.name,
        "description": app.description,
        "kind": app.kind,
    })
}

/// 1 つに絞れなかったときの返事（起動しない）
fn refusal(res: Resolution) -> Value {
    match res {
        Resolution::Unavailable(r) => json!({ "error": r }),
        Resolution::NotFound => json!({
            "error": "その名前のアプリは一覧にありません。apps_list で確かめてください"
        }),
        Resolution::Ambiguous(c) => json!({
            "candidates": c.iter().map(brief).collect::<Vec<_>>(),
            "note": "同じくらい近い名前が複数あります。どれを開くか持ち主に聞いてください",
        }),
        Resolution::Found(a) => json!({ "found": brief(&a) }),
    }
}

/// 名前を照合する。強い段階（完全一致 → 頭文字 → 部分一致）だけを返す
fn match_apps(apps: &[CatalogApp], query: &str) -> Vec<CatalogApp> {
    let q = normalize(query);
    if q.is_empty() {
        return Vec::new();
    }
    let exact: Vec<CatalogApp> = apps
        .iter()
        .filter(|a| normalize(&a.id) == q || normalize(&a.name) == q)
        .cloned()
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let short: Vec<CatalogApp> = apps
        .iter()
        .filter(|a| {
            let x = acronym(&a.name);
            !x.is_empty() && x == q
        })
        .cloned()
        .collect();
    if !short.is_empty() {
        return short;
    }
    let reverse = |target: &str| target.chars().count() >= 2 && q.contains(target);
    apps.iter()
        .filter(|a| {
            let name = normalize(&a.name);
            let id = normalize(&a.id);
            (!name.is_empty() && (name.contains(&q) || reverse(&name)))
                || (!id.is_empty() && (id.contains(&q) || reverse(&id)))
        })
        .cloned()
        .collect()
}

/// 表記ゆれを吸収する（全角英数→半角、カタカナ→ひらがな、小文字、英数以外を除く）
fn normalize(s: &str) -> String {
    let mut out = String::new();
    for raw in s.chars() {
        let c = half_width(raw);
        let c = hiragana(c);
        if !c.is_alphanumeric() {
            continue;
        }
        for lc in c.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

fn half_width(c: char) -> char {
    let n = c as u32;
    if (0xFF01..=0xFF5E).contains(&n) {
        char::from_u32(n - 0xFEE0).unwrap_or(c)
    } else if n == 0x3000 {
        ' '
    } else {
        c
    }
}

fn hiragana(c: char) -> char {
    let n = c as u32;
    if (0x30A1..=0x30F6).contains(&n) {
        char::from_u32(n - 0x60).unwrap_or(c)
    } else {
        c
    }
}

/// CamelCase・区切りの頭文字（InstaVault → iv）。2 語以上のときだけ
fn acronym(s: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    let mut prev_lower = false;
    let mut words = 0usize;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            start = true;
            prev_lower = false;
            continue;
        }
        if start || (c.is_uppercase() && prev_lower) {
            out.push(c.to_lowercase().next().unwrap_or(c));
            words += 1;
        }
        prev_lower = c.is_lowercase() || c.is_numeric();
        start = false;
    }
    if words >= 2 { out } else { String::new() }
}

/// パス・URL らしい入力を名前として扱わない（照合にしか使わないが、念のため）
fn looks_like_path(q: &str) -> bool {
    let lower = q.to_ascii_lowercase();
    q.contains('/')
        || q.contains(std::path::MAIN_SEPARATOR)
        || q.contains(':')
        || lower.starts_with("http")
        || lower.ends_with(".exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, kind: &str) -> CatalogApp {
        CatalogApp {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            kind: kind.into(),
            installed: None,
            url: None,
        }
    }

    fn write_catalog(home: &Path) {
        let path = crate::ksanhub::catalog_path(home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let catalog = serde_json::json!({
            "apps": [
                { "id": "note", "name": "Altair Note", "tagline": "メモ", "kind": "web" },
                { "id": "map", "name": "Altair Map", "tagline": "地図", "kind": "web" },
                { "id": "vault", "name": "InstaVault", "tagline": "金庫", "kind": "nsis" },
                { "id": "hikari", "name": "ひかり", "tagline": "光", "kind": "pages", "url": "https://example.com/" }
            ]
        });
        std::fs::write(&path, serde_json::to_vec(&catalog).unwrap()).unwrap();
    }

    #[test]
    fn 名前の表記ゆれを吸収して1つに絞る() {
        let apps = vec![
            app("instavault", "InstaVault", "nsis"),
            app("mediashelf", "MediaShelf", "velopack"),
            app("hikari", "ひかり", "web"),
        ];
        let ids = |q: &str| -> Vec<String> {
            match_apps(&apps, q).into_iter().map(|a| a.id).collect()
        };
        assert_eq!(ids("instavault"), vec!["instavault"]);
        assert_eq!(ids("ヒカリ"), vec!["hikari"]);
        assert_eq!(ids("ＩＮＳＴＡＶＡＵＬＴ"), vec!["instavault"]);
        assert_eq!(ids("IV"), vec!["instavault"]);
        assert_eq!(ids("vault"), vec!["instavault"]);
    }

    #[test]
    fn 近い名前が複数なら起動せずに候補を返す() {
        let apps = vec![
            app("note", "Altair Note", "web"),
            app("map", "Altair Map", "web"),
        ];
        let found = match_apps(&apps, "altair");
        assert_eq!(found.len(), 2);

        let refused = refusal(Resolution::NotFound).to_string();
        assert!(refused.contains("一覧にありません"), "{refused}");
        let asked = refusal(Resolution::Ambiguous(found)).to_string();
        assert!(asked.contains("candidates"), "{asked}");
        assert!(asked.contains("聞いて"), "{asked}");
    }

    #[test]
    fn resolve_は一覧_あいまい_なし_を分ける() {
        let home = tempfile::tempdir().unwrap();
        write_catalog(home.path());
        let vars = BTreeMap::new();

        let one = |q: &str| match resolve(home.path(), &vars, q) {
            Resolution::Found(a) => a.id,
            other => panic!("{other:?}"),
        };
        assert_eq!(one("insta"), "vault");
        assert_eq!(one("IV"), "vault");
        assert_eq!(one("ヒカリ"), "hikari");
        match resolve(home.path(), &vars, "altair") {
            Resolution::Ambiguous(c) => assert_eq!(c.len(), 2),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            resolve(home.path(), &vars, "vim"),
            Resolution::NotFound
        );
        // パスらしい入力は名前として扱わない
        assert_eq!(
            resolve(home.path(), &vars, "C:/tmp/a.exe"),
            Resolution::NotFound
        );
    }

    #[test]
    fn catalog_が無ければ理由を返す() {
        let home = tempfile::tempdir().unwrap();
        assert!(matches!(
            resolve(home.path(), &BTreeMap::new(), "note"),
            Resolution::Unavailable(_)
        ));
    }
}
