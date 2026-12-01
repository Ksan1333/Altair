#!/usr/bin/env node
// M3-6：話し終えてから最初の声までを 20 回測る（仕様書 14 章。PC の目標 3 秒・Vega 5 秒、中央値）。
// 内蔵サーバー（dev_server）を本物の whisper-server と VOICEVOX で動かし、VOICEVOX で作った「話しかける声」を
// POST /api/voice/turn に送って、聞き取り・返事の最初の区切り・最初の声の時間を集める。窓は出さない。
//
// 使い方（Git Bash。先に cargo build -p altair-core --example dev_server）:
//   node tools/m3/probe-m3.mjs [--rounds 20] [--voice <声の部品の場所>] [--out <結果の JSON>]
//       返事は偽の上流（127.0.0.1。最初の文字まで --ttft ミリ秒、既定 700）で作る。鍵もお金も使わない
//   node tools/m3/probe-m3.mjs --real
//       返事を本物の DeepSeek で作る（資格情報マネージャーの altair.deepseek。1 回 0.1 円ほどかかる）
//
// PC の時間は「サーバーが声を受けてから最初の声ができるまで ＋ 無音の 0.8 秒」で見積もる（録音そのものは含まない）。
// Vega の時間は、この PC の中から送った値（スマホから PC までの送る時間は入らない）。
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: {
    rounds: { type: "string", default: "20" },
    voice: { type: "string" },
    out: { type: "string" },
    real: { type: "boolean", default: false },
    ttft: { type: "string", default: "700" },
    speaker: { type: "string", default: "2" },
  },
});
const root = path.resolve(import.meta.dirname, "..", "..");
const home = process.env.KSANHUB_HOME || path.join(os.homedir(), ".ksanhub");
const voiceDir = values.voice || path.join(home, "Altair", "voice");
const exe = path.join(root, "target", "debug", "examples", process.platform === "win32" ? "dev_server.exe" : "dev_server");
const rounds = Number(values.rounds);

// 架空の話しかけ（実在の人・端末の名前は使わない）
const PHRASES = [
  "今日の作業はいくつ残っていますか。",
  "ビルドが終わったら教えてください。",
  "今月の支出はどれくらいですか。",
  "承認を待っているものはありますか。",
  "空き時間帯は何時からですか。",
  "テストが落ちたときはどうすればいいですか。",
  "明日の朝の予定を短く教えてください。",
  "今いちばん急ぎの作業は何ですか。",
  "読み上げの速さはちょうどいいですか。",
  "週末にやることを一つ提案してください。",
  "おはようございます。調子はどうですか。",
  "リリースの前に確かめることは何ですか。",
  "コミットメッセージの書き方のこつを教えてください。",
  "長い作業を頼むときの注意を教えてください。",
  "夜のあいだに終わった作業はありますか。",
  "キャッシュの命中率とは何ですか。",
  "今日はもう休んでもいいですか。",
  "作業の上限はいくらにしていますか。",
  "声の聞き取りはうまくいっていますか。",
  "最後に一言お願いします。",
];

const REPLIES = [
  "はい、分かりました。今日の作業は三件残っていて、どれも急ぎではありません。",
  "了解です、終わったらすぐに知らせます。ほかに気になることはありますか。",
];

// 偽の上流（OpenAI 互換の流し）。最初の文字まで ttft ミリ秒待ってから、少しずつ流す
function fakeUpstream(ttft) {
  let n = 0;
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", async () => {
      const text = REPLIES[n++ % REPLIES.length];
      res.writeHead(200, { "content-type": "text/event-stream" });
      await new Promise((r) => setTimeout(r, ttft));
      const chars = [...text];
      for (let i = 0; i < chars.length; i += 4) {
        res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: chars.slice(i, i + 4).join("") } }] })}\n\n`);
        await new Promise((r) => setTimeout(r, 25));
      }
      res.write(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 300, completion_tokens: 40, prompt_tokens_details: { cached_tokens: 0 } } })}\n\n`);
      res.end("data: [DONE]\n\n");
    });
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve({ server, url: `http://127.0.0.1:${server.address().port}` })));
}

const median = (xs) => {
  const s = xs.filter((x) => x != null).sort((a, b) => a - b);
  return s.length ? s[Math.floor((s.length - 1) / 2)] : null;
};
const norm = (s) => s.replace(/[\s、。，．,.!?！？「」]/g, "");
function cer(ref, hyp) {
  const a = [...norm(ref)], b = [...norm(hyp)];
  const d = Array.from({ length: a.length + 1 }, (_, i) => [i, ...Array(b.length).fill(0)]);
  for (let j = 1; j <= b.length; j++) d[0][j] = j;
  for (let i = 1; i <= a.length; i++)
    for (let j = 1; j <= b.length; j++) d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return a.length ? +(d[a.length][b.length] / a.length).toFixed(3) : 0;
}

const data = fs.mkdtempSync(path.join(os.tmpdir(), "altair-m3-"));
const up = values.real ? null : await fakeUpstream(Number(values.ttft));
const args = [data, "0", "--voice", voiceDir, ...(values.real ? ["--real-deepseek"] : ["--upstream", up.url])];
const proc = spawn(exe, args, { stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
const info = await new Promise((resolve, reject) => {
  let buf = "";
  proc.stdout.on("data", (d) => {
    buf += d;
    const line = buf.split("\n").find((l) => l.trim().startsWith("{"));
    if (line) resolve(JSON.parse(line));
  });
  proc.once("exit", (c) => reject(new Error(`dev_server が終わった（${c}）`)));
});
const base = `http://127.0.0.1:${info.port}`;
const headers = { cookie: `altair_owner=${info.ownerKey}`, "x-altair": "1" };
const finish = () => {
  proc.stdin.end();
  up?.server.close();
};

async function speech(text) {
  const r = await fetch(`${base}/api/voice/preview`, { method: "POST", headers: { ...headers, "content-type": "application/json" }, body: JSON.stringify({ speaker: Number(values.speaker), speed: 1.0, text }) });
  if (!r.ok) throw new Error(`話しかける声を作れない: ${r.status} ${await r.text()}`);
  return Buffer.from(await r.arrayBuffer());
}

async function turn(wav) {
  const t0 = performance.now();
  const r = await fetch(`${base}/api/voice/turn`, { method: "POST", headers: { ...headers, "content-type": "audio/wav" }, body: wav });
  if (!r.ok) throw new Error(`turn ${r.status}: ${await r.text()}`);
  const out = { heard: "", reply: "", firstAudioClientMs: null, audios: 0, timing: null, yen: null, errors: [] };
  const reader = r.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true });
    const blocks = buf.split("\n\n");
    buf = blocks.pop();
    for (const b of blocks) {
      if (!b.startsWith("data: ")) continue;
      const e = JSON.parse(b.slice(6));
      if (e.type === "heard") out.heard = e.text;
      else if (e.type === "delta") out.reply += e.text;
      else if (e.type === "audio") {
        out.audios++;
        out.firstAudioClientMs ??= Math.round(performance.now() - t0);
      } else if (e.type === "error") out.errors.push(e.message);
      else if (e.type === "done") {
        out.timing = e.timing;
        out.yen = e.message?.yen ?? null;
      }
    }
  }
  return out;
}

try {
  // 1 回目は部品を起こす分を含むので数えない
  const warm = await turn(await speech("準備です。"));
  console.error(`準備: 聞き取り「${warm.heard}」 最初の声まで ${warm.timing?.firstAudioMs} ms`);
  const results = [];
  for (let i = 0; i < rounds; i++) {
    const phrase = PHRASES[i % PHRASES.length];
    const wav = await speech(phrase);
    const o = await turn(wav);
    const t = o.timing ?? {};
    const row = {
      phrase,
      heard: o.heard,
      cer: cer(phrase, o.heard),
      sttMs: t.sttMs,
      gpu: t.gpu,
      firstTextMs: t.firstTextMs,
      firstTtsMs: t.firstTtsMs,
      serverFirstAudioMs: t.firstAudioMs,
      pcEstimateMs: t.firstAudioMs == null ? null : t.firstAudioMs + 800,
      clientFirstAudioMs: o.firstAudioClientMs,
      audios: o.audios,
      yen: o.yen,
      reply: o.reply,
      errors: o.errors,
    };
    results.push(row);
    console.error(`${String(i + 1).padStart(2)}: PC 見積もり ${row.pcEstimateMs} ms（聞き取り ${row.sttMs}・最初の区切り ${row.firstTextMs}・合成 ${row.firstTtsMs}） 誤り率 ${row.cer} 「${o.heard}」`);
  }
  const summary = {
    date: new Date().toISOString(),
    model: values.real ? "DeepSeek（本物）" : `偽の上流（最初の文字まで ${values.ttft} ms）`,
    rounds,
    median: {
      pcEstimateMs: median(results.map((r) => r.pcEstimateMs)),
      serverFirstAudioMs: median(results.map((r) => r.serverFirstAudioMs)),
      clientFirstAudioMs: median(results.map((r) => r.clientFirstAudioMs)),
      sttMs: median(results.map((r) => r.sttMs)),
      firstTextMs: median(results.map((r) => r.firstTextMs)),
      firstTtsMs: median(results.map((r) => r.firstTtsMs)),
      cer: median(results.map((r) => r.cer)),
    },
    max: { pcEstimateMs: Math.max(...results.map((r) => r.pcEstimateMs ?? 0)) },
    yen: +results.reduce((n, r) => n + (r.yen ?? 0), 0).toFixed(4),
    results,
  };
  const json = JSON.stringify(summary, null, 2);
  if (values.out) fs.writeFileSync(values.out, json);
  console.log(JSON.stringify({ model: summary.model, median: summary.median, max: summary.max, yen: summary.yen }, null, 2));
} finally {
  finish();
}
