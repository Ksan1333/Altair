#!/usr/bin/env node
// アプリのアイコン（docs/design/icons の SVG）から、Tauri の PNG と .ico と、Vega（PWA）のホーム画面の PNG を作る。
//   node tools/make-icons.mjs
// この PC の Edge をヘッドレス（窓なし）で起こし、canvas に SVG を描いて読み取る。外へは通信しない。
// .ico は `tauri icon` と同じ形にする（256 は PNG、それより小さいものは 32 ビットの BMP）。
// 16〜32px には、あれば `*-small.svg`（小さい用の簡単な形）を使う。

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const iconsDir = path.join(root, "docs", "design", "icons");
const outDir = path.join(root, "src-tauri", "icons");
// Vega の manifest のアイコン（案ごとに別の URL。内蔵サーバーが今の案のものを manifest に書く）
const vegaDir = path.join(root, "web", "public", "icons");
const VEGA_SIZES = [192, 512];

const ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 256];
const PNGS = [
  ["32x32.png", 32],
  ["128x128.png", 128],
  ["128x128@2x.png", 256],
];

function svgFor(name, size) {
  const small = path.join(iconsDir, `${name}-small.svg`);
  const file = size <= 32 && fs.existsSync(small) ? small : path.join(iconsDir, `${name}.svg`);
  return fs.readFileSync(file, "utf8");
}

function findEdge() {
  const candidates = [
    process.env.EDGE_PATH,
    path.join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft", "Edge", "Application", "msedge.exe"),
    path.join(process.env.ProgramFiles ?? "C:\\Program Files", "Microsoft", "Edge", "Application", "msedge.exe"),
  ];
  const found = candidates.find((p) => p && fs.existsSync(p));
  if (!found) throw new Error("Edge（msedge.exe）が見つかりません。EDGE_PATH で場所を渡してください");
  return found;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function withHeadlessEdge(fn) {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "altair-icons-"));
  const edge = spawn(
    findEdge(),
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      // 外へ出ないように（127.0.0.1 は既定でプロキシーを通らない）
      "--proxy-server=http://127.0.0.1:9",
      "--no-first-run",
      "--no-default-browser-check",
      "about:blank",
    ],
    { stdio: "ignore", windowsHide: true },
  );
  try {
    const portFile = path.join(profile, "DevToolsActivePort");
    let port;
    for (let i = 0; i < 100 && !port; i++) {
      await sleep(100);
      if (fs.existsSync(portFile)) port = Number(fs.readFileSync(portFile, "utf8").split(/\r?\n/)[0]);
    }
    if (!port) throw new Error("Edge の CDP につながりません");
    const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    const page = targets.find((t) => t.type === "page");
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      ws.onopen = resolve;
      ws.onerror = reject;
    });
    let nextId = 1;
    const pending = new Map();
    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.id && pending.has(msg.id)) {
        pending.get(msg.id)(msg);
        pending.delete(msg.id);
      }
    };
    const send = (method, params = {}) =>
      new Promise((resolve) => {
        const id = nextId++;
        pending.set(id, resolve);
        ws.send(JSON.stringify({ id, method, params }));
      });
    try {
      return await fn(send);
    } finally {
      ws.close();
    }
  } finally {
    edge.kill();
    await sleep(300);
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  }
}

/** ページの中で SVG を size×size に描き、PNG と RGBA（どちらも Base64）を返す */
async function render(send, svg, size) {
  const expr = `(async () => {
    const svg = ${JSON.stringify(svg)}.replace(/width="\\d+" height="\\d+"/, 'width="${size}" height="${size}"');
    const img = new Image();
    img.src = "data:image/svg+xml;base64," + btoa(unescape(encodeURIComponent(svg)));
    await img.decode();
    const c = document.createElement("canvas");
    c.width = c.height = ${size};
    const ctx = c.getContext("2d");
    ctx.drawImage(img, 0, 0, ${size}, ${size});
    const rgba = ctx.getImageData(0, 0, ${size}, ${size}).data;
    let bin = "";
    for (let i = 0; i < rgba.length; i++) bin += String.fromCharCode(rgba[i]);
    return JSON.stringify({ png: c.toDataURL("image/png").split(",")[1], rgba: btoa(bin) });
  })()`;
  const res = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
  if (res.result?.exceptionDetails || !res.result?.result?.value) throw new Error(`描けません（${size}px）: ${JSON.stringify(res.result)}`);
  const v = JSON.parse(res.result.result.value);
  return { png: Buffer.from(v.png, "base64"), rgba: Buffer.from(v.rgba, "base64") };
}

/** 32 ビットの BMP（.ico の中の形。高さは 2 倍、下の行から、最後に 1 ビットのマスク） */
function icoBmp(size, rgba) {
  const maskRow = Math.ceil(size / 32) * 4;
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  header.writeUInt32LE(0, 16);
  header.writeUInt32LE(size * size * 4 + maskRow * size, 20);
  const pixels = Buffer.alloc(size * size * 4);
  const mask = Buffer.alloc(maskRow * size);
  for (let y = 0; y < size; y++) {
    const dstRow = size - 1 - y;
    for (let x = 0; x < size; x++) {
      const s = (y * size + x) * 4;
      const d = (dstRow * size + x) * 4;
      pixels[d] = rgba[s + 2];
      pixels[d + 1] = rgba[s + 1];
      pixels[d + 2] = rgba[s];
      pixels[d + 3] = rgba[s + 3];
      if (rgba[s + 3] === 0) mask[dstRow * maskRow + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return Buffer.concat([header, pixels, mask]);
}

function ico(images) {
  const dir = Buffer.alloc(6 + images.length * 16);
  dir.writeUInt16LE(0, 0);
  dir.writeUInt16LE(1, 2);
  dir.writeUInt16LE(images.length, 4);
  let offset = dir.length;
  images.forEach(({ size, data }, i) => {
    const e = 6 + i * 16;
    dir.writeUInt8(size >= 256 ? 0 : size, e);
    dir.writeUInt8(size >= 256 ? 0 : size, e + 1);
    dir.writeUInt8(0, e + 2);
    dir.writeUInt8(0, e + 3);
    dir.writeUInt16LE(1, e + 4);
    dir.writeUInt16LE(32, e + 6);
    dir.writeUInt32LE(data.length, e + 8);
    dir.writeUInt32LE(offset, e + 12);
    offset += data.length;
  });
  return Buffer.concat([dir, ...images.map((i) => i.data)]);
}

await withHeadlessEdge(async (send) => {
  fs.mkdirSync(outDir, { recursive: true });
  const name = "altair-b";
  const images = [];
  for (const size of ICO_SIZES) {
    const { png, rgba } = await render(send, svgFor(name, size), size);
    images.push({ size, data: size >= 256 ? png : icoBmp(size, rgba) });
  }
  fs.writeFileSync(path.join(outDir, "icon.ico"), ico(images));
  for (const [file, size] of PNGS) {
    const { png } = await render(send, svgFor(name, size), size);
    fs.writeFileSync(path.join(outDir, file), png);
  }
  fs.mkdirSync(vegaDir, { recursive: true });
  // 窓のいちばん上の帯に出す Altair のアイコン（16px で描くので、あれば小さい用の形）
  for (const v of ["a", "b", "c"]) {
    fs.writeFileSync(path.join(vegaDir, `altair-${v}.svg`), svgFor(`altair-${v}`, 16));
  }
  for (const v of ["a", "b", "c"]) {
    for (const size of VEGA_SIZES) {
      const { png } = await render(send, svgFor(`vega-${v}`, size), size);
      fs.writeFileSync(path.join(vegaDir, `vega-${v}-${size}.png`), png);
    }
  }
  console.log(`作りました: ${path.relative(root, vegaDir)}（vega-a・b・c の ${VEGA_SIZES.join("・")}）`);
  console.log(`作りました: ${path.relative(root, outDir)}（icon.ico と ${PNGS.map((p) => p[0]).join("・")}）`);
});
