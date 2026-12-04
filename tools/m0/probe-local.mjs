#!/usr/bin/env node
// 段階 3（ローカルのモデル）を本物の Ollama で通しで確かめる（docs/AI_SYSTEM.md 3 章）。お金は使わない。
//   1. Ollama の一覧と能力を読む → 元のモデル（窓 4096）は作業に使えない
//   2. 「準備」で派生モデル（窓 32k）を作り、道具を呼べるか試す → 作業に使える
//   3. 派生モデルで会話できる
//   4. 送り先「ローカルだけ」のリポジトリの作業を、ローカルのモデルで計画 → 承認 → 実行 → 確認 → 取り込み（push）まで
//   5. 選んだわけ（model.selected）が残る
// 雲のモデル（DeepSeek など）の道は偽の上流に向けるので、外へは何も出ない。作った派生モデルは最後に消す（KEEP=1 なら残す）。
// 使い方（先に cargo build -p altair-core --example edit_probe と、tools/m0 で npm ci）:
//   node probe-local.mjs [出力先]   環境変数 MODEL（既定 qwen3:8b）
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { opencodeBin, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-local"));
const BASE_MODEL = process.env.MODEL ?? "qwen3:8b";
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, model: BASE_MODEL, checks: {}, timings: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const lap = (name) => (summary.timings[name] = Math.round((Date.now() - t0) / 1000));

// 雲のモデルは偽の上流（呼ばれたら記録する。ローカルだけの作業では呼ばれないはず）
const cloudCalls = [];
const mock = await startMockModel({
  respond: async (body) => {
    cloudCalls.push(body.model);
    return { text: "（偽の上流）" };
  },
});

const { repo } = makeSampleRepo(out);
const origin = path.join(out, "repos", "origin.git");
execFileSync("git", ["clone", "-q", "--bare", repo, origin]);
const git = (dir, ...args) => execFileSync("git", ["-C", dir, ...args], { encoding: "utf8" }).trim();
git(repo, "remote", "add", "origin", origin);
git(repo, "fetch", "-q", "origin");

const exe = path.join(process.env.CARGO_TARGET_DIR || path.join(repoRoot, "target"), "debug", "examples", process.platform === "win32" ? "edit_probe.exe" : "edit_probe");
const proc = spawn(exe, [path.join(out, "altair"), mock.url, opencodeBin(), path.join(out, "altair-work"), "watch"], {
  stdio: ["ignore", "pipe", "pipe"],
  windowsHide: true,
  env: { ...process.env, ALTAIR_PROBE_OLLAMA: "1" },
});
proc.stderr.on("data", (d) => fs.appendFileSync(path.join(out, "probe-stderr.log"), d));
const { port, ownerKey } = await new Promise((resolve, reject) => {
  readline.createInterface({ input: proc.stdout }).once("line", (l) => resolve(JSON.parse(l)));
  proc.once("exit", (c) => reject(new Error(`edit_probe が終わった（${c}）`)));
});
const base = `http://127.0.0.1:${port}`;
const api = async (method, p, body) => {
  const res = await fetch(base + p, {
    method,
    headers: { cookie: `altair_owner=${ownerKey}`, "x-altair": "1", ...(body ? { "content-type": "application/json" } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = text;
  }
  if (res.status >= 400) (summary.httpErrors ??= []).push({ method, path: p, status: res.status, body: json });
  return { status: res.status, json, text };
};
const modelOf = (list, id) => list.json?.models?.find((m) => m.id === id);

let derived = null;
try {
  // ---- 1. 読み直す ----
  const r = await api("POST", "/api/models/refresh");
  check("Ollama の一覧と能力を読む", r.status === 200 && r.json.count >= 1, r.json);
  let list = await api("GET", "/api/models");
  const baseM = modelOf(list, `local/${BASE_MODEL}`);
  check("元のモデルは Ollama の既定の窓（4096）なので作業に使わない", baseM && baseM.task.ok === false && baseM.task.reasons.includes("窓の長さ"), baseM?.task);
  lap("refresh");

  // ---- 2. 準備 ----
  const prep = await api("POST", "/api/models/local", { model: BASE_MODEL });
  derived = prep.json?.model?.id;
  check("準備すると派生モデル（窓 32k）を作り、道具を呼べると確かめて作業に使える", prep.status === 200 && prep.json.model.task.ok === true && prep.json.model.caps.toolCalling.source === "probe", {
    status: prep.status,
    id: derived,
    task: prep.json?.model?.task,
  });
  lap("prepare");

  // ---- 3. 会話 ----
  const chat = await fetch(base + "/api/chat", {
    method: "POST",
    headers: { cookie: `altair_owner=${ownerKey}`, "x-altair": "1", "content-type": "application/json" },
    body: JSON.stringify({ model: derived, text: "日本の首都はどこですか？ 都市の名前だけを答えてください。" }),
  });
  const said = await chat.text();
  check("ローカルのモデルで会話できる", chat.status === 200 && said.includes("東京"), said.slice(-300));
  lap("chat");

  // ---- 4. ローカルだけのリポジトリの作業 ----
  const reg = await api("POST", "/api/repos", {
    path: repo,
    defaultBranch: "main",
    checkCommand: "test -f README.md",
    // 聞かずに許すコマンドは置かない（* は使えない）。途中の承認は下で 1 回ずつ許す
    allowCommands: [],
    pushMode: "auto",
    destination: "local",
  });
  check("送り先「ローカルだけ」のリポジトリを登録する", reg.status === 201, reg.status);
  const goal = "docs/hello.md を新しく作ってください。\n中身は「こんにちは」という 1 行だけにしてください。\n作ったら git add と git commit をしてください。";
  const made = await api("POST", "/api/tasks", { kind: "edit", repoId: reg.json.id, title: "[ローカルで足す]", goal, limitMin: 30 });
  check("作業はローカルのモデルで作られ、計画から始まる", made.status === 201 && made.json.model === derived && made.json.status === "planning", {
    status: made.status,
    model: made.json?.model,
    taskStatus: made.json?.status,
  });
  const id = made.json?.id;
  // 計画 → 承認 → 実行 → 確認 → 取り込み。途中のコマンドの承認は 1 回ずつ許す（一時のリポジトリなので）
  let t = null;
  let approved = false;
  const until = Date.now() + 25 * 60_000;
  while (id && Date.now() < until) {
    t = (await api("GET", `/api/tasks/${id}`)).json;
    if (["done", "failed", "stuck", "canceled"].includes(t.status)) break;
    if (t.status === "plan" && !approved) {
      lap("plan");
      summary.plan = t.plan;
      await api("POST", `/api/tasks/${id}/plan`, { approve: true });
      approved = true;
    }
    for (const a of t.approvals ?? []) {
      (summary.approvals ??= []).push(a.detail ?? a.pattern ?? a.kind);
      await api("POST", `/api/approvals/${a.id}`, { reply: "once" });
    }
    await sleep(3000);
  }
  lap("task");
  summary.task = { status: t?.status, result: t?.result, model: t?.model };
  const pushed = (() => {
    try {
      return git(origin, "show", "main:docs/hello.md");
    } catch {
      return "";
    }
  })();
  check("ローカルのモデルで作業が終わり、確認を通って origin に push される", t?.status === "done" && pushed.includes("こんにちは"), { status: t?.status, result: t?.result?.slice(0, 200), pushed });
  const sel = (t?.events ?? []).find((e) => e.kind === "model.selected");
  check("選んだわけ（送り先が外へ出さない設定なのでローカル）を残す", sel?.body?.model === derived && String(sel?.body?.why).includes("ローカル"), sel?.body);
  check("雲のモデル（偽の上流）には一度も送らない", cloudCalls.length === 0, cloudCalls);
} catch (e) {
  summary.error = String(e.stack ?? e);
  console.error("ERROR", e);
} finally {
  proc.kill();
  await mock.close();
  // 作った派生モデルを消す（KEEP=1 なら残す）
  if (derived && process.env.KEEP !== "1") {
    const name = derived.replace(/^local\//, "");
    await fetch("http://127.0.0.1:11434/api/delete", { method: "DELETE", body: JSON.stringify({ model: name }) }).catch(() => {});
    summary.cleanedUp = name;
  }
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
}
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
