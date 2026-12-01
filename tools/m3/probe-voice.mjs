#!/usr/bin/env node
// M3-0：声の部品（whisper.cpp と VOICEVOX エンジン）をこの PC の CPU で動かし、速さと聞き取りの正しさを測る。
// 外の AI には何も送らない（どちらも 127.0.0.1 で動かす）。窓は出さない。
// 使い方（Git Bash）:
//   node tools/m3/probe-voice.mjs [--voice <声の部品の場所>] [--whisper x64|blas] [--threads 6] [--rounds 3] [--out <結果の JSON>]
//   声の部品の場所の既定は <KSANHUB_HOME か %USERPROFILE%\.ksanhub>\Altair\voice。中身は docs/m3/results.md の「置き場所」。
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: {
    voice: { type: "string" },
    whisper: { type: "string", default: "x64" },
    model: { type: "string", default: "ggml-kotoba-whisper-v2.0-q5_0.bin" },
    threads: { type: "string", default: String(Math.min(6, os.cpus().length)) },
    speaker: { type: "string", default: "3" },
    rounds: { type: "string", default: "3" },
    out: { type: "string" },
    // whisper-server に足す引数（例：--whisper-args="--audio-ctx 768"。= でつなぐ）。GPU の版（cuda）では -ng を付けなければ GPU で動く
    "whisper-args": { type: "string", default: "" },
  },
});

const home = process.env.KSANHUB_HOME || path.join(os.homedir(), ".ksanhub");
const voiceDir = values.voice || path.join(home, "Altair", "voice");
const whisperDir = path.join(voiceDir, "whisper", values.whisper);
const modelPath = path.join(voiceDir, "models", values.model);
const voicevoxDir = path.join(voiceDir, "voicevox");
const work = fs.mkdtempSync(path.join(os.tmpdir(), "altair-m3-"));
const VV = "http://127.0.0.1:50021";
const WH = "http://127.0.0.1:8178";
const rounds = Number(values.rounds);

// 架空の頼みごと（実在の人・端末の名前は使わない）
const SENTENCES = [
  "今日の作業はあと三件残っています。",
  "ビルドが終わったら知らせてください。",
  "明日の朝九時に、支出のまとめを読み上げて。",
  "テストが二回落ちたので、止めて待っています。",
  "このリポジトリの説明書を短く直してほしい。",
  "設定の画面に、声の速さを選べる欄を足してください。それから、終わったら確認のコマンドを回して結果を教えて。",
];

const procs = [];
const cleanup = () => { for (const p of procs) try { p.kill(); } catch {} };
process.on("exit", cleanup);
process.on("SIGINT", () => { cleanup(); process.exit(130); });

const ms = (t0) => Math.round(performance.now() - t0);
const median = (xs) => { const s = [...xs].sort((a, b) => a - b); return s.length ? s[Math.floor((s.length - 1) / 2)] : NaN; };

function start(exe, args, cwd) {
  if (!fs.existsSync(exe)) throw new Error(`見つからない: ${exe}`);
  const p = spawn(exe, args, { cwd, stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
  let log = "";
  p.stdout.on("data", (d) => { log += d; });
  p.stderr.on("data", (d) => { log += d; });
  p.log = () => log;
  procs.push(p);
  return p;
}

async function waitUp(url, p, limitMs) {
  const t0 = performance.now();
  for (;;) {
    if (p.exitCode !== null) throw new Error(`起動に失敗: ${p.log().slice(-800)}`);
    try { const r = await fetch(url); if (r.ok || r.status === 404) return ms(t0); } catch {}
    if (performance.now() - t0 > limitMs) throw new Error(`起動を待ちきれない: ${url}`);
    await new Promise((r) => setTimeout(r, 200));
  }
}

async function synth(text, speaker) {
  const t0 = performance.now();
  const q = await fetch(`${VV}/audio_query?speaker=${speaker}&text=${encodeURIComponent(text)}`, { method: "POST" });
  if (!q.ok) throw new Error(`audio_query ${q.status}`);
  const query = await q.json();
  const tq = ms(t0);
  const s = await fetch(`${VV}/synthesis?speaker=${speaker}`, {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(query),
  });
  if (!s.ok) throw new Error(`synthesis ${s.status}`);
  const wav = Buffer.from(await s.arrayBuffer());
  // 24kHz・16bit・モノラルの WAV（先頭 44 バイト）
  const audioSec = (wav.length - 44) / (query.outputSamplingRate * 2 * (query.outputStereo ? 2 : 1));
  return { wav, queryMs: tq, totalMs: ms(t0), audioSec };
}

async function transcribe(wavPath) {
  const fd = new FormData();
  fd.append("file", new Blob([fs.readFileSync(wavPath)], { type: "audio/wav" }), "a.wav");
  fd.append("response_format", "json");
  fd.append("temperature", "0");
  const t0 = performance.now();
  const r = await fetch(`${WH}/inference`, { method: "POST", body: fd });
  if (!r.ok) throw new Error(`inference ${r.status}: ${await r.text()}`);
  const j = await r.json();
  return { text: String(j.text || "").trim(), ms: ms(t0) };
}

// 句読点と空白を除いて、文字の誤り率（編集距離 / 元の長さ）を出す
const norm = (s) => s.replace(/[\s、。，．,.!?！？「」]/g, "");
function cer(ref, hyp) {
  const a = [...norm(ref)], b = [...norm(hyp)];
  const d = Array.from({ length: a.length + 1 }, (_, i) => [i, ...Array(b.length).fill(0)]);
  for (let j = 1; j <= b.length; j++) d[0][j] = j;
  for (let i = 1; i <= a.length; i++)
    for (let j = 1; j <= b.length; j++)
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return a.length ? d[a.length][b.length] / a.length : 0;
}

const result = { date: new Date().toISOString(), cpu: os.cpus()[0].model.trim(), threads: Number(values.threads), whisper: values.whisper, whisperArgs: values["whisper-args"], model: values.model };

// 1. VOICEVOX エンジン（CPU）
const vvExe = path.join(voicevoxDir, "run.exe");
const vv = start(vvExe, ["--host", "127.0.0.1", "--port", "50021", "--cpu_num_threads", values.threads], voicevoxDir);
result.voicevoxStartMs = await waitUp(`${VV}/version`, vv, 120_000);
result.voicevoxVersion = await (await fetch(`${VV}/version`)).json();
const speakers = await (await fetch(`${VV}/speakers`)).json();
result.voicevoxCharacters = speakers.length;
result.voicevoxStyles = speakers.reduce((n, s) => n + s.styles.length, 0);
const spk = speakers.find((s) => s.styles.some((st) => String(st.id) === values.speaker));
result.speaker = spk ? `${spk.name}（${spk.styles.find((st) => String(st.id) === values.speaker).name}）` : values.speaker;
// 初めの 1 回は話者の読み込みを含む
const first = await synth(SENTENCES[0], values.speaker);
result.voicevoxFirstMs = first.totalMs;
result.tts = [];
for (const text of SENTENCES) {
  const runs = [];
  let last;
  for (let i = 0; i < rounds; i++) { last = await synth(text, values.speaker); runs.push(last.totalMs); }
  const wav = path.join(work, `s${result.tts.length}.wav`);
  fs.writeFileSync(wav, last.wav);
  result.tts.push({ text, audioSec: +last.audioSec.toFixed(2), medianMs: median(runs), queryMs: last.queryMs, runs, wav });
}

// 2. whisper.cpp の whisper-server（CPU）。VOICEVOX の声を 16kHz に直して聞かせる（前後に 0.3 秒の無音）
const whExe = path.join(whisperDir, "whisper-server.exe");
const wh = start(whExe, ["-m", modelPath, "-l", "ja", "-t", values.threads, "--host", "127.0.0.1", "--port", "8178", "-nt", ...values["whisper-args"].split(/\s+/).filter(Boolean)], whisperDir);
result.whisperStartMs = await waitUp(`${WH}/`, wh, 180_000);
result.stt = [];
for (const t of result.tts) {
  const in16 = t.wav.replace(/\.wav$/, "-16k.wav");
  execFileSync("ffmpeg", ["-v", "error", "-y", "-i", t.wav, "-af", "adelay=300,apad=pad_dur=0.3", "-ar", "16000", "-ac", "1", in16]);
  const runs = [];
  let last;
  for (let i = 0; i < rounds; i++) { last = await transcribe(in16); runs.push(last.ms); }
  result.stt.push({ ref: t.text, hyp: last.text, cer: +cer(t.text, last.text).toFixed(3), audioSec: t.audioSec, medianMs: median(runs), runs });
}
result.whisperLogTail = wh.log().split(/\r?\n/).filter((l) => /system_info|model size|backend|device/.test(l)).slice(0, 6);

// 3. 目安：話し終えてから最初の声まで ＝ 無音の待ち 0.8 秒 ＋ 聞き取り ＋ 返事の 1 文目（ここでは測らない）＋ 1 文目の合成
const sttShort = median(result.stt.slice(0, 5).map((s) => s.medianMs));
const ttsShort = median(result.tts.slice(0, 5).map((s) => s.medianMs));
result.budget = { vadMs: 800, sttMs: sttShort, ttsFirstSentenceMs: ttsShort, leftForLlmMs: 3000 - 800 - sttShort - ttsShort };

for (const t of result.tts) delete t.wav;
const json = JSON.stringify(result, null, 2);
if (values.out) fs.writeFileSync(values.out, json);
console.log(json);
fs.rmSync(work, { recursive: true, force: true });
cleanup();
