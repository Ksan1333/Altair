//! 画面の確かめ（仕様書 6 章「取り込みの決まり」7 章）。`web/` を変えた作業では、確認のコマンドが通ったあとに
//! `tools/ui-shots.mjs` を変えた画面だけ回し、`report.json` の不具合を確認の失敗と同じように直させる。
//! 画像はモデルに渡さず、文字にした issues だけを渡す。

use crate::db::Task;
use crate::server::AppState;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

/// モデルに渡す issues の上限
pub const MAX_ISSUES: usize = 60;

/// 変えたファイルから決めた、撮る画面
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screens {
    /// web の変更ではない
    Skip,
    /// この画面だけ
    Only(Vec<&'static str>),
    /// どれに効くか分からないので全部
    All,
}

/// 撮った画像（DB に入れる前のもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotImage {
    pub name: String,
    pub screen: String,
    pub surface: String,
    pub png: Vec<u8>,
}

/// 画面の確かめの結果。`error` が None で issues が空なら通った
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Run {
    pub screens: Vec<String>,
    pub issues: Vec<String>,
    pub shots: Vec<ShotImage>,
    pub tail: String,
    pub secs: u64,
    pub error: Option<String>,
}

impl Run {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.issues.is_empty()
    }

    fn skipped() -> Self {
        Self::default()
    }

    fn failed(message: String, tail: String, secs: u64) -> Self {
        Self {
            tail,
            secs,
            error: Some(message),
            ..Self::default()
        }
    }
}

/// `web/` の中を変えたか
pub fn touches_web(paths: &[String]) -> bool {
    paths.iter().any(|p| {
        let p = p.replace('\\', "/");
        p == "web" || p.starts_with("web/")
    })
}

/// 変えたファイルから、撮る画面を決める。迷ったら全部撮る（見落とすより多いほうがよい）
pub fn screens_for(paths: &[String]) -> Screens {
    let files: Vec<String> = paths
        .iter()
        .map(|p| p.replace('\\', "/"))
        .filter(|p| p.starts_with("web/"))
        .collect();
    if files.is_empty() {
        return Screens::Skip;
    }
    let mut screens = BTreeSet::new();
    for path in &files {
        let rest = path.strip_prefix("web/").unwrap_or(path);
        let file = rest.rsplit('/').next().unwrap_or(rest);
        match file {
            "WorkDetail.tsx" => {
                screens.insert("work-detail");
            }
            "Work.tsx" => {
                screens.insert("work");
                screens.insert("work-detail");
            }
            "Chat.tsx" => {
                screens.insert("chat");
            }
            "Home.tsx" => {
                screens.insert("home");
            }
            "Memory.tsx" => {
                screens.insert("memory");
            }
            "Spend.tsx" => {
                screens.insert("spend");
            }
            "Tech.tsx" => {
                screens.insert("tech");
            }
            "Notices.tsx" => {
                screens.insert("notices");
            }
            "More.tsx" => {
                screens.insert("more");
            }
            "Pair.tsx" => {
                screens.insert("pair");
            }
            "Approvals.tsx" => {
                screens.insert("approvals");
            }
            "Settings.tsx" => {
                for s in [
                    "settings/look",
                    "settings/devices",
                    "settings/voice",
                    "settings/agent",
                    "settings/models",
                ] {
                    screens.insert(s);
                }
            }
            "VoiceSettings.tsx" => {
                screens.insert("settings/voice");
            }
            "UpdateSettings.tsx" => {
                screens.insert("settings/agent");
            }
            "PlanCard.tsx" | "WorkShots.tsx" | "shots.ts" => {
                // 取り込みの承認待ちは、作業の詳しい画面と承認の画面の両方に出る
                screens.insert("work-detail");
                screens.insert("approvals");
            }
            // 画面そのものではないファイルは、どこに効くか決められないので全部にする
            _ => return Screens::All,
        }
    }
    if screens.is_empty() {
        Screens::All
    } else {
        Screens::Only(screens.into_iter().collect())
    }
}

/// `report.json` の不具合を、モデルに渡す短い文にする
pub fn issues_from_report(report: &Value) -> Vec<String> {
    let Some(obj) = report.as_object() else {
        return Vec::new();
    };
    let mut issues = Vec::new();
    for (name, r) in obj {
        if r["drawn"] == false && r["content"] != true {
            issues.push(format!("{name}: 画面が描けていません"));
        }
        if let Some(bad) = r["bad"].as_array() {
            for b in bad {
                let text = clip(b["text"].as_str().unwrap_or(""), 40);
                if let Some(size) = b["small"].as_f64() {
                    issues.push(format!(
                        "{name}: 文字「{text}」が {}px で小さい（13px 以上にする）",
                        round(size)
                    ));
                } else if let Some(ratio) = b["ratio"].as_f64() {
                    issues.push(format!(
                        "{name}: 文字「{text}」のコントラストが {}:1（{}:1 以上にする）",
                        round(ratio),
                        round(b["need"].as_f64().unwrap_or(4.5))
                    ));
                }
            }
        }
        if let Some(targets) = r["targets"].as_array() {
            for t in targets {
                let text = clip(t["text"].as_str().unwrap_or(""), 40);
                let h = t["h"].as_f64().unwrap_or(0.0);
                issues.push(format!(
                    "{name}: 押せる所「{text}」の高さが {}px（48px 以上にする）",
                    round(h)
                ));
            }
        }
        if r["overflow"] == true {
            issues.push(format!("{name}: 横にはみ出しています（画面の幅に収める）"));
        }
    }
    if issues.len() > MAX_ISSUES {
        let rest = issues.len() - MAX_ISSUES;
        issues.truncate(MAX_ISSUES);
        issues.push(format!("…ほか {rest} 件"));
    }
    issues
}

fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if t.chars().count() < s.chars().count() {
        format!("{t}…")
    } else {
        t
    }
}

fn round(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// 画面を撮って、`report.json` を読む。`web/` を変えていなければ何もしない
pub async fn run(app: &AppState, task: &Task, dir: &Path) -> Run {
    let started = Instant::now();
    let mut r = run_inner(app, task, dir).await;
    r.secs = started.elapsed().as_secs();
    r
}

async fn run_inner(app: &AppState, task: &Task, dir: &Path) -> Run {
    let Some(repo) = task
        .repo_id
        .as_deref()
        .and_then(|id| app.store.repo(id).ok().flatten())
    else {
        return Run::skipped();
    };
    let Some(base) = task.base_commit.as_deref() else {
        return Run::skipped();
    };
    let wt = match super::worktree_of(app, &repo, dir) {
        Ok(wt) => wt,
        Err(e) => return Run::failed(e, String::new(), 0),
    };
    let files = match crate::git::changed_files(&wt, base) {
        Ok(f) => f,
        Err(e) => return Run::failed(e.to_string(), String::new(), 0),
    };
    let paths: Vec<String> = files.into_iter().map(|c| c.path).collect();
    if !touches_web(&paths) {
        return Run::skipped();
    }
    if !dir.join("tools").join("ui-shots.mjs").is_file() {
        return Run::skipped();
    }
    let screens = screens_for(&paths);
    let keys = match &screens {
        Screens::Skip => return Run::skipped(),
        Screens::All => Vec::new(),
        Screens::Only(keys) => keys.iter().map(|s| s.to_string()).collect(),
    };
    let Some(oc) = app.opencode() else {
        return Run::failed("OpenCode を使えません".into(), String::new(), 0);
    };
    let out = out_dir(dir, oc.uses_work_user(), &crate::new_id());
    if let Err(e) = std::fs::create_dir_all(&out) {
        return Run::failed(
            format!("画面の置き場所を作れません: {e}"),
            String::new(),
            0,
        );
    }
    let shots_arg = sh(&out.to_string_lossy().replace('\\', "/"));
    // Altair 自身の道具は、先に見本のサーバー（dev_server）を作る。ほかのリポジトリの道具は、その道具に任せる
    let build = if dir
        .join("crates")
        .join("altair-core")
        .join("Cargo.toml")
        .is_file()
    {
        "cargo build -p altair-core --example dev_server && "
    } else {
        ""
    };
    let command = if keys.is_empty() {
        format!("{build}node tools/ui-shots.mjs {shots_arg}")
    } else {
        format!(
            "{build}SHOTS_SCREENS={} node tools/ui-shots.mjs {shots_arg}",
            sh(&keys.join(","))
        )
    };
    let check = oc.run_check(dir, &command).await;
    let result = match check {
        Ok(check) if !check.passed => Run::failed(
            "画面の撮影が終わりませんでした".into(),
            check.tail,
            check.secs,
        ),
        Ok(check) => read_report(&out, &keys, check.tail, check.secs),
        Err(e) => Run::failed(e, String::new(), 0),
    };
    crate::opencode::remove_tree_best_effort(&out);
    result
}

/// 撮った画像と report.json を置く場所。作業用ユーザーで動かすときは、そのユーザーが書ける worktree の中に作る
/// （持ち主の Temp は作業用ユーザーから書けず、後始末で EPERM になっていた。2026-12-05）
fn out_dir(dir: &Path, work_user: bool, id: &str) -> std::path::PathBuf {
    let name = format!("altair-shots-{id}");
    if work_user {
        dir.join("tools").join("out").join(".tmp").join(name)
    } else {
        std::env::temp_dir().join(name)
    }
}

fn read_report(
    out: &Path,
    keys: &[String],
    tail: String,
    secs: u64,
) -> Run {
    let text = match std::fs::read_to_string(out.join("report.json")) {
        Ok(t) => t,
        Err(e) => return Run::failed(format!("report.json を読めません: {e}"), tail, secs),
    };
    let report: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return Run::failed(
                format!("report.json の形が正しくありません: {e}"),
                tail,
                secs,
            )
        }
    };
    let issues = issues_from_report(&report);
    let names: Vec<String> = report
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    if names.is_empty() {
        return Run::failed(
            "画面が 1 つも撮れませんでした".into(),
            tail,
            secs,
        );
    }
    let screens = if keys.is_empty() {
        names
            .iter()
            .filter_map(|n| {
                report[n]["screen"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| Some(n.clone()))
            })
            .collect::<Vec<_>>()
    } else {
        keys.to_vec()
    };
    let mut screens = screens;
    screens.sort();
    screens.dedup();
    if !issues.is_empty() {
        return Run {
            screens,
            issues,
            tail,
            secs,
            ..Run::default()
        };
    }
    let mut shots = Vec::with_capacity(names.len());
    for name in names {
        let png = match std::fs::read(out.join(format!("{name}.png"))) {
            Ok(p) => p,
            Err(e) => {
                return Run::failed(
                    format!("{name}.png を読めません: {e}"),
                    tail.clone(),
                    secs,
                )
            }
        };
        let r = &report[&name];
        let screen = r["screen"].as_str().unwrap_or(&name).to_string();
        let surface = r["surface"].as_str().unwrap_or_else(|| {
            if name.starts_with("vega-") {
                "vega"
            } else {
                "pc"
            }
        });
        shots.push(ShotImage {
            name,
            screen,
            surface: surface.to_string(),
            png,
        });
    }
    Run {
        screens,
        shots,
        tail,
        secs,
        ..Run::default()
    }
}

fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn webの変更だけを拾う() {
        assert!(touches_web(&["web/src/screens/Work.tsx".into()]));
        assert!(!touches_web(&["src/main.rs".into()]));
        assert!(!touches_web(&["website/index.html".into()]));
    }

    #[test]
    fn 変えた画面だけを撮る() {
        assert_eq!(
            screens_for(&["web/src/screens/WorkDetail.tsx".into()]),
            Screens::Only(vec!["work-detail"])
        );
        assert_eq!(
            screens_for(&["web/src/screens/Work.tsx".into()]),
            Screens::Only(vec!["work", "work-detail"])
        );
        assert_eq!(
            screens_for(&["web/src/components/PlanCard.tsx".into()]),
            Screens::Only(vec!["approvals", "work-detail"])
        );
        assert_eq!(
            screens_for(&["web/src/components/WorkShots.tsx".into()]),
            Screens::Only(vec!["approvals", "work-detail"])
        );
        assert_eq!(
            screens_for(&["web/src/styles/app.css".into()]),
            Screens::All
        );
        assert_eq!(screens_for(&["src/main.rs".into()]), Screens::Skip);
    }

    #[test]
    fn reportの不具合を文にする() {
        let report = json!({
            "pc-work-detail": {
                "drawn": true,
                "bad": [
                    { "text": "説明", "ratio": 3.1, "need": 4.5 },
                    { "text": "小さい字", "small": 11 }
                ],
                "targets": [{ "text": "保存", "h": 40 }],
                "overflow": true
            },
            "pc-artifact-view-react": { "drawn": false, "content": true, "bad": [], "targets": [] }
        });
        let issues = issues_from_report(&report);
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues.iter().any(|s| s.contains("コントラスト")));
        assert!(issues.iter().any(|s| s.contains("小さい")));
        assert!(issues.iter().any(|s| s.contains("押せる所")));
        assert!(issues.iter().any(|s| s.contains("はみ出し")));
        assert!(!issues.iter().any(|s| s.contains("描けていません")));
    }

    #[test]
    fn issuesが多すぎたら切る() {
        let bad: Vec<Value> = (0..(MAX_ISSUES + 2))
            .map(|_| json!({ "text": "x", "ratio": 1.0, "need": 4.5 }))
            .collect();
        let issues = issues_from_report(&json!({ "pc-work": { "bad": bad } }));
        assert_eq!(issues.len(), MAX_ISSUES + 1);
        assert!(issues.last().unwrap().contains("ほか 2 件"));
    }

    #[test]
    fn 作業用ユーザーの画面は_worktree_の中に置く() {
        let dir = Path::new(r"C:\work\wt\repo-123");
        let out = out_dir(dir, true, "id");
        assert_eq!(
            out,
            dir.join("tools")
                .join("out")
                .join(".tmp")
                .join("altair-shots-id")
        );
        let out = out_dir(dir, false, "id");
        assert!(out.starts_with(std::env::temp_dir()));
        assert_eq!(out.file_name().unwrap(), "altair-shots-id");
    }
}
