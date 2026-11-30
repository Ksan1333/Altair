// 使った量を記録する中継。OpenCode → 中継（127.0.0.1）→ DeepSeek・Moonshot。
// - 鍵は中継が付ける（OpenCode には渡さない。OpenCode の bash の子から環境変数で読めるため）
// - 記録するのは usage の数・時刻・モデル・状態と、会話を見分けるハッシュだけ。頼みと答えの中身・ヘッダーは書かない
// - capYen に達したら、それからの呼び出しを 402 で断る（OpenCode はやり直さずに止まる）。達する 1 回の分は越える
// - 料金表（pricing.mjs）にないモデルは数えられないので、上流に送らず 400 で断る
// - 上流の残高切れ・鍵の誤り・1 日の上限は state.fatal に覚え、OpenCode には 402 で返す（429 のままだと、
//   OpenCode はやり直しを重ね、比べではモデルの失敗に見えてしまう）
// - OpenCode 1.19.6 は、402 でも本文に「429・500・502・503・504・524」の数字の並びや rate limit・overloaded などの
//   語があるとやり直す（OPENCODE_RETRY_PATTERNS）。なので中継が返す断りの文には、数字と英語の語を入れない
//   （額・上流の状態・上流の文は記録にだけ残す）
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { splitUsage, callCostUsd, toYen, isDeepSeekPeak, PRICES, DEFAULT_YEN_PER_USD } from "./pricing.mjs";

const ALLOWED = [/^\/chat\/completions$/, /^\/models$/];
const PASS_HEADERS = ["content-type", "retry-after", "retry-after-ms"];

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => resolve(Buffer.concat(chunks)));
    req.on("error", reject);
  });
}

/** SSE の文字から、最後に出てきた usage を探す */
export function lastUsageFromSse(text) {
  let usage = null;
  for (const line of text.split(/\r?\n/)) {
    if (!line.startsWith("data:")) continue;
    const data = line.slice(5).trim();
    if (!data || data === "[DONE]") continue;
    try {
      const j = JSON.parse(data);
      if (j.usage) usage = j.usage;
    } catch {
      // 途中で切れた行は読まない
    }
  }
  return usage;
}

/**
 * OpenCode 1.19.6 が「やり直す」と決める文の型（exe の中の一覧を写したもの。状態が 402 でも、本文がこれに合うとやり直す）。
 * 中継の断りの文がこれに合わないことをテストで確かめる。OpenCode の版を上げたら写し直す
 */
export const OPENCODE_RETRY_PATTERNS = [
  /429|500|502|503|504|524/i,
  /rate increased too quickly|rate limit|rate-limit|rate_limit|too many requests/i,
  /overloaded|service unavailable|service_unavailable|service-unavailable|internal error|internal_error|internal server error|server error|server_error|server-error|provider returned error|provider_returned_error|provider-returned-error/i,
  /terminated|fetch failed|failed to fetch|network[-_\s]error|upstream connect|connection error|connection refused|connection lost|socket connection was closed|socket hang up|reset before headers|getaddrinfo|enotfound|eai_again|econnrefused|econnreset|etimedout/i,
  /^timeout$|\b(?:request|response|connection|network|stream|read) (?:timeout|timed out|time out)\b/i,
  /try your request again|retry your request|resource exhausted|resource_exhausted/i,
  /\btry again (?:later|in\b)|\b(?:currently|temporarily) at capacity\b/i,
];

const FATAL_JA = { balance: "残高切れ", auth: "鍵が通らない", "daily-limit": "1 日の上限" };

/**
 * 上流の失敗のうち、待っても直らないもの（モデルの出来とは関係ない）を見分ける。
 * DeepSeek の残高切れは 402。Moonshot の残高切れは 429 などで type が exceeded_current_quota_error になる。
 * @returns {"balance"|"auth"|"daily-limit"|null}
 */
export function classifyUpstreamError(status, text) {
  let type = "";
  let message = String(text ?? "");
  try {
    const e = JSON.parse(text).error ?? {};
    type = String(e.type ?? e.code ?? "");
    message = String(e.message ?? message);
  } catch {
    // 本文が JSON でなければ、文字のまま見る
  }
  if (status === 401) return "auth";
  if (status === 402) return "balance";
  if ((status === 429 || status === 403) && (/quota/i.test(type) || /quota|suspend|balance|billing|insufficient|recharge/i.test(message))) return "balance";
  if (status === 429 && /\bTPD\b|tokens? per day|per day|daily/i.test(message)) return "daily-limit";
  return null;
}

/** 会話を見分ける印。最初の 2 つのメッセージ（指示と最初の頼み）のハッシュ。中身は残さない */
export function conversationKey(messages) {
  return createHash("sha256")
    .update(JSON.stringify((messages ?? []).slice(0, 2)))
    .digest("hex")
    .slice(0, 12);
}

/**
 * @param {object} o
 * @param {string} o.upstream   例："https://api.deepseek.com"・"https://api.moonshot.ai/v1"
 * @param {string} o.provider   料金表の名前の前半（"deepseek"・"moonshotai"）
 * @param {string} o.apiKey     付ける鍵（記録しない）
 * @param {string} o.logPath    JSONL の記録
 * @param {number} [o.capYen]   この中継で使ってよい上限（円）
 * @param {string} [o.label]    記録に付ける名前（測る回・課題の名前など）
 */
export function startUsageRelay({ upstream, provider, apiKey, logPath, capYen, label, rate = DEFAULT_YEN_PER_USD, port = 0, holidays }) {
  fs.mkdirSync(path.dirname(logPath), { recursive: true });
  // label と capYen は動かしている間に変えてよい（課題ごとに名前と上限を変える）
  // fatal：待っても直らない上流の失敗（最初の 1 つ）。lastStatus：最後の上流の状態（つながらなければ 0）
  const state = { spentYen: 0, calls: 0, blocked: 0, unpriced: 0, netErrors: 0, fatal: null, lastStatus: null, label, capYen };
  const write = (rec) => fs.appendFileSync(logPath, JSON.stringify({ time: new Date().toISOString(), label: state.label, provider, ...rec }) + "\n");
  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, "http://relay");
    if (!ALLOWED.some((r) => r.test(url.pathname))) {
      res.writeHead(403, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: `relay: ${url.pathname} は通さない` } }));
      return;
    }
    if (state.capYen !== undefined && state.spentYen >= state.capYen) {
      state.blocked++;
      write({ event: "cap", spentYen: state.spentYen, capYen: state.capYen });
      res.writeHead(402, { "content-type": "application/json" });
      // 額は文に入れない（数字の並びで OpenCode がやり直すことがあるため。額は記録にある）
      res.end(JSON.stringify({ error: { message: "Altair M0: この作業で使ってよい額の上限に達したので止めた（額は Altair の記録にある）", type: "altair_cap" } }));
      return;
    }
    const started = Date.now();
    let body = req.method === "POST" ? await readBody(req) : undefined;
    const meta = {};
    if (body?.length) {
      try {
        const j = JSON.parse(body.toString("utf8"));
        meta.model = j.model;
        meta.stream = Boolean(j.stream);
        meta.agent = Array.isArray(j.tools) && j.tools.length > 0;
        meta.messages = Array.isArray(j.messages) ? j.messages.length : undefined;
        meta.conv = conversationKey(j.messages);
        // 流しの最後に使った量を入れてもらう（OpenCode 1.19.6 は自分で付けるので、ふつうは書き換えない）
        if (j.stream && !j.stream_options?.include_usage) {
          j.stream_options = { ...(j.stream_options ?? {}), include_usage: true };
          body = Buffer.from(JSON.stringify(j));
          meta.addedIncludeUsage = true;
        }
      } catch {
        // 読めない本文は、下の料金表の確かめで断る
      }
    }
    // 料金表にないモデル（と、本文の読めない頼み）は、使った額を数えられず上限を守れないので通さない
    if (url.pathname === "/chat/completions" && !PRICES[`${provider}/${meta.model}`]) {
      state.unpriced++;
      write({ event: "unpriced", model: meta.model ?? null });
      const usable = Object.keys(PRICES).filter((k) => k.startsWith(`${provider}/`)).join("・");
      res.writeHead(400, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: `Altair M0: 料金表にないモデル（${provider}/${meta.model ?? "?"}）は通さない。使えるのは ${usable}`, type: "altair_unpriced" } }));
      return;
    }
    const controller = new AbortController();
    // 頼んだ側が先に切ったら上流も切る（req の close は本文を読み終えたときにも来るので res で見る）
    res.on("close", () => {
      if (!res.writableFinished) controller.abort();
    });
    let upstreamRes;
    try {
      upstreamRes = await fetch(upstream.replace(/\/$/, "") + url.pathname + url.search, {
        method: req.method,
        headers: { "content-type": "application/json", authorization: `Bearer ${apiKey}`, accept: req.headers.accept ?? "*/*" },
        body,
        signal: controller.signal,
      });
    } catch (e) {
      if (!res.writableEnded && !controller.signal.aborted) {
        state.netErrors++;
        state.lastStatus = 0;
      }
      write({ start: new Date(started).toISOString(), ...meta, status: 0, error: String(e.message ?? e).slice(0, 200), ms: Date.now() - started });
      if (!res.headersSent) res.writeHead(502, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: "relay: つながらない" } }));
      return;
    }
    const headers = {};
    for (const h of PASS_HEADERS) {
      const v = upstreamRes.headers.get(h);
      if (v) headers[h] = v;
    }
    state.lastStatus = upstreamRes.status;
    if (upstreamRes.status >= 400) {
      // 失敗の本文は小さいので読み切ってから、待っても直らないものかを見る
      const errText = await upstreamRes.text().catch(() => "");
      const kind = classifyUpstreamError(upstreamRes.status, errText);
      let msg = errText.slice(0, 300);
      try {
        msg = JSON.parse(errText).error?.message?.slice(0, 200) ?? msg;
      } catch {
        // 文字のまま
      }
      if (kind) {
        state.fatal ??= { kind, status: upstreamRes.status, message: msg };
        // 上流の状態と文は入れない（429 や rate limit で OpenCode がやり直すため。どちらも記録にある）
        res.writeHead(402, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: { message: `Altair M0: 上流が断った（${FATAL_JA[kind]}）。待っても直らないので止める`, type: "altair_stop" } }));
      } else {
        res.writeHead(upstreamRes.status, headers);
        res.end(errText);
      }
      if (url.pathname === "/chat/completions") write({ start: new Date(started).toISOString(), ...meta, status: upstreamRes.status, ms: Date.now() - started, error: msg, fatal: kind ?? undefined });
      return;
    }
    res.writeHead(upstreamRes.status, headers);
    const decoder = new TextDecoder();
    let text = "";
    let aborted = false;
    try {
      for await (const chunk of upstreamRes.body ?? []) {
        res.write(chunk);
        text += decoder.decode(chunk, { stream: true });
        // 大きな答えでも、usage は最後の塊にあるので、後ろだけ残す
        if (text.length > 200000) text = text.slice(-100000);
      }
    } catch {
      aborted = true;
    }
    res.end();
    if (url.pathname !== "/chat/completions") return;
    const rec = { start: new Date(started).toISOString(), ...meta, status: upstreamRes.status, ms: Date.now() - started };
    let usage = null;
    if (meta.stream) usage = lastUsageFromSse(text);
    else {
      try {
        usage = JSON.parse(text).usage ?? null;
      } catch {
        usage = null;
      }
    }
    const u = splitUsage(usage);
    if (!u) {
      // 途中で切れた呼び出しは、上流では払っていても数が分からない
      write({ ...rec, aborted: aborted || undefined, usage: null });
      return;
    }
    const key = `${provider}/${meta.model}`;
    const peak = provider === "deepseek" ? isDeepSeekPeak(started, holidays) : null;
    const costUsd = PRICES[key] ? callCostUsd({ model: key, ...u, time: started }, { holidays }) : null;
    if (costUsd !== null) state.spentYen += toYen(costUsd, rate);
    state.calls++;
    write({ ...rec, ...u, peak, costUsd, costYen: costUsd === null ? null : toYen(costUsd, rate), spentYen: state.spentYen, usage });
  });
  return new Promise((resolve) => {
    server.listen(port, "127.0.0.1", () => {
      resolve({
        url: `http://127.0.0.1:${server.address().port}`,
        state,
        close: () =>
          new Promise((r) => {
            server.closeAllConnections?.();
            server.close(() => r());
          }),
      });
    });
  });
}
