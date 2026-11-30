import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { startUsageRelay, classifyUpstreamError, OPENCODE_RETRY_PATTERNS } from "../lib/usage-relay.mjs";
import { readJsonl } from "../lib/report.mjs";

const RELAY_KEY = "sk-relay-test-0000";
const MARKER = "PROMPT_CONTENT_MARKER";

/** 偽の DeepSeek。頼みを記録し、流しの最後に usage を入れて答える。最後の発言が "busy" なら 429、"slow" ならゆっくり流す */
async function fakeUpstream() {
  const seen = [];
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", async () => {
      const body = raw ? JSON.parse(raw) : {};
      const rec = { path: req.url, authorization: req.headers.authorization, body, closedEarly: false };
      seen.push(rec);
      res.on("close", () => {
        if (!res.writableFinished) rec.closedEarly = true;
      });
      const mode = body.messages?.at(-1)?.content;
      // 失敗の筋書き（本文の形は DeepSeek・Moonshot の説明書の形をまねた架空のもの）
      const fail = {
        busy: [429, { message: "Rate limit reached (fake)" }],
        broke: [402, { message: "Insufficient Balance", type: "unknown_error" }],
        quota: [429, { message: "Your account is suspended, please check your plan and billing details (fake)", type: "exceeded_current_quota_error" }],
        tpd: [429, { message: "Your account reached organization max TPD rate limit (fake)", type: "rate_limit_reached_error" }],
        badkey: [401, { message: "Invalid Authentication", type: "invalid_authentication_error" }],
      }[mode];
      if (fail) {
        res.writeHead(fail[0], { "content-type": "application/json", "retry-after": "3" });
        res.end(JSON.stringify({ error: fail[1] }));
        return;
      }
      const usage = { prompt_tokens: 1000, completion_tokens: 20, prompt_cache_hit_tokens: 896, prompt_cache_miss_tokens: 104 };
      if (!body.stream) {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(JSON.stringify({ choices: [{ message: { role: "assistant", content: "ok" } }], usage }));
        return;
      }
      res.writeHead(200, { "content-type": "text/event-stream" });
      const n = mode === "slow" ? 20 : 3;
      for (let i = 0; i < n && !res.destroyed; i++) {
        res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: `part${i} ` } }] })}\n\n`);
        await new Promise((r) => setTimeout(r, mode === "slow" ? 100 : 5));
      }
      if (res.destroyed) return;
      if (body.stream_options?.include_usage) res.write(`data: ${JSON.stringify({ choices: [], usage })}\n\n`);
      res.end("data: [DONE]\n\n");
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}`, seen, close: () => new Promise((r) => (server.closeAllConnections(), server.close(r))) };
}

function tmpLog() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "altair-relay-"));
  return path.join(dir, "usage.jsonl");
}

const chat = (relay, body, opts = {}) =>
  fetch(`${relay.url}/chat/completions`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: "Bearer dummy-from-opencode" },
    body: JSON.stringify(body),
    ...opts,
  });

test("中継：鍵を付け替えて流し、使った量だけを記録する（中身と鍵は残さない）", async () => {
  const up = await fakeUpstream();
  const logPath = tmpLog();
  const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath, label: "unit" });
  try {
    const res = await chat(relay, {
      model: "deepseek-flash",
      stream: true,
      stream_options: { include_usage: true },
      messages: [{ role: "system", content: MARKER }, { role: "user", content: MARKER }],
      tools: [{ type: "function", function: { name: "bash" } }],
    });
    const text = await res.text();
    assert.equal(res.status, 200);
    assert.match(text, /part0 [\s\S]*\[DONE\]/);
    assert.equal(up.seen[0].authorization, `Bearer ${RELAY_KEY}`);
    const [r] = readJsonl(logPath);
    assert.equal(r.hit, 896);
    assert.equal(r.miss, 104);
    assert.equal(r.output, 20);
    assert.equal(r.agent, true);
    assert.equal(r.messages, 2);
    assert.match(r.conv, /^[0-9a-f]{12}$/);
    assert.equal(r.label, "unit");
    assert.equal(typeof r.peak, "boolean");
    assert.ok(r.costYen > 0);
    const raw = fs.readFileSync(logPath, "utf8");
    assert.ok(!raw.includes(MARKER), "頼みの中身が記録に残った");
    assert.ok(!raw.includes(RELAY_KEY), "鍵が記録に残った");
    assert.ok(!raw.includes("dummy-from-opencode"));
  } finally {
    await relay.close();
    await up.close();
  }
});

test("中継：include_usage がない流しには足す。止める道・失敗・上限", async () => {
  const up = await fakeUpstream();
  const logPath = tmpLog();
  const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath, capYen: 1e-9 });
  try {
    // 1. include_usage を足す
    await (await chat(relay, { model: "deepseek-flash", stream: true, messages: [{ role: "user", content: "a" }] })).text();
    assert.equal(up.seen[0].body.stream_options.include_usage, true);
    assert.equal(readJsonl(logPath)[0].addedIncludeUsage, true);
    // 2. 通さない道
    const denied = await fetch(`${relay.url}/user/balance`);
    assert.equal(denied.status, 403);
    assert.equal(up.seen.length, 1);
    // 3. 上限：1 回目で超えたので、次からは 402 で上流に行かない
    const capped = await chat(relay, { model: "deepseek-flash", messages: [{ role: "user", content: "b" }] });
    assert.equal(capped.status, 402);
    assert.match((await capped.json()).error.message, /上限/);
    assert.equal(up.seen.length, 1);
    assert.equal(readJsonl(logPath).at(-1).event, "cap");
  } finally {
    await relay.close();
  }
  // 4. 上流の失敗はそのまま返し、retry-after も渡す
  const relay2 = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath });
  try {
    const busy = await chat(relay2, { model: "deepseek-flash", messages: [{ role: "user", content: "busy" }] });
    assert.equal(busy.status, 429);
    assert.equal(busy.headers.get("retry-after"), "3");
    await busy.text();
    const last = readJsonl(logPath).at(-1);
    assert.equal(last.status, 429);
    assert.match(last.error, /Rate limit/);
  } finally {
    await relay2.close();
    await up.close();
  }
});

test("中継：料金表にないモデルと読めない本文は、上流に送らず 400 で断る", async () => {
  const up = await fakeUpstream();
  const logPath = tmpLog();
  const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath });
  try {
    const res = await chat(relay, { model: "deepseek-unknown", messages: [{ role: "user", content: "d" }] });
    assert.equal(res.status, 400);
    const err = (await res.json()).error;
    assert.equal(err.type, "altair_unpriced");
    assert.match(err.message, /deepseek\/deepseek-flash/);
    const broken = await fetch(`${relay.url}/chat/completions`, { method: "POST", headers: { "content-type": "application/json" }, body: "{" });
    assert.equal(broken.status, 400);
    await broken.text();
    assert.equal(up.seen.length, 0);
    assert.equal(relay.state.unpriced, 2);
    assert.equal(relay.state.blocked, 0); // 上限で止めた数とは分ける
    assert.deepEqual(readJsonl(logPath).map((r) => r.event), ["unpriced", "unpriced"]);
    // 料金表にあるモデルは通す
    const okRes = await chat(relay, { model: "deepseek-flash", messages: [{ role: "user", content: "e" }] });
    assert.equal(okRes.status, 200);
    await okRes.text();
    assert.equal(up.seen.length, 1);
  } finally {
    await relay.close();
    await up.close();
  }
});

test("中継：頼んだ側が途中で切ったら、上流も切る（読み終えただけでは切らない）", async () => {
  const up = await fakeUpstream();
  const logPath = tmpLog();
  const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath });
  try {
    const ac = new AbortController();
    const res = await chat(relay, { model: "deepseek-flash", stream: true, stream_options: { include_usage: true }, messages: [{ role: "user", content: "slow" }] }, { signal: ac.signal });
    const reader = res.body.getReader();
    await reader.read();
    ac.abort();
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(up.seen[0].closedEarly, true);
    const last = readJsonl(logPath).at(-1);
    assert.equal(last.usage, null);
  } finally {
    await relay.close();
    await up.close();
  }
});

test("中継の上限の断り：額が 500 円・502.4 円のような数でも、OpenCode がやり直す文の型に合わない", async () => {
  const up = await fakeUpstream();
  const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath: tmpLog(), capYen: 500 });
  try {
    relay.state.spentYen = 502.4;
    const res = await chat(relay, { model: "deepseek-flash", messages: [{ role: "user", content: "x" }] });
    assert.equal(res.status, 402);
    const text = await res.text();
    assert.match(JSON.parse(text).error.message, /上限/);
    assert.ok(!OPENCODE_RETRY_PATTERNS.some((p) => p.test(text)), text);
    assert.equal(up.seen.length, 0);
    // 写した型そのものは働く（前の文の「上限 0.32172314500000004 円」は 500 を含むのでやり直された）
    assert.ok(OPENCODE_RETRY_PATTERNS[0].test("上限 0.32172314500000004 円"));
  } finally {
    await relay.close();
    await up.close();
  }
});

test("上流の失敗の見分け：残高切れ・鍵の誤り・1 日の上限だけを、待っても直らないものとする", () => {
  const body = (message, type) => JSON.stringify({ error: { message, type } });
  assert.equal(classifyUpstreamError(402, body("Insufficient Balance", "unknown_error")), "balance");
  assert.equal(classifyUpstreamError(429, body("Your account is suspended, please check your plan and billing details", "exceeded_current_quota_error")), "balance");
  assert.equal(classifyUpstreamError(403, body("insufficient balance")), "balance");
  assert.equal(classifyUpstreamError(401, body("Invalid Authentication")), "auth");
  assert.equal(classifyUpstreamError(429, body("Your account reached organization max TPD rate limit")), "daily-limit");
  // 1 分ごとの上限や混雑は、待てば直るので見分けない（OpenCode がやり直す）
  assert.equal(classifyUpstreamError(429, body("Your account reached max RPM: 3, please try again after 1 seconds", "rate_limit_reached_error")), null);
  assert.equal(classifyUpstreamError(429, body("The engine is currently overloaded", "engine_overloaded_error")), null);
  assert.equal(classifyUpstreamError(500, "<html>bad gateway</html>"), null);
  assert.equal(classifyUpstreamError(400, body("context length exceeded")), null);
});

test("中継：待っても直らない上流の失敗は覚えて 402 で返す。ほかの 429 はそのまま。つながらないのは数える", async () => {
  const up = await fakeUpstream();
  const logPath = tmpLog();
  const ask = async (relay, content) => {
    const res = await chat(relay, { model: "deepseek-flash", messages: [{ role: "user", content }] });
    return { status: res.status, body: await res.json() };
  };
  try {
    for (const [mode, kind, status] of [
      ["broke", "balance", 402],
      ["quota", "balance", 429],
      ["tpd", "daily-limit", 429],
      ["badkey", "auth", 401],
    ]) {
      const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath });
      try {
        const r = await ask(relay, mode);
        assert.equal(r.status, 402, mode);
        assert.equal(r.body.error.type, "altair_stop");
        assert.match(r.body.error.message, { balance: /残高切れ/, auth: /鍵が通らない/, "daily-limit": /1 日の上限/ }[kind]);
        // 上流の状態と文は OpenCode に返さない（429・rate limit で OpenCode がやり直すため）
        assert.ok(!OPENCODE_RETRY_PATTERNS.some((p) => p.test(JSON.stringify(r.body))), JSON.stringify(r.body));
        assert.deepEqual({ kind: relay.state.fatal.kind, status: relay.state.fatal.status }, { kind, status });
        assert.equal(relay.state.lastStatus, status);
        const last = readJsonl(logPath).at(-1);
        assert.equal(last.fatal, kind);
        assert.equal(last.status, status);
        assert.ok(!JSON.stringify(last).includes(RELAY_KEY));
      } finally {
        await relay.close();
      }
    }
    // 1 分ごとの上限（busy）はそのまま 429 で返し、fatal にしない
    const relay = await startUsageRelay({ upstream: up.url, provider: "deepseek", apiKey: RELAY_KEY, logPath });
    try {
      const r = await ask(relay, "busy");
      assert.equal(r.status, 429);
      assert.equal(relay.state.fatal, null);
      assert.equal(relay.state.lastStatus, 429);
      // 通ったあとは lastStatus が 200 に戻る
      await ask(relay, "ok");
      assert.equal(relay.state.lastStatus, 200);
      assert.equal(relay.state.netErrors, 0);
    } finally {
      await relay.close();
    }
  } finally {
    await up.close();
  }
  // つながらない上流（閉じた番号）は netErrors に数え、lastStatus は 0
  const dead = await startUsageRelay({ upstream: "http://127.0.0.1:9", provider: "deepseek", apiKey: RELAY_KEY, logPath });
  try {
    const res = await chat(dead, { model: "deepseek-flash", messages: [{ role: "user", content: "x" }] });
    assert.equal(res.status, 502);
    await res.text();
    assert.equal(dead.state.netErrors, 1);
    assert.equal(dead.state.lastStatus, 0);
    assert.equal(dead.state.fatal, null);
  } finally {
    await dead.close();
  }
});
