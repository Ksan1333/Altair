//! リポジトリの登録（仕様書 6 章）。登録と変更は PC の窓からだけ（送り先の段階を緩める変更は設定画面でだけ行い、
//! 会話・エージェント・Vega からは変えない。11 章）。一覧は Vega からも見られる。

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use crate::db::Repo;
use crate::git;
use crate::opencode::config::ALWAYS_DENY;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path as FsPath, PathBuf};

pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    sync_folders(&st).await;
    Ok(Json(json!({ "repos": st.store.repos()? })))
}

/// フォルダーの中の git のリポジトリ：そのフォルダー自身がリポジトリならそれだけ、でなければすぐ下のリポジトリ（名前順）
pub fn found_repos(folder: &FsPath) -> Vec<PathBuf> {
    if folder.join(".git").exists() {
        return vec![folder.to_path_buf()];
    }
    let mut out: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && p.join(".git").exists())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// 登録したフォルダーの中の、まだ登録していないリポジトリを既定の形で登録する。
/// push は「見てから」、送り先はフォルダーの決め方、確認のコマンドは候補の 1 つ目（なければ空）
pub async fn sync_folders(st: &Shared) -> usize {
    let folders = st.settings().repo_folders;
    let mut added = 0;
    for f in folders {
        let known: Vec<String> = st
            .store
            .repos()
            .map(|v| v.into_iter().map(|r| r.path.to_lowercase()).collect())
            .unwrap_or_default();
        let dir = PathBuf::from(&f.path);
        let found = tokio::task::spawn_blocking(move || found_repos(&dir))
            .await
            .unwrap_or_default();
        for p in found {
            if known.contains(&p.to_string_lossy().to_lowercase()) {
                continue;
            }
            let p2 = p.clone();
            let (branch, candidates) = tokio::task::spawn_blocking(move || {
                (git::default_branch(&p2).unwrap_or_else(|_| "main".into()), check_candidates(&p2))
            })
            .await
            .unwrap_or_else(|_| ("main".into(), Vec::new()));
            let input = RepoInput {
                path: p.to_string_lossy().into_owned(),
                name: String::new(),
                default_branch: branch,
                check_command: candidates.into_iter().next().unwrap_or_default(),
                allow_commands: Vec::new(),
                push_mode: "review".into(),
                destination: f.destination.clone(),
                show_diff: true,
                needs_release: false,
            };
            match checked(st, input, None).await {
                Ok(repo) if st.store.repo_by_path(&repo.path).ok().flatten().is_none() => {
                    if st.store.add_repo(&repo).is_ok() {
                        tracing::info!("フォルダーの中のリポジトリを登録しました（{}。送り先 {}）", repo.name, repo.destination);
                        added += 1;
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("{} は登録しませんでした: {}", p.display(), e.message),
            }
        }
    }
    added
}

pub async fn folders(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "folders": st.settings().repo_folders })))
}

#[derive(Deserialize)]
pub struct FoldersInput {
    folders: Vec<crate::settings::RepoFolder>,
}

pub async fn put_folders(
    _owner: Owner,
    State(st): State<Shared>,
    Json(p): Json<FoldersInput>,
) -> ApiResult<Json<Value>> {
    if p.folders.len() > 20 {
        return Err(ApiError::bad_request("フォルダーは 20 個までにしてください"));
    }
    let mut out: Vec<crate::settings::RepoFolder> = Vec::new();
    for f in p.folders {
        let path = f.path.trim().trim_end_matches(['\\', '/']).to_string();
        let dir = FsPath::new(&path);
        if path.is_empty() || !dir.is_absolute() || !dir.is_dir() {
            return Err(ApiError::bad_request(format!("「{path}」はフォルダーとして見つかりません（絶対パスで入れてください）")));
        }
        if let Some(work) = st.work_root()
            && (dir.starts_with(&work) || work.starts_with(dir))
        {
            return Err(ApiError::bad_request("Altair の作業の場所（.altair-work）を含むフォルダーは登録できません"));
        }
        if !matches!(f.destination.as_str(), "open" | "no_retention" | "local") {
            return Err(ApiError::bad_request("送り先は open・no_retention・local のどれかにしてください"));
        }
        if !out.iter().any(|o| o.path.eq_ignore_ascii_case(&path)) {
            out.push(crate::settings::RepoFolder { path, destination: f.destination });
        }
    }
    st.update_settings(|s| s.repo_folders = out.clone()).map_err(internal)?;
    let added = sync_folders(&st).await;
    Ok(Json(json!({ "folders": out, "added": added })))
}

#[derive(Deserialize)]
pub struct PathInput {
    path: String,
}

/// 持ち主のホームのフォルダー（clone 先を決める）
fn user_home() -> ApiResult<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| ApiError::internal("ホームのフォルダーが分かりません"))
}

/// GitHub の自分のリポジトリの一覧（この PC の gh で読む）。それぞれ、clone 先にもうあるか・登録してあるかを付ける
pub async fn github(_owner: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let home = user_home()?;
    let list = crate::github::list().await.map_err(ApiError::bad_request)?;
    let mut out = Vec::new();
    for r in list {
        let dest = crate::github::clone_dest(&home, &r.name);
        let local = dest.join(".git").exists();
        let path = dest.to_string_lossy().into_owned();
        let registered = if local {
            st.store.repo_by_path(&path)?.map(|x| x.id)
        } else {
            None
        };
        out.push(json!({ "name": r.name, "fullName": r.name_with_owner, "private": r.is_private, "description": r.description, "path": path, "local": local, "registered": registered }));
    }
    Ok(Json(json!({ "repos": out })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneInput {
    full_name: String,
}

/// GitHub から clone する（登録は、このあと画面で場所を調べてから行う）
pub async fn clone(_owner: Owner, Json(p): Json<CloneInput>) -> ApiResult<Json<Value>> {
    if !crate::github::valid_full_name(&p.full_name) {
        return Err(ApiError::bad_request(
            "リポジトリの名前は「持ち主/名前」の形で書いてください",
        ));
    }
    let name = p
        .full_name
        .split_once('/')
        .map(|(_, n)| n)
        .unwrap_or_default();
    let dest = crate::github::clone_dest(&user_home()?, name);
    tracing::info!("リポジトリ: {} を clone します", p.full_name);
    crate::github::clone(&p.full_name, &dest)
        .await
        .map_err(ApiError::bad_request)?;
    tracing::info!("リポジトリ: {} を clone しました", p.full_name);
    Ok(Json(json!({ "path": dest.to_string_lossy() })))
}

/// 登録の前に場所を調べる：いちばん上のフォルダー・既定のブランチ・確認のコマンドの候補（README・package.json・Cargo.toml から）
pub async fn inspect(
    _owner: Owner,
    State(st): State<Shared>,
    Json(p): Json<PathInput>,
) -> ApiResult<Json<Value>> {
    let top = toplevel(&p.path)?;
    let (top2, top3) = (top.clone(), top.clone());
    let branch = tokio::task::spawn_blocking(move || git::default_branch(&top2))
        .await
        .map_err(internal)?
        .unwrap_or_else(|_| "main".into());
    let candidates = tokio::task::spawn_blocking(move || check_candidates(&top3))
        .await
        .map_err(internal)?;
    let path = top.to_string_lossy().into_owned();
    Ok(Json(json!({
        "path": path,
        "name": top.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        "defaultBranch": branch,
        "checkCandidates": candidates,
        "registered": st.store.repo_by_path(&path)?.map(|r| r.id),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInput {
    path: String,
    #[serde(default)]
    name: String,
    default_branch: String,
    #[serde(default)]
    check_command: String,
    #[serde(default)]
    allow_commands: Vec<String>,
    push_mode: String,
    destination: String,
    #[serde(default = "yes")]
    show_diff: bool,
    #[serde(default)]
    needs_release: bool,
}

fn yes() -> bool {
    true
}

pub async fn add(
    _owner: Owner,
    State(st): State<Shared>,
    Json(input): Json<RepoInput>,
) -> ApiResult<(StatusCode, Json<Repo>)> {
    let repo = checked(&st, input, None).await?;
    if st.store.repo_by_path(&repo.path)?.is_some() {
        return Err(ApiError::bad_request(
            "このリポジトリはもう登録してあります",
        ));
    }
    let repo = st.store.add_repo(&repo)?;
    tracing::info!(
        "リポジトリを登録しました（{}。送り先 {}）",
        repo.name,
        repo.destination
    );
    Ok((StatusCode::CREATED, Json(repo)))
}

pub async fn update(
    _owner: Owner,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(input): Json<RepoInput>,
) -> ApiResult<Json<Repo>> {
    let old = st
        .store
        .repo(&id)?
        .ok_or_else(|| ApiError::not_found("そのリポジトリは登録されていません"))?;
    let repo = checked(&st, input, Some(&old)).await?;
    if st
        .store
        .repo_by_path(&repo.path)?
        .is_some_and(|r| r.id != id)
    {
        return Err(ApiError::bad_request("その場所はほかの登録で使っています"));
    }
    st.store.update_repo(&repo)?;
    if old.destination != repo.destination {
        tracing::info!(
            "リポジトリ {} の送り先を {} から {} に変えました",
            repo.name,
            old.destination,
            repo.destination
        );
    }
    Ok(Json(st.store.repo(&id)?.unwrap_or(repo)))
}

pub async fn remove(
    _owner: Owner,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if st.store.remove_repo(&id)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("そのリポジトリは登録されていません"))
    }
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

fn toplevel(path: &str) -> ApiResult<PathBuf> {
    let p = FsPath::new(path.trim());
    if path.trim().is_empty() || !p.is_absolute() || !p.is_dir() {
        return Err(ApiError::bad_request(
            "リポジトリのフォルダーを、絶対パスで入れてください",
        ));
    }
    let top = git::toplevel(p)
        .map_err(|_| ApiError::bad_request("そのフォルダーは git のリポジトリではありません"))?;
    // git は / で返すので、Windows の形にそろえる
    Ok(PathBuf::from(
        top.to_string_lossy()
            .replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

/// 入力を確かめて、登録の形にする
async fn checked(st: &Shared, i: RepoInput, old: Option<&Repo>) -> ApiResult<Repo> {
    let top = toplevel(&i.path)?;
    if let Some(work) = st.work_root()
        && top.starts_with(&work)
    {
        return Err(ApiError::bad_request(
            "Altair の作業の場所（.altair-work）の中は登録できません",
        ));
    }
    let name = if i.name.trim().is_empty() {
        top.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        i.name.trim().to_string()
    };
    if name.is_empty() || name.chars().count() > 60 {
        return Err(ApiError::bad_request("名前は 1〜60 文字で入れてください"));
    }
    let branch = i.default_branch.trim().to_string();
    let (top2, b2) = (top.clone(), branch.clone());
    if branch.is_empty()
        || !tokio::task::spawn_blocking(move || git::valid_branch(&top2, &b2))
            .await
            .map_err(internal)?
    {
        return Err(ApiError::bad_request(
            "既定のブランチの名前が正しくありません",
        ));
    }
    let check = i.check_command.trim().to_string();
    if check.chars().count() > 200 || check.contains(['\n', '\r']) {
        return Err(ApiError::bad_request(
            "確認のコマンドは 1 行・200 文字までにしてください",
        ));
    }
    if denied(&check) {
        return Err(ApiError::bad_request(
            "確認のコマンドに push・tag・Release・Actions の操作は入れられません",
        ));
    }
    let mut allow = Vec::new();
    for c in i
        .allow_commands
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
    {
        if c.chars().count() > 100 || c.contains(['\n', '\r', '*', '?']) {
            return Err(ApiError::bad_request(format!(
                "聞かずに使わせるコマンド「{c}」は、1 行・100 文字まで・* と ? なしにしてください"
            )));
        }
        if denied(c) {
            return Err(ApiError::bad_request(format!(
                "「{c}」は聞かずに使わせられません（push・tag・Release・Actions は Altair がしない操作です）"
            )));
        }
        if !allow.iter().any(|a: &String| a == c) {
            allow.push(c.to_string());
        }
    }
    if allow.len() > 30 {
        return Err(ApiError::bad_request(
            "聞かずに使わせるコマンドは 30 個までにしてください",
        ));
    }
    if !matches!(i.push_mode.as_str(), "auto" | "review") {
        return Err(ApiError::bad_request(
            "push のしかたは auto か review にしてください",
        ));
    }
    if !matches!(i.destination.as_str(), "open" | "no_retention" | "local") {
        return Err(ApiError::bad_request(
            "送り先は open・no_retention・local のどれかにしてください",
        ));
    }
    Ok(Repo {
        id: old.map(|o| o.id.clone()).unwrap_or_default(),
        name,
        path: top.to_string_lossy().into_owned(),
        default_branch: branch,
        check_command: check,
        allow_commands: allow,
        push_mode: i.push_mode,
        destination: i.destination,
        show_diff: i.show_diff,
        needs_release: i.needs_release,
        server_paths: old.map(|o| o.server_paths.clone()).unwrap_or_default(),
        created_ms: old.map_or(0, |o| o.created_ms),
        updated_ms: 0,
    })
}

/// Altair がしない操作（git push・gh release など）を含むか。つないだコマンドの途中も見る
fn denied(command: &str) -> bool {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, '&' | '|' | ';' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    ALWAYS_DENY.iter().any(|d| {
        let d: Vec<&str> = d.split(' ').collect();
        words.windows(d.len()).any(|w| w == d.as_slice())
    })
}

/// 確認のコマンドの候補：package.json の check・test、Cargo.toml、README のコードの行（npm・pnpm・cargo・node で始まるもの）
pub fn check_candidates(top: &FsPath) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |c: String| {
        if !out.contains(&c) && !denied(&c) {
            out.push(c);
        }
    };
    if let Ok(text) = std::fs::read_to_string(top.join("package.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        for s in ["check", "test", "lint", "build"] {
            if v["scripts"][s].is_string() {
                push(if s == "test" {
                    "npm test".into()
                } else {
                    format!("npm run {s}")
                });
            }
        }
    }
    if top.join("Cargo.toml").is_file() {
        push("cargo test".into());
    }
    if let Ok(text) = std::fs::read_to_string(top.join("README.md")) {
        let mut in_code = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("```") {
                in_code = !in_code;
                continue;
            }
            if in_code
                && ["npm ", "pnpm ", "cargo ", "node "]
                    .iter()
                    .any(|p| t.starts_with(p))
            {
                let c = t.split(" #").next().unwrap_or(t).trim();
                if c.chars().count() <= 200 {
                    push(c.to_string());
                }
            }
        }
    }
    out.truncate(8);
    out
}

/// フォルダーを選ぶ窓を出す（設定の「フォルダー」の記号を持ち主が押したときだけ。PC の画面に出る。2026-12-08）
pub async fn pick_folder(_owner: Owner) -> ApiResult<Json<Value>> {
    if cfg!(test) {
        return Ok(Json(json!({ "path": null })));
    }
    let path = rfd::AsyncFileDialog::new()
        .set_title("登録するフォルダーを選ぶ")
        .pick_folder()
        .await
        .map(|h| h.path().display().to_string());
    Ok(Json(json!({ "path": path })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn フォルダーの中のリポジトリを見つける() {
        let d = tempfile::tempdir().unwrap();
        for n in ["b-app", "a-app", "notes"] {
            std::fs::create_dir_all(d.path().join(n)).unwrap();
        }
        std::fs::create_dir_all(d.path().join("a-app").join(".git")).unwrap();
        std::fs::write(d.path().join("b-app").join(".git"), "gitdir: x").unwrap();
        let found = found_repos(d.path());
        assert_eq!(found, vec![d.path().join("a-app"), d.path().join("b-app")]);
        // フォルダー自身がリポジトリならそれだけ
        assert_eq!(found_repos(&d.path().join("a-app")), vec![d.path().join("a-app")]);
        assert!(found_repos(&d.path().join("none")).is_empty());
    }

    #[test]
    fn しない操作を見分ける() {
        for c in [
            "git push",
            "npm run check && git push origin main",
            "gh release create v1",
            "x;gh workflow run a",
        ] {
            assert!(denied(c), "{c}");
        }
        for c in ["npm run check", "git status", "echo push", "pushd x"] {
            assert!(!denied(c), "{c}");
        }
    }

    #[test]
    fn 確認のコマンドの候補を出す() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"check":"x","test":"y"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("README.md"), "```sh\nnpm install\nnpm run check        # push の前に回す\ngit push\n```\nnpm run outside\n").unwrap();
        assert_eq!(
            check_candidates(dir.path()),
            ["npm run check", "npm test", "npm install"]
        );
    }
}

