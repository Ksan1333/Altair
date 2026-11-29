#!/usr/bin/env node
// M0：OpenCode → 中継 → 偽の上流 を確かめる（鍵もお金も使わない）。
// 使い方: node check-relay.mjs [出力先]   （既定は tools/m0/out/check-relay）
// OpenCode には「記録する偽のプロキシ」を HTTPS_PROXY で渡し、中継（127.0.0.1）のほかへ出ようとしたら記録して断る。
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { startOpenCode, EventHub, opencodeBin, childEnv, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";
import { startUsageRelay } from "./lib/usage-relay.mjs";
import { readJsonl } from "./lib/report.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "check-relay"));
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

// ---- 記録する偽のプロキシ（どこにもつながず、403 で断る） ----
const proxySeen = [];
const proxy = http.createServer((req, res) => {
  proxySeen.push({ method: req.method, url: req.url });
  res.writeHead(403);
  res.end();
});
proxy.on("connect", (req, socket) => {
  proxySeen.push({ method: "CONNECT", url: req.url });
  socket.on("error", () => {});
  socket.end("HTTP/1.1 403 Forbidden\r\n\r\n");
});
proxy.on("clientError", (_e, socket) => socket.destroy());
await new Promise((r) => proxy.listen(0, "127.0.0.1", r));
const proxyUrl = `http://127.0.0.1:${proxy.address().port}`;
const NET_ENV = {
  HTTPS_PROXY: proxyUrl,
  HTTP_PROXY: proxyUrl,
  https_proxy: proxyUrl,
  http_proxy: proxyUrl,
  NO_PROXY: "127.0.0.1,localhost",
  no_proxy: "127.0.0.1,localhost",
  OPENCODE_DISABLE_MODELS_FETCH: "1",
};

// ---- 偽の上流（DeepSeek と Moonshot の形の usage を返す） ----
const scenarioOf = (body) => {
  const first = (body.messages ?? []).find((m) => m.role === "user");
  return JSON.stringify(first?.content ?? "").match(/\[scenario:([a-z0-9-]+)\]/)?.[1] ?? "none";
};
const mock = await startMockModel({
  prefixKey: (body) => `${scenarioOf(body)}:${body.tools?.length ? "agent" : "aux"}`,
  respond: (body, ctx) => {
    const scenario = scenarioOf(body);
    ctx.info.scenario = scenario;
    ctx.info.bodyKeys = Object.keys(body).sort();
    ctx.info.temperature = body.temperature;
    ctx.info.assistantKeys = (body.messages ?? []).filter((m) => m.role === "assistant").map((m) => Object.keys(m).sort());
    if (!body.tools?.length) return { text: "試し" };
    const step = (body.messages ?? []).filter((m) => m.role === "tool").length;
    if (scenario === "kimi") {
      const usage = { prompt_tokens: 3000, completion_tokens: 12, total_tokens: 3012, prompt_tokens_details: { cached_tokens: step ? 2048 : 0 } };
      return step ? { text: "終わりました。", usage } : { toolCalls: [{ name: "bash", args: { command: "git status", description: "試し" } }], usage };
    }
    if (scenario === "cap") return step ? { text: "（ここには来ないはず）" } : { toolCalls: [{ name: "bash", args: { command: "git status", description: "試し" } }] };
    if (scenario === "deepseek") return step ? { text: "終わりました。" } : { reasoning: "まず git status を見る。", toolCalls: [{ name: "bash", args: { command: "git status", description: "試し" } }] };
    return { text: "run の返事です。" };
  },
});

const { worktree: wt } = makeSampleRepo(out);
const logPath = path.join(out, "usage.jsonl");
const relayDs = await startUsageRelay({ upstream: mock.url, provider: "deepseek", apiKey: "sk-fake-deepseek", logPath, label: "check-deepseek" });
const relayMs = await startUsageRelay({ upstream: mock.url, provider: "moonshotai", apiKey: "sk-fake-moonshot", logPath, label: "check-kimi" });
const providers = {
  // 組み込みのプロバイダーは宛先と鍵だけ替える（モデルの設定は OpenCode の一覧のまま）
  deepseek: { options: { baseURL: relayDs.url, apiKey: "via-altair-relay" } },
  moonshotai: {
    options: { baseURL: relayMs.url, apiKey: "via-altair-relay" },
    models: { "kimi-k3.1-pro": { name: "Kimi K3.1 Pro", tool_call: true, reasoning: true, limit: { context: 262144, output: 32768 }, cost: { input: 2, output: 10, cache_read: 0.2, cache_write: 2 } } },
  },
  // 名前の解決できない宛先。プロキシに従うなら、プロキシに CONNECT が届く
  probeinvalid: {
    npm: "@ai-sdk/openai-compatible",
    name: "Probe",
    options: { baseURL: "https://altair-m0-probe.invalid/v1", apiKey: "dummy" },
    models: { m: { name: "m", tool_call: true, limit: { context: 128000, output: 4096 } } },
  },
};
const config = altairOpenCodeConfig({ providers, model: "deepseek/deepseek-flash", enabledProviders: Object.keys(providers) });
const env = { ...NET_ENV, OPENCODE_CONFIG_CONTENT: JSON.stringify(config), OPENCODE_DISABLE_PROJECT_CONFIG: "1" };
const dataRoot = path.join(out, "oc");
const allEvents = [];

async function runPrompt(client, hub, sessionID, model, text, timeoutMs = 60000) {
  const idle = hub.waitIdle(sessionID, timeoutMs);
  await client.promptAsyncV1(sessionID, wt, { text, agent: "altair", model });
  await idle;
  return allEvents.filter((e) => e.data?.sessionID === sessionID);
}

try {
  const oc = await startOpenCode({ dataRoot, cwd: out, env, logPath: path.join(out, "serve.log") });
  const hub = new EventHub(oc.client, `/event?directory=${encodeURIComponent(wt)}`);
  hub.on((e) => allEvents.push(e));
  await hub.connected;
  try {
    const cat = await oc.client.req("GET", "/config/providers", { query: { directory: wt } });
    const list = Array.isArray(cat.providers) ? cat.providers : Object.values(cat.providers ?? {});
    const pick = (id) => list.find((p) => p.id === id);
    finding("OpenCode の一覧の moonshotai のモデル（設定で足す前からあるか）", Object.keys(pick("moonshotai")?.models ?? {}).filter((m) => /k3|k2/.test(m)));
    finding("組み込みの deepseek-flash の設定", (({ reasoning, interleaved, limit, cost }) => ({ reasoning, interleaved, limit, cost }))(pick("deepseek")?.models?.["deepseek-flash"] ?? {}));

    // 1. プロキシに従うか
    const newSession = (title, providerID, id) => oc.client.createSessionV1({ directory: wt, agent: "altair", model: { providerID, id }, title });
    const s0 = await newSession("プロキシ", "probeinvalid", "m");
    const ev0 = await runPrompt(oc.client, hub, s0.id, { providerID: "probeinvalid", modelID: "m" }, "[scenario:none] こんにちは", 90000);
    const err0 = ev0.filter((e) => e.type === "session.error").map((e) => JSON.stringify(e.data.error).slice(0, 200));
    check("OpenCode のモデルの呼び出しは HTTPS_PROXY に従う（中継のほかへ出ようとするとプロキシに届く）", proxySeen.some((p) => p.method === "CONNECT" && p.url.startsWith("altair-m0-probe.invalid")), { proxySeen, err0 });

    // 2. 組み込みの deepseek の宛先を中継に向ける
    const s1 = await newSession("DeepSeek", "deepseek", "deepseek-flash");
    const ev1 = await runPrompt(oc.client, hub, s1.id, { providerID: "deepseek", modelID: "deepseek-flash" }, "[scenario:deepseek] 試す");
    const dsRows = readJsonl(logPath).filter((r) => r.label === "check-deepseek");
    const dsAgent = mock.requests.filter((r) => r.info.scenario === "deepseek" && r.info.prefixKey.endsWith(":agent"));
    check("V1 で、組み込みの deepseek の baseURL の上書きが効く（中継を通って偽の上流に届く）", dsRows.length >= 2 && dsAgent.length >= 2, { relayRows: dsRows.length, mock: dsAgent.length });
    check("中継の記録の命中・命中なしが上流の usage と同じ", dsRows.every((r) => mock.requests.some((m) => m.info.usage?.prompt_cache_hit_tokens === r.hit && m.info.usage?.prompt_cache_miss_tokens === r.miss)), dsRows.map((r) => [r.hit, r.miss]));
    check("上流には中継の鍵が付き、OpenCode の仮の鍵は届かない", mock.requests.filter((r) => r.info.scenario === "deepseek").every((r) => r.info.authorization === "set"), mock.requests.map((r) => r.info.authorization));
    finding("2 回目の頼みの assistant のメッセージの項目（reasoning_content を返し戻すか）", dsAgent[1]?.info.assistantKeys);
    finding("deepseek に送る項目", dsAgent[0]?.info.bodyKeys);
    check("DeepSeek の作業は session.error なしで終わる", !ev1.some((e) => e.type === "session.error"), ev1.filter((e) => e.type === "session.error").map((e) => e.data.error));

    // 3. 組み込みの moonshotai（Kimi）
    const s2 = await newSession("Kimi", "moonshotai", "kimi-k3.1-pro");
    const ev2 = await runPrompt(oc.client, hub, s2.id, { providerID: "moonshotai", modelID: "kimi-k3.1-pro" }, "[scenario:kimi] 試す");
    const msRows = readJsonl(logPath).filter((r) => r.label === "check-kimi");
    const msAgent = mock.requests.filter((r) => r.info.scenario === "kimi" && r.info.prefixKey.endsWith(":agent"));
    check("moonshotai の baseURL の上書きも効く", msRows.length >= 2 && msAgent.length >= 2, { relayRows: msRows.length });
    check("Kimi の cached_tokens を命中として記録する", msRows.some((r) => r.hit === 2048 && r.miss === 952), msRows.map((r) => [r.hit, r.miss, r.cacheWrite]));
    finding("Kimi に送る temperature と項目", { temperature: msAgent[0]?.info.temperature, keys: msAgent[0]?.info.bodyKeys });
    const kimiTokens = allEvents.filter((e) => e.type === "message.updated" && e.data?.info?.sessionID === s2.id && e.data.info.role === "assistant" && e.data.info.time?.completed).map((e) => e.data.info.tokens);
    finding("Kimi の usage を OpenCode がどう読むか（message.updated の tokens）", kimiTokens.at(-1));
    check("Kimi の作業は session.error なしで終わる", !ev2.some((e) => e.type === "session.error"), ev2.filter((e) => e.type === "session.error").map((e) => e.data.error));

    // 4. 上限：2 回目の呼び出しから 402 → OpenCode はやり直さずに止まる
    relayDs.state.capYen = relayDs.state.spentYen + 1e-9;
    relayDs.state.label = "check-cap";
    const s3 = await newSession("上限", "deepseek", "deepseek-flash");
    const t3 = Date.now();
    const ev3 = await runPrompt(oc.client, hub, s3.id, { providerID: "deepseek", modelID: "deepseek-flash" }, "[scenario:cap] 上限");
    const capRows = readJsonl(logPath).filter((r) => r.label === "check-cap");
    const retries = ev3.filter((e) => e.type === "session.status" && e.data.status?.type === "retry");
    const errors = ev3.filter((e) => e.type === "session.error").map((e) => e.data.error);
    check("上限に達すると 402 で断り、OpenCode はやり直さずに session.error で止まる", capRows.filter((r) => r.event === "cap").length === 1 && retries.length === 0 && JSON.stringify(errors).includes("上限"), { ms: Date.now() - t3, capRows: capRows.map((r) => r.event ?? r.status), errors: JSON.stringify(errors).slice(0, 200) });
  } finally {
    hub.close();
    await oc.stop();
  }

  // 5. 端末の使い方（opencode run）も同じ設定で中継を通るか
  relayDs.state.capYen = undefined;
  relayDs.state.label = "check-run";
  const child = spawn(opencodeBin(), ["run", "--model", "deepseek/deepseek-flash", "[scenario:run] こんにちは"], {
    cwd: wt,
    env: childEnv(path.join(out, "oc-run"), env),
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let stdout = "";
  child.stdout.on("data", (d) => (stdout += d));
  child.stderr.on("data", () => {});
  const code = await new Promise((r) => {
    const t = setTimeout(() => (child.kill(), r("timeout")), 90000);
    child.on("exit", (c) => (clearTimeout(t), r(c)));
  });
  const runRows = readJsonl(logPath).filter((r) => r.label === "check-run");
  check("opencode run（TUI と同じ道）でも、組み込みの deepseek の上書きが効いて中継を通る", code === 0 && runRows.length >= 1 && stdout.includes("run の返事です"), { code, runRows: runRows.length, stdout: stdout.slice(-80) });

  check("モデルの呼び出しは中継を飛ばして api.deepseek.com・api.moonshot.ai へ出ようとしていない", !proxySeen.some((p) => /deepseek|moonshot/i.test(p.url)), proxySeen);
  finding("OpenCode が自分で外へ出ようとした先（プロキシが断った）", [...new Set(proxySeen.map((p) => p.url))]);

  // 6. measure.mjs を偽の上流で 1 回だけ（TUI の代わりに opencode run）
  const mlog = path.join(out, "measure-usage.jsonl");
  const m = spawn(process.execPath, [path.join(here, "measure.mjs"), "--dir", wt, "--upstream", mock.url, "--log", mlog, "--label", "check-measure", "--data-root", path.join(out, "oc-measure"), "--run", "[scenario:run] こんにちは"], {
    cwd: here,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let mout = "";
  m.stdout.on("data", (d) => (mout += d));
  m.stderr.on("data", (d) => (mout += d));
  const mcode = await new Promise((r) => {
    const t = setTimeout(() => (m.kill(), r("timeout")), 120000);
    m.on("exit", (c) => (clearTimeout(t), r(c)));
  });
  const mrows = readJsonl(mlog);
  check("measure.mjs（偽の上流・opencode run）で中継を通って記録と集計が出る", mcode === 0 && mrows.length >= 1 && /命中率/.test(mout) && mout.includes("run の返事です"), { mcode, rows: mrows.length, tail: mout.slice(-200) });
  const raw = fs.readFileSync(logPath, "utf8");
  check("中継の記録に鍵と頼みの中身がない", !/sk-fake|scenario:|git status/.test(raw), raw.length);
} catch (e) {
  summary.error = String(e.stack ?? e);
  console.error("ERROR", e);
} finally {
  await relayDs.close();
  await relayMs.close();
  await mock.close();
  proxy.close();
  summary.proxySeen = proxySeen;
  summary.mockRequests = mock.requests.map((r) => r.info);
  fs.writeFileSync(path.join(out, "events.jsonl"), allEvents.map((e) => JSON.stringify(e)).join("\n"));
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
}
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
