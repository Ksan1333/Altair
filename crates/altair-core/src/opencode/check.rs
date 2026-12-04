//! 確認のコマンドを Altair が自分で回す（仕様書 6 章「取り込みの決まり」1・7 章）。モデルの「通った」という報告だけでは取り込まない。
//!
//! - エージェントと同じ環境で動かす：Git Bash・OpenCode に渡すのと同じ環境変数（鍵を抜き、フックを止め、外へ出すかの決まりも同じ）
//! - 作業用ユーザーで OpenCode を動かしているときは、確認のコマンドも作業用ユーザーで動かす（エージェントが書いたコードを持ち主の権限で動かさない）
//! - Job に入れ、時間切れなら子ごと止める。出力は終わりの方だけ残す（モデルに渡すのと、画面に出すため）

#[cfg(windows)]
use super::job;
use super::{OpenCode, env};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// 確認のコマンドの時間の上限
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// 残す出力の終わりの文字数
pub const TAIL_CHARS: usize = 6000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckOutcome {
    pub passed: bool,
    /// 終了コード（時間切れなら None）
    pub code: Option<i32>,
    pub timed_out: bool,
    /// 出力の終わり（標準出力と標準エラーをまとめたもの）
    pub tail: String,
    pub secs: u64,
}

/// コマンドの出力を文字にする。UTF-8 でなければ、Windows のコンソールの文字コード（日本語なら Shift_JIS）として読む
/// （cmd の「'pnpm' は、内部コマンドまたは外部コマンド…」が文字化けしていた。2026-12-01）
/// 確認の出力から、Altair が決めた環境変数のせいで毎回出る関係のない警告を除く（エージェントが読む量を減らす）。
/// npm は pnpm 向けの `npm_config_manage_package_manager_versions` を知らないので、1 行の警告を出す
pub fn strip_noise(text: &str) -> String {
    text.lines()
        .filter(|l| {
            !(l.starts_with("npm warn Unknown env config")
                && l.contains("manage-package-manager-versions"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn decode_output(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
        if let Ok(len) = i32::try_from(bytes.len()) {
            // SAFETY: 入力は bytes の範囲、出力は数えた長さの Vec。1 回目で長さを数え、2 回目で書く
            let n = unsafe {
                MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0)
            };
            if n > 0 {
                let mut wide = vec![0u16; n as usize];
                let m = unsafe {
                    MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), n)
                };
                if m > 0 {
                    return String::from_utf16_lossy(&wide[..m as usize]);
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// 出力の終わりを残す
pub fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    if count <= n {
        return text.to_string();
    }
    let cut: String = text.chars().skip(count - n).collect();
    format!("…（前の {} 文字は省きました）\n{cut}", count - n)
}

/// bash の 1 つの引数として ' で囲む
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// 確認のコマンドを動かす bash の台本（作業の場所に移り、出力をまとめる）
pub fn script(dir: &Path, command: &str) -> String {
    let d = dir.to_string_lossy().replace('\\', "/");
    format!(
        "exec 2>&1\ncd {} || exit 97\n{}\n",
        sh_quote(&d),
        command.trim()
    )
}

impl OpenCode {
    /// 作業の worktree で確認のコマンドを回す
    pub async fn run_check(&self, dir: &Path, command: &str) -> Result<CheckOutcome, String> {
        let p = &self.plan;
        let Some(shell) = p.shell.clone() else {
            return Err("Git Bash が見つからないので、確認のコマンドを動かせません".into());
        };
        let checks = p.root.join("checks");
        std::fs::create_dir_all(&checks)
            .map_err(|e| format!("{} を作れません: {e}", checks.display()))?;
        let name = format!(
            "check-{}",
            crate::server::auth::new_secret()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(12)
                .collect::<String>()
        );
        let script_path = checks.join(format!("{name}.sh"));
        std::fs::write(&script_path, script(dir, command))
            .map_err(|e| format!("確認の台本を書けません: {e}"))?;
        // 確認のコマンドが使う一時フォルダーも、作業用ユーザーが書ける作業の場所の中にする
        // （持ち主の Temp は作業用ユーザーから書けない。2026-12-05）
        let temp_dir = if p.run_as.is_some() {
            p.root.parent().and_then(|base| {
                let d = super::work_layout::temp(base).join(dir.file_name()?);
                match std::fs::create_dir_all(&d) {
                    Ok(()) => Some(d),
                    Err(e) => {
                        tracing::warn!("確認の一時フォルダーを作れません（{}）: {e}", d.display());
                        None
                    }
                }
            })
        } else {
            None
        };
        let env_plan = env::EnvPlan {
            root: &p.root,
            password: "",
            config_json: "{}",
            shell: Some(&shell),
            bin_dir: p.bin_dir.as_deref(),
            allow_net: p.allow_net,
            rust: p.rust_home.as_deref(),
            temp: temp_dir.as_deref(),
        };
        let started = Instant::now();
        let r = match &p.run_as {
            None => run_local(&shell, &script_path, dir, &env_plan).await,
            #[cfg(windows)]
            Some(user) => {
                self.run_as_user(
                    user,
                    &shell,
                    &script_path,
                    &checks.join(format!("{name}.log")),
                    dir,
                    &env_plan,
                )
                .await
            }
            #[cfg(not(windows))]
            Some(_) => Err("作業用ユーザーで動かせるのは Windows だけです".into()),
        };
        let _ = std::fs::remove_file(&script_path);
        if let Some(t) = &temp_dir {
            super::remove_tree_best_effort(t);
        }
        let (code, timed_out, out) = r?;
        Ok(CheckOutcome {
            passed: code == Some(0) && !timed_out,
            code,
            timed_out,
            tail: tail(&out, TAIL_CHARS),
            secs: started.elapsed().as_secs(),
        })
    }

    #[cfg(windows)]
    async fn run_as_user(
        &self,
        user: &str,
        shell: &Path,
        script_path: &Path,
        log: &Path,
        dir: &Path,
        env_plan: &env::EnvPlan<'_>,
    ) -> Result<(Option<i32>, bool, String), String> {
        let (secret, base) = self.logon_env(user).await?;
        let mut vars = env::child_env(base, env_plan);
        // 作業用ユーザーには git の名前とメールがないので、持ち主のものをコミットの作者として渡す
        vars.extend(env::owner_identity());
        let comspec = std::env::var("SystemRoot")
            .map(|r| format!(r"{r}\System32\cmd.exe"))
            .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        let q = |p: &Path| super::logon::quote(&p.to_string_lossy());
        let (Some(cmd), Some(sh), Some(sc), Some(lg)) = (
            super::logon::quote(&comspec),
            q(shell),
            q(script_path),
            q(log),
        ) else {
            return Err("作業の場所のパスに \" が入っています".into());
        };
        let line = format!("{cmd} /d /s /c \"{sh} {sc} > {lg}\"");
        let job = job::Job::kill_on_close();
        let child = super::logon::spawn_as(user, &secret, &line, dir, &vars, job.as_ref())
            .map_err(|e| format!("作業用ユーザーで確認のコマンドを動かせません: {e}"))?;
        let deadline = Instant::now() + CHECK_TIMEOUT;
        let timed_out = loop {
            if !child.alive() {
                break false;
            }
            if Instant::now() > deadline {
                child.kill();
                break true;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        };
        drop(job);
        let code = if timed_out { None } else { child.exit_code() };
        let out = strip_noise(&decode_output(
            &tokio::fs::read(log).await.unwrap_or_default(),
        ));
        let _ = std::fs::remove_file(log);
        Ok((code, timed_out, out))
    }
}

async fn run_local(
    shell: &Path,
    script_path: &Path,
    dir: &Path,
    env_plan: &env::EnvPlan<'_>,
) -> Result<(Option<i32>, bool, String), String> {
    let vars = env::child_env(std::env::vars_os(), env_plan);
    let mut c = tokio::process::Command::new(shell);
    c.arg(script_path)
        .current_dir(dir)
        .env_clear()
        .envs(vars)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let child = c.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("Git Bash（{}）が見つかりません: {e}", shell.display())
        } else {
            format!("確認のコマンドを動かせません: {e}")
        }
    })?;
    #[cfg(windows)]
    let _job =
        job::Job::kill_on_close().filter(|j| child.raw_handle().is_some_and(|h| j.assign(h)));
    match tokio::time::timeout(CHECK_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) => Ok((
            out.status.code(),
            false,
            strip_noise(&decode_output(&out.stdout)),
        )),
        Ok(Err(e)) => Err(format!("確認のコマンドの終わりを読めません: {e}")),
        // 時間切れ：child は wait_with_output の中で落とされ（kill_on_drop）、Job が子ごと止める
        Err(_) => Ok((None, true, String::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_でない出力はコンソールの文字コードで読む() {
        assert_eq!(
            decode_output("確認が通りました".as_bytes()),
            "確認が通りました"
        );
        // Shift_JIS の「内部コマンド」（日本語の Windows のコンソールの文字コードのとき）
        let sjis = [
            0x93, 0xe0, 0x95, 0x94, 0x83, 0x52, 0x83, 0x7d, 0x83, 0x93, 0x83, 0x68,
        ];
        let s = decode_output(&sjis);
        assert!(!s.contains('\u{fffd}'), "{s}");
        #[cfg(windows)]
        if unsafe { windows_sys::Win32::Globalization::GetOEMCP() } == 932 {
            assert_eq!(s, "内部コマンド");
        }
    }

    #[test]
    fn 出力は終わりだけ残し_台本は作業の場所に移る() {
        assert_eq!(tail("abc", 5), "abc");
        let t = tail("0123456789", 4);
        assert!(t.ends_with("\n6789") && t.contains("6 文字"));
        let s = script(Path::new(r"C:\work\it's"), "  npm run check \n");
        assert_eq!(
            s,
            "exec 2>&1\ncd 'C:/work/it'\\''s' || exit 97\nnpm run check\n"
        );
    }
}
