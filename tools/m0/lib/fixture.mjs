// 試すための一時のリポジトリと worktree を作る（架空の sample-app）
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

export function git(cwd, ...args) {
  return execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
}

/** 1 つ commit のある架空のリポジトリと、作業用の worktree を作る */
export function makeSampleRepo(root, { files = {}, worktreeName = "sample-app-t1", branch = "altair/t1" } = {}) {
  const repo = path.join(root, "repos", "sample-app");
  fs.mkdirSync(repo, { recursive: true });
  git(repo, "init", "-q", "-b", "main");
  git(repo, "config", "user.name", "Altair M0");
  git(repo, "config", "user.email", "m0@example.invalid");
  git(repo, "config", "core.autocrlf", "false");
  const base = {
    "README.md": "# sample-app\n\n架空のアプリ（Altair の M0 の確かめ用）。\n",
    "package.json": JSON.stringify({ name: "sample-app", private: true, scripts: { check: 'node -e "process.exit(0)"' } }, null, 2) + "\n",
    "src/greet.js": "export function greet(name) {\n  return `こんにちは、${name}`;\n}\n",
    ...files,
  };
  for (const [rel, content] of Object.entries(base)) {
    const p = path.join(repo, rel);
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, content);
  }
  git(repo, "add", "-A");
  git(repo, "commit", "-q", "-m", "first");
  const worktree = path.join(root, "work", worktreeName);
  fs.mkdirSync(path.dirname(worktree), { recursive: true });
  git(repo, "worktree", "add", "-q", "-b", branch, worktree);
  return { repo, worktree, branch };
}
