// 偽のモデル。OpenAI 形式の /v1/chat/completions に答え、usage は DeepSeek の形
// （prompt_cache_hit_tokens・prompt_cache_miss_tokens・prompt_tokens_details.cached_tokens）で返す。
// 鍵もお金も使わずに、OpenCode の承認・出来事・使った量の流れを確かめるためのもの。
import http from "node:http";
import { createHash } from "node:crypto";

/** 文字列のおおよそのトークン数（UTF-8 のバイト数 / 4）。本物の数ではない */
export function estimateTokens(text) {
  return Math.ceil(Buffer.byteLength(text, "utf8") / 4);
}

export function commonPrefixLength(a, b) {
  const n = Math.min(a.length, b.length);
  let i = 0;
  while (i < n && a.charCodeAt(i) === b.charCodeAt(i)) i++;
  return i;
}

const sha = (text) => createHash("sha256").update(text).digest("hex").slice(0, 12);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
    req.on("error", reject);
  });
}

function sendJson(res, status, value) {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(value));
}

/** 中身を文字にした一続き（キャッシュの前方一致を見るため）。ツールの定義が先、会話があと */
function serializeRequest(body) {
  return JSON.stringify({ tools: body.tools ?? [], messages: body.messages ?? [] });
}

function systemText(body) {
  return (body.messages ?? [])
    .filter((m) => m.role === "system")
    .map((m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content)))
    .join("\n");
}

/**
 * DeepSeek の形の usage を作る。命中は「前の頼みと同じ先頭」を 64 トークン単位で切り捨てた数。
 * 本物の DeepSeek の命中の決まりとは違う（M0 の配線の確かめ用）。
 */
export function deepseekUsage({ promptTokens, hitTokens, completionTokens, reasoningTokens = 0 }) {
  const hit = Math.min(hitTokens, promptTokens);
  const miss = promptTokens - hit;
  return {
    prompt_tokens: promptTokens,
    completion_tokens: completionTokens,
    total_tokens: promptTokens + completionTokens,
    prompt_tokens_details: { cached_tokens: hit },
    prompt_cache_hit_tokens: hit,
    prompt_cache_miss_tokens: miss,
    completion_tokens_details: { reasoning_tokens: reasoningTokens },
  };
}

/**
 * 偽のモデルを立てる。
 * @param {object} o
 * @param {(body: object, ctx: object) => Promise<object>|object} o.respond
 *   返す中身を決める。{ text?, reasoning?, toolCalls?: [{name, args}], chunkDelayMs?, status?, error?, usage? }
 * @param {number} [o.port]
 */
export function startMockModel({ respond, port = 0, host = "127.0.0.1", prefixKey = (body) => (body.tools?.length ? "agent" : "aux") }) {
  const requests = [];
  // 前の頼みとの同じ先頭は、種類（prefixKey）ごとに比べる（題名づけなどが間に入っても崩れないように）
  const previousByKey = new Map();
  let callSeq = 0;
  const server = http.createServer(async (req, res) => {
    try {
      if (req.method === "GET" && /\/models$/.test(req.url)) {
        sendJson(res, 200, { object: "list", data: [{ id: "deepseek-flash", object: "model" }] });
        return;
      }
      if (req.method !== "POST" || !/\/chat\/completions$/.test(req.url)) {
        sendJson(res, 404, { error: { message: `not found: ${req.method} ${req.url}` } });
        return;
      }
      const raw = await readBody(req);
      const body = JSON.parse(raw);
      const serialized = serializeRequest(body);
      const key = prefixKey(body);
      const prefixChars = commonPrefixLength(previousByKey.get(key) ?? "", serialized);
      previousByKey.set(key, serialized);
      const promptTokens = estimateTokens(serialized);
      const hitTokens = Math.floor(estimateTokens(serialized.slice(0, prefixChars)) / 64) * 64;
      const info = {
        index: requests.length,
        time: new Date().toISOString(),
        path: req.url,
        prefixKey: key,
        model: body.model,
        stream: Boolean(body.stream),
        streamOptions: body.stream_options ?? null,
        authorization: req.headers.authorization ? "set" : "none",
        messageCount: (body.messages ?? []).length,
        roles: (body.messages ?? []).map((m) => m.role).join(","),
        toolNames: (body.tools ?? []).map((t) => t.function?.name),
        toolsHash: sha(JSON.stringify(body.tools ?? [])),
        systemHash: sha(systemText(body)),
        systemChars: systemText(body).length,
        promptChars: serialized.length,
        prefixChars,
        estimatedPromptTokens: promptTokens,
        extraKeys: Object.keys(body).filter((k) => !["model", "messages", "tools", "stream", "stream_options"].includes(k)),
      };
      requests.push({ info, body });
      const plan = (await respond(body, { index: info.index, info, requests })) ?? { text: "ok" };
      if (plan.status && plan.status >= 400) {
        sendJson(res, plan.status, { error: { message: plan.error ?? "mock error", type: "mock" } });
        return;
      }
      const toolCalls = (plan.toolCalls ?? []).map((tc, i) => ({
        id: tc.id ?? `call_${++callSeq}_${i}`,
        name: tc.name,
        args: tc.args ?? {},
      }));
      const completionText = (plan.reasoning ?? "") + (plan.text ?? "") + toolCalls.map((t) => JSON.stringify(t.args)).join("");
      const usage =
        plan.usage ??
        deepseekUsage({
          promptTokens,
          hitTokens,
          completionTokens: Math.max(1, estimateTokens(completionText)),
          reasoningTokens: plan.reasoning ? estimateTokens(plan.reasoning) : 0,
        });
      info.usage = usage;
      const finish = toolCalls.length ? "tool_calls" : "stop";
      const id = `mock-${info.index}`;
      const created = Math.floor(Date.now() / 1000);
      if (!body.stream) {
        sendJson(res, 200, {
          id,
          object: "chat.completion",
          created,
          model: body.model,
          choices: [
            {
              index: 0,
              message: {
                role: "assistant",
                content: plan.text ?? "",
                ...(plan.reasoning ? { reasoning_content: plan.reasoning } : {}),
                ...(toolCalls.length
                  ? { tool_calls: toolCalls.map((t) => ({ id: t.id, type: "function", function: { name: t.name, arguments: JSON.stringify(t.args) } })) }
                  : {}),
              },
              logprobs: null,
              finish_reason: finish,
            },
          ],
          usage,
        });
        return;
      }
      let closed = false;
      res.on("close", () => (closed = true));
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", connection: "keep-alive" });
      const delay = plan.chunkDelayMs ?? 0;
      const send = async (delta, finishReason = null, extra = {}) => {
        if (closed) return false;
        res.write(
          "data: " +
            JSON.stringify({ id, object: "chat.completion.chunk", created, model: body.model, choices: [{ index: 0, delta, logprobs: null, finish_reason: finishReason }], ...extra }) +
            "\n\n",
        );
        if (delay) await sleep(delay);
        return !closed;
      };
      await send({ role: "assistant", content: "" });
      if (plan.reasoning) await send({ reasoning_content: plan.reasoning });
      for (const piece of (plan.text ?? "").match(/[\s\S]{1,24}/g) ?? []) {
        if (!(await send({ content: piece }))) break;
      }
      for (const [i, t] of toolCalls.entries()) {
        await send({ tool_calls: [{ index: i, id: t.id, type: "function", function: { name: t.name, arguments: "" } }] });
        await send({ tool_calls: [{ index: i, function: { arguments: JSON.stringify(t.args) } }] });
      }
      if (closed) {
        info.aborted = true;
        return;
      }
      // DeepSeek と同じく、最後の塊に finish_reason と usage を入れる
      await send({ content: "" }, finish, { usage });
      res.write("data: [DONE]\n\n");
      res.end();
    } catch (error) {
      if (!res.headersSent) sendJson(res, 500, { error: { message: String(error) } });
      else res.end();
    }
  });
  return new Promise((resolve) => {
    server.listen(port, host, () => {
      const address = server.address();
      resolve({
        url: `http://${host}:${address.port}/v1`,
        port: address.port,
        requests,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}
