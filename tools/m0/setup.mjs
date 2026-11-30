#!/usr/bin/env node
// M0 の準備：OpenCode が使う ripgrep を %USERPROFILE%\.altair-work\m0\opencode\cache\opencode\bin に置く（lib/paths.mjs の rgDir）。
// OpenCode 1.19.6 は rg が PATH にないと GitHub から自分で取りに行くが、M0 では OpenCode を中継のほかへ出さないので先に置く。
// 取るのは OpenCode が取りに行くのと同じ版・同じ場所。GitHub の .sha256 と合うか確かめる。
// 使い方: node setup.mjs
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { rgDir } from "./lib/paths.mjs";

export const RG_VERSION = "15.1.0";
const NAME = `ripgrep-${RG_VERSION}-x86_64-pc-windows-msvc`;
const URL_ZIP = `https://github.com/BurntSushi/ripgrep/releases/download/${RG_VERSION}/${NAME}.zip`;

const dir = rgDir();
const rg = path.join(dir, "rg.exe");
const version = () => {
  try {
    return execFileSync(rg, ["--version"], { encoding: "utf8" }).split("\n")[0].trim();
  } catch {
    return null;
  }
};
if (version()?.startsWith(`ripgrep ${RG_VERSION}`)) {
  console.log(`もうある：${rg}（${version()}）`);
  process.exit(0);
}
const get = async (url) => {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url} → ${res.status}`);
  return Buffer.from(await res.arrayBuffer());
};
console.log(`取る：${URL_ZIP}`);
const zip = await get(URL_ZIP);
const expected = (await get(`${URL_ZIP}.sha256`)).toString("utf8").match(/[0-9a-f]{64}/i)?.[0]?.toLowerCase();
const actual = crypto.createHash("sha256").update(zip).digest("hex");
if (!expected || expected !== actual) throw new Error(`SHA-256 が合わない（期待 ${expected}、実際 ${actual}）`);
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "altair-rg-"));
try {
  const zipPath = path.join(tmp, `${NAME}.zip`);
  fs.writeFileSync(zipPath, zip);
  // Windows 10 からの tar（bsdtar）は zip も開ける。Git Bash の GNU tar は C: をホスト名と読むので、場所をはっきり指す
  execFileSync(path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe"), ["-xf", zipPath, "-C", tmp]);
  fs.mkdirSync(dir, { recursive: true });
  fs.copyFileSync(path.join(tmp, NAME, "rg.exe"), rg);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
console.log(`置いた：${rg}（${version()}、zip の SHA-256 ${actual}）`);
