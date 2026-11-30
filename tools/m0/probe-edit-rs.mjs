#!/usr/bin/env node
// M1-4：内蔵サーバーの API から、本物の OpenCode 1.19.6 に短い編集を頼む流れを確かめる（鍵もお金も使わない。偽の上流だけ）。
// リポジトリの登録 → 編集を頼む（worktree・セッション・頼み）→ モデルがファイルを書いてコミットする → 作業が「終わり」になり、
// 変えたファイル・差分・使った金額（円）・キャッシュの命中率が出る → 捨てると worktree とブランチが消える。
// 中身は crates/altair-core/examples/edit_probe.rs（窓なしの Altair）。
// 使い方（先に cargo build -p altair-core --example edit_probe と、tools/m0 で npm ci）:
//   node probe-edit-rs.mjs [出力先]   （既定は tools/m0/out/probe-edit-rs）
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
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-edit-rs"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, checks: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  " } ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};

// ---- 偽の上流：system に書いてある worktree にファイルを書き、git add と git commit をして終わる ----
const systemText = (body) => (body.messages ?? []).filter((m) => m.role === "system").map((m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content))).join("\n");
const mock = await startMockModel({
  respond: (body) => {
    if (!body.tools?.length) return { text: "試し" };
    const wt = systemText(body).match(/git の worktree「([^」]+)」/)?.[1];
    const step = (body.messages ?? []).filter((m) => m.role === "tool").length;
    if (!wt) return { text: "worktree が分かりません" };
    if (step === 0) return { toolCalls: [{ name: "write", args: { filePath: path.join(wt, "hello.txt"), content: "こんにちは\nAltair\n" } }] };
    if (step === 1) return { toolCalls: [{ name: "bash", args: { command: 'git add hello.txt && git commit -q -m "hello を足す"', description: "コミット" } }] };
    return { text: "hello.txt を足しました。" };
  },
});

const { repo } = makeSampleRepo(out);
const workRoot = path.join(out, "altair-work");
const exe = path.join(repoRoot, "target", "debug", "examples", process.platform === "win32" ? "edit_probe.exe" : "edit_probe");
const proc = spawn(exe, [path.join(out, "altair"), mock.url, opencodeBin(), workRoot], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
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
  return { status: res.status, json: text ? JSON.parse(text) : null };
};
const git = (...args) => execFileSync("git", ["-C", repo, ...args], { encoding: "utf8" }).trim();

try {
  const insp = await api("POST", "/api/repos/inspect", { path: repo });
  check("登録の前に場所を調べる（既定のブランチ）", insp.status === 200 && insp.json.defaultBranch === "main", insp.json);
  const reg = await api("POST", "/api/repos", { path: repo, defaultBranch: "main", checkCommand: "", allowCommands: [], pushMode: "auto", destination: "open" });
  check("リポジトリを「制限なし」で登録する", reg.status === 201, reg.json?.destination);

  const t0 = Date.now();
  const made = await api("POST", "/api/tasks", { kind: "edit", repoId: reg.json.id, title: "[hello を足す]", goal: "hello.txt を足してください" });
  check("編集を頼むと、作業が worktree とブランチつきで実行中になる", made.status === 201 && made.json.status === "running" && made.json.branch?.startsWith("altair/") && fs.existsSync(made.json.worktree), {
    status: made.status,
    task: made.json?.status,
    branch: made.json?.branch,
  });
  const id = made.json.id;
  let task;
  for (let i = 0; i < 120; i++) {
    task = (await api("GET", `/api/tasks/${id}`)).json;
    if (!["running", "approval"].includes(task.status)) break;
    await new Promise((r) => setTimeout(r, 500));
  }
  check("モデルが終わると作業は「終わり」になる", task.status === "done", { status: task.status, result: task.result, ms: Date.now() - t0 });
  check("worktree の中でファイルが書かれ、作業のブランチにコミットされる", fs.readFileSync(path.join(task.worktree, "hello.txt"), "utf8").includes("Altair") && git("log", "-1", "--format=%s", task.branch) === "hello を足す", git("log", "-1", "--format=%s", task.branch));
  check("元の clone（main）は変わらない", !fs.existsSync(path.join(repo, "hello.txt")) && git("log", "-1", "--format=%s", "main") === "first");
  check("変えたファイルが行数つきで出る", task.files?.length === 1 && task.files[0].path === "hello.txt" && task.files[0].added === 2, task.files);
  const d = await api("GET", `/api/tasks/${id}/diff?path=hello.txt`);
  check("ファイルの差分が出る", d.status === 200 && d.json.diff.includes("+こんにちは"), d.json?.diff?.slice(0, 120));
  const bad = await api("GET", `/api/tasks/${id}/diff?path=${encodeURIComponent("../secret")}`);
  check("worktree の外の差分は出さない", bad.status === 400, bad.status);
  check(
    "使った金額が円で出る（作業に結びついた呼び出しの合計）",
    task.yen > 0 && task.usage.calls >= 3 && task.hitRate !== null,
    { yen: task.yen, calls: task.usage.calls, hitRate: task.hitRate },
  );
  check("作業の記録に始まりが入る", task.events.some((e) => e.kind === "started") && task.events.some((e) => e.kind === "session.idle"), task.events.map((e) => e.kind));
  const spend = await api("GET", "/api/spend");
  check("支出の画面の作業別にも出る", spend.json.byTask.some((r) => r.taskId === id && r.yen > 0), spend.json.byTask);

  const gone = await api("POST", `/api/tasks/${id}/discard`);
  check("捨てると worktree とブランチが消え、作業と金額の記録は残る", gone.status === 200 && !fs.existsSync(task.worktree) && !git("branch", "--list", task.branch) && gone.json.yen === task.yen, {
    status: gone.status,
    yen: gone.json?.yen,
  });
} catch (e) {
  summary.error = String(e.stack ?? e);
  console.error("ERROR", e);
} finally {
  proc.kill();
  await mock.close();
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
}
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
