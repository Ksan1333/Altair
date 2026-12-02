//! ふだんの会話から、登録したリポジトリ（と KsanHub の clone）のファイルを読むだけの道具の中身（2026-12-02 ユーザーの声
//! 「全然頼めない」：会話が「ファイルは見えません」「PowerShell で探してください」と返し、持ち主に探させていた）。
//! 読むだけで、書き換えない。根（リポジトリの場所）の外・`.git`・秘密らしいファイル（鍵・署名・.env など）は読まない。
//! 送り先が「制限なし」でないリポジトリは、呼ぶ側（work::assist）が根に入れない（仕事のコードを外のモデルに出さない）。

use std::path::{Component, Path, PathBuf};

/// 1 回に読むファイルの大きさの上限（バイト）。超えた分は切って、切ったと伝える
pub const READ_MAX: usize = 48 * 1024;
/// 一覧・探すで返す数の上限
pub const LIST_MAX: usize = 200;
pub const FIND_MAX: usize = 60;
/// 探すときにたどる深さ
const FIND_DEPTH: usize = 8;

/// たどらないフォルダー（大きいだけで、読む意味がない）
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".gradle",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    "bin",
    "obj",
];

/// 読ませないファイルか（鍵・署名・資格情報らしいもの）。名前だけで決める
pub fn is_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".env"
        || n.starts_with(".env.")
        || n == "signing.properties"
        || n == "local.properties"
        || n.starts_with("credentials")
        || n.starts_with("id_rsa")
        || n.starts_with("id_ed25519")
        || n == ".npmrc"
        || n == ".netrc"
        || [".jks", ".keystore", ".pem", ".key", ".pfx", ".p12"]
            .iter()
            .any(|e| n.ends_with(e))
}

/// 根の中の相対パスを、本物のパスにする。根の外・`.git`・秘密のファイルは断る（理由の文を返す）
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() || rel.starts_with('/') || rel.contains(':') {
        return Err("パスはリポジトリの中の相対パスで書いてください（例：docs/README.md）".into());
    }
    for c in rel_path.components() {
        match c {
            Component::Normal(s) => {
                let s = s.to_string_lossy();
                if s.eq_ignore_ascii_case(".git") {
                    return Err(".git の中は読めません".into());
                }
            }
            Component::CurDir => {}
            _ => return Err("リポジトリの外は読めません".into()),
        }
    }
    if rel_path
        .file_name()
        .is_some_and(|n| is_secret(&n.to_string_lossy()))
    {
        return Err("鍵や資格情報らしいファイルは読めません".into());
    }
    let joined = root.join(rel_path);
    // つなぎ（ジャンクション・シンボリックリンク）で外へ出ていないかを、本物のパスで確かめる
    let real_root = root
        .canonicalize()
        .map_err(|_| "リポジトリの場所が見つかりません".to_string())?;
    let real = joined
        .canonicalize()
        .map_err(|_| format!("{rel} は見つかりません"))?;
    if !real.starts_with(&real_root) {
        return Err("リポジトリの外は読めません".into());
    }
    Ok(real)
}

/// フォルダーの中身（フォルダーは名前の後ろに / を付ける）。秘密のファイルは出さない
pub fn list_dir(dir: &Path) -> Result<(Vec<String>, bool), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("フォルダーを読めません: {e}"))?;
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.eq_ignore_ascii_case(".git") || is_secret(&name) {
                return None;
            }
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            Some(if is_dir { format!("{name}/") } else { name })
        })
        .collect();
    names.sort_by_key(|n| (!n.ends_with('/'), n.to_lowercase()));
    let more = names.len() > LIST_MAX;
    names.truncate(LIST_MAX);
    Ok((names, more))
}

/// 文字のファイルを読む（上限で切る）。中身に NUL があれば文字のファイルではないとして断る。切ったかも返す
pub fn read_text(path: &Path) -> Result<(String, bool), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("ファイルを読めません: {e}"))?;
    let head = &bytes[..bytes.len().min(8 * 1024)];
    if head.contains(&0) {
        return Err("文字のファイルではないので読めません".into());
    }
    let cut = bytes.len() > READ_MAX;
    let mut end = bytes.len().min(READ_MAX);
    // UTF-8 の文字の途中で切らない
    while end > 0 && end < bytes.len() && (bytes[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    Ok((String::from_utf8_lossy(&bytes[..end]).into_owned(), cut))
}

/// 名前に言葉を含むファイル・フォルダーを探す（大文字・小文字は区別しない）。根からの相対パス（/ 区切り）で返す
pub fn find(root: &Path, word: &str) -> Vec<String> {
    let word = word.trim().to_lowercase();
    let mut out = Vec::new();
    if word.is_empty() {
        return out;
    }
    walk(root, root, &word, 0, &mut out);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, word: &str, depth: usize, out: &mut Vec<String>) {
    if depth > FIND_DEPTH || out.len() >= FIND_MAX {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= FIND_MAX {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if is_secret(&name) {
            continue;
        }
        // つなぎはたどらない（根の外へ出ないように）
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let is_dir = ft.is_dir();
        if is_dir && SKIP_DIRS.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            continue;
        }
        let path = e.path();
        if name.to_lowercase().contains(word)
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel = rel.to_string_lossy().replace('\\', "/");
            out.push(if is_dir { format!("{rel}/") } else { rel });
        }
        if is_dir {
            walk(root, &path, word, depth + 1, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("docs")).unwrap();
        std::fs::create_dir_all(r.join("node_modules/catalog")).unwrap();
        std::fs::create_dir_all(r.join(".git")).unwrap();
        std::fs::write(r.join("catalog.json"), "{\"apps\":[]}").unwrap();
        std::fs::write(r.join("docs/catalog-notes.md"), "メモ").unwrap();
        std::fs::write(r.join(".env"), "SECRET=1").unwrap();
        std::fs::write(r.join("release.jks"), [0u8, 1, 2]).unwrap();
        std::fs::write(r.join(".git/config"), "x").unwrap();
        std::fs::write(r.join("bin.dat"), [b'a', 0, b'b']).unwrap();
        d
    }

    #[test]
    fn 根の中の相対パスだけを読み_外と_git_と秘密は断る() {
        let d = tree();
        let r = d.path();
        assert!(resolve(r, "catalog.json").is_ok());
        assert!(resolve(r, "./docs\\catalog-notes.md").is_ok());
        assert!(resolve(r, "").is_ok(), "空は根そのもの");
        assert!(resolve(r, "../x").is_err());
        assert!(resolve(r, "docs/../../x").is_err());
        assert!(resolve(r, "C:/Windows/win.ini").is_err());
        assert!(resolve(r, "/etc/passwd").is_err());
        assert!(resolve(r, ".git/config").is_err());
        assert!(resolve(r, ".env").is_err());
        assert!(resolve(r, "release.jks").is_err());
        assert!(resolve(r, "nothing.txt").is_err());
    }

    #[test]
    fn 一覧はフォルダーを先にして_git_と秘密を出さない() {
        let d = tree();
        let (names, more) = list_dir(d.path()).unwrap();
        assert!(!more);
        assert_eq!(names[0], "docs/");
        assert!(names.contains(&"catalog.json".to_string()));
        assert!(
            !names
                .iter()
                .any(|n| n == ".git/" || n == ".env" || n == "release.jks")
        );
    }

    #[test]
    fn 文字のファイルだけを上限で切って読む() {
        let d = tree();
        let (text, cut) = read_text(&d.path().join("catalog.json")).unwrap();
        assert_eq!(text, "{\"apps\":[]}");
        assert!(!cut);
        assert!(read_text(&d.path().join("bin.dat")).is_err());
        let big = "あ".repeat(READ_MAX); // 3 バイトの文字なので上限を超える
        std::fs::write(d.path().join("big.txt"), &big).unwrap();
        let (text, cut) = read_text(&d.path().join("big.txt")).unwrap();
        assert!(cut);
        assert!(
            text.len() <= READ_MAX && text.chars().all(|c| c == 'あ'),
            "文字の途中で切らない"
        );
    }

    #[test]
    fn 名前で探し_重いフォルダーと秘密はたどらない() {
        let d = tree();
        assert_eq!(
            find(d.path(), "CATALOG"),
            vec![
                "catalog.json".to_string(),
                "docs/catalog-notes.md".to_string()
            ]
        );
        assert!(find(d.path(), "env").is_empty());
        assert!(find(d.path(), " ").is_empty());
    }

    #[test]
    fn 秘密らしい名前() {
        for n in [
            ".env",
            ".env.local",
            "signing.properties",
            "local.properties",
            "credentials.json",
            "a.JKS",
            "server.pem",
            "id_rsa.pub",
        ] {
            assert!(is_secret(n), "{n}");
        }
        for n in ["catalog.json", "README.md", "envelope.ts", "keys.rs"] {
            assert!(!is_secret(n), "{n}");
        }
    }
}
