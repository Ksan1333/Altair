#!/usr/bin/env node
// M3-0：声の部品を、決めた版・決めたハッシュで <ホーム>\Altair\voice に置く。もう置いてあれば何もしない。
// 置くもの：whisper.cpp（CPU と CUDA の版）・kotoba-whisper-v2.0 の q5_0・Silero VAD（whisper.cpp 用）・VOICEVOX エンジン（CPU）
// 使い方（Git Bash）： node tools/m3/setup-voice.mjs [--voice <置き場所>] [--keep-downloads]
// 取ってきたものは voice\_dl に置き、ハッシュが合わなければ展開せずに止める。展開には Windows の tar.exe と 7z（scoop）を使う。
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: { voice: { type: "string" }, "keep-downloads": { type: "boolean", default: false } },
});
const home = process.env.KSANHUB_HOME || path.join(os.homedir(), ".ksanhub");
const voice = values.voice || path.join(home, "Altair", "voice");
const dl = path.join(voice, "_dl");

const WHISPER = "b5907";
const VOICEVOX = "0.26.2";
const GH = "https://github.com";
const HF = "https://huggingface.co";
// 公式のハッシュ（GitHub の Release の digest・Hugging Face の LFS の oid）と照らした値
const PARTS = [
  { file: "whisper-bin-x64.zip", url: `${GH}/ggml-org/whisper.cpp/releases/download/${WHISPER}/whisper-bin-x64.zip`,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b", unzipTo: "whisper/x64", inner: "Release" },
  { file: "whisper-bin-win-cuda-12.4.0-x64.zip", url: `${GH}/ggml-org/whisper.cpp/releases/download/${WHISPER}/whisper-bin-win-cuda-12.4.0-x64.zip`,
    sha256: "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039", unzipTo: "whisper/cuda", inner: "Release" },
  { file: "ggml-kotoba-whisper-v2.0-q5_0.bin", url: `${HF}/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0-q5_0.bin`,
    sha256: "4a3b92192b5d3578ff854a5876213e2e27af0c2d357492c2d14271e82c303658", copyTo: "models" },
  { file: "ggml-silero-v6.2.0.bin", url: `${HF}/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin`,
    sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987", copyTo: "models" },
  { file: `voicevox_engine-windows-cpu-${VOICEVOX}.7z.001`, url: `${GH}/VOICEVOX/voicevox_engine/releases/download/${VOICEVOX}/voicevox_engine-windows-cpu-${VOICEVOX}.7z.001`,
    sha256: "55824ce0267a121c5d8f47c7d5d82a08b5c072f8417fddd20dc4096ac47aeaaa", sevenZipTo: "voicevox", inner: "windows-cpu" },
];
const STAMP = path.join(voice, "installed.json");
const want = { whisper: WHISPER, voicevox: VOICEVOX, files: PARTS.map((p) => p.sha256) };

function sha256(file) {
  const h = crypto.createHash("sha256");
  const fd = fs.openSync(file, "r");
  const buf = Buffer.alloc(1 << 20);
  for (let n; (n = fs.readSync(fd, buf, 0, buf.length, null)) > 0; ) h.update(buf.subarray(0, n));
  fs.closeSync(fd);
  return h.digest("hex");
}

async function fetchTo(url, file) {
  const r = await fetch(url, { redirect: "follow" });
  if (!r.ok) throw new Error(`取れない（${r.status}）: ${url}`);
  await pipeline(Readable.fromWeb(r.body), fs.createWriteStream(file + ".part"));
  fs.renameSync(file + ".part", file);
}

// 展開は一時のフォルダーに出し、中の 1 つのフォルダー（inner）を置き場所へ動かす
function extract(part, src) {
  const dest = path.join(voice, part.unzipTo || part.sevenZipTo);
  const tmp = path.join(dl, `_x-${path.basename(dest)}`);
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  if (part.unzipTo) execFileSync(path.join(process.env.SystemRoot || "C:\\Windows", "System32", "tar.exe"), ["-xf", src, "-C", tmp]);
  else execFileSync("7z", ["x", "-y", `-o${tmp}`, src], { stdio: "ignore" });
  fs.rmSync(dest, { recursive: true, force: true });
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.renameSync(path.join(tmp, part.inner), dest);
  fs.rmSync(tmp, { recursive: true, force: true });
}

if (fs.existsSync(STAMP) && JSON.stringify(JSON.parse(fs.readFileSync(STAMP, "utf8"))) === JSON.stringify(want)) {
  console.log(`もう置いてある: ${voice}`);
  process.exit(0);
}
fs.mkdirSync(dl, { recursive: true });
for (const part of PARTS) {
  const src = path.join(dl, part.file);
  if (!fs.existsSync(src) || sha256(src) !== part.sha256) {
    console.log(`取る: ${part.file}`);
    await fetchTo(part.url, src);
  }
  const got = sha256(src);
  if (got !== part.sha256) throw new Error(`ハッシュが合わない: ${part.file}（${got}）`);
  if (part.copyTo) {
    fs.mkdirSync(path.join(voice, part.copyTo), { recursive: true });
    fs.copyFileSync(src, path.join(voice, part.copyTo, part.file));
  } else {
    console.log(`展開: ${part.file}`);
    extract(part, src);
  }
}
fs.writeFileSync(STAMP, JSON.stringify(want));
if (!values["keep-downloads"]) fs.rmSync(dl, { recursive: true, force: true });
console.log(`置いた: ${voice}`);
