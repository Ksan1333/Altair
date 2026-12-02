//! Altair を最新にする（2026-12-02 ユーザーの希望「Claude Code が使えなくなったあとも入れ替えられるように」）。
//! 持ち主の clone（`%USERPROFILE%\Documents\Claude\Altair`）で、次を順に行う。
//! 1. 直していない変更がないか確かめ、`git pull --ff-only`
//! 2. `package-lock.json` が変わった・`node_modules` がないときだけ `npm ci`
//! 3. `npm run check`（落ちたら入れ替えない）
//! 4. `npx --yes @tauri-apps/cli@2 build --bundles nsis`
//! 5. 手伝いの台本（cmd）を別に起こして Altair を終える。台本は Altair が終わるのを待ってインストーラーを
//!    `/S /UPDATE` で動かし、入れ終わったら Altair を起動し直す（動いている exe は自分を上書きできないため）
//!
//! 動いている作業があるとき・clone から直接動かしているとき（ビルドが exe を上書きできない）は断る。

use crate::server::Shared;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 1 つの段の上限（check とビルドは数分かかる）
const STEP_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// 画面に出す出力の末尾
const TAIL_CHARS: usize = 3000;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// idle・pulling・deps・checking・building・restarting・failed・uptodate
    pub state: String,
    /// 画面に出す一言
    pub message: String,
    /// 落ちたときの出力の末尾
    pub tail: String,
    pub started_ms: Option<i64>,
    pub finished_ms: Option<i64>,
    /// 取り込んだコミット（前 → 後、短い形）
    pub from: Option<String>,
    pub to: Option<String>,
}

impl Status {
    pub fn busy(&self) -> bool {
        matches!(
            self.state.as_str(),
            "pulling" | "deps" | "checking" | "building" | "restarting"
        )
    }
}

/// Altair の clone の場所（ホームの `Documents\Claude\Altair`）。Altair の clone でなければ None
pub fn clone_dir(home: &Path) -> Option<PathBuf> {
    let dir = home.join("Documents").join("Claude").join("Altair");
    is_altair_clone(&dir).then_some(dir)
}

/// `src-tauri/tauri.conf.json` の識別子が Altair のものか
pub fn is_altair_clone(dir: &Path) -> bool {
    dir.join(".git").exists()
        && std::fs::read_to_string(dir.join("src-tauri").join("tauri.conf.json"))
            .is_ok_and(|s| s.contains("\"com.ksan1333.altair\""))
}

/// 始めてよいか（断る理由を返す）
pub fn refuse_reason(
    exe: &Path,
    clone: &Path,
    active_tasks: usize,
    status: &Status,
) -> Option<String> {
    if status.busy() {
        return Some("いま最新にしている途中です".into());
    }
    if active_tasks > 0 {
        return Some(format!(
            "動いている作業が {active_tasks} 件あります。終わってから最新にしてください（起動し直すと作業が止まります）"
        ));
    }
    let lower = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    if lower(exe).starts_with(&format!("{}\\", lower(clone).trim_end_matches('\\'))) {
        return Some("clone の中から直接動かしている Altair は、ビルドで自分の exe を上書きできないので最新にできません。入れた Altair から行ってください".into());
    }
    None
}

/// できたインストーラー（`target/release/bundle/nsis/*-setup.exe` のいちばん新しいもの）
pub fn newest_installer(clone: &Path) -> Option<PathBuf> {
    let dir = clone
        .join("target")
        .join("release")
        .join("bundle")
        .join("nsis");
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .to_lowercase()
                .ends_with("-setup.exe")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// 手伝いの台本：Altair（pid）が終わるのを待ち、黙って入れ、起動し直し、自分を消す。
/// 窓のないプロセスでは `timeout` が使えないので、待つのは ping で行う
pub fn helper_script(pid: u32, installer: &Path, exe: &Path) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy());
    [
        "@echo off".to_string(),
        "chcp 65001 >nul".to_string(),
        "set /a n=0".to_string(),
        ":wait".to_string(),
        format!("tasklist /FI \"PID eq {pid}\" /NH | find \"{pid}\" >nul"),
        "if errorlevel 1 goto install".to_string(),
        "set /a n+=1".to_string(),
        "if %n% geq 120 goto install".to_string(),
        "ping -n 2 127.0.0.1 >nul".to_string(),
        "goto wait".to_string(),
        ":install".to_string(),
        format!("{} /S /UPDATE", q(installer)),
        format!("start \"\" {}", q(exe)),
        "(goto) 2>nul & del \"%~f0\"".to_string(),
    ]
    .join("\r\n")
        + "\r\n"
}

fn tail(s: &str) -> String {
    let n = s.chars().count();
    if n <= TAIL_CHARS {
        s.to_string()
    } else {
        s.chars().skip(n - TAIL_CHARS).collect()
    }
}

fn set(app: &Shared, f: impl FnOnce(&mut Status)) {
    app.update_status_mut(f);
}

fn fail(app: &Shared, message: String, out: &str) {
    tracing::warn!("最新にできません: {message}");
    set(app, |s| {
        s.state = "failed".into();
        s.message = message;
        s.tail = tail(out);
        s.finished_ms = Some(crate::now_ms());
    });
}

/// cmd で 1 行を動かす（窓は出さない）。戻りは（通ったか、出力）
async fn run(dir: &Path, line: &str) -> (bool, String) {
    let comspec = std::env::var("SystemRoot")
        .map(|r| format!(r"{r}\System32\cmd.exe"))
        .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
    let mut c = tokio::process::Command::new(comspec);
    c.arg("/d")
        .arg("/s")
        .arg("/c")
        .arg(line)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    // ビルドの色の記号を出させない
    c.env("NO_COLOR", "1").env("CARGO_TERM_COLOR", "never");
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    match tokio::time::timeout(STEP_TIMEOUT, c.output()).await {
        Err(_) => (
            false,
            format!(
                "{} 分たっても終わらないので止めました",
                STEP_TIMEOUT.as_secs() / 60
            ),
        ),
        Ok(Err(e)) => (false, format!("動かせません: {e}")),
        Ok(Ok(o)) => {
            let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
            out.push_str(&String::from_utf8_lossy(&o.stderr));
            (o.status.success(), out)
        }
    }
}

async fn head(dir: &Path) -> Option<String> {
    let (ok, out) = run(dir, "git rev-parse --short HEAD").await;
    ok.then(|| out.trim().to_string())
}

/// 最新にする（裏で動かす）。`force` なら新しいコミットがなくても作り直す
pub fn start(app: &Shared, force: bool) -> Result<Status, String> {
    let home = app.home().ok_or("ホームのフォルダーが分かりません")?;
    let clone = clone_dir(&home).ok_or_else(|| {
        format!(
            "Altair の clone（{}）が見つかりません",
            home.join("Documents")
                .join("Claude")
                .join("Altair")
                .display()
        )
    })?;
    let exe =
        std::env::current_exe().map_err(|e| format!("Altair の exe の場所が分かりません: {e}"))?;
    let active = crate::work::limits::ACTIVE
        .iter()
        .map(|s| app.store.tasks(None, Some(s)).map(|v| v.len()).unwrap_or(0))
        .sum();
    if let Some(why) = refuse_reason(&exe, &clone, active, &app.update_status()) {
        return Err(why);
    }
    set(app, |s| {
        *s = Status {
            state: "pulling".into(),
            message: "最新のコミットを取っています".into(),
            started_ms: Some(crate::now_ms()),
            ..Default::default()
        };
    });
    let app2 = app.clone();
    tokio::spawn(async move { flow(&app2, &clone, &exe, force).await });
    Ok(app.update_status())
}

async fn flow(app: &Shared, clone: &Path, exe: &Path, force: bool) {
    let (ok, out) = run(clone, "git status --porcelain --untracked-files=no").await;
    if !ok || !out.trim().is_empty() {
        return fail(app, "clone に直していない変更があるので、最新にしません（変更を commit するか戻してから、もう一度押してください）".into(), &out);
    }
    let before = head(clone).await;
    let (ok, out) = run(clone, "git pull --ff-only").await;
    if !ok {
        return fail(
            app,
            "git pull ができませんでした（手元とリモートが分かれている・ネットにつながらないなど）"
                .into(),
            &out,
        );
    }
    let after = head(clone).await;
    set(app, |s| {
        s.from = before.clone();
        s.to = after.clone();
    });
    if before == after && !force {
        set(app, |s| {
            s.state = "uptodate".into();
            s.message = "新しいコミットはありません。作り直すときは「作り直して入れ替える」を押してください".into();
            s.finished_ms = Some(crate::now_ms());
        });
        return;
    }
    let lock_changed = match (&before, &after) {
        (Some(b), Some(a)) if b != a => !run(
            clone,
            &format!("git diff --name-only {b} {a} -- package-lock.json"),
        )
        .await
        .1
        .trim()
        .is_empty(),
        _ => false,
    };
    if lock_changed || !clone.join("node_modules").exists() {
        set(app, |s| {
            s.state = "deps".into();
            s.message = "部品を入れています（npm ci）".into();
        });
        let (ok, out) = run(clone, "npm ci").await;
        if !ok {
            return fail(app, "npm ci が落ちました".into(), &out);
        }
    }
    set(app, |s| {
        s.state = "checking".into();
        s.message = "確かめています（npm run check。数分かかります）".into();
    });
    let (ok, out) = run(clone, "npm run check").await;
    if !ok {
        return fail(
            app,
            "npm run check が落ちたので、入れ替えません".into(),
            &out,
        );
    }
    set(app, |s| {
        s.state = "building".into();
        s.message = "インストーラーを作っています（数分かかります）".into();
    });
    let (ok, out) = run(clone, "npx --yes @tauri-apps/cli@2 build --bundles nsis").await;
    let Some(installer) = newest_installer(clone).filter(|_| ok) else {
        return fail(app, "インストーラーを作れませんでした".into(), &out);
    };
    let script = std::env::temp_dir().join(format!("altair-update-{}.cmd", std::process::id()));
    if let Err(e) = std::fs::write(&script, helper_script(std::process::id(), &installer, exe)) {
        return fail(app, format!("入れ替えの台本を書けません: {e}"), "");
    }
    let mut c = std::process::Command::new(
        std::env::var("SystemRoot")
            .map(|r| format!(r"{r}\System32\cmd.exe"))
            .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()),
    );
    c.arg("/d")
        .arg("/c")
        .arg(&script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // 窓を出さず、Altair が終わっても残るよう別の組にする
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    if let Err(e) = c.spawn() {
        return fail(app, format!("入れ替えを始められません: {e}"), "");
    }
    set(app, |s| {
        s.state = "restarting".into();
        s.message = "入れ替えて起動し直します（1 分ほど Altair につながりません）".into();
    });
    tracing::info!("最新にする: {} を入れて起動し直します", installer.display());
    // 画面に「起動し直します」を届けてから終える
    tokio::time::sleep(Duration::from_secs(3)).await;
    app.quit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 動いている作業_途中_clone_の中の_exe_は断る() {
        let clone = Path::new(r"C:\Users\sample\Documents\Claude\Altair");
        let installed = Path::new(r"C:\Users\sample\AppData\Local\Altair\altair.exe");
        let idle = Status::default();
        assert_eq!(refuse_reason(installed, clone, 0, &idle), None);
        assert!(
            refuse_reason(installed, clone, 2, &idle)
                .unwrap()
                .contains("2 件")
        );
        assert!(
            refuse_reason(
                Path::new(r"c:\users\sample\documents\claude\altair\target\release\altair.exe"),
                clone,
                0,
                &idle
            )
            .unwrap()
            .contains("clone の中")
        );
        // 名前が似ているだけの別のフォルダーは断らない
        assert_eq!(
            refuse_reason(
                Path::new(r"C:\Users\sample\Documents\Claude\Altair2\altair.exe"),
                clone,
                0,
                &idle
            ),
            None
        );
        let busy = Status {
            state: "building".into(),
            ..Default::default()
        };
        assert!(
            refuse_reason(installed, clone, 0, &busy)
                .unwrap()
                .contains("途中")
        );
        assert!(
            !Status {
                state: "failed".into(),
                ..Default::default()
            }
            .busy()
        );
    }

    #[test]
    fn 台本は終わるのを待って黙って入れ_起動し直す() {
        let s = helper_script(
            4242,
            Path::new(r"C:\c\Altair_0.4.0_x64-setup.exe"),
            Path::new(r"C:\a\altair.exe"),
        );
        let wait = s.find("PID eq 4242").unwrap();
        let install = s
            .find(r#""C:\c\Altair_0.4.0_x64-setup.exe" /S /UPDATE"#)
            .unwrap();
        let start = s.find(r#"start "" "C:\a\altair.exe""#).unwrap();
        assert!(wait < install && install < start, "{s}");
        // 窓のないプロセスでは timeout が使えない
        assert!(!s.contains("timeout"));
        assert!(s.ends_with("\r\n"));
    }

    #[test]
    fn altair_の_clone_とインストーラーを見つける() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(clone_dir(home.path()), None);
        let dir = home.path().join("Documents").join("Claude").join("Altair");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join("src-tauri")).unwrap();
        std::fs::write(
            dir.join("src-tauri").join("tauri.conf.json"),
            r#"{"identifier": "com.example.other"}"#,
        )
        .unwrap();
        assert_eq!(clone_dir(home.path()), None);
        std::fs::write(
            dir.join("src-tauri").join("tauri.conf.json"),
            r#"{"identifier": "com.ksan1333.altair"}"#,
        )
        .unwrap();
        assert_eq!(clone_dir(home.path()), Some(dir.clone()));
        assert_eq!(newest_installer(&dir), None);
        let nsis = dir
            .join("target")
            .join("release")
            .join("bundle")
            .join("nsis");
        std::fs::create_dir_all(&nsis).unwrap();
        std::fs::write(nsis.join("readme.txt"), "x").unwrap();
        std::fs::write(nsis.join("Altair_0.4.0_x64-setup.exe"), "x").unwrap();
        assert_eq!(
            newest_installer(&dir),
            Some(nsis.join("Altair_0.4.0_x64-setup.exe"))
        );
    }
}
