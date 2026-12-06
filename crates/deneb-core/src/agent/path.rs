//! 作業フォルダの外に出ないためのパスの検査。
//!
//! 1. 文字の上で `.` と `..` を解き、作業フォルダより上へ出るものを拒否する。
//! 2. 実在する一番深い親を正規化し（シンボリックリンク・ジャンクションを解く）、作業フォルダの中にあることを確かめる。

use std::path::{Component, Path, PathBuf};

use crate::{Error, Result};

/// 作業フォルダ。`root` は正規化済み（`\\?\C:\…` の形）
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub fn open(dir: &str) -> Result<Self> {
        let p = Path::new(dir);
        if !p.is_dir() {
            return Err(Error::Invalid(format!("作業フォルダが見つかりません: {dir}")));
        }
        let root = p.canonicalize().map_err(|e| Error::Invalid(format!("作業フォルダを開けません（{dir}）: {e}")))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 画面やモデルに見せる形（`\\?\` を外す）
    pub fn display(&self, p: &Path) -> String {
        strip_verbatim(p)
    }

    /// 作業フォルダからの相対パス（区切りは `/`）。根なら "."
    pub fn relative(&self, p: &Path) -> String {
        match p.strip_prefix(&self.root) {
            Ok(r) if r.as_os_str().is_empty() => ".".into(),
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => strip_verbatim(p),
        }
    }

    /// モデルが渡したパスを、作業フォルダの中の絶対パスにする。外を指すならエラー
    pub fn resolve(&self, input: &str) -> Result<PathBuf> {
        let input = input.trim();
        let input = if input.is_empty() { "." } else { input };
        let given = Path::new(input);
        let joined = if given.is_absolute() {
            // 絶対パスは、作業フォルダの中を指しているときだけ受け付ける（正規化した形とそろえて比べる）
            canonicalize_existing(given).unwrap_or_else(|_| given.to_path_buf())
        } else if given.has_root() {
            // Windows のような、ドライブのない絶対パス
            return Err(outside(input));
        } else {
            self.root.join(given)
        };
        let normal = lexical_normalize(&joined).ok_or_else(|| outside(input))?;
        if !normal.starts_with(&self.root) {
            return Err(outside(input));
        }
        // リンクで外へ出ていないか（まだないファイルは、実在する一番深い親で確かめる）
        let real = canonicalize_existing(&normal)?;
        if !real.starts_with(&self.root) {
            return Err(Error::Invalid(format!("作業フォルダの外へのリンクは使えません: {input}")));
        }
        Ok(normal)
    }
}

fn outside(input: &str) -> Error {
    Error::Invalid(format!("作業フォルダの外は使えません: {input}（作業フォルダからの相対パスで指定してください）"))
}

/// `.` と `..` を文字の上で解く。根より上へ出るなら None
fn lexical_normalize(p: &Path) -> Option<PathBuf> {
    let mut parts: Vec<Component> = Vec::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            // 根（C:\ や \\?\C:\）より上へは出られない
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                _ => return None,
            },
            other => parts.push(other),
        }
    }
    Some(parts.iter().collect())
}

/// 実在する一番深い親を正規化し、残りをつなげる
fn canonicalize_existing(p: &Path) -> Result<PathBuf> {
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = cur.canonicalize() {
            let mut out = c;
            for r in rest.iter().rev() {
                out.push(r);
            }
            return Ok(out);
        }
        match (cur.file_name().map(|f| f.to_os_string()), cur.parent().map(Path::to_path_buf)) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                cur = parent;
            }
            _ => return Err(Error::Invalid(format!("パスを確かめられません: {}", p.display()))),
        }
    }
}

fn strip_verbatim(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(name: &str) -> (PathBuf, Workspace) {
        let dir = std::env::temp_dir().join(format!("deneb-ws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src").join("a.txt"), "a").unwrap();
        let ws = Workspace::open(dir.to_str().unwrap()).unwrap();
        (dir, ws)
    }

    #[test]
    fn 中のパスは通す() {
        let (_d, ws) = temp_ws("inside");
        assert!(ws.resolve("src/a.txt").unwrap().ends_with("a.txt"));
        assert_eq!(ws.resolve(".").unwrap(), ws.root());
        assert_eq!(ws.resolve("").unwrap(), ws.root());
        assert!(ws.resolve("src/../src/./a.txt").unwrap().ends_with("a.txt"));
        assert!(ws.resolve("new/dir/b.txt").unwrap().ends_with("b.txt"), "まだないファイルも作れる");
        assert_eq!(ws.relative(&ws.resolve("src\\a.txt").unwrap()), "src/a.txt");
    }

    #[test]
    fn 外へ出るパスは拒否する() {
        let (dir, ws) = temp_ws("outside");
        for p in ["..", "../x.txt", "src/../../x", "C:\\Windows\\win.ini", "\\Windows"] {
            assert!(ws.resolve(p).is_err(), "{p}");
        }
        // 絶対パスでも中なら通す
        let abs = dir.join("src").join("a.txt");
        assert!(ws.resolve(abs.to_str().unwrap()).is_ok());
        // 名前の前方が同じ別フォルダ（deneb-ws-outside-123x）は外
        let sibling = format!("{}x\\f.txt", dir.display());
        assert!(ws.resolve(&sibling).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn ジャンクションで外へ出るものは拒否する() {
        let (dir, ws) = temp_ws("junction");
        let target = std::env::temp_dir().join(format!("deneb-ws-target-{}", std::process::id()));
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("secret.txt"), "s").unwrap();
        let link = dir.join("link");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", link.to_str().unwrap(), target.to_str().unwrap()])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            eprintln!("mklink /J が使えないので飛ばす");
            return;
        }
        assert!(ws.resolve("link/secret.txt").is_err());
        assert!(ws.resolve("link/new.txt").is_err(), "リンクの先に新しく作るのも拒否");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&target);
    }
}
