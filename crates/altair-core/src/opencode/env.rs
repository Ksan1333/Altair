//! OpenCode に渡す環境変数（仕様書 6・11 章）。`tools/m0/lib/opencode.mjs` の `childEnv` から移した。
//!
//! - 親の鍵らしい変数（`*_API_KEY`・`*_TOKEN`・`*_SECRET`・`*PASSWORD`）は渡さない。渡したものは、エージェントが動かすコマンドからも読める
//! - Windows では `SHELL` に Git Bash を渡す（PowerShell だと `@scope/pkg` で規則と比べる形が切れる。M0 の比べ）
//! - エージェントの git ではフックを動かさない（`GIT_CONFIG_COUNT` で `core.hooksPath` を空のフォルダーに・`core.fsmonitor=false`）
//! - 設定・データ・キャッシュ（XDG）を Altair 専用にし、リポジトリの `opencode.json` と `~/.claude` は読ませない

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// 外へ出さないときに向ける、閉じた番号のプロキシー（従うもの＝OpenCode・git・curl だけに効く。11 章）
const CLOSED_PROXY: &str = "http://127.0.0.1:9";

/// 環境変数を作る材料
pub struct EnvPlan<'a> {
    /// OpenCode のデータの場所（`<データ>\opencode`）
    pub root: &'a Path,
    /// `OPENCODE_SERVER_PASSWORD`（起動ごと）
    pub password: &'a str,
    /// `OPENCODE_CONFIG_CONTENT`
    pub config_json: &'a str,
    /// Git Bash（`…\Git\bin\bash.exe`）。Windows で None なら起こさない（呼ぶ側で止める）
    pub shell: Option<&'a Path>,
    /// PATH の前に足すフォルダー（ripgrep を置いた場所）
    pub bin_dir: Option<&'a Path>,
    /// false なら、プロキシーの環境変数で 127.0.0.1 のほかへ出さない（16 章で決めるまでの既定）
    pub allow_net: bool,
}

/// 親から渡さない変数か
fn dropped(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    k.ends_with("_API_KEY")
        || k.ends_with("_TOKEN")
        || k.ends_with("_SECRET")
        || k.ends_with("PASSWORD")
        || k.starts_with("OPENCODE_")
        || k.starts_with("XDG_")
        || matches!(k.as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "NO_PROXY" | "ALL_PROXY" | "SHELL" | "GIT_CONFIG_COUNT" | "GIT_CONFIG_PARAMETERS")
        || k.starts_with("GIT_CONFIG_KEY_")
        || k.starts_with("GIT_CONFIG_VALUE_")
}

/// エージェントのフックを置かせない空のフォルダー（データの場所の中。worktree の外）
pub fn hooks_dir(root: &Path) -> PathBuf {
    root.join("no-hooks")
}

/// 子に渡す環境変数の全部（`Command::env_clear` のあとに入れる）
pub fn child_env(parent: impl IntoIterator<Item = (OsString, OsString)>, plan: &EnvPlan) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = parent.into_iter().filter(|(k, _)| !dropped(&k.to_string_lossy())).collect();
    let mut set = |k: &str, v: &OsStr| env.push((k.into(), v.to_os_string()));
    if let Some(shell) = plan.shell {
        set("SHELL", shell.as_os_str());
    }
    set("GIT_CONFIG_COUNT", "3".as_ref());
    set("GIT_CONFIG_KEY_0", "core.hooksPath".as_ref());
    set("GIT_CONFIG_VALUE_0", hooks_dir(plan.root).as_os_str());
    set("GIT_CONFIG_KEY_1", "core.fsmonitor".as_ref());
    set("GIT_CONFIG_VALUE_1", "false".as_ref());
    // 作業用ユーザーで動かすと、worktree の持ち主（持ち主のユーザー）と違うので git が「持ち主の違うリポジトリ」と断る。作業の場所の中だけで動くので許す
    set("GIT_CONFIG_KEY_2", "safe.directory".as_ref());
    set("GIT_CONFIG_VALUE_2", "*".as_ref());
    for (k, sub) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
        set(k, plan.root.join(sub).as_os_str());
    }
    set("OPENCODE_DISABLE_AUTOUPDATE", "1".as_ref());
    // ~/.claude の CLAUDE.md・skill を読ませない（Altair が渡す指示だけにする）
    set("OPENCODE_DISABLE_CLAUDE_CODE", "1".as_ref());
    // リポジトリの opencode.json を読ませない（規則を緩められる・MCP を起こされる。M0）
    set("OPENCODE_DISABLE_PROJECT_CONFIG", "1".as_ref());
    // models.dev から一覧を取りに行かせない（同梱の一覧を使う）
    set("OPENCODE_DISABLE_MODELS_FETCH", "1".as_ref());
    set("OPENCODE_CONFIG_CONTENT", plan.config_json.as_ref());
    set("OPENCODE_SERVER_PASSWORD", plan.password.as_ref());
    if !plan.allow_net {
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
            set(k, CLOSED_PROXY.as_ref());
        }
        for k in ["NO_PROXY", "no_proxy"] {
            set(k, "127.0.0.1,localhost".as_ref());
        }
    }
    if let Some(dir) = plan.bin_dir {
        prepend_path(&mut env, dir);
    }
    env
}

/// PATH（Windows では Path のこともある）の前に dir を足す。名前の違う PATH を 2 つ作らない
fn prepend_path(env: &mut Vec<(OsString, OsString)>, dir: &Path) {
    match env.iter_mut().find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH")) {
        Some((_, v)) => {
            let mut paths = vec![dir.to_path_buf()];
            paths.extend(std::env::split_paths(v));
            if let Ok(joined) = std::env::join_paths(paths) {
                *v = joined;
            }
        }
        None => env.push(("PATH".into(), dir.as_os_str().to_os_string())),
    }
}

/// 持ち主の git の名前とメール（作業用ユーザーには git の設定がないので、コミットの作者として環境変数で渡す）
pub fn owner_identity() -> Vec<(OsString, OsString)> {
    let get = |key: &str| -> Option<String> {
        let mut c = std::process::Command::new("git");
        c.args(["config", "--global", "--get", key]).stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let out = c.output().ok()?;
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !v.is_empty()).then_some(v)
    };
    let mut vars = Vec::new();
    if let Some(name) = get("user.name") {
        vars.push(("GIT_AUTHOR_NAME".into(), name.clone().into()));
        vars.push(("GIT_COMMITTER_NAME".into(), name.into()));
    }
    if let Some(mail) = get("user.email") {
        vars.push(("GIT_AUTHOR_EMAIL".into(), mail.clone().into()));
        vars.push(("GIT_COMMITTER_EMAIL".into(), mail.into()));
    }
    vars
}

/// Git for Windows の bash.exe（`…\Git\bin\bash.exe`。PATH を整えてから本物の bash を起こす入り口）を探す。
/// OpenCode が自分で探すときは、PATH で最初に見つけた git.exe の 2 つ上しか見ないので、scoop の shim などが先にあると見つからない
pub fn git_bash_path() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = var("ProgramFiles") {
        candidates.push(p.join("Git").join("bin").join("bash.exe"));
    }
    if let Some(p) = var("LOCALAPPDATA") {
        candidates.push(p.join("Programs").join("Git").join("bin").join("bash.exe"));
    }
    if let Some(p) = var("USERPROFILE") {
        candidates.push(p.join("scoop").join("apps").join("git").join("current").join("bin").join("bash.exe"));
    }
    // PATH の git.exe（…\Git\cmd・…\Git\mingw64\bin・…\Git\ucrt64\bin）から Git の入れ先（usr\bin があるところ）を探す
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.join("git.exe").is_file() {
                continue;
            }
            let mut d = dir.clone();
            for _ in 0..3 {
                if d.join("usr").join("bin").is_dir() {
                    candidates.push(d.join("bin").join("bash.exe"));
                }
                if !d.pop() {
                    break;
                }
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(env: &'a [(OsString, OsString)], key: &str) -> Vec<&'a OsString> {
        env.iter().filter(|(k, _)| k == key).map(|(_, v)| v).collect()
    }

    #[test]
    fn 親の鍵とプロキシーと設定は渡さず_決めたものだけを足す() {
        let parent = [
            ("DEEPSEEK_API_KEY", "x"),
            ("GH_TOKEN", "x"),
            ("Some_Secret", "x"),
            ("OPENCODE_CONFIG", "x"),
            ("XDG_CONFIG_HOME", "x"),
            ("https_proxy", "x"),
            ("SHELL", "pwsh"),
            ("GIT_CONFIG_COUNT", "0"),
            ("GIT_CONFIG_KEY_0", "x"),
            ("Path", r"C:\Windows"),
            ("USERNAME", "someone"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let root = Path::new(r"C:\data\opencode");
        let shell = Path::new(r"C:\Git\bin\bash.exe");
        let bin = Path::new(r"C:\data\opencode\bin");
        let env = child_env(parent, &EnvPlan { root, password: "pw", config_json: "{}", shell: Some(shell), bin_dir: Some(bin), allow_net: false });
        for k in ["DEEPSEEK_API_KEY", "GH_TOKEN", "Some_Secret", "OPENCODE_CONFIG"] {
            assert!(get(&env, k).is_empty(), "{k}");
        }
        assert_eq!(get(&env, "USERNAME"), [&OsString::from("someone")]);
        assert_eq!(get(&env, "SHELL"), [&OsString::from(shell)]);
        assert_eq!(get(&env, "GIT_CONFIG_COUNT"), [&OsString::from("3")]);
        assert_eq!(get(&env, "GIT_CONFIG_VALUE_2"), [&OsString::from("*")]);
        assert_eq!(get(&env, "GIT_CONFIG_VALUE_0"), [&OsString::from(root.join("no-hooks"))]);
        assert_eq!(get(&env, "XDG_CONFIG_HOME"), [&OsString::from(root.join("config"))]);
        assert_eq!(get(&env, "https_proxy"), [&OsString::from(CLOSED_PROXY)]);
        assert_eq!(get(&env, "OPENCODE_DISABLE_PROJECT_CONFIG"), [&OsString::from("1")]);
        assert_eq!(get(&env, "OPENCODE_SERVER_PASSWORD"), [&OsString::from("pw")]);
        // PATH は 1 つのまま、前に足す
        assert!(get(&env, "PATH").is_empty());
        let path = get(&env, "Path")[0].to_string_lossy().into_owned();
        assert!(path.starts_with(r"C:\data\opencode\bin;") && path.ends_with(r"C:\Windows"), "{path}");
    }

    #[test]
    fn 外へ出してよいときはプロキシーを付けない() {
        let root = Path::new("/data");
        let env = child_env([], &EnvPlan { root, password: "pw", config_json: "{}", shell: None, bin_dir: None, allow_net: true });
        assert!(get(&env, "HTTPS_PROXY").is_empty());
        assert!(get(&env, "SHELL").is_empty());
    }
}
