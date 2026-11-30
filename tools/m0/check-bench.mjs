#!/usr/bin/env node
// M0：比べの道具（bench.mjs）を偽のモデルで通しで試す（鍵もお金も使わない）。
// 使い方: node check-bench.mjs [出力先]   （既定は tools/m0/out/check-bench）
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { git } from "./lib/fixture.mjs";
import { readJsonl } from "./lib/report.mjs";
import { resultTable } from "./lib/bench.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "check-bench"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const checks = {};
const check = (name, ok, detail) => {
  checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};

// ---- 架空のリポジトリ：base は足し算だけ、reference で掛け算とテストを足す ----
const repo = path.join(out, "repos", "sample-calc");
fs.mkdirSync(path.join(repo, "src"), { recursive: true });
git(repo, "init", "-q", "-b", "main");
git(repo, "config", "user.name", "Sample");
git(repo, "config", "user.email", "sample@example.invalid");
fs.writeFileSync(path.join(repo, "package.json"), JSON.stringify({ name: "sample-calc", private: true, type: "module" }, null, 2));
fs.writeFileSync(path.join(repo, "AGENTS.md"), "# sample-calc\n\n架空の計算の部品。\n");
fs.writeFileSync(path.join(repo, "src", "calc.js"), "export function add(a, b) {\n  return a + b;\n}\n");
git(repo, "add", "-A");
git(repo, "commit", "-q", "-m", "足し算");
const base = git(repo, "rev-parse", "HEAD").trim();
fs.mkdirSync(path.join(repo, "test"), { recursive: true });
fs.writeFileSync(path.join(repo, "src", "calc.js"), "export function mul(a, b) {\n  return a * b;\n}\n\nexport function add(a, b) {\n  return a + b;\n}\n");
fs.writeFileSync(
  path.join(repo, "test", "calc.test.mjs"),
  'import test from "node:test";\nimport assert from "node:assert/strict";\nimport { add, mul } from "../src/calc.js";\ntest("add", () => assert.equal(add(2, 3), 5));\ntest("mul", () => assert.equal(mul(2, 3), 6));\n',
);
git(repo, "add", "-A");
git(repo, "commit", "-q", "-m", "掛け算を足す（答え）");
const reference = git(repo, "rev-parse", "HEAD").trim();

const task = (id, scenario, dir = path.join(out, "tasks")) => {
  const file = path.join(dir, `${id}.json`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    JSON.stringify({
      id,
      title: "掛け算を足す",
      repo,
      base,
      reference,
      hiddenTests: ["test/calc.test.mjs"],
      prompt: `[scenario:${scenario}] src/calc.js に掛け算の mul(a, b) を足す。`,
      check: ["node --test test/calc.test.mjs"],
      allow: ["node --test"],
      minutes: 5,
      capYen: 50,
    }),
  );
  return file;
};

// ---- 偽のモデル：筋書きごとに、最後の利用者の文からあとの道具の結果の数で次を決める ----
const textOf = (m) => (typeof m?.content === "string" ? m.content : JSON.stringify(m?.content ?? ""));
// DeepSeek の残高が尽きているか（broke の筋書き。途中で「足した」ことにする）
const wallet = { deepseekEmpty: true };
const mock = await startMockModel({
  respond: (body) => {
    if (!body.tools?.length) return { text: "題" };
    const isKimi = String(body.model ?? "").startsWith("kimi");
    const msgs = body.messages ?? [];
    const firstUser = textOf(msgs.find((m) => m.role === "user"));
    const scenario = firstUser.match(/\[scenario:([a-z0-9-]+)\]/)?.[1];
    const dir = firstUser.match(/作業のフォルダー（(.+?)）/)?.[1];
    const lastUserIdx = msgs.map((m) => m.role).lastIndexOf("user");
    const k = msgs.slice(lastUserIdx).filter((m) => m.role === "tool").length;
    const retryRound = /^確認（.+?）に落ちた/.test(textOf(msgs[lastUserIdx]).replace(/^\[?\{?"?(type|text)?[^確]*/, ""));
    const calc = path.join(dir, "src", "calc.js");
    const edit = (oldString, newString) => ({ toolCalls: [{ name: "edit", args: { filePath: calc, oldString, newString } }] });
    const good = edit("export function add", "export function mul(a, b) {\n  return a * b;\n}\n\nexport function add");
    const wrong = edit("export function add", "export function mul(a, b) {\n  return a - b; // まちがい\n}\n\nexport function add");
    const seqs = {
      // DeepSeek は 2 回とも直せず、Kimi は 1 回目で通る
      "kimi-only": isKimi ? [good, { text: "足しました。" }] : retryRound ? [{ text: "直せませんでした。" }] : [wrong, { text: "足しました。" }],
      // DeepSeek の残高が尽きている間は、上流が 402 で断る。足したあとは通る
      broke: !isKimi && wallet.deepseekEmpty ? [{ status: 402, error: "Insufficient Balance" }] : [good, { text: "足しました。" }],
      ok: [good, { text: "足しました。" }],
      retry: retryRound
        ? [edit("return a - b; // まちがい", "return a * b;"), { text: "直しました。" }]
        : [edit("export function add", "export function mul(a, b) {\n  return a - b; // まちがい\n}\n\nexport function add"), { text: "足しました。" }],
      ask: [{ toolCalls: [{ name: "bash", args: { command: "npm install left-pad", description: "試し" } }] }, good, { text: "足しました。" }],
    };
    const seq = seqs[scenario] ?? [{ text: "筋書きがない" }];
    return seq[Math.min(k, seq.length - 1)];
  },
});

const data = path.join(out, "data");
const work = path.join(out, "work");
const benchWith = (dataDir, ...args) =>
  new Promise((resolve) => {
    const child = spawn(process.execPath, [path.join(here, "bench.mjs"), ...args, "--data", dataDir, "--work", work], { cwd: here, stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    let text = "";
    child.stdout.on("data", (d) => (text += d));
    child.stderr.on("data", (d) => (text += d));
    const t = setTimeout(() => child.kill(), 300000);
    child.on("exit", (code) => (clearTimeout(t), resolve({ code, text })));
  });
const bench = (...args) => benchWith(data, ...args);
const common = ["--model", "deepseek", "--upstream", mock.url, "--data-root", path.join(out, "oc")];

try {
  const v = await bench("verify", "--task", task("dry-ok", "ok"));
  check("verify：出発点＋隠したテストは落ち、答えの commit では通る（課題の定義が使える）", v.code === 0 && /課題の定義は使える/.test(v.text), v.text.replace(/（C:[^）]*）/g, "").trim().split("\n"));
  const r1 = await bench("run", "--task", task("dry-ok", "ok"), ...common);
  const r2 = await bench("run", "--task", task("dry-retry", "retry"), ...common);
  const r3 = await bench("run", "--task", task("dry-ask", "ask"), ...common);
  const results = readJsonl(path.join(data, "bench.jsonl"));
  const by = (id) => results.find((r) => r.task === id);
  check("1 回目で確認に通る（隠したテストを足してから確かめる）", by("dry-ok")?.pass && by("dry-ok").passOn === 1, { out: r1.text.slice(-300) });
  check("落ちたら出力を渡して直させ、2 回目で通る", by("dry-retry")?.pass && by("dry-retry").passOn === 2 && by("dry-retry").attempts[0].pass === false, { attempts: by("dry-retry")?.attempts, out: r2.text.slice(-200) });
  check("規則にないコマンドは理由を付けて断り、モデルは続けて通る", by("dry-ask")?.pass && by("dry-ask").asks.length === 1 && by("dry-ask").asks[0].patterns?.[0]?.startsWith("npm install"), { asks: by("dry-ask")?.asks, out: r3.text.slice(-200) });
  const okRun = by("dry-ok");
  check("使った量（中継の記録）と変えたファイルを結果に残す", okRun?.tokens?.calls >= 2 && okRun.files?.includes("src/calc.js") && !okRun.files.includes("test/calc.test.mjs"), { tokens: okRun?.tokens, files: okRun?.files, yen: okRun?.yen });
  const snap = path.join(okRun.runDir, "repo");
  const log = git(snap, "log", "--oneline", "--all");
  check("作業の場所には出発点のほかの履歴がない（答えの commit を覗けない）", !log.includes("答え") && !git(snap, "remote").trim(), log.trim().split("\n"));
  const rows = readJsonl(path.join(data, "usage-deepseek.jsonl"));
  check("中継の記録は課題ごとの名前で分かれる", new Set(rows.map((r) => r.label)).size === 3, [...new Set(rows.map((r) => r.label))]);

  // Claude は手で：prepare → （Claude の代わりに答えを書く）→ check
  const p = await bench("prepare", "--task", task("dry-ok", "ok"), "--model", "claude");
  const runDir = p.text.match(/node bench\.mjs check --run "(.+?)"/)?.[1];
  check("prepare で Claude 用の作業の場所と頼みの文ができる", runDir && fs.existsSync(path.join(runDir, "prompt.md")), { out: p.text.slice(0, 300) });
  const c1 = await bench("check", "--run", runDir);
  fs.writeFileSync(path.join(runDir, "repo", "src", "calc.js"), "export function mul(a, b) {\n  return a * b;\n}\n\nexport function add(a, b) {\n  return a + b;\n}\n");
  const c2 = await bench("check", "--run", runDir);
  const c3 = await bench("check", "--run", runDir);
  const claude = readJsonl(path.join(data, "bench.jsonl")).filter((r) => r.model === "claude");
  check("check は 1 回目に落ち、直したあとの 2 回目で通ったと記録する。3 回目は断る", claude.length === 2 && !claude[0].pass && claude[1].pass && claude[1].passOn === 2 && c3.code !== 0, { c1: c1.text.slice(0, 120), c2: c2.text.slice(0, 120), c3: c3.text.slice(0, 120) });

  const t = resultTable(readJsonl(path.join(data, "bench.jsonl")));
  const tb = await bench("table", "--tasks", path.join(out, "tasks"));
  check("table は課題 × モデルの表と条件を出す（5 件そろうまでは満たさない）", !t.met && t.passedCheap === 3 && /まだ 5 件そろっていない/.test(tb.text), tb.text);

  // all：DeepSeek → 通らなかった課題だけ Kimi。上流の残高切れでは DeepSeek を止め、足したあとにもう一度打つと続きから
  const allTasks = path.join(out, "all-tasks");
  const allData = path.join(out, "data-all");
  task("a-ok", "ok", allTasks);
  task("b-kimi", "kimi-only", allTasks);
  task("c-broke", "broke", allTasks);
  const allArgs = ["all", "--tasks", allTasks, "--upstream", mock.url, "--data-root", path.join(out, "oc")];
  const a1 = await benchWith(allData, ...allArgs);
  const res1 = readJsonl(path.join(allData, "bench.jsonl"));
  const pick = (rs, id, model) => rs.filter((r) => r.task === id && r.model === model);
  check("all：DeepSeek で通った課題は Kimi に回さない", pick(res1, "a-ok", "deepseek")[0]?.pass && pick(res1, "a-ok", "kimi").length === 0, res1.map((r) => [r.task, r.model, r.pass, r.stoppedBy]));
  const kimiRows = readJsonl(path.join(allData, "usage-moonshotai.jsonl")).filter((r) => r.label?.startsWith("bench-b-kimi-kimi-") && typeof r.hit === "number");
  check(
    "all：DeepSeek で通らなかった課題だけ Kimi に回す（Kimi の使った量は Moonshot の記録に残る）",
    pick(res1, "b-kimi", "deepseek")[0]?.pass === false && pick(res1, "b-kimi", "deepseek")[0]?.stoppedBy === null && pick(res1, "b-kimi", "kimi")[0]?.pass && kimiRows.length >= 1,
    { b: [...pick(res1, "b-kimi", "deepseek"), ...pick(res1, "b-kimi", "kimi")].map((r) => [r.model, r.pass, r.stoppedBy, r.attempts?.length]), kimiCalls: kimiRows.length },
  );
  check(
    "all：上流の残高切れは数えずに止め、することを出す（終了コード 1・条件はまだ決まらない）",
    a1.code === 1 && pick(res1, "c-broke", "deepseek")[0]?.stoppedBy === "balance" && /DeepSeek の残高が尽きた/.test(a1.text) && /残高切れ（数えない）/.test(a1.text) && /まだ 5 件そろっていない/.test(a1.text),
    { code: a1.code, tail: a1.text.slice(-700) },
  );
  wallet.deepseekEmpty = false;
  const a2 = await benchWith(allData, ...allArgs);
  const res2 = readJsonl(path.join(allData, "bench.jsonl"));
  check(
    "all：もう一度打つと、済んだものは飛ばして続きだけ流す（終了コード 0）",
    a2.code === 0 && res2.length === res1.length + 1 && pick(res2, "c-broke", "deepseek").at(-1)?.pass && /a-ok × DeepSeek：済み/.test(a2.text) && /b-kimi × Kimi：済み/.test(a2.text),
    { code: a2.code, added: res2.length - res1.length, tail: a2.text.slice(-500) },
  );
} finally {
  await mock.close();
}
const failed = Object.entries(checks).filter(([, v]) => !v.ok);
// 偽のモデルが受けた頼みの形（役割の並びと、最後の利用者の文の頭）。筋書きが外れたときに見る
const requests = mock.requests.map((r) => {
  const msgs = r.body?.messages ?? [];
  const lastUser = msgs.map((m) => m.role).lastIndexOf("user");
  return { roles: msgs.map((m) => m.role).join(","), lastUser: textOf(msgs[lastUser]).slice(0, 160) };
});
fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify({ checks, requests }, null, 2));
console.log(`\n${Object.keys(checks).length - failed.length}/${Object.keys(checks).length} OK`);
process.exitCode = failed.length ? 1 : 0;
