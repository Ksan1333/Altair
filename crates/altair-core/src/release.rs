//! Altair を Release する（2026-12-06 持ち主の希望。設定の「エージェント」の「Altair を最新にする」の下）。
//! 持ち主が PC の窓で押したときだけ、持ち主の clone（`%USERPROFILE%\Documents\Claude\Altair`）で次を順に行う。
//! GitHub Actions は使わず、全部この PC で行う。Altair が動かすエージェント（OpenCode）の `gh release`・`git tag` は今までどおり断る。
//!
//! 1. clone が main で、直していない変更がなく、リモートの main と同じか確かめる（タグがまだないことも）
//! 2. `npm run check`（落ちたら止める）
//! 3. 版を上げてコミットする（package.json・package-lock.json・Cargo.toml・Cargo.lock・tauri.conf.json・
//!    CHANGELOG の [Unreleased] を版と日付の見出しに・Release ノート・仕様書の対象の版）
//! 4. NSIS のインストーラーを作る（`Altair_<版>_x64-setup.exe`）
//! 5. タグを付けて main とタグを push し、`gh release create`（本文は CHANGELOG の版の中身と、インストーラーの SHA-256）

use crate::server::Shared;
use serde::Serialize;
use sha2::Digest;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

/// 版の上げ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bump {
    Patch,
    Minor,
    Major,
}

impl Bump {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "patch" | "" => Some(Bump::Patch),
            "minor" => Some(Bump::Minor),
            "major" => Some(Bump::Major),
            _ => None,
        }
    }
}

/// 版を上げる（x.y.z の形だけ）
pub fn next_version(current: &str, bump: Bump) -> Option<String> {
    let parts: Vec<u64> = current
        .trim()
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [major, minor, patch] = parts[..] else {
        return None;
    };
    Some(match bump {
        Bump::Patch => format!("{major}.{minor}.{}", patch + 1),
        Bump::Minor => format!("{major}.{}.0", minor + 1),
        Bump::Major => format!("{}.0.0", major + 1),
    })
}

/// CHANGELOG の [Unreleased] の中身（次の「## [」の見出しまで）。空なら空
pub fn unreleased(changelog: &str) -> String {
    let Some(start) = changelog.find("## [Unreleased]") else {
        return String::new();
    };
    let body = &changelog[start + "## [Unreleased]".len()..];
    let end = body.find("\n## [").unwrap_or(body.len());
    body[..end].trim().to_string()
}

/// CHANGELOG の [Unreleased] を版と日付の見出しにし、上に空の [Unreleased] を残す
pub fn changelog_released(changelog: &str, version: &str, date: &str) -> Option<String> {
    let at = changelog.find("## [Unreleased]")?;
    let mut out = String::with_capacity(changelog.len() + 40);
    out.push_str(&changelog[..at]);
    out.push_str(&format!("## [Unreleased]\n\n## [{version}] - {date}"));
    out.push_str(&changelog[at + "## [Unreleased]".len()..]);
    Some(out)
}

/// 文字の中の、最初に出てくる `"version": "<前>"` を新しい版にする（JSON の上のほう。package.json・tauri.conf.json）
fn replace_json_version(text: &str, from: &str, to: &str, times: usize) -> Option<String> {
    let needle = format!("\"version\": \"{from}\"");
    if text.matches(&needle).count() < times {
        return None;
    }
    Some(text.replacen(&needle, &format!("\"version\": \"{to}\""), times))
}

/// Cargo.toml の `[workspace.package]` の version を新しい版にする
fn replace_cargo_version(text: &str, from: &str, to: &str) -> Option<String> {
    let at = text.find("[workspace.package]")?;
    let needle = format!("version = \"{from}\"");
    let rel = text[at..].find(&needle)?;
    let pos = at + rel;
    Some(format!(
        "{}version = \"{to}\"{}",
        &text[..pos],
        &text[pos + needle.len()..]
    ))
}

/// 仕様書の頭の「対象の版：**x.y.z**」を新しい版にする（なければそのまま）
fn replace_spec_version(text: &str, to: &str) -> String {
    let key = "対象の版：**";
    let Some(at) = text.find(key) else {
        return text.to_string();
    };
    let start = at + key.len();
    let Some(len) = text[start..].find("**") else {
        return text.to_string();
    };
    format!("{}{to}{}", &text[..start], &text[start + len..])
}

/// インストーラーの名前（Tauri の NSIS）
pub fn installer_name(version: &str) -> String {
    format!("Altair_{version}_x64-setup.exe")
}

/// 版を上げて書き換えるファイル（clone からの相対）
pub const VERSION_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "Cargo.toml",
    "Cargo.lock",
    "src-tauri/tauri.conf.json",
    "CHANGELOG.md",
    "docs/RELEASE_NOTES.md",
    "docs/APP_SPECIFICATION.md",
];

/// 版を上げる（Cargo.lock は cargo update で書き換えるのでここでは触らない）
pub fn bump_files(clone: &Path, from: &str, to: &str, date: &str) -> Result<(), String> {
    let read = |p: &str| {
        std::fs::read_to_string(clone.join(p)).map_err(|e| format!("{p} を読めません: {e}"))
    };
    let write = |p: &str, s: &str| {
        std::fs::write(clone.join(p), s).map_err(|e| format!("{p} を書けません: {e}"))
    };
    let pkg = replace_json_version(&read("package.json")?, from, to, 1)
        .ok_or("package.json の版が今の版と合いません")?;
    let lock = replace_json_version(&read("package-lock.json")?, from, to, 2)
        .ok_or("package-lock.json の版が今の版と合いません")?;
    let cargo = replace_cargo_version(&read("Cargo.toml")?, from, to)
        .ok_or("Cargo.toml の [workspace.package] の版が今の版と合いません")?;
    let tauri = replace_json_version(&read("src-tauri/tauri.conf.json")?, from, to, 1)
        .ok_or("tauri.conf.json の版が今の版と合いません")?;
    let changelog = read("CHANGELOG.md")?;
    let notes_body = unreleased(&changelog);
    if notes_body.is_empty() {
        return Err("CHANGELOG の [Unreleased] が空です".into());
    }
    let changelog =
        changelog_released(&changelog, to, date).ok_or("CHANGELOG に [Unreleased] がありません")?;
    let spec = replace_spec_version(&read("docs/APP_SPECIFICATION.md")?, to);
    write("package.json", &pkg)?;
    write("package-lock.json", &lock)?;
    write("Cargo.toml", &cargo)?;
    write("src-tauri/tauri.conf.json", &tauri)?;
    write("CHANGELOG.md", &changelog)?;
    write("docs/APP_SPECIFICATION.md", &spec)?;
    write(
        "docs/RELEASE_NOTES.md",
        &release_notes(to, &notes_body, None),
    )?;
    Ok(())
}

/// Release ノート（docs/RELEASE_NOTES.md と、gh release の本文）
pub fn release_notes(version: &str, body: &str, sha256: Option<(&str, &str)>) -> String {
    let mut s = format!(
        "# Altair {version}\n\n{}\n\n## 確かめたこと\n\n- この PC で `npm run check` が通ってから作った（GitHub Actions は使っていない）。\n",
        body.trim()
    );
    if let Some((name, hash)) = sha256 {
        s.push_str(&format!("\n## 添付\n\n- `{name}`\n  - SHA-256: `{hash}`\n"));
    }
    s
}

/// 今の版（package.json）
pub fn current_version(clone: &Path) -> Option<String> {
    let text = std::fs::read_to_string(clone.join("package.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str().map(str::to_string)
}

/// 押す前に見せる中身
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub current: String,
    pub next: String,
    pub tag: String,
    pub installer: String,
    /// CHANGELOG の [Unreleased] の中身
    pub unreleased: String,
}

pub fn preview(clone: &Path, bump: Bump) -> Result<Preview, String> {
    let current = current_version(clone).ok_or("package.json の版を読めません")?;
    let next = next_version(&current, bump).ok_or("今の版が x.y.z の形ではありません")?;
    let changelog = std::fs::read_to_string(clone.join("CHANGELOG.md"))
        .map_err(|e| format!("CHANGELOG.md を読めません: {e}"))?;
    Ok(Preview {
        tag: format!("v{next}"),
        installer: installer_name(&next),
        unreleased: unreleased(&changelog),
        current,
        next,
    })
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// idle・checking_clone・checking・bumping・building・publishing・done・failed
    pub state: String,
    pub message: String,
    /// 落ちたときの出力の末尾
    pub tail: String,
    pub version: Option<String>,
    /// できた Release のページ
    pub url: Option<String>,
    pub started_ms: Option<i64>,
    pub finished_ms: Option<i64>,
}

impl Status {
    pub fn busy(&self) -> bool {
        matches!(
            self.state.as_str(),
            "checking_clone" | "checking" | "bumping" | "building" | "publishing"
        )
    }
}

/// コマンドを動かす口（試験では差し替える。本物は cmd で窓を出さずに動かす）
pub type Runner = Arc<
    dyn Fn(PathBuf, String) -> Pin<Box<dyn Future<Output = (bool, String)> + Send>> + Send + Sync,
>;

pub fn real_runner() -> Runner {
    Arc::new(|dir: PathBuf, line: String| {
        Box::pin(async move { crate::selfupdate::run(&dir, &line).await })
    })
}

/// 様子を書く口（試験でも同じものを使う）
pub type Report = Arc<dyn Fn(&dyn Fn(&mut Status)) + Send + Sync>;

const TAIL_CHARS: usize = 3000;

fn tail(s: &str) -> String {
    let n = s.chars().count();
    s.chars().skip(n.saturating_sub(TAIL_CHARS)).collect()
}

/// 始める（裏で動かす）。PC の窓（持ち主）からだけ呼ぶ
pub fn start(app: &Shared, bump: Bump, expect: &str) -> Result<Status, String> {
    let home = app.home().ok_or("ホームのフォルダーが分かりません")?;
    let clone = crate::selfupdate::clone_dir(&home).ok_or_else(|| {
        format!(
            "Altair の clone（{}）が見つかりません",
            home.join("Documents")
                .join("Claude")
                .join("Altair")
                .display()
        )
    })?;
    if app.release_status().busy() {
        return Err("いま Release している途中です".into());
    }
    if app.update_status().busy() {
        return Err(
            "いま Altair を最新にしている途中です。終わってから Release してください".into(),
        );
    }
    let exe =
        std::env::current_exe().map_err(|e| format!("Altair の exe の場所が分かりません: {e}"))?;
    let lower = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    if lower(&exe).starts_with(&format!("{}\\", lower(&clone).trim_end_matches('\\'))) {
        return Err("clone の中から直接動かしている Altair は、ビルドで自分の exe を上書きできないので Release できません。入れた Altair から行ってください".into());
    }
    let p = preview(&clone, bump)?;
    // 確かめた画面の版と違えば（ほかで版を上げたなど）、出し直してもらう
    if p.next != expect.trim() {
        return Err(format!(
            "次の版が {} になっています（画面は {}）。開き直して確かめてください",
            p.next,
            expect.trim()
        ));
    }
    if p.unreleased.is_empty() {
        return Err("CHANGELOG の [Unreleased] が空なので Release しません".into());
    }
    let app2 = app.clone();
    let report: Report = Arc::new(move |f: &dyn Fn(&mut Status)| app2.release_status_mut(|s| f(s)));
    report(&|s: &mut Status| {
        *s = Status {
            state: "checking_clone".into(),
            message: "clone を確かめています".into(),
            version: Some(p.next.clone()),
            started_ms: Some(crate::now_ms()),
            ..Default::default()
        };
    });
    let today = crate::clock::ymd(crate::now_ms(), crate::clock::JST_MS);
    tokio::spawn(async move {
        flow(&clone, &p, &today, real_runner(), report).await;
    });
    Ok(app.release_status())
}

fn failed(report: &Report, message: &str, out: &str) {
    tracing::warn!("Release できません: {message}");
    let (message, out) = (message.to_string(), tail(out));
    report(&|s: &mut Status| {
        s.state = "failed".into();
        s.message = message.clone();
        s.tail = out.clone();
        s.finished_ms = Some(crate::now_ms());
    });
}

fn step(report: &Report, state: &str, message: &str) {
    let (state, message) = (state.to_string(), message.to_string());
    report(&|s: &mut Status| {
        s.state = state.clone();
        s.message = message.clone();
    });
}

/// Release の流れ（1〜5）
pub async fn flow(clone: &Path, p: &Preview, date: &str, run: Runner, report: Report) {
    let go = |line: &str| run(clone.to_path_buf(), line.to_string());
    // 1. main で、直していない変更がなく、リモートの main と同じか
    let (ok, branch) = go("git rev-parse --abbrev-ref HEAD").await;
    if !ok || branch.trim() != "main" {
        return failed(
            &report,
            &format!("clone が main ではありません（{}）", branch.trim()),
            &branch,
        );
    }
    let (ok, out) = go("git status --porcelain --untracked-files=no").await;
    if !ok {
        return failed(&report, "clone の様子を確かめられませんでした", &out);
    }
    if !out.trim().is_empty() {
        return failed(
            &report,
            "clone にコミットしていない変更があるので Release しません（コミットするか片づけてから押してください）",
            &out,
        );
    }
    let (ok, out) = go("git fetch origin main").await;
    if !ok {
        return failed(&report, "リモートの main を取れませんでした", &out);
    }
    let (ok1, local) = go("git rev-parse HEAD").await;
    let (ok2, remote) = go("git rev-parse origin/main").await;
    if !(ok1 && ok2) || local.trim() != remote.trim() {
        return failed(
            &report,
            "clone の main がリモートの main と違います（pull か push をしてから押してください）",
            &format!("手元 {}\nリモート {}", local.trim(), remote.trim()),
        );
    }
    let (ok, out) = go(&format!("git tag -l {}", p.tag)).await;
    if !ok || !out.trim().is_empty() {
        return failed(&report, &format!("タグ {} がもうあります", p.tag), &out);
    }
    // 2. 確かめる
    step(
        &report,
        "checking",
        "確かめています（npm run check。数分かかります）",
    );
    let (ok, out) = go("npm run check").await;
    if !ok {
        return failed(&report, "npm run check が落ちたので Release しません", &out);
    }
    // 3. 版を上げてコミット
    step(
        &report,
        "bumping",
        &format!("版を {} に上げています", p.next),
    );
    if let Err(e) = bump_files(clone, &p.current, &p.next, date) {
        return failed(&report, &format!("版を上げられません: {e}"), "");
    }
    let (ok, out) = go("cargo update --workspace --offline").await;
    if !ok {
        return failed(&report, "Cargo.lock の版を上げられませんでした", &out);
    }
    let files = VERSION_FILES.join(" ");
    let (ok, out) = go(&format!(
        "git commit -m \"{}：版を上げ、CHANGELOG・Release ノート・仕様書の対象の版を直す\" -- {files}",
        p.next
    ))
    .await;
    if !ok {
        return failed(&report, "版を上げたコミットを作れませんでした", &out);
    }
    // 4. インストーラーを作る
    step(
        &report,
        "building",
        "インストーラーを作っています（数分かかります）",
    );
    let (ok, out) = go("npx --yes @tauri-apps/cli@2 build --bundles nsis").await;
    let installer = clone
        .join("target")
        .join("release")
        .join("bundle")
        .join("nsis")
        .join(&p.installer);
    if !ok || !installer.is_file() {
        return failed(
            &report,
            &format!(
                "インストーラー（{}）を作れませんでした。版を上げたコミットは手元にあります（push していません）",
                p.installer
            ),
            &out,
        );
    }
    let hash = match std::fs::read(&installer) {
        Ok(b) => format!("{:x}", sha2::Sha256::digest(&b)),
        Err(e) => return failed(&report, &format!("インストーラーを読めません: {e}"), ""),
    };
    let changelog = std::fs::read_to_string(clone.join("CHANGELOG.md")).unwrap_or_default();
    let body = section(&changelog, &p.next);
    let notes = release_notes(&p.next, &body, Some((&p.installer, &hash)));
    let notes_file = clone
        .join("target")
        .join(format!("release-notes-{}.md", p.next));
    if let Err(e) = std::fs::write(&notes_file, notes) {
        return failed(&report, &format!("Release の本文を書けません: {e}"), "");
    }
    // 5. タグ・push・gh release create
    step(
        &report,
        "publishing",
        "タグを付けて push し、Release を作っています",
    );
    for line in [
        format!("git tag {}", p.tag),
        "git push origin main".to_string(),
        format!("git push origin {}", p.tag),
    ] {
        let (ok, out) = go(&line).await;
        if !ok {
            return failed(&report, &format!("{line} が通りませんでした"), &out);
        }
    }
    let (ok, out) = go(&format!(
        "gh release create {} \"{}\" --title \"Altair {}\" --notes-file \"{}\" --verify-tag",
        p.tag,
        installer.display(),
        p.next,
        notes_file.display()
    ))
    .await;
    if !ok {
        return failed(
            &report,
            "gh release create が通りませんでした（タグと版を上げたコミットは push 済みです）",
            &out,
        );
    }
    let url = out
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("https://"))
        .map(str::to_string);
    let version = p.next.clone();
    report(&|s: &mut Status| {
        s.state = "done".into();
        s.message = format!("Altair {version} を Release しました");
        s.url = url.clone();
        s.finished_ms = Some(crate::now_ms());
    });
    tracing::info!("Altair {} を Release しました", p.next);
}

/// CHANGELOG の、ある版の見出しの中身
pub fn section(changelog: &str, version: &str) -> String {
    let head = format!("## [{version}]");
    let Some(start) = changelog.find(&head) else {
        return String::new();
    };
    let body = &changelog[start..];
    let body = &body[body.find('\n').map_or(body.len(), |i| i + 1)..];
    let end = body.find("\n## [").unwrap_or(body.len());
    body[..end].trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn 版の上げ方() {
        assert_eq!(next_version("0.4.0", Bump::Patch).as_deref(), Some("0.4.1"));
        assert_eq!(next_version("0.4.9", Bump::Minor).as_deref(), Some("0.5.0"));
        assert_eq!(next_version("0.4.9", Bump::Major).as_deref(), Some("1.0.0"));
        assert_eq!(next_version("0.4", Bump::Patch), None);
        assert_eq!(next_version("0.4.x", Bump::Patch), None);
        assert_eq!(Bump::parse("minor"), Some(Bump::Minor));
        assert_eq!(Bump::parse("x"), None);
    }

    const LOG: &str = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- 新しいこと\n\n## [0.4.0] - 2026-12-02\n\n- 前のこと\n";

    #[test]
    fn changelogの書き換え() {
        assert_eq!(unreleased(LOG), "### Added\n\n- 新しいこと");
        let out = changelog_released(LOG, "0.4.1", "2026-12-06").unwrap();
        assert!(
            out.starts_with(
                "# Changelog\n\n## [Unreleased]\n\n## [0.4.1] - 2026-12-06\n\n### Added"
            )
        );
        assert!(out.contains("## [0.4.0] - 2026-12-02"));
        assert_eq!(unreleased(&out), "");
        assert_eq!(section(&out, "0.4.1"), "### Added\n\n- 新しいこと");
        assert_eq!(section(&out, "0.4.0"), "- 前のこと");
    }

    fn sample_clone(dir: &Path) {
        std::fs::create_dir_all(dir.join("src-tauri")).unwrap();
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("package.json"), "{\n  \"name\": \"altair\",\n  \"version\": \"0.4.0\",\n  \"dependencies\": { \"x\": { \"version\": \"0.4.0\" } }\n}\n").unwrap();
        std::fs::write(dir.join("package-lock.json"), "{\n  \"name\": \"altair\",\n  \"version\": \"0.4.0\",\n  \"packages\": { \"\": { \"version\": \"0.4.0\" }, \"node_modules/x\": { \"version\": \"0.4.0\" } }\n}\n").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[workspace]\nmembers = []\n\n[workspace.package]\nedition = \"2024\"\nversion = \"0.4.0\"\n\n[workspace.dependencies]\nx = { version = \"0.4.0\" }\n").unwrap();
        std::fs::write(
            dir.join("src-tauri/tauri.conf.json"),
            "{\n  \"productName\": \"Altair\",\n  \"version\": \"0.4.0\"\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("CHANGELOG.md"), LOG).unwrap();
        std::fs::write(
            dir.join("docs/APP_SPECIFICATION.md"),
            "# 仕様書\n\n対象の版：**0.4.0**（説明）\n",
        )
        .unwrap();
        std::fs::write(dir.join("docs/RELEASE_NOTES.md"), "# Altair 0.4.0\n").unwrap();
    }

    #[test]
    fn 版を上げるファイルの書き換え() {
        let dir = tempfile::tempdir().unwrap();
        sample_clone(dir.path());
        let p = preview(dir.path(), Bump::Patch).unwrap();
        assert_eq!(
            (p.current.as_str(), p.next.as_str(), p.tag.as_str()),
            ("0.4.0", "0.4.1", "v0.4.1")
        );
        assert_eq!(p.installer, "Altair_0.4.1_x64-setup.exe");
        assert_eq!(p.unreleased, "### Added\n\n- 新しいこと");
        bump_files(dir.path(), "0.4.0", "0.4.1", "2026-12-06").unwrap();
        let read = |f: &str| std::fs::read_to_string(dir.path().join(f)).unwrap();
        // 自分の版だけを変え、依存の版は変えない
        assert!(read("package.json").contains(
            "\"version\": \"0.4.1\",\n  \"dependencies\": { \"x\": { \"version\": \"0.4.0\" }"
        ));
        let lock = read("package-lock.json");
        assert_eq!(lock.matches("0.4.1").count(), 2);
        assert!(lock.contains("\"node_modules/x\": { \"version\": \"0.4.0\" }"));
        let cargo = read("Cargo.toml");
        assert!(
            cargo.contains("edition = \"2024\"\nversion = \"0.4.1\"")
                && cargo.contains("x = { version = \"0.4.0\" }")
        );
        assert!(read("src-tauri/tauri.conf.json").contains("\"version\": \"0.4.1\""));
        assert!(read("CHANGELOG.md").contains("## [0.4.1] - 2026-12-06"));
        assert!(read("docs/APP_SPECIFICATION.md").contains("対象の版：**0.4.1**（説明）"));
        let notes = read("docs/RELEASE_NOTES.md");
        assert!(notes.starts_with("# Altair 0.4.1\n\n### Added\n\n- 新しいこと"));
        // 今の版と合わなければ書き換えない
        assert!(bump_files(dir.path(), "0.4.0", "0.4.2", "2026-12-06").is_err());
    }

    /// 動かしたコマンドを覚え、答えを決めておく口
    fn fake(answers: Vec<(&'static str, bool, &'static str)>) -> (Runner, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let log2 = log.clone();
        let r: Runner = Arc::new(move |_dir, line: String| {
            log2.lock().unwrap().push(line.clone());
            let (ok, out) = answers
                .iter()
                .find(|(p, _, _)| line.starts_with(p))
                .map_or((true, String::new()), |(_, ok, out)| {
                    (*ok, (*out).to_string())
                });
            Box::pin(async move { (ok, out) })
        });
        (r, log)
    }

    fn reporter() -> (Report, Arc<Mutex<Status>>) {
        let st = Arc::new(Mutex::new(Status::default()));
        let st2 = st.clone();
        (
            Arc::new(move |f: &dyn Fn(&mut Status)| f(&mut st2.lock().unwrap())),
            st,
        )
    }

    #[tokio::test]
    async fn コミットしていない変更があれば止まり_何も変えない() {
        let dir = tempfile::tempdir().unwrap();
        sample_clone(dir.path());
        let p = preview(dir.path(), Bump::Patch).unwrap();
        let (run, log) = fake(vec![
            ("git rev-parse --abbrev-ref", true, "main\n"),
            ("git status", true, " M src/x.rs\n"),
        ]);
        let (report, st) = reporter();
        flow(dir.path(), &p, "2026-12-06", run, report).await;
        let s = st.lock().unwrap().clone();
        assert_eq!(s.state, "failed");
        assert!(
            s.message.contains("コミットしていない変更"),
            "{}",
            s.message
        );
        assert_eq!(log.lock().unwrap().len(), 2, "そこで止める");
        assert_eq!(current_version(dir.path()).as_deref(), Some("0.4.0"));
    }

    #[tokio::test]
    async fn 確認が落ちたら止まり_版を上げない() {
        let dir = tempfile::tempdir().unwrap();
        sample_clone(dir.path());
        let p = preview(dir.path(), Bump::Patch).unwrap();
        let (run, log) = fake(vec![
            ("git rev-parse --abbrev-ref", true, "main\n"),
            ("git rev-parse HEAD", true, "abc\n"),
            ("git rev-parse origin/main", true, "abc\n"),
            ("npm run check", false, "test failed"),
        ]);
        let (report, st) = reporter();
        flow(dir.path(), &p, "2026-12-06", run, report).await;
        let s = st.lock().unwrap().clone();
        assert_eq!(
            (s.state.as_str(), s.tail.as_str()),
            ("failed", "test failed")
        );
        assert!(s.message.contains("npm run check"));
        assert!(
            !log.lock()
                .unwrap()
                .iter()
                .any(|l| l.starts_with("git commit") || l.starts_with("gh "))
        );
        assert_eq!(current_version(dir.path()).as_deref(), Some("0.4.0"));
    }

    #[tokio::test]
    async fn リモートと違えば止まる() {
        let dir = tempfile::tempdir().unwrap();
        sample_clone(dir.path());
        let p = preview(dir.path(), Bump::Patch).unwrap();
        let (run, _) = fake(vec![
            ("git rev-parse --abbrev-ref", true, "main\n"),
            ("git rev-parse HEAD", true, "abc\n"),
            ("git rev-parse origin/main", true, "def\n"),
        ]);
        let (report, st) = reporter();
        flow(dir.path(), &p, "2026-12-06", run, report).await;
        assert!(
            st.lock()
                .unwrap()
                .message
                .contains("リモートの main と違います")
        );
    }

    #[tokio::test]
    async fn 通れば順に版を上げてコミットし_作って_タグ_push_releaseまで進む() {
        let dir = tempfile::tempdir().unwrap();
        sample_clone(dir.path());
        let p = preview(dir.path(), Bump::Minor).unwrap();
        assert_eq!(p.next, "0.5.0");
        // ビルドの代わりにインストーラーを置いておく
        let nsis = dir.path().join("target/release/bundle/nsis");
        std::fs::create_dir_all(&nsis).unwrap();
        std::fs::write(nsis.join(&p.installer), b"installer").unwrap();
        let (run, log) = fake(vec![
            ("git rev-parse --abbrev-ref", true, "main\n"),
            ("git rev-parse HEAD", true, "abc\n"),
            ("git rev-parse origin/main", true, "abc\n"),
            (
                "gh release create",
                true,
                "https://github.com/[持ち主]/Altair/releases/tag/v0.5.0\n",
            ),
        ]);
        let (report, st) = reporter();
        flow(dir.path(), &p, "2026-12-06", run, report).await;
        let s = st.lock().unwrap().clone();
        assert_eq!(s.state, "done", "{} {}", s.message, s.tail);
        assert_eq!(
            s.url.as_deref(),
            Some("https://github.com/[持ち主]/Altair/releases/tag/v0.5.0")
        );
        let log = log.lock().unwrap().clone();
        let at = |p: &str| {
            log.iter()
                .position(|l| l.starts_with(p))
                .unwrap_or_else(|| panic!("{p} がない: {log:?}"))
        };
        assert!(at("git status") < at("npm run check"));
        assert!(at("npm run check") < at("git commit"));
        assert!(at("git commit") < at("npx --yes @tauri-apps/cli@2 build --bundles nsis"));
        assert!(at("npx") < at("git tag v0.5.0"));
        assert!(at("git tag v0.5.0") < at("git push origin main"));
        assert!(at("git push origin v0.5.0") < at("gh release create v0.5.0"));
        let gh = &log[at("gh release create")];
        assert!(
            gh.contains("--title \"Altair 0.5.0\"")
                && gh.contains("Altair_0.5.0_x64-setup.exe")
                && gh.contains("--notes-file")
        );
        // 本文は CHANGELOG の版の中身とインストーラーの SHA-256
        let notes =
            std::fs::read_to_string(dir.path().join("target/release-notes-0.5.0.md")).unwrap();
        assert!(notes.contains("- 新しいこと") && notes.contains("SHA-256"));
        assert_eq!(current_version(dir.path()).as_deref(), Some("0.5.0"));
    }
}
