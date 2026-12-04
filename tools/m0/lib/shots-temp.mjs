// 画面の撮影（tools/ui-shots.mjs）が使う一時フォルダーの置き場所。
// 作業用ユーザーで動かすと持ち主の Temp には書けないので、worktree の中（tools/out/.tmp）に作る（2026-12-05）。
import fs from "node:fs";
import path from "node:path";

/** 一時フォルダーをまとめる場所。worktree の tools/out/.tmp（.gitignore 済み） */
export function tempBase(root) {
  return path.join(root, "tools", "out", ".tmp");
}

/** 親を作ってから、重ならない名前の一時フォルダーを作る */
export function newTempDir(base, prefix) {
  fs.mkdirSync(base, { recursive: true });
  return fs.mkdtempSync(path.join(base, prefix));
}

/**
 * 消せなくても落ちないようにフォルダーを消す。Windows で Edge や作業用ユーザーが掴んでいても、
 * 少し待って試し直し、最後までだめなら警告だけ出す（2026-12-05）。
 * 消せたら true、消せなかったら false。もともと無いときは true。
 */
export function removeDirBestEffort(dir, warn = console.warn, rm = fs.rmSync) {
  try {
    rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    return true;
  } catch (e) {
    if (e.code === "ENOENT") return true;
    warn(`警告: 一時フォルダーを消せません（${dir}）: ${e.message}`);
    return false;
  }
}
