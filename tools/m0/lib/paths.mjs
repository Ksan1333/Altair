// M0 の記録の置き場所。データは %USERPROFILE%\.ksanhub\Altair（KSANHUB_HOME があればそこ）の m0。
// OpenCode の設定・データ（大きくなる）と課題の worktree は %USERPROFILE%\.altair-work\m0 に分ける。
import os from "node:os";
import path from "node:path";

export function ksanHome(env = process.env) {
  return env.KSANHUB_HOME ? path.resolve(env.KSANHUB_HOME) : path.join(os.homedir(), ".ksanhub");
}

export function m0DataDir(env = process.env) {
  return path.join(ksanHome(env), "Altair", "m0");
}

export function m0WorkDir() {
  return path.join(os.homedir(), ".altair-work", "m0");
}

/** 本物で動かす OpenCode の XDG の場所（測る・比べるで同じものを使う） */
export function openCodeDataRoot() {
  return path.join(m0WorkDir(), "opencode");
}

/** setup.mjs が ripgrep を置く場所。OpenCode が自分で取ってきたときに置く場所と同じ（XDG_CACHE_HOME/opencode/bin） */
export function rgDir() {
  return path.join(openCodeDataRoot(), "cache", "opencode", "bin");
}
