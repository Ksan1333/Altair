//! 止めた作業を Claude に回す（仕様書 7 章 AUTO-08。M4-3）。
//!
//! その作業の worktree で、新しいコンソールの窓に `claude remote-control --spawn same-dir` を開くだけ。
//! 続きは持ち主が Claude のアプリ（claude.ai/code・スマホ）で手で進める。Altair は Claude のトークンに触れず、やりとりもしない（2 章）。
//!
//! - Remote Control は契約のログインでだけ動き、`ANTHROPIC_BASE_URL` などが別の場所を指していると使えないので、それらの環境変数は渡さない（13 章）
//! - worktree の `.git` ファイルはエージェントが書き換えられるので、git のフォルダーは Altair が決めたもの（`GIT_DIR`）を指させ、
//!   フック・fsmonitor は止める（git.rs と同じ考え。エージェントが置いたフックを持ち主の権限で動かさない）

use super::{LIVE_OR_PAUSED, WorkError, fail, worktree_of};
use crate::db::Task;
use crate::git::Wt;
use crate::server::Shared;
use serde_json::json;
use std::path::Path;
use std::process::Command;

/// 回せる状態（エージェントが動いていないもの）
pub const HANDABLE: &[&str] = &["stuck", "interrupted", "review", "failed"];

/// 渡さない環境変数（別のモデルの場所・鍵）
const DROP_ENV: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "DEEPSEEK_API_KEY",
    "MOONSHOT_API_KEY",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
];

/// Remote Control の名前（cmd に渡すので、文字・数字・空白・- _ だけにして 40 文字まで）
pub fn session_name(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let s: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(40)
        .collect();
    if s.is_empty() {
        "Altair の作業".into()
    } else {
        format!("Altair {s}")
    }
}

/// 起動するコマンド（新しいコンソールの窓。終わっても窓を残して、失敗の文を読めるように `cmd /k`）
pub fn command(wt: &Wt, name: &str) -> Command {
    let comspec = std::env::var("SystemRoot")
        .map(|r| format!(r"{r}\System32\cmd.exe"))
        .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
    let mut c = Command::new(comspec);
    c.args([
        "/k",
        "claude",
        "remote-control",
        "--name",
        name,
        "--spawn",
        "same-dir",
    ])
    .current_dir(&wt.dir);
    for k in DROP_ENV {
        c.env_remove(k);
    }
    c.env("GIT_DIR", &wt.git_dir).env("GIT_WORK_TREE", &wt.dir);
    // 環境変数の設定はコマンドの行の設定と同じ扱い（safe.directory も効く）
    let hooks = crate::git::empty_hooks();
    let config = [
        ("core.hooksPath", hooks.display().to_string()),
        ("core.fsmonitor", "false".into()),
        (
            "safe.directory",
            wt.dir.display().to_string().replace('\\', "/"),
        ),
    ];
    c.env("GIT_CONFIG_COUNT", config.len().to_string());
    for (i, (k, v)) in config.iter().enumerate() {
        c.env(format!("GIT_CONFIG_KEY_{i}"), k)
            .env(format!("GIT_CONFIG_VALUE_{i}"), v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_CONSOLE
        c.creation_flags(0x0000_0010);
    }
    c
}

/// Claude に回す。作業の記録に残し、作業を返す
pub async fn hand_to_claude(app: &Shared, task_id: &str, by: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "Claude に回せるのは Altair の作業だけです".into(),
        ));
    }
    if !HANDABLE.contains(&t.status.as_str()) {
        let why = if LIVE_OR_PAUSED.contains(&t.status.as_str()) {
            "エージェントが動いている間は回せません。先に止めてください"
        } else {
            "この作業には続きの場所（worktree）がありません"
        };
        return Err(WorkError::Refused(why.into()));
    }
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| app.store.repo(id).ok().flatten())
        .ok_or_else(|| WorkError::Refused("リポジトリが見つかりません".into()))?;
    // 仕事の現場のコードは外部の AI に送らない（送り先「ローカルだけ」）
    if repo.destination == "local" {
        return Err(WorkError::Refused(
            "送り先が「ローカルだけ」のリポジトリなので、Claude には回せません".into(),
        ));
    }
    let Some(dir) = t.worktree.clone().filter(|d| Path::new(d).is_dir()) else {
        return Err(WorkError::Refused(
            "この作業の worktree がもうありません".into(),
        ));
    };
    let wt = worktree_of(app, &repo, Path::new(&dir)).map_err(WorkError::Failed)?;
    let name = session_name(&t.title);
    if !cfg!(test) {
        command(&wt, &name).spawn().map_err(|e| {
            WorkError::Failed(format!(
                "claude を起動できません（Claude Code を入れて、ログインしてください）: {e}"
            ))
        })?;
    }
    tracing::info!("{by} が作業 {} を Claude に回しました", t.id);
    app.store
        .add_task_event(task_id, "claude.opened", &json!({ "name": name, "by": by }))
        .map_err(fail)?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn 名前は_cmd_で困る文字を除いて短くする() {
        assert_eq!(
            session_name("ログを ISO 8601 に & \"直す\" %PATH%"),
            "Altair ログを ISO 8601 に 直す PATH"
        );
        assert_eq!(session_name("!!!"), "Altair の作業");
        assert!(session_name(&"あ".repeat(60)).chars().count() <= 47);
    }

    #[test]
    fn 起動は_worktree_で_別のモデルの環境変数を渡さず_git_は_altair_の決めた場所とフックなしで() {
        let wt = Wt {
            dir: PathBuf::from(r"C:\work\wt"),
            git_dir: PathBuf::from(r"C:\work\mirror\worktrees\wt"),
        };
        let c = command(&wt, "Altair 直す");
        let args: Vec<String> = c
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "/k",
                "claude",
                "remote-control",
                "--name",
                "Altair 直す",
                "--spawn",
                "same-dir"
            ]
        );
        assert_eq!(c.get_current_dir(), Some(Path::new(r"C:\work\wt")));
        let envs: Vec<(String, Option<String>)> = c
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        let get = |k: &str| envs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("ANTHROPIC_BASE_URL"), Some(None), "消す");
        assert_eq!(get("ANTHROPIC_API_KEY"), Some(None));
        assert_eq!(
            get("GIT_DIR"),
            Some(Some(r"C:\work\mirror\worktrees\wt".into()))
        );
        assert_eq!(get("GIT_CONFIG_KEY_0"), Some(Some("core.hooksPath".into())));
        assert_eq!(get("GIT_CONFIG_VALUE_2"), Some(Some("C:/work/wt".into())));
    }
}
