#!/usr/bin/env node
// M0：OpenCode の Web 画面を確かめる（外へは出さない。OpenCode が出ようとした先は proxy.jsonl に記録して断る）。
// 調べること：画面がどこから来るか、パスワードなしで開けるか、画面の JS に閉じていても届く知らせ（service worker・Web Push）の
// 仕組みがあるか（入口から import の先まで全部たどる）、API の道（/doc）。
// 使い方: node probe-web.mjs [出力先] [--keep]
//   --keep：偽のモデルで「終わった会話」と「承認待ちの作業」を 1 つずつ作り、Ctrl+C まで動かしたままにする（shot-web.mjs で撮る）
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { startOpenCode } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";

const PUSH_WORDS = {
  serviceWorker: /serviceworker/i,
  PushManager: /pushmanager/i,
  showNotification: /showNotification/,
  "new Notification": /new Notification\(/,
  requestPermission: /Notification\.requestPermission/,
};
const API_WORDS = ["worktree", "workspace", "memory", "push", "notif", "cost", "budget", "limit", "todo", "share"];

const here = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const keep = args.includes("--keep");
const out = path.resolve(args.find((a) => !a.startsWith("--")) ?? path.join(here, "out", "probe-web"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });

// OpenCode の外への通信はここに来る。記録して断る
const proxySeen = [];
const seeProxy = (entry) => {
  proxySeen.push(entry);
  fs.appendFileSync(path.join(out, "proxy.jsonl"), JSON.stringify(entry) + "\n");
};
const proxy = http.createServer((req, res) => {
  seeProxy({ method: req.method, url: req.url });
  res.writeHead(403);
  res.end();
});
proxy.on("connect", (req, socket) => {
  seeProxy({ method: "CONNECT", url: req.url });
  socket.on("error", () => {});
  socket.end("HTTP/1.1 403 Forbidden\r\n\r\n");
});
proxy.on("clientError", (_e, socket) => socket.destroy());
await new Promise((r) => proxy.listen(0, "127.0.0.1", r));
const proxyUrl = `http://127.0.0.1:${proxy.address().port}`;

// [scenario:ask] なら規則にないコマンドを頼み、承認待ちにする。ほかは文字で答える
const mock = await startMockModel({
  respond: (body) => {
    if (!body.tools?.length) return { text: "試しの作業" };
    const first = JSON.stringify((body.messages ?? []).find((m) => m.role === "user")?.content ?? "");
    const tools = (body.messages ?? []).filter((m) => m.role === "tool").length;
    if (first.includes("[scenario:ask]") && tools === 0) return { toolCalls: [{ name: "bash", args: { command: 'node -e "console.log(1)"', description: "数を出す" } }] };
    return { text: "src/greet.js のあいさつを確かめました。変えるところはありません。" };
  },
});
const { worktree } = makeSampleRepo(out);
const config = altairOpenCodeConfig({
  providers: {
    altairmock: {
      npm: "@ai-sdk/openai-compatible",
      name: "Altair Mock",
      options: { baseURL: mock.url, apiKey: "dummy" },
      models: { "mock-flash": { name: "Mock Flash", tool_call: true, limit: { context: 128000, output: 8192 } } },
    },
  },
  model: "altairmock/mock-flash",
  enabledProviders: ["altairmock"],
});
const env = {
  HTTPS_PROXY: proxyUrl,
  HTTP_PROXY: proxyUrl,
  https_proxy: proxyUrl,
  http_proxy: proxyUrl,
  NO_PROXY: "127.0.0.1,localhost",
  no_proxy: "127.0.0.1,localhost",
  OPENCODE_DISABLE_MODELS_FETCH: "1",
  OPENCODE_CONFIG_CONTENT: JSON.stringify(config),
  OPENCODE_DISABLE_PROJECT_CONFIG: "1",
};
const oc = await startOpenCode({ dataRoot: path.join(out, "oc"), cwd: worktree, env, logPath: path.join(out, "serve.log") });
const auth = "Basic " + Buffer.from(`opencode:${oc.password}`).toString("base64");
const get = (p, withAuth = true) => fetch(oc.url + p, withAuth ? { headers: { authorization: auth } } : {});

// 画面の JS をすべてたどり（入口から import の先まで）、知らせの仕組みの言葉を探す
async function scanAssets() {
  const html = await (await get("/")).text();
  const queue = [...html.matchAll(/(?:src|href)="(\/[^"#?]+)"/g)].map((m) => m[1]);
  const seen = new Set();
  const found = Object.fromEntries(Object.keys(PUSH_WORDS).map((k) => [k, []]));
  // index.html の中に直接書かれた script も見る
  for (const [k, re] of Object.entries(PUSH_WORDS)) if (re.test(html)) found[k].push("/（index.html の中）");
  const inlineScripts = [...html.matchAll(/<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/g)].filter((m) => m[1].trim()).length;
  const notServed = [];
  const notServedKinds = {};
  let scripts = 0;
  let bytes = 0;
  while (queue.length) {
    const p = queue.shift();
    if (seen.has(p)) continue;
    seen.add(p);
    const res = await get(p).catch(() => null);
    const type = res?.headers.get("content-type") ?? "";
    if (!res?.ok || !/javascript|json|manifest/.test(type)) {
      // CSS と、コードの中の別の言葉が .js に見えただけのもの（index.html が返る）はここで落ちる。
      // それ以外（読めなかった JS かもしれないもの）は notServed に残す
      const kind = `${res?.status ?? "err"} ${type.split(";")[0] || "-"}`;
      notServedKinds[kind] = (notServedKinds[kind] ?? 0) + 1;
      if (!/^200 text\/(html|css)$/.test(kind)) notServed.push(`${p} ${kind}`);
      continue;
    }
    const text = await res.text();
    bytes += text.length;
    for (const [k, re] of Object.entries(PUSH_WORDS)) if (re.test(text)) found[k].push(p);
    if (!/javascript/.test(type)) continue;
    scripts++;
    const dir = p.slice(0, p.lastIndexOf("/") + 1);
    for (const m of text.matchAll(/["'`]((?:\.{1,2}\/|\/)?[\w\-/.]*?[\w\-]+\.js)["'`]/g)) {
      const ref = m[1];
      const next = ref.startsWith("/") ? ref : ref.startsWith("assets/") ? "/" + ref : path.posix.normalize(dir + ref);
      if (!seen.has(next)) queue.push(next);
    }
  }
  return { requested: seen.size, scripts, inlineScripts, bytes, found, notServedKinds, notServed: notServed.slice(0, 30), notServedCount: notServed.length };
}

const result = { url: oc.url, pages: {} };
for (const p of ["/", "/index.html", "/doc", `/session?directory=${encodeURIComponent(worktree)}`]) {
  const before = proxySeen.length;
  const res = await get(p).catch((e) => ({ status: 0, error: String(e) }));
  const text = res.text ? await res.text() : "";
  result.pages[p] = { status: res.status, type: res.headers?.get?.("content-type"), head: text.slice(0, 300), proxy: proxySeen.slice(before) };
  result.pages[p].withoutAuth = (await get(p, false).catch(() => null))?.status;
}
result.assets = await scanAssets();
const doc = await (await get("/doc")).json();
const apiPaths = Object.keys(doc.paths ?? {}).sort();
fs.writeFileSync(path.join(out, "api-paths.txt"), apiPaths.join("\n") + "\n");
result.api = { count: apiPaths.length, keywords: Object.fromEntries(API_WORDS.map((w) => [w, apiPaths.filter((p) => p.toLowerCase().includes(w))])) };
result.proxySeen = proxySeen;
fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(result, null, 2));
console.log(JSON.stringify({ assets: result.assets, api: result.api, proxySeen }, null, 2).slice(0, 6000));

if (keep) {
  // 画面に出すもの：終わった会話を 1 つと、承認待ちの作業を 1 つ
  const model = { providerID: "altairmock", modelID: "mock-flash" };
  const s1 = await oc.client.createSessionV1({ directory: worktree, agent: "altair", title: "あいさつを確かめる" });
  await oc.client.promptAsyncV1(s1.id, worktree, { text: "[scenario:chat] src/greet.js のあいさつを確かめて", agent: "altair", model });
  const s2 = await oc.client.createSessionV1({ directory: worktree, agent: "altair", title: "数を出す" });
  await oc.client.promptAsyncV1(s2.id, worktree, { text: "[scenario:ask] node で 1 を出して", agent: "altair", model });
  await new Promise((r) => setTimeout(r, 4000));
  const pending = await oc.client.permissionsV1(worktree).catch((e) => String(e));
  fs.writeFileSync(path.join(out, "server.json"), JSON.stringify({ url: oc.url, auth, worktree, sessions: [s1.id, s2.id], pending }, null, 2));
  console.log(`承認待ち：${JSON.stringify(pending).slice(0, 200)}`);
  console.log(`動かしたまま：${oc.url}（Ctrl+C で止める）`);
  await new Promise(() => {});
}
await oc.stop();
await mock.close();
proxy.close();
