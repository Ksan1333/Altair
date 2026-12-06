//! Hugging Face のモデル検索とファイル一覧（SPEC §8.2）。利用者が操作したときだけ呼ぶ。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, Result, net};

const API: &str = "https://huggingface.co/api/models";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfModel {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub abliterated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfFile {
    /// 量子化（Q4_K_M など）。読み取れなければファイル名
    pub label: String,
    pub quant: Option<String>,
    pub size_bytes: u64,
    /// 分割ファイルの数
    pub parts: u32,
    /// `ollama pull` に渡す名前
    pub pull_ref: String,
}

#[derive(Deserialize)]
struct RawModel {
    id: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    likes: u64,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct RawEntry {
    #[serde(rename = "type")]
    kind: String,
    path: String,
    #[serde(default)]
    size: u64,
}

/// リポジトリ名として正しいか（URL の組み立てに使うので、パスを壊す文字を通さない）
pub fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if ok(a) && ok(b))
}

/// ファイル名から量子化の種類を読む（`model-Q4_K_M.gguf`、`model.q5_k_m-00001-of-00002.gguf` など）
pub fn parse_quant(file: &str) -> Option<String> {
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name.strip_suffix(".gguf").or(name.strip_suffix(".GGUF")).unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    let is_boundary = |b: Option<u8>| b.is_none_or(|c| !c.is_ascii_alphanumeric());
    let bytes = upper.as_bytes();
    // 後ろの方にあるものを優先する（モデル名に Q や F が含まれることがある）
    (0..bytes.len()).rev().find_map(|i| {
        if !is_boundary(i.checked_sub(1).map(|p| bytes[p])) {
            return None;
        }
        let rest = &upper[i..];
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let token = &rest[..end];
        is_quant_token(token).then(|| token.to_string())
    })
}

fn is_quant_token(t: &str) -> bool {
    if matches!(t, "F16" | "F32" | "BF16" | "FP16" | "FP32") {
        return true;
    }
    let digits = t.strip_prefix("IQ").or(t.strip_prefix('Q'));
    match digits {
        Some(rest) => {
            let mut chars = rest.chars();
            chars.next().is_some_and(|c| c.is_ascii_digit())
                && chars.next().is_none_or(|c| c == '_')
                && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

/// `-00001-of-00003` が付いた分割ファイルかどうかを読み、(まとめる名前) を返す
fn split_group(path: &str) -> String {
    if let Some(of) = path.rfind("-of-") {
        let before = &path[..of];
        if let Some(dash) = before.rfind('-')
            && before[dash + 1..].chars().all(|c| c.is_ascii_digit())
            && !before[dash + 1..].is_empty()
        {
            return before[..dash].to_string();
        }
    }
    path.strip_suffix(".gguf").unwrap_or(path).to_string()
}

/// ファイル一覧を、量子化ごとの取得候補にまとめる（小さい順）
pub(crate) fn group_files(repo: &str, entries: Vec<RawEntry>) -> Vec<HfFile> {
    let mut groups: BTreeMap<String, HfFile> = BTreeMap::new();
    for e in entries {
        let lower = e.path.to_ascii_lowercase();
        // mmproj は画像入力用の別ファイルで、本体ではない
        if e.kind != "file" || !lower.ends_with(".gguf") || lower.contains("mmproj") {
            continue;
        }
        let quant = parse_quant(&e.path);
        let group = groups.entry(split_group(&e.path)).or_insert_with(|| HfFile {
            label: quant.clone().unwrap_or_else(|| e.path.rsplit('/').next().unwrap_or(&e.path).to_string()),
            pull_ref: match &quant {
                Some(q) => format!("hf.co/{repo}:{q}"),
                None => format!("hf.co/{repo}"),
            },
            quant,
            size_bytes: 0,
            parts: 0,
        });
        group.size_bytes += e.size;
        group.parts += 1;
    }
    let mut out: Vec<HfFile> = groups.into_values().collect();
    out.sort_by_key(|f| f.size_bytes);
    out
}

fn map_model(m: RawModel) -> HfModel {
    let text = format!("{} {}", m.id, m.tags.join(" ")).to_lowercase();
    HfModel {
        abliterated: ["abliterat", "uncensored"].iter().any(|k| text.contains(k)),
        id: m.id,
        downloads: m.downloads,
        likes: m.likes,
    }
}

async fn get_json<T: serde::de::DeserializeOwned>(req: reqwest::RequestBuilder) -> Result<T> {
    let resp = req.send().await.map_err(|e| Error::Hf(e.without_url().to_string()))?;
    if !resp.status().is_success() {
        return Err(Error::Hf(format!("HTTP {}", resp.status())));
    }
    resp.json().await.map_err(|e| Error::Hf(e.without_url().to_string()))
}

/// GGUF を検索する（ダウンロード数順）
pub async fn search(query: &str) -> Result<Vec<HfModel>> {
    let req = net::hf_client().get(API).query(&[
        ("search", query),
        ("filter", "gguf"),
        ("sort", "downloads"),
        ("limit", "30"),
    ]);
    let raw: Vec<RawModel> = get_json(req).await?;
    Ok(raw.into_iter().map(map_model).collect())
}

/// リポジトリの GGUF の一覧。量子化ごとのフォルダに分かれたリポジトリがあるので再帰的に見る
pub async fn files(repo: &str) -> Result<Vec<HfFile>> {
    if !valid_repo(repo) {
        return Err(Error::Invalid(format!("リポジトリ名が正しくありません: {repo}")));
    }
    let req = net::hf_client().get(format!("{API}/{repo}/tree/main")).query(&[("recursive", "true")]);
    let raw: Vec<RawEntry> = get_json(req).await?;
    Ok(group_files(repo, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64) -> RawEntry {
        RawEntry { kind: "file".into(), path: path.into(), size }
    }

    #[test]
    fn 量子化を読み取る() {
        for (name, want) in [
            ("qwen3-14b-Q4_K_M.gguf", Some("Q4_K_M")),
            ("model.q5_k_s.gguf", Some("Q5_K_S")),
            ("Model-IQ3_XXS.gguf", Some("IQ3_XXS")),
            ("sub/Model-UD-Q8_0-00001-of-00002.gguf", Some("Q8_0")),
            ("a-F16.gguf", Some("F16")),
            ("Q4-model-BF16.gguf", Some("BF16")),
            ("Qwen3-27B.gguf", None),
            ("plain.gguf", None),
        ] {
            assert_eq!(parse_quant(name).as_deref(), want, "{name}");
        }
    }

    #[test]
    fn 分割をまとめ本体以外を除いて小さい順に並べる() {
        let files = group_files(
            "user/repo",
            vec![
                RawEntry { kind: "directory".into(), path: "Q2_0".into(), size: 0 },
                file(".gitattributes", 1),
                file("README.md", 1),
                file("mmproj-F16.gguf", 900),
                file("m-Q8_0-00001-of-00002.gguf", 500),
                file("m-Q8_0-00002-of-00002.gguf", 400),
                file("m-Q4_K_M.gguf", 300),
                file("nameless.gguf", 100),
            ],
        );
        let got: Vec<_> = files.iter().map(|f| (f.label.as_str(), f.size_bytes, f.parts, f.pull_ref.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("nameless.gguf", 100, 1, "hf.co/user/repo"),
                ("Q4_K_M", 300, 1, "hf.co/user/repo:Q4_K_M"),
                ("Q8_0", 900, 2, "hf.co/user/repo:Q8_0"),
            ]
        );
    }

    #[test]
    fn リポジトリ名を検査する() {
        assert!(valid_repo("unsloth/Qwen3.8-27B-GGUF"));
        for ng in ["", "a", "a/b/c", "../etc", "a/..", "a/b?x=1", "a/b#c", "a b/c", "/a"] {
            assert!(!valid_repo(ng), "{ng}");
        }
    }

    #[test]
    fn abliterated系を見分ける() {
        let m = |id: &str, tags: &[&str]| {
            map_model(RawModel { id: id.into(), downloads: 1, likes: 2, tags: tags.iter().map(|t| t.to_string()).collect() })
        };
        assert!(m("huihui-ai/Huihui-abliterated-GGUF", &[]).abliterated);
        assert!(m("x/y", &["uncensored"]).abliterated);
        assert!(!m("x/y", &["gguf"]).abliterated);
    }

    #[test]
    fn 実機のapi応答を読める() {
        let m: Vec<RawModel> =
            serde_json::from_str(r#"[{"id":"unsloth/Qwen3.8-27B-GGUF","downloads":6069455,"likes":5618,"tags":["gguf"],"extra":1}]"#).unwrap();
        assert_eq!(map_model(m.into_iter().next().unwrap()).downloads, 6069455);
        let e: Vec<RawEntry> = serde_json::from_str(r#"[{"type":"directory","path":"Q2_0","size":0},{"type":"file","path":".gitattributes","size":2413}]"#).unwrap();
        assert_eq!(e[1].size, 2413);
    }
}
