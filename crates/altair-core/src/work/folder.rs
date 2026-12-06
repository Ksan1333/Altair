//! フォルダーを選んで頼んだ作業（2026-12-06。中身の決まりは crate::folder）。
//! 仮の登録・写しの作り・確認が通ったあとの「反映する」（push の代わり）・「元に戻す」・登録を残すか。

use super::{Repo, WorkError};
use crate::folder::{self, CopyInfo, Ctx, Scan};
use crate::server::{AppState, Shared};
use crate::settings::TempRepo;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};

pub const GIT: &str = "git";
pub const COPY: &str = "copy";

fn fail(e: impl std::fmt::Display) -> WorkError {
    WorkError::Failed(e.to_string())
}

/// 選べないかの決まりに、この PC の場所（データの場所・作業の場所）を入れる
pub fn ctx(app: &AppState) -> Ctx {
    let extra: Vec<PathBuf> = [app.data_dir(), app.work_root()]
        .into_iter()
        .flatten()
        .chain(app.home().map(|h| crate::home::work_root(&h)))
        .collect();
    Ctx::from_env(app.home(), &extra)
}

/// 入れたパスを整える（エクスプローラーの「パスのコピー」の引用符を外す）
pub fn clean_path(s: &str) -> PathBuf {
    PathBuf::from(s.trim().trim_matches('"').trim())
}

/// 選んだフォルダーを確かめた結果（頼む前に画面に出す）
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub path: String,
    pub name: String,
    pub scan: Scan,
    /// 写す前に聞く大きさか（git でないときだけ）
    pub large: bool,
    /// もう登録してあるリポジトリ（その ID）
    pub registered: Option<String>,
}

/// 選べるかを確かめ、中を数える。選べなければ Refused
pub fn check(app: &AppState, path: &Path) -> Result<Checked, WorkError> {
    if let Some(why) = folder::refuse_reason(path, &ctx(app)) {
        return Err(WorkError::Refused(why));
    }
    if !path.is_dir() {
        return Err(WorkError::Refused("そのフォルダーが見つかりません".into()));
    }
    let scan = folder::scan(path);
    if let Some(k) = &scan.key_file {
        return Err(WorkError::Refused(format!(
            "鍵や資格情報らしいファイル（{k}）があるので、このフォルダーは選べません"
        )));
    }
    let registered = app
        .store
        .repo_by_path(&path.to_string_lossy())
        .map_err(fail)?
        .map(|r| r.id);
    Ok(Checked {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        large: !scan.git && scan.large(),
        scan,
        registered,
    })
}

/// 送り先は「制限なし」と「ローカルだけ」から選ぶ（既定はローカルだけ）
pub fn destination(d: &str) -> Result<&'static str, WorkError> {
    match d.trim() {
        "" | "local" => Ok("local"),
        "open" => Ok("open"),
        _ => Err(WorkError::Refused(
            "送り先は「制限なし」か「ローカルだけ」から選んでください".into(),
        )),
    }
}

/// 頼む前の用意：git なら仮に登録し、git でなければ写しを作って登録する。作業に使うリポジトリを返す
pub fn prepare(
    app: &AppState,
    path: &Path,
    dest: &str,
    confirm_large: bool,
) -> Result<Repo, WorkError> {
    let c = check(app, path)?;
    let dest = destination(dest)?;
    if let Some(id) = &c.registered {
        // もう登録してあるリポジトリは、そのまま使う（送り先はそのリポジトリの決まり）
        return app
            .store
            .repo(id)
            .map_err(fail)?
            .ok_or_else(|| WorkError::NotFound("登録が見つかりません".into()));
    }
    if c.scan.git {
        let branch = crate::git::default_branch(path).unwrap_or_else(|_| "main".into());
        let repo = app
            .store
            .add_repo(&Repo {
                id: String::new(),
                name: c.name.clone(),
                path: c.path.clone(),
                default_branch: branch,
                check_command: String::new(),
                allow_commands: Vec::new(),
                push_mode: "review".into(),
                destination: dest.into(),
                show_diff: true,
                needs_release: false,
                server_paths: Vec::new(),
                created_ms: 0,
                updated_ms: 0,
            })
            .map_err(fail)?;
        remember(app, &repo.id, GIT, &c.path, "")?;
        tracing::info!("フォルダー {} を仮に登録しました（git）", c.path);
        return Ok(repo);
    }
    if c.large && !confirm_large {
        return Err(WorkError::Refused(format!(
            "大きいフォルダーです（{} ファイル・{}）。写してよければ、確かめてから頼み直してください",
            c.scan.files,
            size_text(c.scan.bytes)
        )));
    }
    let root = app
        .work_root()
        .ok_or_else(|| WorkError::Refused("作業の場所が決まっていません".into()))?;
    let id = crate::new_id();
    let dir = root.join("folders").join(&id[..8.min(id.len())]);
    let copy = dir.join("copy");
    let files = folder::copy_tree(path, &copy).map_err(|e| fail(format!("写せません: {e}")))?;
    folder::init_copy(&copy).map_err(fail)?;
    let info = CopyInfo {
        source: c.path.clone(),
        files,
        created_ms: crate::now_ms(),
    };
    std::fs::write(
        dir.join("folder.json"),
        serde_json::to_vec_pretty(&info).map_err(fail)?,
    )
    .map_err(|e| fail(format!("写しの記録を書けません: {e}")))?;
    let repo = app
        .store
        .add_repo(&Repo {
            id: String::new(),
            name: format!("{}（フォルダーの写し）", c.name),
            path: copy.to_string_lossy().into_owned(),
            default_branch: "main".into(),
            check_command: String::new(),
            allow_commands: Vec::new(),
            push_mode: "review".into(),
            destination: dest.into(),
            show_diff: true,
            needs_release: false,
            server_paths: Vec::new(),
            created_ms: 0,
            updated_ms: 0,
        })
        .map_err(fail)?;
    remember(app, &repo.id, COPY, &c.path, &dir.to_string_lossy())?;
    tracing::info!(
        "フォルダー {} を写して作業します（{}）",
        c.path,
        copy.display()
    );
    Ok(repo)
}

fn remember(
    app: &AppState,
    repo_id: &str,
    kind: &str,
    source: &str,
    copy_dir: &str,
) -> Result<(), WorkError> {
    app.update_settings(|s| {
        s.temp_repos.insert(
            repo_id.into(),
            TempRepo {
                kind: kind.into(),
                source: source.into(),
                copy_dir: copy_dir.into(),
            },
        );
    })
    .map(|_| ())
    .map_err(fail)
}

pub fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.0} MB", (bytes as f64 / (1u64 << 20) as f64).max(1.0))
    }
}

/// 仮の登録か（フォルダーを選んで頼んだもの）
pub fn temp(app: &AppState, repo_id: &str) -> Option<TempRepo> {
    app.settings().temp_repos.get(repo_id).cloned()
}

/// 写しで作業しているか
pub fn is_copy(app: &AppState, repo_id: Option<&str>) -> bool {
    repo_id
        .and_then(|r| temp(app, r))
        .is_some_and(|t| t.kind == COPY)
}

/// 確認が通った（取り込みの代わり）：差分を見せて「反映する」を待つ
pub fn ready(app: &AppState, id: &str) {
    let files = changed(app, id).unwrap_or_default();
    if app
        .store
        .set_task_status(
            id,
            "review",
            &["checking"],
            Some("確認が通りました。差分を見て「反映する」を押すと、元のフォルダーに書き戻します（書き戻す前に元を控えに取ります）"),
        )
        .unwrap_or(false)
    {
        let _ = app
            .store
            .add_task_event(id, "folder.ready", &json!({ "files": files }));
        tracing::info!("作業 {id} は写しでの作業が終わりました（反映を待ちます）");
    }
}

fn changed(app: &AppState, id: &str) -> Result<Vec<String>, String> {
    let t = app
        .store
        .task(id)
        .map_err(|e| e.to_string())?
        .ok_or("作業がありません")?;
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .ok_or("リポジトリが見つかりません")?;
    let (Some(dir), Some(base)) = (&t.worktree, &t.base_commit) else {
        return Err("worktree がありません".into());
    };
    let wt = super::worktree_of(app, &repo, Path::new(dir))?;
    Ok(crate::git::changed_files(&wt, base)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|c| c.path)
        .collect())
}

fn backup_dir(app: &AppState, id: &str) -> Result<PathBuf, String> {
    Ok(app
        .data_dir()
        .ok_or("データの場所が分かりません")?
        .join("backups")
        .join(id))
}

/// 「反映する」：元が写したときから変わっていなければ、変えたファイルを控えに取ってから元に書き戻す。
/// 変わっていたら書き戻さずに止めて聞く（もう一度押すと、変わった所も上書きする）
pub fn reflect(app: &Shared, id: &str) -> Result<(), WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    let tr = t
        .repo_id
        .as_deref()
        .and_then(|r| temp(app, r))
        .filter(|x| x.kind == COPY)
        .ok_or_else(|| WorkError::Refused("フォルダーの写しの作業ではありません".into()))?;
    let why = super::limits::last_why(app, id);
    let force = t.status == "stuck" && why.as_deref() == Some("folder_changed");
    if t.status != "review" && !force {
        return Err(WorkError::Refused(
            "反映できるのは、確認が通って反映を待っている作業だけです".into(),
        ));
    }
    let info: CopyInfo = serde_json::from_slice(
        &std::fs::read(Path::new(&tr.copy_dir).join("folder.json"))
            .map_err(|e| fail(format!("写しの記録を読めません: {e}")))?,
    )
    .map_err(fail)?;
    let files = changed(app, id).map_err(WorkError::Failed)?;
    let backup = backup_dir(app, id).map_err(WorkError::Failed)?;
    let dir = t.worktree.clone().unwrap_or_default();
    match folder::reflect(
        Path::new(&tr.source),
        Path::new(&dir),
        &files,
        &info.files,
        &backup,
        crate::now_ms(),
        force,
    ) {
        Ok(rec) => {
            let n = rec.modified.len() + rec.added.len() + rec.deleted.len();
            let _ = app.store.set_task_status(
                id,
                "done",
                &["review", "stuck"],
                Some(&format!(
                    "元のフォルダーに反映しました（{n} 件。書き換え {}・追加 {}・削除 {}）。「元に戻す」で戻せます",
                    rec.modified.len(),
                    rec.added.len(),
                    rec.deleted.len()
                )),
            );
            let _ = app.store.add_task_event(
                id,
                "folder.reflected",
                &json!({ "modified": rec.modified, "added": rec.added, "deleted": rec.deleted, "backup": backup.to_string_lossy() }),
            );
            tracing::info!("作業 {id} を元のフォルダーに反映しました（{n} 件）");
            Ok(())
        }
        Err(e) if e.contains("元のフォルダーが変わっている") => {
            let _ = app
                .store
                .add_task_event(id, "folder.changed", &json!({ "message": e }));
            super::limits::to_stuck(app, id, super::limits::Why::FolderChanged, &["review"]);
            Err(WorkError::Refused(e))
        }
        Err(e) => Err(WorkError::Failed(e)),
    }
}

/// 「元に戻す」：控えから元のフォルダーを戻す
pub fn undo(app: &AppState, id: &str) -> Result<usize, WorkError> {
    let backup = backup_dir(app, id).map_err(WorkError::Failed)?;
    let n = folder::undo(&backup, crate::now_ms()).map_err(WorkError::Refused)?;
    let _ = app
        .store
        .add_task_event(id, "folder.undone", &json!({ "files": n }));
    tracing::info!("作業 {id} の反映を元に戻しました（{n} 件）");
    Ok(n)
}

/// 反映したときの記録（画面に出す。元に戻せるか）
pub fn record(app: &AppState, id: &str) -> Option<folder::Record> {
    folder::read_record(&backup_dir(app, id).ok()?)
}

/// 仮の登録を残すか消すか（作業が終わったあと）。消すのは、動いている作業がないときだけ
pub fn settle(app: &AppState, repo_id: &str, keep: bool) -> Result<(), WorkError> {
    if temp(app, repo_id).is_none() {
        return Err(WorkError::NotFound("仮の登録ではありません".into()));
    }
    if !keep {
        let busy = app.store.tasks(None, None).map_err(fail)?.iter().any(|t| {
            t.repo_id.as_deref() == Some(repo_id)
                && super::limits::ACTIVE.contains(&t.status.as_str())
        });
        if busy {
            return Err(WorkError::Refused(
                "このフォルダーで動いている作業があるので、まだ消せません".into(),
            ));
        }
        app.store.remove_repo(repo_id).map_err(fail)?;
    }
    app.update_settings(|s| {
        s.temp_repos.remove(repo_id);
    })
    .map_err(fail)?;
    tracing::info!(
        "フォルダーの仮の登録を{}",
        if keep {
            "残しました"
        } else {
            "消しました"
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Store, Task};
    use crate::settings::Settings;

    /// 一時フォルダーは AppData の下（選べない場所）なので、リポジトリの target の下に作る
    fn scratch() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("target")
            .join("test-folders");
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    fn app(dir: &Path) -> Shared {
        let st = AppState::new(
            Store::open_in_memory().unwrap(),
            Settings::default(),
            Some(dir.join("data").join("settings.json")),
            None,
        );
        st.set_work_root(dir.join("work"));
        st
    }

    fn sample(src: &Path) {
        std::fs::create_dir_all(src.join("docs")).unwrap();
        std::fs::write(src.join("index.html"), "<p>old</p>").unwrap();
        std::fs::write(src.join("docs/a.md"), "a").unwrap();
    }

    /// 写しから worktree を作り、作業を「反映を待つ」にしておく
    fn task_on(st: &Shared, repo: &Repo, dir: &Path) -> (Task, PathBuf) {
        let wt = dir.join("work").join(format!("wt-{}", crate::new_id()));
        let branch = format!("altair/{}", &crate::new_id()[..8]);
        let base = crate::git::add_worktree(Path::new(&repo.path), "main", &wt, &branch).unwrap();
        let t = st
            .store
            .insert_task(&Task {
                title: "t".into(),
                assignee: "altair".into(),
                repo_id: Some(repo.id.clone()),
                status: "review".into(),
                worktree: Some(wt.to_string_lossy().into_owned()),
                branch: Some(branch),
                base_commit: Some(base),
                ..Default::default()
            })
            .unwrap();
        (t, wt)
    }

    #[test]
    fn 選べないフォルダーと鍵のあるフォルダーを断る() {
        let d = scratch();
        let st = app(d.path());
        for p in [r"C:\Windows", r"C:\", r"C:\Program Files"] {
            assert!(
                matches!(check(&st, Path::new(p)), Err(WorkError::Refused(_))),
                "{p}"
            );
        }
        // 作業の場所の中も選べない
        std::fs::create_dir_all(d.path().join("work").join("x")).unwrap();
        assert!(check(&st, &d.path().join("work").join("x")).is_err());
        let src = d.path().join("site");
        sample(&src);
        assert!(check(&st, &src).is_ok());
        std::fs::write(src.join(".env"), "TOKEN=x").unwrap();
        let Err(WorkError::Refused(e)) = check(&st, &src) else {
            panic!("鍵のあるフォルダーは断る");
        };
        assert!(e.contains(".env"), "{e}");
        assert_eq!(destination("").unwrap(), "local", "既定はローカルだけ");
        assert!(destination("no_retention").is_err());
    }

    #[test]
    fn gitでないフォルダーは写しで作業し_反映して_控えから戻せる() {
        let d = scratch();
        let st = app(d.path());
        let src = d.path().join("site");
        sample(&src);
        let repo = prepare(&st, &src, "", false).unwrap();
        assert_eq!(repo.destination, "local");
        assert!(repo.path.contains("folders") && repo.path.ends_with("copy"));
        assert!(!src.join(".git").exists(), "元で git を始めない");
        assert!(is_copy(&st, Some(&repo.id)));
        let (t, wt) = task_on(&st, &repo, d.path());
        std::fs::write(wt.join("index.html"), "<p>new</p>").unwrap();
        std::fs::write(wt.join("docs/b.md"), "b").unwrap();
        // 作業中は元を触らない
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        reflect(&st, &t.id).unwrap();
        let got = st.store.task(&t.id).unwrap().unwrap();
        assert_eq!(got.status, "done", "{}", got.result);
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>new</p>"
        );
        assert!(src.join("docs/b.md").exists());
        let rec = record(&st, &t.id).unwrap();
        assert_eq!((rec.modified.len(), rec.added.len()), (1, 1));
        assert!(
            d.path()
                .join("data")
                .join("backups")
                .join(&t.id)
                .join("files")
                .join("index.html")
                .exists()
        );
        assert_eq!(undo(&st, &t.id).unwrap(), 2);
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        assert!(!src.join("docs/b.md").exists());
    }

    #[test]
    fn 写してから元が変わっていたら止めて聞き_もう一度押すと上書きする() {
        let d = scratch();
        let st = app(d.path());
        let src = d.path().join("site");
        sample(&src);
        let repo = prepare(&st, &src, "open", false).unwrap();
        assert_eq!(repo.destination, "open");
        let (t, wt) = task_on(&st, &repo, d.path());
        std::fs::write(wt.join("index.html"), "<p>new</p>").unwrap();
        std::fs::write(src.join("docs/a.md"), "持ち主が直した").unwrap();
        assert!(reflect(&st, &t.id).is_err());
        let got = st.store.task(&t.id).unwrap().unwrap();
        assert_eq!(got.status, "stuck");
        assert_eq!(
            super::super::limits::last_why(&st, &t.id).as_deref(),
            Some("folder_changed")
        );
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>old</p>"
        );
        // 確かめてもう一度押したら、元を控えてから書き戻す
        reflect(&st, &t.id).unwrap();
        assert_eq!(
            std::fs::read_to_string(src.join("index.html")).unwrap(),
            "<p>new</p>"
        );
        assert_eq!(st.store.task(&t.id).unwrap().unwrap().status, "done");
    }

    #[test]
    fn gitのフォルダーは仮に登録し_残すか消すかを選べる() {
        let d = scratch();
        let st = app(d.path());
        let src = crate::git::tests::sample_repo(&d.path().join("proj"));
        let repo = prepare(&st, &src, "", false).unwrap();
        assert_eq!(Path::new(&repo.path), src.as_path());
        assert_eq!(temp(&st, &repo.id).unwrap().kind, GIT);
        assert!(!is_copy(&st, Some(&repo.id)));
        // 2 度目は同じ登録を使う
        assert_eq!(prepare(&st, &src, "", false).unwrap().id, repo.id);
        settle(&st, &repo.id, false).unwrap();
        assert!(st.store.repo(&repo.id).unwrap().is_none());
        assert!(temp(&st, &repo.id).is_none());
        let again = prepare(&st, &src, "", false).unwrap();
        settle(&st, &again.id, true).unwrap();
        assert!(
            st.store.repo(&again.id).unwrap().is_some(),
            "残したら登録はそのまま"
        );
        assert!(temp(&st, &again.id).is_none());
    }
}
