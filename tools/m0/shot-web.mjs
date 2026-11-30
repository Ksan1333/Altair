#!/usr/bin/env node
// M0：OpenCode の Web 画面をヘッドレスの Edge で開き、画面の文字と写真を残す（窓は出さない）。
// Edge は行き止まりのプロキシーの後ろに置き、画面が 127.0.0.1 のほかへ取りに行こうとした先を external.json に記録する（届かない）。
// 使い方: node probe-web.mjs <出力先> --keep を別に動かしておき、node shot-web.mjs <出力先>/server.json <写真の置き場>
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const [serverFile, outDir] = process.argv.slice(2);
const server = JSON.parse(fs.readFileSync(serverFile, "utf8"));
fs.mkdirSync(outDir, { recursive: true });
const edge = ["C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe"].find((p) => fs.existsSync(p));
if (!edge) throw new Error("Edge が見つからない");
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "altair-edge-"));
// 127.0.0.1 はプロキシーを通らない（Chromium の既定）。ほかはつながらない 127.0.0.1:9 に向かい、届かない
const browser = spawn(edge, ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--proxy-server=http://127.0.0.1:9", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "--remote-allow-origins=*", "about:blank"], { stdio: "ignore", windowsHide: true });
const portFile = path.join(profile, "DevToolsActivePort");
for (let i = 0; i < 100 && !fs.existsSync(portFile); i++) await new Promise((r) => setTimeout(r, 100));
const [port, wsPath] = fs.readFileSync(portFile, "utf8").trim().split("\n");
const ws = new WebSocket(`ws://127.0.0.1:${port}${wsPath}`);
await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = j)));
let nextId = 1;
const pending = new Map();
const listeners = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) {
    const { resolve, reject } = pending.get(msg.id);
    pending.delete(msg.id);
    msg.error ? reject(new Error(JSON.stringify(msg.error))) : resolve(msg.result);
  } else listeners.forEach((l) => l(msg));
};
const send = (method, params = {}, sessionId) =>
  new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
// 画面が 127.0.0.1 のほかへ取りに行こうとした先
const external = new Set();
const loopback = /^(https?|wss?):\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?\//;
listeners.push((msg) => {
  const u = msg.method === "Network.requestWillBeSent" ? msg.params?.request?.url : msg.method === "Network.webSocketCreated" ? msg.params?.url : null;
  if (u && /^(https?|wss?):\/\//.test(u) && !loopback.test(u)) external.add(u);
});
try {
  for (const vp of [
    { name: "pc", width: 1280, height: 800, deviceScaleFactor: 1, mobile: false },
    { name: "phone", width: 390, height: 844, deviceScaleFactor: 2, mobile: true },
  ]) {
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    const { sessionId: s } = await send("Target.attachToTarget", { targetId, flatten: true });
    await send("Network.enable", {}, s);
    await send("Network.setExtraHTTPHeaders", { headers: { Authorization: server.auth } }, s);
    await send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: vp.deviceScaleFactor, mobile: vp.mobile }, s);
    await send("Page.enable", {}, s);
    const visit = async (label, url) => {
      await send("Page.navigate", { url }, s);
      await sleep(5000);
      const { result } = await send("Runtime.evaluate", { expression: "JSON.stringify({ url: location.href, title: document.title, text: document.body.innerText.slice(0, 2500), links: [...document.querySelectorAll('a[href]')].map(a => a.getAttribute('href')).slice(0, 40), buttons: [...document.querySelectorAll('button')].map(b => (b.innerText || b.getAttribute('aria-label') || '').trim()).filter(Boolean).slice(0, 60) })", returnByValue: true }, s);
      const page = JSON.parse(result.value);
      const shot = await send("Page.captureScreenshot", { format: "png" }, s);
      const file = path.join(outDir, `${vp.name}-${label}.png`);
      fs.writeFileSync(file, Buffer.from(shot.data, "base64"));
      results.push({ viewport: vp.name, label, file, ...page });
      return page;
    };
    const home = await visit("home", server.url + "/");
    // 作業の画面を開く。リンクがなければ、フォルダーを base64（URL 用）にした道で直接開く
    const dir = Buffer.from(server.worktree, "utf8").toString("base64url");
    for (const [i, id] of (server.sessions ?? []).entries()) {
      const href = home.links.find((h) => h.includes(id)) ?? `/${dir}/session/${id}`;
      await visit(`session${i + 1}`, new URL(href, server.url).href);
    }
    await send("Target.closeTarget", { targetId });
  }
} finally {
  fs.writeFileSync(path.join(outDir, "pages.json"), JSON.stringify(results, null, 2));
  fs.writeFileSync(path.join(outDir, "external.json"), JSON.stringify([...external], null, 2));
  ws.close();
  browser.kill();
  await sleep(500);
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
for (const r of results) console.log(`== ${r.viewport} ${r.label} ${r.url}\n${r.text.slice(0, 600)}\nbuttons: ${r.buttons.join(" | ").slice(0, 400)}\nlinks: ${r.links.join(" ").slice(0, 300)}`);
console.log(`== 画面が 127.0.0.1 のほかへ取りに行こうとした先：${external.size} 件\n${[...external].join("\n")}`);
