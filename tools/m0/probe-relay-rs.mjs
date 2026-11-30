#!/usr/bin/env node
// M1-2：本物の OpenCode 1.19.6 → Rust の中継（crates/altair-core/examples/relay_probe.rs）→ 偽の上流 を確かめる（鍵もお金も使わない）。
// 確かめること：
// - OpenCode は中継への頼みに x-opencode-session-id を付けるので、1 つの中継で呼び出しを作業に結びつけられる（exe の中を見て見つけたことを、動かして確かめる）
// - 作業の上限に達したら中継が 402 で断り、OpenCode はやり直さずに止まる
// 使い方（先に cargo build -p altair-core --example relay_probe）:
//   node probe-relay-rs.mjs [出力先]   （既定は tools/m0/out/probe-relay-rs）
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { startOpenCode, EventHub, OFFLINE_ENV, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-relay-rs"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, checks: {}, findings: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};
const finding = (name, value) => {
  summary.findings[name] = value;
  console.log(`--  ${name}  ${JSON.stringify(value).slice(0, 300)}`);
};

// ---- 偽の上流：道具のある頼みは、1 回目で git status を呼び、2 回目で終わる ----
const scenarioOf = (body) => {
  const first = (body.messages ?? []).find((m) => m.role === "user");
  return JSON.stringify(first?.content ?? "").match(/\[scenario:([a-z0-9-]+)\]/)?.[1] ?? "none";
};
const mock = await startMockModel({
  prefixKey: (body) => `${scenarioOf(body)}:${body.tools?.length ? "agent" : "aux"}`,
  respond: (body, ctx) => {
    ctx.info.scenario = scenarioOf(body);
    if (!body.tools?.length) return { text: "試し" };
    const step = (body.messages ?? []).filter((m) => m.role === "tool").length;
    return step ? { text: "終わりました。" } : { toolCalls: [{ name: "bash", args: { command: "git status", description: "試し" } }] };
  },
});

// ---- Rust の中継（偽の鍵を付け、偽の上流へだけ送る） ----
const exe = path.join(repoRoot, "target", "debug", "examples", process.platform === "win32" ? "relay_probe.exe" : "relay_probe");
const dataDir = path.join(out, "altair");
const relayProc = spawn(exe, [dataDir, mock.url], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
relayProc.stderr.on("data", (d) => fs.appendFileSync(path.join(out, "relay-stderr.log"), d));
const { port, token } = await new Promise((resolve, reject) => {
  readline.createInterface({ input: relayProc.stdout }).once("line", (l) => resolve(JSON.parse(l)));
  relayProc.once("exit", (c) => reject(new Error(`relay_probe が終わった（${c}）。relay-stderr.log を見る`)));
  relayProc.once("error", reject);
});
const db = new DatabaseSync(path.join(dataDir, "altair.db"));
db.exec("PRAGMA busy_timeout = 5000");
const rows = () => db.prepare("SELECT provider, model, task_id, oc_session, input_hit, input_miss, output, usd, status, note FROM usage ORDER BY id").all();

const { worktree: wt } = makeSampleRepo(out);
// 本番と同じ形：プロバイダーの宛先を中継に向け、鍵の代わりに中継の合言葉を入れる
const providers = { deepseek: { options: { baseURL: `http://127.0.0.1:${port}/deepseek`, apiKey: token } } };
const config = altairOpenCodeConfig({ providers, model: "deepseek/deepseek-flash", enabledProviders: ["deepseek"] });
const env = { ...OFFLINE_ENV, OPENCODE_CONFIG_CONTENT: JSON.stringify(config), OPENCODE_DISABLE_PROJECT_CONFIG: "1" };
const events = [];

try {
  const oc = await startOpenCode({ dataRoot: path.join(out, "oc"), cwd: out, env, logPath: path.join(out, "serve.log") });
  const hub = new EventHub(oc.client, `/event?directory=${encodeURIComponent(wt)}`);
  hub.on((e) => events.push(e));
  await hub.connected;
  const model = { providerID: "deepseek", modelID: "deepseek-flash" };
  const newSession = (title) => oc.client.createSessionV1({ directory: wt, agent: "altair", model: { providerID: "deepseek", id: "deepseek-flash" }, title });
  const run = async (sessionID, text) => {
    const idle = hub.waitIdle(sessionID, 90000);
    await oc.client.promptAsyncV1(sessionID, wt, { text, agent: "altair", model });
    await idle;
    return events.filter((e) => e.data?.sessionID === sessionID);
  };
  try {
    // 1. 作業に結びついたセッション（作業の oc_session に OpenCode のセッションの ID を入れておく）
    const s1 = await newSession("作業");
    db.prepare("INSERT INTO tasks (id, title, assignee, oc_session, limit_yen, created_ms, updated_ms) VALUES ('t1', '[作業]', 'altair', ?, 300, 0, 0)").run(s1.id);
    const ev1 = await run(s1.id, "[scenario:task] 試す");
    const r1 = rows().filter((r) => r.oc_session === s1.id);
    const m1 = mock.requests.filter((m) => m.info.scenario === "task");
    check("OpenCode は中継への頼みに x-opencode-session-id を付ける（記録のセッションが OpenCode のセッションの ID と同じ）", r1.length >= 2, { rows: r1.length, sessionID: s1.id });
    check("セッションから作業に結びつく", r1.length > 0 && r1.every((r) => r.task_id === "t1" && r.status === "ok"), r1.map((r) => [r.task_id, r.status]));
    check("偽の上流に届いた数と記録の数が同じ（このセッションの呼び出しには、どれもセッションの ID が付く）", r1.length === m1.length, { rows: r1.length, mock: m1.length, kinds: m1.map((m) => m.info.prefixKey) });
    check(
      "命中・命中なしが上流の usage と同じ",
      r1.every((r, i) => m1[i]?.info.usage?.prompt_cache_hit_tokens === r.input_hit && m1[i]?.info.usage?.prompt_cache_miss_tokens === r.input_miss),
      r1.map((r) => [r.input_hit, r.input_miss]),
    );
    check("上流には偽の鍵が付く（OpenCode の合言葉はそのまま届かない）", m1.every((m) => m.info.authorization === "set"), m1.map((m) => m.info.authorization));
    const spent = db.prepare("SELECT spent_usd FROM tasks WHERE id = 't1'").get().spent_usd;
    check("作業の使った額に足される", spent > 0 && Math.abs(spent - r1.reduce((a, r) => a + r.usd, 0)) < 1e-12, spent);
    check("作業は session.error なしで終わる", !ev1.some((e) => e.type === "session.error"), ev1.filter((e) => e.type === "session.error").map((e) => e.data.error));
    const others = rows().filter((r) => r.oc_session !== s1.id);
    finding("このセッションの外の呼び出し（題名づけなど）", others.map((r) => ({ session: r.oc_session === null ? null : r.oc_session === s1.id ? "s1" : "other", status: r.status })));

    // 2. 作業に結びつかないセッション
    const s2 = await newSession("会話");
    await run(s2.id, "[scenario:free] 試す");
    const r2 = rows().filter((r) => r.oc_session === s2.id);
    check("作業に結びつかないセッションも、セッションの ID つきで記録する（作業は空）", r2.length >= 1 && r2.every((r) => r.task_id === null && r.status === "ok"), r2.map((r) => [r.task_id, r.status]));

    // 3. 作業の上限：使った額を上限（300 円）より上にすると、次の呼び出しは 402 で断り、OpenCode はやり直さずに止まる
    db.prepare("UPDATE tasks SET spent_usd = 10 WHERE id = 't1'").run();
    const before = mock.requests.length;
    const t3 = Date.now();
    const ev3 = await run(s1.id, "[scenario:cap] 続けて");
    const refused = rows().filter((r) => r.oc_session === s1.id && r.status === "refused");
    const retries = ev3.filter((e) => e.type === "session.status" && e.data.status?.type === "retry");
    const errors = ev3.filter((e) => e.type === "session.error").map((e) => e.data.error);
    check(
      "上限で 402 を返すと、OpenCode はやり直さずに session.error で止まる（断ったのは 1 回だけ）",
      refused.length === 1 && refused[0].note === "task_cap" && retries.length === 0 && errors.length >= 1,
      { ms: Date.now() - t3, refused: refused.map((r) => r.note), retries: retries.length },
    );
    check("断った呼び出しは上流に届かない", mock.requests.length === before, { before, after: mock.requests.length });
    finding("OpenCode の session.error に入った断りの文", JSON.stringify(errors).slice(0, 400));
  } finally {
    hub.close();
    await oc.stop();
  }
  const dump = JSON.stringify(rows());
  check("記録に合言葉・鍵・頼みの中身がない", !dump.includes(token) && !/fake-upstream-key|scenario:|git status/.test(dump), dump.length);
} catch (e) {
  summary.error = String(e.stack ?? e);
  console.error("ERROR", e);
} finally {
  relayProc.kill();
  db.close();
  await mock.close();
  fs.writeFileSync(path.join(out, "events.jsonl"), events.map((e) => JSON.stringify(e)).join("\n"));
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
}
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
