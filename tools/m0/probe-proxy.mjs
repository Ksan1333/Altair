#!/usr/bin/env node
// M0：プロキシーの環境変数（HTTP_PROXY・HTTPS_PROXY）に従うかを、Node の fetch・curl・git で比べる。
// 宛先は名前の引けない altair-proxy-test.invalid。従うものは、ここで立てる記録用のプロキシーに頼みが来る（403 で断る）。
// 従わないものは自分で名前を引いて失敗する（名前の問い合わせのほかは外へ出ない）。
// エージェントのコマンドをプロキシーだけで外へ出さない形にできるかの確かめ（docs/m0/README.md の 1 章）。
// 使い方: node probe-proxy.mjs
import http from "node:http";
import { spawn } from "node:child_process";

const seen = [];
const proxy = http.createServer((req, res) => {
  seen.push(`${req.method} ${req.url}`);
  res.writeHead(403);
  res.end();
});
proxy.on("connect", (req, socket) => {
  seen.push(`CONNECT ${req.url}`);
  socket.on("error", () => {});
  socket.end("HTTP/1.1 403 Forbidden\r\n\r\n");
});
await new Promise((r) => proxy.listen(0, "127.0.0.1", r));
const p = `http://127.0.0.1:${proxy.address().port}`;
const env = { ...process.env, HTTP_PROXY: p, HTTPS_PROXY: p, http_proxy: p, https_proxy: p, NO_PROXY: "", no_proxy: "" };
delete env.NODE_USE_ENV_PROXY;
const target = "http://altair-proxy-test.invalid/x";
const cases = [
  ["Node の fetch", process.execPath, ["-e", `fetch(${JSON.stringify(target)}).then(r=>console.log("status",r.status)).catch(e=>console.log("error",e.cause?.code??e.message))`]],
  ["curl", "curl", ["-s", "-o", "/dev/null", "-w", "%{http_code}", "--max-time", "5", target]],
  ["git", "git", ["ls-remote", target]],
];
// spawnSync だと、待つあいだこのプロセスの中のプロキシーが答えられないので、spawn で待つ
const run = (cmd, args) =>
  new Promise((resolve) => {
    let text = "";
    const child = spawn(cmd, args, { env, windowsHide: true });
    child.stdout.on("data", (d) => (text += d));
    child.stderr.on("data", (d) => (text += d));
    const timer = setTimeout(() => child.kill(), 15000);
    child.on("error", (e) => resolve(String(e)));
    child.on("close", () => (clearTimeout(timer), resolve(text)));
  });
for (const [name, cmd, args] of cases) {
  const before = seen.length;
  const text = await run(cmd, args);
  const hits = seen.slice(before);
  console.log(`${name}: プロキシーに${hits.length ? "従った（" + hits.join(" ") + "）" : "従わなかった"}（${text.trim().split("\n")[0].slice(0, 100)}）`);
}
proxy.close();
console.log(`node ${process.version}`);
