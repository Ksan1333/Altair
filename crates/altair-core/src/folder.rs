//! フォルダーを選んで作業を頼む（2026-12-06 持ち主の希望。PC の窓だけ）。
//!
//! - git のリポジトリなら、その場で仮の登録をして今までどおり worktree で作業する（終わったら登録を残すか聞く）
//! - git でないフォルダーなら、作業の場所（workRoot）の `folders\<ID>\copy` に写しを作り、写しで git を始めてから作業する。
//!   元のフォルダーは作業中に触らない。確認が通ったら差分を見せ、持ち主が「反映する」を押したときだけ元に書き戻す（push の代わり）
//! - 書き戻す前に、変わるファイルの元を控え（`<データ>\backups\<作業 ID>`）に取り、「元に戻す」で戻せる
//! - 写しを作ってから元のフォルダーが変わっていたら、書き戻さずに止めて聞く
//! - 選べないフォルダー：Windows・Program Files・ProgramData・ユーザーのフォルダーとその直下・.ssh・AppData・資格情報や鍵のあるところ・
//!   Altair と Deneb のデータの場所（.ksanhub）・作業の場所・ドライブの直下。それらを中に含むフォルダーも選べない

use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 写す前に聞く大きさ
pub const MAX_FILES: u64 = 10_000;
pub const MAX_BYTES: u64 = 1 << 30;
/// 数えるのをやめるファイルの数（とても大きいフォルダーで止まらないように）
const COUNT_CAP: u64 = 200_000;

/// 名前がこれなら、その下を選べない（大文字と小文字は区別しない）
const BLOCKED_NAMES: &[&str] = &[
    ".ssh",
    "appdata",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".ksanhub",
    ".ksanhub-local",
    ".altair-work",
    ".mediashelf_pocket",
    ".ksanhub-android",
    ".mediarelay",
    ".exitinterview",
    ".basho",
    "$recycle.bin",
    "system volume information",
];

/// 鍵や資格情報らしいファイル（中にあれば選べない）
const KEY_EXTS: &[&str] = &["jks", "keystore", "pem", "pfx", "p12", "ppk", "kdbx", "key"];
const KEY_NAMES: &[&str] = &[
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "credentials",
    "credentials.json",
    "signing.properties",
    ".env",
    ".netrc",
    ".git-credentials",
];
/// 鍵を探さないフォルダー（依存やビルドの出力。数えはする）
const SKIP_KEY_DIRS: &[&str] = &["node_modules", "target", ".venv", "venv", "dist", "build"];

/// 選べないかを決めるための場所
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// ユーザーのフォルダー（それと直下は選べない）
    pub home: Option<PathBuf>,
    /// その中も、それを含むフォルダーも選べない場所（Windows・Program Files・データの場所・作業の場所など）
    pub protected: Vec<PathBuf>,
}

impl Ctx {
    /// この PC の場所から作る
    pub fn from_env(home: Option<PathBuf>, extra: &[PathBuf]) -> Self {
        let mut protected: Vec<PathBuf> = [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
        ]
        .iter()
        .filter_map(|k| std::env::var_os(k).map(PathBuf::from))
        .collect();
        for p in [
            r"C:\Windows",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\ProgramData",
        ] {
            protected.push(PathBuf::from(p));
        }
        if let Some(h) = &home {
            protected.push(h.join(".ksanhub"));
            protected.push(h.join(".ksanhub-local"));
            protected.push(h.join("AppData"));
            protected.push(h.join(".ssh"));
            protected.push(h.join(".altair-work"));
        }
        protected.extend(extra.iter().cloned());
        Self { home, protected }
    }
}

/// 比べるための形（小文字・\ 区切り・末尾の \ なし）
fn norm(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.trim_end_matches('\\').to_string()
}

fn inside(child: &str, parent: &str) -> bool {
    child == parent || child.starts_with(&format!("{parent}\\"))
}

/// 選べない理由（選べるなら None）。存在や中身は見ない（scan で見る）
pub fn refuse_reason(path: &Path, ctx: &Ctx) -> Option<String> {
    if !path.is_absolute() {
        return Some("フォルダーは C:\\ などから始まる場所で入れてください".into());
    }
    let p = norm(path);
    // ドライブの直下（C:\）
    if path.parent().is_none() || p.len() <= 2 {
        return Some("ドライブの直下は選べません".into());
    }
    if let Some(name) = p.split('\\').find(|c| BLOCKED_NAMES.contains(c)) {
        return Some(format!(
            "「{name}」の中は選べません（設定・鍵・データの置き場です）"
        ));
    }
    if let Some(home) = &ctx.home {
        let h = norm(home);
        if p == h {
            return Some("ユーザーのフォルダーそのものは選べません".into());
        }
        if Path::new(&p).parent().map(norm).as_deref() == Some(h.as_str()) {
            return Some("ユーザーのフォルダーの直下（ドキュメント・デスクトップなど）は選べません。その中のフォルダーを選んでください".into());
        }
        if inside(&h, &p) {
            return Some("ユーザーのフォルダーを含むフォルダーは選べません".into());
        }
    }
    for q in &ctx.protected {
        let q = norm(q);
        if q.is_empty() {
            continue;
        }
        if inside(&p, &q) {
            return Some(format!(
                "{q} の中は選べません（Windows・アプリ・Altair と Deneb のデータ・作業の場所です）"
            ));
        }
        if inside(&q, &p) {
            return Some(format!("{q} を含むフォルダーは選べません"));
        }
    }
    None
}

/// 鍵や資格情報らしいファイルか
pub fn is_key_file(name: &str) -> bool {
    let n = name.to_lowercase();
    if KEY_NAMES.contains(&n.as_str()) || n.starts_with("id_rsa") || n.starts_with("id_ed25519") {
        return true;
    }
    if n.starts_with(".env.") && !n.ends_with(".example") && !n.ends_with(".sample") {
        return true;
    }
    Path::new(&n)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| KEY_EXTS.contains(&e))
}

/// 中を数えた結果
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub files: u64,
    pub bytes: u64,
    /// 数えるのを途中でやめた（とても大きい）
    pub capped: bool,
    /// 見つけた鍵らしいファイル（相対パス）
    pub key_file: Option<String>,
    /// git のリポジトリか（直下に .git がある）
    pub git: bool,
}

impl Scan {
    pub fn large(&self) -> bool {
        self.capped || self.files > MAX_FILES || self.bytes > MAX_BYTES
    }
}

/// 中を数え、鍵らしいファイルを探す（.git の中は数えない。リンクはたどらない）
pub fn scan(root: &Path) -> Scan {
    let mut s = Scan {
        git: root.join(".git").exists(),
        ..Scan::default()
    };
    let mut stack = vec![(root.to_path_buf(), false)];
    while let Some((dir, skip_keys)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                if name == ".git" {
                    continue;
                }
                let skip = skip_keys || SKIP_KEY_DIRS.contains(&name.to_lowercase().as_str());
                stack.push((e.path(), skip));
            } else if ft.is_file() {
                s.files += 1;
                s.bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                if !skip_keys && s.key_file.is_none() && is_key_file(&name) {
                    s.key_file = Some(rel(root, &e.path()));
                }
                if s.files >= COUNT_CAP {
                    s.capped = true;
                    return s;
                }
            }
        }
    }
    s
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// ファイルの相対パス → SHA-256（.git の中は見ない。リンクはたどらない）
pub type Manifest = BTreeMap<String, String>;

pub fn manifest(root: &Path) -> std::io::Result<Manifest> {
    let mut out = Manifest::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let ft = e.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if e.file_name() != ".git" {
                    stack.push(e.path());
                }
            } else if ft.is_file() {
                let bytes = std::fs::read(e.path())?;
                out.insert(
                    rel(root, &e.path()),
                    format!("{:x}", sha2::Sha256::digest(&bytes)),
                );
            }
        }
    }
    Ok(out)
}

/// 写す（.git とリンクは写さない）。写したファイルの印を返す
pub fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<Manifest> {
    let m = manifest(src)?;
    for r in m.keys() {
        let to = dst.join(r);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(src.join(r), &to)?;
    }
    std::fs::create_dir_all(dst)?;
    Ok(m)
}

/// 写しを作ったときの記録（`folders\<ID>\folder.json`）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CopyInfo {
    /// 元のフォルダー
    pub source: String,
    /// 写したときの元の中身
    pub files: Manifest,
    pub created_ms: i64,
}

/// 元のフォルダーが写したときと変わったか（変わったファイルを、頭から 10 件まで）
pub fn source_changes(source: &Path, at_copy: &Manifest) -> Result<Vec<String>, String> {
    let now = manifest(source).map_err(|e| format!("元のフォルダーを読めません: {e}"))?;
    let mut changed: Vec<String> = now
        .iter()
        .filter(|(k, v)| at_copy.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .chain(at_copy.keys().filter(|k| !now.contains_key(*k)).cloned())
        .collect();
    changed.sort();
    changed.dedup();
    changed.truncate(10);
    Ok(changed)
}

/// 書き戻した記録（控えの `record.json`）。元に戻すときに使う
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub source: String,
    /// 書き換えたファイル（元は控えの files\ にある）
    pub modified: Vec<String>,
    /// 足したファイル（元に戻すときは消す）
    pub added: Vec<String>,
    /// 消したファイル（元は控えの files\ にある）
    pub deleted: Vec<String>,
    pub at_ms: i64,
    /// 元に戻した時刻
    pub undone_ms: Option<i64>,
}

fn safe(r: &str) -> bool {
    crate::git::safe_rel_path(r) && !r.split('/').any(|c| c.eq_ignore_ascii_case(".git"))
}

/// 写しの作業（worktree）で変わったファイル（相対パス）を元のフォルダーに書き戻す。先に元を控えに取る。
/// 元が写したときと変わっていたら、何もせずに Err（止めて聞く）
pub fn reflect(
    source: &Path,
    worktree: &Path,
    changed: &[String],
    at_copy: &Manifest,
    backup: &Path,
    now_ms: i64,
    force: bool,
) -> Result<Record, String> {
    // force：元が変わっていたと聞いたうえで、持ち主がもう一度「反映する」を押した（変わった所も上書きする。元は控えに取る）
    let moved = if force {
        Vec::new()
    } else {
        source_changes(source, at_copy)?
    };
    if !moved.is_empty() {
        return Err(format!(
            "写しを作ってから元のフォルダーが変わっているので、書き戻しません（{}）",
            moved.join("、")
        ));
    }
    if backup.join("record.json").exists() {
        return Err("この作業はもう反映しています".into());
    }
    let mut rec = Record {
        source: source.to_string_lossy().into_owned(),
        at_ms: now_ms,
        ..Record::default()
    };
    for r in changed {
        if !safe(r) {
            return Err(format!("書き戻せない名前です: {r}"));
        }
        let (from, to) = (worktree.join(r), source.join(r));
        match (from.is_file(), to.is_file()) {
            (true, true) => rec.modified.push(r.clone()),
            (true, false) => rec.added.push(r.clone()),
            (false, true) => rec.deleted.push(r.clone()),
            (false, false) => {}
        }
    }
    // 控え（書き換える・消すファイルの元）
    let files = backup.join("files");
    for r in rec.modified.iter().chain(rec.deleted.iter()) {
        let to = files.join(r);
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("控えを作れません: {e}"))?;
        }
        std::fs::copy(source.join(r), &to).map_err(|e| format!("控えを作れません（{r}）: {e}"))?;
    }
    std::fs::create_dir_all(backup).map_err(|e| format!("控えを作れません: {e}"))?;
    write_record(backup, &rec)?;
    // 書き戻す
    for r in rec.modified.iter().chain(rec.added.iter()) {
        let to = source.join(r);
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("書き戻せません（{r}）: {e}"))?;
        }
        std::fs::copy(worktree.join(r), &to).map_err(|e| format!("書き戻せません（{r}）: {e}"))?;
    }
    for r in &rec.deleted {
        std::fs::remove_file(source.join(r)).map_err(|e| format!("消せません（{r}）: {e}"))?;
    }
    Ok(rec)
}

fn write_record(backup: &Path, rec: &Record) -> Result<(), String> {
    let text = serde_json::to_string_pretty(rec).map_err(|e| e.to_string())?;
    std::fs::write(backup.join("record.json"), text)
        .map_err(|e| format!("控えの記録を書けません: {e}"))
}

pub fn read_record(backup: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(backup.join("record.json")).ok()?).ok()
}

/// 控えから元に戻す（書き換えた・消したファイルを戻し、足したファイルを消す）。戻したファイルの数
pub fn undo(backup: &Path, now_ms: i64) -> Result<usize, String> {
    let mut rec = read_record(backup).ok_or("控えが見つかりません")?;
    if rec.undone_ms.is_some() {
        return Err("もう元に戻しています".into());
    }
    let source = PathBuf::from(&rec.source);
    let files = backup.join("files");
    for r in rec.modified.iter().chain(rec.deleted.iter()) {
        if !safe(r) {
            continue;
        }
        let to = source.join(r);
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("戻せません（{r}）: {e}"))?;
        }
        std::fs::copy(files.join(r), &to).map_err(|e| format!("戻せません（{r}）: {e}"))?;
    }
    for r in &rec.added {
        if safe(r) {
            let _ = std::fs::remove_file(source.join(r));
        }
    }
    rec.undone_ms = Some(now_ms);
    write_record(backup, &rec)?;
    Ok(rec.modified.len() + rec.deleted.len() + rec.added.len())
}

/// 写しで git を始め、写したものを最初のコミットにする
pub fn init_copy(copy: &Path) -> Result<(), String> {
    let g = |args: &[&str]| crate::git::run(copy, args).map_err(|e| e.to_string());
    g(&["init", "-q", "-b", "main"])?;
    g(&["add", "-A"])?;
    g(&[
        "-c",
        "user.name=Altair",
        "-c",
        "user.email=altair@localhost",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "写したときの中身（Altair）",
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(home: &Path) -> Ctx {
        Ctx {
            home: Some(home.to_path_buf()),
            protected: vec![
                PathBuf::from(r"C:\Windows"),
                PathBuf::from(r"C:\Program Files"),
                home.join(".ksanhub"),
                PathBuf::from(r"D:\AltairWork"),
            ],
        }
    }

    #[test]
    fn 選べないフォルダーを断る() {
        let home = Path::new(r"C:\Users\someone");
        let c = ctx(home);
        for p in [
            r"C:\",
            r"D:\",
            r"C:\Windows\System32",
            r"C:\Program Files\App",
            r"C:\Users\someone",
            r"C:\Users\someone\Documents",
            r"C:\Users",
            r"C:\Users\someone\.ssh",
            r"C:\Users\someone\AppData\Local\Thing",
            r"C:\Users\someone\.ksanhub\Altair",
            r"C:\Users\someone\.ksanhub\Deneb",
            r"C:\Users\someone\Documents\Claude\.mediarelay",
            r"D:\AltairWork\folders\x",
            r"D:\AltairWork",
            "relative\\path",
        ] {
            assert!(refuse_reason(Path::new(p), &c).is_some(), "{p} は断る");
        }
        for p in [
            r"C:\Users\someone\Documents\Claude\Notes",
            r"D:\work\site",
            r"C:\Users\someone\Desktop\draft\images",
        ] {
            assert_eq!(refuse_reason(Path::new(p), &c), None, "{p} は選べる");
        }
    }

    #[test]
    fn 鍵らしいファイルを見つけ_大きさを数える() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello").unwrap();
        std::fs::create_dir_all(d.path().join("node_modules/x")).unwrap();
        std::fs::write(d.path().join("node_modules/x/test.pem"), "fixture").unwrap();
        let s = scan(d.path());
        assert_eq!((s.files, s.bytes, s.git), (2, 12, false));
        assert_eq!(s.key_file, None, "依存の中は鍵を探さない");
        assert!(!s.large());
        std::fs::create_dir_all(d.path().join("conf")).unwrap();
        std::fs::write(d.path().join("conf/release.jks"), "k").unwrap();
        assert_eq!(scan(d.path()).key_file.as_deref(), Some("conf/release.jks"));
        assert!(is_key_file(".env") && is_key_file(".env.local") && !is_key_file(".env.example"));
        assert!(is_key_file("id_ed25519.pub") && !is_key_file("readme.md"));
        let big = Scan {
            files: MAX_FILES + 1,
            ..Scan::default()
        };
        assert!(big.large());
        let heavy = Scan {
            bytes: MAX_BYTES + 1,
            ..Scan::default()
        };
        assert!(heavy.large());
    }

    fn sample(src: &Path) {
        std::fs::create_dir_all(src.join("docs")).unwrap();
        std::fs::write(src.join("index.html"), "<p>old</p>").unwrap();
        std::fs::write(src.join("docs/a.md"), "a").unwrap();
        std::fs::write(src.join("gone.txt"), "x").unwrap();
    }

    #[test]
    fn 写しで作業して元を触らず_反映して_控えから戻せる() {
        let d = tempfile::tempdir().unwrap();
        let (src, copy, backup) = (
            d.path().join("src"),
            d.path().join("copy"),
            d.path().join("backup"),
        );
        sample(&src);
        let at_copy = copy_tree(&src, &copy).unwrap();
        assert_eq!(at_copy.len(), 3);
        // 写しで作業する（元は触らない）
        std::fs::write(copy.join("index.html"), "<p>new</p>").unwrap();
        std::fs::write(copy.join("docs/b.md"), "b").unwrap();
        std::fs::remove_file(copy.join("gone.txt")).unwrap();
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        assert!(source_changes(&src, &at_copy).unwrap().is_empty());
        let changed = vec![
            "index.html".to_string(),
            "docs/b.md".into(),
            "gone.txt".into(),
        ];
        let rec = reflect(&src, &copy, &changed, &at_copy, &backup, 1, false).unwrap();
        assert_eq!(
            (rec.modified.len(), rec.added.len(), rec.deleted.len()),
            (1, 1, 1)
        );
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>new</p>"
        );
        assert!(src.join("docs/b.md").exists() && !src.join("gone.txt").exists());
        // 2 度は反映しない
        assert!(reflect(&src, &copy, &changed, &at_copy, &backup, 2, false).is_err());
        // 元に戻す
        assert_eq!(undo(&backup, 3).unwrap(), 3);
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        assert!(!src.join("docs/b.md").exists());
        assert_eq!(std::fs::read_to_string(src.join("gone.txt")).unwrap(), "x");
        assert!(undo(&backup, 4).is_err(), "2 度は戻さない");
    }

    #[test]
    fn 元が変わっていたら書き戻さない() {
        let d = tempfile::tempdir().unwrap();
        let (src, copy, backup) = (
            d.path().join("src"),
            d.path().join("copy"),
            d.path().join("backup"),
        );
        sample(&src);
        let at_copy = copy_tree(&src, &copy).unwrap();
        std::fs::write(copy.join("index.html"), "<p>new</p>").unwrap();
        // 作業のあいだに、持ち主が元を直した
        std::fs::write(src.join("docs/a.md"), "edited").unwrap();
        let e = reflect(
            &src,
            &copy,
            &["index.html".into()],
            &at_copy,
            &backup,
            1,
            false,
        )
        .unwrap_err();
        assert!(e.contains("docs/a.md"), "{e}");
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        assert!(!backup.exists());
        // 持ち主が確かめてもう一度押したら、元を控えに取ってから上書きする
        reflect(
            &src,
            &copy,
            &["index.html".into()],
            &at_copy,
            &backup,
            2,
            true,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>new</p>"
        );
        undo(&backup, 3).unwrap();
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
    }

    #[test]
    fn 写しでgitを始める() {
        let d = tempfile::tempdir().unwrap();
        let (src, copy) = (d.path().join("src"), d.path().join("copy"));
        sample(&src);
        copy_tree(&src, &copy).unwrap();
        init_copy(&copy).unwrap();
        let files = crate::git::run(&copy, &["ls-files"]).unwrap();
        assert!(files.contains("index.html") && files.contains("docs/a.md"));
        assert!(!src.join(".git").exists(), "元に .git を作らない");
    }
}
