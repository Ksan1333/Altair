//! 作業の system に添える「その場の状況」（2026-12-07 持ち主の希望「どこにどんなファイルがあって、どんな役割の関数があるかを渡したい」）
//!
//! - リポジトリの地図：フォルダーごとに「ファイル: 主な名前（関数・型）」。行の頭の宣言を拾うだけで、構文解析はしない。
//!   形は AgentRules の `kit/repo-map.mjs`（docs/REPO_MAP.md を作る）と同じ。worktree から毎回作るので、REPO_MAP.md が古くても効く
//! - ARCHITECTURE.md：直下か docs/ にあれば、そのまま添える（設計の意図・入口・触ってはいけない所は人が書く）
//! - 最近のコミット：題名を 5 つ
//!
//! どれも大きさの上限で切る（毎回の頼みに入り、費用が増えるため）。読めないもの・ないものは黙って省く。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// 地図の上限（バイト）。Altair の大きさのリポジトリで、浅いフォルダーに名前が付き、深いフォルダーはファイル名だけになるくらい
pub const MAP_MAX: usize = 12 * 1024;
/// ARCHITECTURE.md の上限（バイト）
pub const ARCH_MAX: usize = 16 * 1024;
/// 1 ファイルから拾う名前の数
const NAMES_MAX: usize = 24;
/// これより大きいファイルは名前を拾わない
const FILE_MAX: u64 = 512 * 1024;
/// git が使えないときに見て回るファイルの数
const WALK_MAX: usize = 5000;
/// 地図そのもの（kit が作る）は地図に載せない
const MAP_FILE: &str = "docs/REPO_MAP.md";

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "dist",
    "build",
    "target",
    "out",
    "vendor",
    ".git",
    ".idea",
    ".vscode",
    ".gradle",
    "bin",
    "obj",
    "coverage",
    "__snapshots__",
];
const SKIP_FILES: &[&str] = &[
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "Cargo.lock",
];
const NOISE: &[&str] = &["tests", "test", "main_test"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rs,
    Ts,
    Kt,
    Java,
    Cs,
    Py,
    Go,
    Ps1,
    Sh,
}

fn lang_of(ext: &str) -> Option<Lang> {
    Some(match ext {
        "rs" => Lang::Rs,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "svelte" | "vue" => Lang::Ts,
        "kt" | "kts" => Lang::Kt,
        "java" => Lang::Java,
        "cs" => Lang::Cs,
        "py" => Lang::Py,
        "go" => Lang::Go,
        "ps1" => Lang::Ps1,
        "sh" => Lang::Sh,
        _ => return None,
    })
}

/// 頭の空白がこれ以下の行だけ見る（関数の中の関数などを拾わない）
fn max_indent(l: Lang) -> usize {
    match l {
        Lang::Rs | Lang::Kt | Lang::Java | Lang::Py => 4,
        Lang::Cs => 8,
        Lang::Ts | Lang::Go | Lang::Ps1 | Lang::Sh => 0,
    }
}

const ID: &str = r"([A-Za-z_$][\w$]*)";

static RULES: LazyLock<Vec<(Lang, Regex)>> = LazyLock::new(|| {
    let r = |l: Lang, p: String| (l, Regex::new(&p).expect("地図の正規表現"));
    vec![
        r(
            Lang::Rs,
            format!(
                r"^(?:pub(?:\([\w:]+\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:const\s+)?fn\s+{ID}"
            ),
        ),
        r(
            Lang::Rs,
            format!(r"^(?:pub(?:\([\w:]+\))?\s+)?(?:struct|enum|trait|type)\s+{ID}"),
        ),
        r(
            Lang::Ts,
            format!(r"^export\s+(?:default\s+)?(?:async\s+)?function\*?\s+{ID}"),
        ),
        r(
            Lang::Ts,
            format!(
                r"^export\s+(?:default\s+)?(?:abstract\s+)?(?:class|interface|type|enum)\s+{ID}"
            ),
        ),
        r(Lang::Ts, format!(r"^export\s+(?:const|let|var)\s+{ID}")),
        r(Lang::Ts, format!(r"^(?:async\s+)?function\*?\s+{ID}")),
        r(Lang::Ts, format!(r"^class\s+{ID}")),
        r(
            Lang::Kt,
            format!(
                r"^(?:(?:public|private|internal|protected|override|suspend|inline|operator|data|sealed|abstract|open|enum|annotation|value)\s+)*(?:fun|class|object|interface|typealias)\s+(?:<[^>]*>\s*)?(?:[\w.]+\.)?{ID}"
            ),
        ),
        r(
            Lang::Java,
            format!(
                r"^(?:(?:public|private|protected|static|final|abstract|sealed)\s+)*(?:class|interface|enum|record)\s+{ID}"
            ),
        ),
        r(
            Lang::Cs,
            format!(
                r"^(?:(?:public|private|protected|internal|static|sealed|abstract|partial|readonly)\s+)*(?:class|interface|enum|record|struct)\s+{ID}"
            ),
        ),
        r(
            Lang::Cs,
            format!(
                r"^(?:(?:public|internal|protected)\s+)(?:(?:static|async|override|virtual|abstract|sealed)\s+)*[\w<>\[\],.?]+\s+{ID}\s*\("
            ),
        ),
        r(Lang::Py, format!(r"^(?:async\s+)?(?:def|class)\s+{ID}")),
        r(Lang::Go, format!(r"^(?:func(?:\s*\([^)]*\))?|type)\s+{ID}")),
        r(Lang::Ps1, r"(?i)^function\s+([\w-]+)".to_string()),
        r(
            Lang::Sh,
            r"^(?:function\s+)?([\w-]+)\s*\(\)\s*\{".to_string(),
        ),
    ]
});

static TEST_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(^|/)(tests?|__tests__|androidTest)/|(^|/)tests?\.rs$|[._-](test|tests|spec)\.[a-z]+$|_tests?\.rs$|Test\.kt$|Tests?\.cs$",
    )
    .expect("テストの正規表現")
});

/// ファイルの中の主な名前（関数・型）を、出てきた順に重ねずに拾う
fn names(ext: &str, text: &str) -> Vec<String> {
    let Some(lang) = lang_of(ext) else {
        return Vec::new();
    };
    let rules: Vec<&Regex> = RULES
        .iter()
        .filter(|(l, _)| *l == lang)
        .map(|(_, r)| r)
        .collect();
    let mut seen = HashSet::new();
    let mut list = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        if raw.len() - line.len() > max_indent(lang) {
            continue;
        }
        let line = line.trim_end();
        if line.is_empty() || line.starts_with("//") || (line.starts_with('#') && lang != Lang::Py)
        {
            continue;
        }
        for re in &rules {
            if let Some(name) = re.captures(line).and_then(|c| c.get(1)).map(|m| m.as_str()) {
                if !NOISE.contains(&name) && seen.insert(name.to_string()) {
                    list.push(name.to_string());
                }
                break;
            }
        }
    }
    list
}

/// Markdown の最初の見出し
fn md_title(text: &str) -> &str {
    text.lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(str::trim)
        .unwrap_or("")
}

fn skipped(rel: &str) -> bool {
    rel == MAP_FILE
        || rel.split('/').any(|p| SKIP_DIRS.contains(&p))
        || rel.rsplit('/').next().is_some_and(|f| {
            SKIP_FILES.contains(&f)
                || f.ends_with(".min.js")
                || f.ends_with(".min.css")
                || f.ends_with(".map")
        })
}

/// 追跡しているファイル（worktree からの相対、`/` 区切り）。git が使えなければ見て回る
fn files_of(dir: &Path) -> Vec<String> {
    if let Ok(out) = crate::git::run(dir, &["ls-files", "-z"]) {
        let mut v: Vec<String> = out
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        v.sort();
        return v;
    }
    let mut v = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && name != ".claude" {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(e.path());
                }
            } else if ft.is_file() {
                if let Ok(rel) = e.path().strip_prefix(dir) {
                    v.push(rel.to_string_lossy().replace('\\', "/"));
                }
                if v.len() >= WALK_MAX {
                    v.sort();
                    return v;
                }
            }
        }
    }
    v.sort();
    v
}

fn depth(d: &str) -> usize {
    if d.is_empty() {
        0
    } else {
        d.split('/').count()
    }
}

/// リポジトリの地図（Markdown）。載せるものがなければ空
pub fn repo_map(dir: &Path, max: usize) -> String {
    let mut by_dir: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut tests = 0usize;
    for rel in files_of(dir) {
        if skipped(&rel) {
            continue;
        }
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let code = lang_of(&ext).is_some();
        if !code && ext != "md" {
            continue;
        }
        if TEST_FILE.is_match(&rel) {
            tests += 1;
            continue;
        }
        let path = dir.join(&rel);
        let text = match std::fs::metadata(&path) {
            Ok(m) if m.len() <= FILE_MAX => std::fs::read_to_string(&path).unwrap_or_default(),
            _ => String::new(),
        };
        let desc = if code {
            let n = names(&ext, &text);
            let mut s = n
                .iter()
                .take(NAMES_MAX)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            if n.len() > NAMES_MAX {
                s.push_str(&format!(" …ほか {}", n.len() - NAMES_MAX));
            }
            s
        } else {
            md_title(&text).to_string()
        };
        let (d, f) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        by_dir
            .entry(d.to_string())
            .or_default()
            .push((f.to_string(), desc));
    }
    if by_dir.is_empty() {
        return String::new();
    }
    let head = "（Altair が worktree から作った索引。名前は行の頭の宣言を拾っただけなので、変える前に実物を読んで確かめてください）\n\n";
    let title = |d: &str| {
        if d.is_empty() {
            "(直下)".to_string()
        } else {
            d.to_string()
        }
    };
    let full: BTreeMap<&str, String> = by_dir
        .iter()
        .map(|(d, fs)| {
            let lines: Vec<String> = fs
                .iter()
                .map(|(f, desc)| {
                    if desc.is_empty() {
                        format!("- `{f}`")
                    } else {
                        format!("- `{f}`: {desc}")
                    }
                })
                .collect();
            (
                d.as_str(),
                format!("## {}\n\n{}\n\n", title(d), lines.join("\n")),
            )
        })
        .collect();
    let brief: BTreeMap<&str, String> = by_dir
        .iter()
        .map(|(d, fs)| {
            let names: Vec<String> = fs.iter().map(|(f, _)| format!("`{f}`")).collect();
            (
                d.as_str(),
                format!("## {}\n\n{}\n\n", title(d), names.join(" ")),
            )
        })
        .collect();
    // まず全部をファイル名だけにし、超えるなら深いフォルダーから省く。余りで浅いフォルダーから名前を付ける
    let mut order: Vec<&str> = by_dir.keys().map(String::as_str).collect();
    order.sort_by(|a, b| depth(a).cmp(&depth(b)).then(a.cmp(b)));
    let mut chosen: BTreeMap<&str, &String> = brief.iter().map(|(d, s)| (*d, s)).collect();
    let size =
        |c: &BTreeMap<&str, &String>| head.len() + 160 + c.values().map(|s| s.len()).sum::<usize>();
    let mut cut = 0usize;
    for d in order.iter().rev() {
        if size(&chosen) <= max {
            break;
        }
        chosen.remove(d);
        cut += by_dir[*d].len();
    }
    let mut total = size(&chosen);
    for d in &order {
        if !chosen.contains_key(d) {
            continue;
        }
        let extra = full[d].len().saturating_sub(brief[d].len());
        if total + extra <= max {
            chosen.insert(d, &full[d]);
            total += extra;
        }
    }
    let short: usize = chosen
        .iter()
        .filter(|(d, s)| **s == &brief[**d] && full[**d] != brief[**d])
        .map(|(d, _)| by_dir[*d].len())
        .sum();
    let mut s = head.to_string();
    for v in chosen.values() {
        s.push_str(v);
    }
    if tests > 0 {
        s.push_str(&format!("テストのファイル {tests} 個は省いた。\n"));
    }
    if short > 0 {
        s.push_str(&format!(
            "大きさの上限のため、{short} ファイルは名前を省いた。\n"
        ));
    }
    if cut > 0 {
        s.push_str(&format!(
            "大きさの上限のため、{cut} ファイルを省いた（glob で探せる）。\n"
        ));
    }
    s
}

/// ARCHITECTURE.md（直下、なければ docs/）
pub fn architecture(dir: &Path) -> Option<String> {
    ["ARCHITECTURE.md", "docs/ARCHITECTURE.md"]
        .iter()
        .find_map(|p| std::fs::read_to_string(dir.join(p)).ok())
        .filter(|t| !t.trim().is_empty())
        .map(|t| cut(&t, ARCH_MAX))
}

/// 最近のコミットの題名（新しい順に 5 つ）
pub fn recent_commits(dir: &Path) -> Option<String> {
    let out = crate::git::run(dir, &["log", "-5", "--format=- %h %s"]).ok()?;
    let out = out.trim();
    (!out.is_empty()).then(|| cut(out, 2048))
}

fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…（大きさの上限で切った）", &text[..end])
}

/// 作業の system の後ろに付ける「その場の状況」。何もなければ空
pub fn context_text(dir: &Path) -> String {
    let mut s = String::new();
    if let Some(log) = recent_commits(dir) {
        s.push_str("\n\n# このリポジトリの最近のコミット\n\n");
        s.push_str(&log);
        s.push('\n');
    }
    if let Some(arch) = architecture(dir) {
        s.push_str("\n\n# このリポジトリの ARCHITECTURE.md（設計の地図）\n\n");
        s.push_str(&arch);
        s.push('\n');
    }
    let map = repo_map(dir, MAP_MAX);
    if !map.is_empty() {
        s.push_str("\n\n# このリポジトリの地図（ファイルと主な関数・型）\n\n");
        s.push_str(&map);
    }
    s
}

/// 今日の日付と曜日（日本時間）。作業の system の頭に入れる
pub fn today_line(now_ms: i64) -> String {
    const JST: i64 = 9 * 3_600_000;
    let wd = ["日", "月", "火", "水", "木", "金", "土"]
        [crate::clock::weekday_utc(now_ms + JST) as usize];
    format!(
        "- 今日は {}（{wd}）です（日本時間）。\n",
        crate::clock::ymd(now_ms, JST)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 言語ごとに主な名前を拾う() {
        let rs = "pub fn alpha() {}\nfn beta() {}\npub(crate) struct Gamma;\n    pub fn method(&self) {}\n        fn inner() {}\nmod tests {}\n#[cfg(test)]\n";
        assert_eq!(names("rs", rs), ["alpha", "beta", "Gamma", "method"]);
        let ts = "export function a() {}\nexport default async function b() {}\nexport const c = 1;\nexport interface D {}\nfunction e() {}\n  function nested() {}\n";
        assert_eq!(names("tsx", ts), ["a", "b", "c", "D", "e"]);
        let kt = "class Repo {\n    suspend fun load() {}\n}\ndata class Item(val x: Int)\nfun String.ext() {}\n";
        assert_eq!(names("kt", kt), ["Repo", "load", "Item", "ext"]);
        let py = "def a():\n    pass\nclass B:\n    def m(self):\n        def inner(): pass\n";
        assert_eq!(names("py", py), ["a", "B", "m"]);
        let cs = "public sealed class Win {\n    public static void Apply(int x) {}\n}\n";
        assert_eq!(names("cs", cs), ["Win", "Apply"]);
        assert!(names("txt", "fn x() {}").is_empty());
    }

    #[test]
    fn 同じ名前は一度だけ() {
        assert_eq!(names("rs", "fn a() {}\nfn a() {}\n"), ["a"]);
    }

    fn sample() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let path = d.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, t).unwrap();
        };
        w("README.md", "# サンプル\n");
        w("src/lib.rs", "pub fn open() {}\npub struct Store;\n");
        w("src/deep/a/b/c.rs", "pub fn deep_one() {}\n");
        w("src/store_tests.rs", "fn t() {}\n");
        w("web/src/App.tsx", "export function App() {}\n");
        w("node_modules/x/index.js", "export function no() {}\n");
        w("docs/REPO_MAP.md", "# 地図\n");
        w("Cargo.lock", "");
        d
    }

    #[test]
    fn 地図はフォルダーごとにファイルと名前を並べ_要らないものを省く() {
        let d = sample();
        let m = repo_map(d.path(), MAP_MAX);
        assert!(m.contains("## (直下)\n\n- `README.md`: サンプル"));
        assert!(m.contains("## src\n\n- `lib.rs`: open, Store"));
        assert!(m.contains("- `App.tsx`: App"));
        assert!(m.contains("テストのファイル 1 個は省いた"));
        assert!(
            !m.contains("node_modules") && !m.contains("REPO_MAP") && !m.contains("Cargo.lock")
        );
        assert!(!m.contains("deep_one\n") || m.contains("c.rs`: deep_one"));
    }

    #[test]
    fn 上限を超えたら深いフォルダーから名前を外し_それでも超えたら省く() {
        let d = sample();
        let all = repo_map(d.path(), MAP_MAX);
        assert!(!all.contains("省いた（") && !all.contains("名前を省いた"));
        // 上限を少しずつ下げ、「名前だけ外す」段階があること・そのとき浅いフォルダーには名前が残ることを確かめる
        let brief_only = (200..all.len() + 400)
            .rev()
            .map(|max| repo_map(d.path(), max))
            .find(|m| m.contains("名前を省いた") && !m.contains("ファイルを省いた"))
            .expect("名前だけを外す大きさがある");
        assert!(
            brief_only.contains("## (直下)\n\n- `README.md`: サンプル"),
            "浅いフォルダーは名前が残る"
        );
        assert!(
            brief_only.contains("`c.rs`") && !brief_only.contains("deep_one"),
            "深いフォルダーから名前を外す"
        );
        let tiny = repo_map(d.path(), 400);
        assert!(tiny.len() <= 400 + 120);
        assert!(tiny.contains("ファイルを省いた"));
        assert!(!tiny.contains("src/deep/a/b"), "深いフォルダーから省く");
    }

    #[test]
    fn 空のフォルダーの地図は空で_状況の文も空() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(repo_map(d.path(), MAP_MAX), "");
        assert_eq!(context_text(d.path()), "");
    }

    #[test]
    fn architecture_md_は直下を先に読み_上限で切る() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("docs")).unwrap();
        std::fs::write(d.path().join("docs/ARCHITECTURE.md"), "# docs の方\n").unwrap();
        assert_eq!(architecture(d.path()).unwrap(), "# docs の方\n");
        std::fs::write(d.path().join("ARCHITECTURE.md"), "あ".repeat(ARCH_MAX)).unwrap();
        let a = architecture(d.path()).unwrap();
        assert!(a.ends_with("…（大きさの上限で切った）"));
        assert!(a.len() < ARCH_MAX + 64);
        assert!(context_text(d.path()).contains("# このリポジトリの ARCHITECTURE.md"));
    }

    #[test]
    fn git_のリポジトリなら追跡しているファイルと最近のコミットを使う() {
        let d = tempfile::tempdir().unwrap();
        let g = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(d.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(args)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            assert!(ok, "git {args:?}");
        };
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        g(&["init", "-q"]);
        std::fs::write(d.path().join(".gitignore"), "ignored.rs\n").unwrap();
        std::fs::write(d.path().join("kept.rs"), "pub fn kept() {}\n").unwrap();
        std::fs::write(d.path().join("ignored.rs"), "pub fn ignored() {}\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "最初のコミット"]);
        let s = context_text(d.path());
        assert!(s.contains("# このリポジトリの最近のコミット") && s.contains("最初のコミット"));
        assert!(s.contains("`kept.rs`: kept"));
        assert!(!s.contains("ignored"), "追跡していないファイルは載せない");
    }

    #[test]
    fn 今日の日付は日本時間() {
        // 2026-12-06T15:30:00Z は日本時間で 12-07（月）
        assert_eq!(
            today_line(1_796_571_000_000),
            "- 今日は 2026-12-07（月）です（日本時間）。\n"
        );
    }
}
