#!/usr/bin/env node
// M1 の条件（仕様書 15 章）を通しで確かめる：「Vega から頼んだ編集が worktree で行われ、使った金額が円で出る」。
// 本物の OpenCode 1.19.6 と偽の上流（鍵もお金も使わない）。Vega は、tailscale serve を通ったときと同じ
// `Tailscale-User-Login` のヘッダーと、ペアリングで受け取った端末の鍵（Cookie）で頼む。
//   PC の窓：リポジトリを登録し、ペアリングの番号を出す
//   Vega   ：6 桁の番号でペアリング → 会話（中継経由で返事が流れ、円が出る）→ 編集を頼む → 終わりを待つ → 金額（円）
// 中身は crates/altair-core/examples/edit_probe.rs（窓なしの Altair）。
// 使い方（先に cargo build -p altair-core --example edit_probe と、tools/m0 で npm ci）:
//   node probe-m1.mjs [出力先]   （既定は tools/m0/out/probe-m1）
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
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-m1"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, checks: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};

// ---- 偽の上流：道具のない頼み（会話）には短く答え、作業には worktree にファイルを書いてコミットする ----
const systemText = (body) => (body.messages ?? []).filter((m) => m.role === "system").map((m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content))).join("\n");
const mock = await startMockModel({
  respond: (body) => {
    if (!body.tools?.length) return { text: "こんにちは。Altair です。" };
    const wt = systemText(body).match(/git の worktree「([^」]+)」/)?.[1];
    const step = (body.messages ?? []).filter((m) => m.role === "tool").length;
    if (!wt) return { text: "worktree が分かりません" };
    if (step === 0) return { toolCalls: [{ name: "write", args: { filePath: path.join(wt, "vega.txt"), content: "Vega から頼みました\n" } }] };
    if (step === 1) return { toolCalls: [{ name: "bash", args: { command: 'git add vega.txt && git commit -q -m "vega を足す"', description: "コミット" } }] };
    return { text: "vega.txt を足しました。" };
  },
});

const { repo } = makeSampleRepo(out);
const workRoot = path.join(out, "altair-work");
const exe = path.join(repoRoot, "target", "debug", "examples", process.platform === "win32" ? "edit_probe.exe" : "edit_probe");
const proc = spawn(exe, [path.join(out, "altair"), mock.url, opencodeBin(), workRoot], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
proc.stderr.on("data", (d) => fs.appendFileSync(path.join(out, "probe-stderr.log"), d));
const { port, ownerKey, tailscaleLogin } = await new Promise((resolve, reject) => {
  readline.createInterface({ input: proc.stdout }).once("line", (l) => resolve(JSON.parse(l)));
  proc.once("exit", (c) => reject(new Error(`edit_probe が終わった（${c}）`)));
});
const base = `http://127.0.0.1:${port}`;
let vegaCookie = "";
/** who は "pc"（持ち主の鍵）か "vega"（Tailscale のヘッダーと端末の鍵） */
const call = (who, method, p, body) =>
  fetch(base + p, {
    method,
    headers: {
      ...(who === "pc" ? { cookie: `altair_owner=${ownerKey}` } : { "tailscale-user-login": tailscaleLogin, ...(vegaCookie ? { cookie: vegaCookie } : {}) }),
      "x-altair": "1",
      ...(body ? { "content-type": "application/json" } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
  });
const api = async (who, method, p, body) => {
  const res = await call(who, method, p, body);
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = text;
  }
  return { status: res.status, headers: res.headers, json };
};
const git = (...args) => execFileSync("git", ["-C", repo, ...args], { encoding: "utf8" }).trim();

try {
  // ---- PC の窓 ----
  const reg = await api("pc", "POST", "/api/repos", { path: repo, defaultBranch: "main", checkCommand: "", allowCommands: [], pushMode: "auto", destination: "open" });
  check("PC の窓でリポジトリを登録する", reg.status === 201, reg.status);
  const code = await api("pc", "POST", "/api/pairing");
  check("PC の窓でペアリングの番号を出す", code.status === 200 && /^\d{6}$/.test(code.json.code));

  // ---- Vega ----
  const before = await api("vega", "GET", "/api/me");
  check("ペアリングの前の Vega は 401", before.status === 401, before.status);
  const paired = await api("vega", "POST", "/api/pair", { code: code.json.code, name: "[端末名]" });
  const setCookie = paired.headers.get("set-cookie") ?? "";
  vegaCookie = setCookie.split(";")[0];
  check("Vega が 6 桁の番号でペアリングし、端末の鍵を HttpOnly の Cookie で受け取る", paired.status === 201 && /HttpOnly/i.test(setCookie) && vegaCookie.startsWith("altair_token="), paired.status);
  const me = await api("vega", "GET", "/api/me");
  check("Vega は持ち主ではなく端末として扱われる", me.status === 200 && me.json.owner === false, me.json);
  const noReg = await api("vega", "POST", "/api/repos", { path: repo, defaultBranch: "main" });
  check("Vega からはリポジトリを登録できない（PC の窓だけ）", noReg.status === 403, noReg.status);

  // 会話：返事が流れ、中継が会話の ID つきで記録し、円が出る
  const res = await call("vega", "POST", "/api/chat", { text: "こんにちは" });
  const raw = await res.text();
  const events = raw
    .split(/\n\n/)
    .map((b) => b.replace(/^data: /, "").trim())
    .filter(Boolean)
    .map((d) => JSON.parse(d));
  const kinds = events.map((e) => e.type);
  const done = events.find((e) => e.type === "done");
  check("Vega から会話すると、start → delta → done の順に流れる", kinds[0] === "start" && kinds.includes("delta") && kinds.at(-1) === "done", kinds);
  check("会話の返事が記録され、使った金額が円で出る", done?.message.status === "ok" && done.message.text.includes("Altair") && done.message.yen > 0, {
    text: done?.message.text,
    yen: done?.message.yen,
  });
  check("会話は「スマホから」として残る", events[0].conversation?.origin === "vega", events[0].conversation?.origin);

  // 編集を頼む
  const t0 = Date.now();
  const made = await api("vega", "POST", "/api/tasks", { kind: "edit", repoId: reg.json.id, title: "[vega を足す]", goal: "vega.txt を足してください" });
  check("Vega から編集を頼むと、作業が worktree とブランチつきで実行中になる", made.status === 201 && made.json.status === "running" && fs.existsSync(made.json.worktree), {
    status: made.status,
    task: made.json?.status,
    branch: made.json?.branch,
  });
  const id = made.json.id;
  let task;
  for (let i = 0; i < 120; i++) {
    task = (await api("vega", "GET", `/api/tasks/${id}`)).json;
    if (!["running", "approval", "queued"].includes(task.status)) break;
    await new Promise((r) => setTimeout(r, 500));
  }
  check("作業は「終わり」になる", task.status === "done", { status: task.status, result: task.result, ms: Date.now() - t0 });
  check(
    "worktree の中でファイルが書かれ、作業のブランチにコミットされ、元の clone は変わらない",
    fs.readFileSync(path.join(task.worktree, "vega.txt"), "utf8").includes("Vega") && git("log", "-1", "--format=%s", task.branch) === "vega を足す" && !fs.existsSync(path.join(repo, "vega.txt")),
    git("log", "-1", "--format=%s", task.branch),
  );
  check("【M1 の条件】Vega から見て、作業に使った金額が円で出る", task.yen > 0 && task.usage.calls >= 3, { yen: task.yen, calls: task.usage.calls, hitRate: task.hitRate });
  const spend = await api("vega", "GET", "/api/spend");
  const byTask = spend.json.byTask.find((r) => r.taskId === id);
  check("Vega の支出の画面にも、作業別の円と今月の合計が出る", byTask?.yen > 0 && spend.json.apiYen >= byTask.yen + done.message.yen - 0.01, {
    task: byTask?.yen,
    month: spend.json.apiYen,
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
