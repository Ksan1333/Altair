#!/usr/bin/env node
// 画面をヘッドレスの Edge で撮って確かめる（窓は出さない。外へは通信しない）。build-ui の手順の 5・6。
// 架空のデータ（dev_server --sample）で内蔵サーバーを動かし、PC の窓（1280×800・960 幅）と Vega（390 幅）で、
// ホームの見た目・明るさ・アイコンの組み合わせを撮る。あわせて、文字のコントラスト（4.5:1、大きな文字は 3:1）と、
// Vega の押せる所の高さ（48px 以上）を測って、外れたものを出す。
//
//   cargo build -p altair-core --example dev_server && npm run build
//   node tools/ui-shots.mjs [出力先]   （既定は tools/out/ui-shots。撮った PNG と report.json）
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";
import { newTempDir, removeDirBestEffort, tempBase } from "./m0/lib/shots-temp.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const out = path.resolve(process.argv[2] ?? path.join(root, "tools", "out", "ui-shots"));
const only = process.env.SHOTS ? new Set(process.env.SHOTS.split(",")) : null;
// ONLY_VEGA=1 で Vega の画面だけを撮る（Vega の見直しを速く回すため）
const onlyVega = process.env.ONLY_VEGA === "1";
// 変えたファイルから決めた画面だけを撮る（Altair が確認のあとに使う。2026-12-04）
const onlyScreens = process.env.SHOTS_SCREENS ? new Set(process.env.SHOTS_SCREENS.split(",")) : null;
// 撮影のハッシュから、変え方のまとまり（画面）を決める。Altair の work/shots.rs と対応する
function screenOf(hash) {
  const h = hash.replace(/^#\//, "");
  if (!h) return "home";
  if (h.startsWith("settings/")) return h;
  if (h === "work" || h === "work-repos" || h === "work-manage") return "work";
  if (h.startsWith("work")) return "work-detail";
  if (h.startsWith("chat") || h.startsWith("artifact")) return "chat";
  if (h === "more" || h === "pair") return h;
  return h.split("/")[0];
}
// 一時フォルダーは worktree の中に置く（作業用ユーザーでも書けて、後始末で EPERM にならない。2026-12-05）
const tmpBase = tempBase(root);
removeDirBestEffort(out);
fs.mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// 子プロセスと、その子（Edge が起こす表示のプロセス）を止めて、終わるのを待つ。
// Windows では taskkill で木ごと止める（Edge の子が残ると profile を消せない）
async function stopAndWait(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const done = new Promise((r) => {
    child.once("exit", r);
    child.once("close", r);
  });
  if (process.platform === "win32" && child.pid) {
    spawnSync("taskkill", ["/pid", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
  }
  const timer = setTimeout(() => child.kill(), 3000);
  await done;
  clearTimeout(timer);
}

// ---- 架空のデータで内蔵サーバー ----
const dataDir = newTempDir(tmpBase, "data-");
// CARGO_TARGET_DIR を設定している環境でも見つけられるようにする（Altair の作業用ユーザーでも同じ）
const targetDir = process.env.CARGO_TARGET_DIR
  ? path.resolve(root, process.env.CARGO_TARGET_DIR)
  : path.join(root, "target");
const exe = path.join(targetDir, "debug", "examples", process.platform === "win32" ? "dev_server.exe" : "dev_server");
// SHOTS_VOICE=<声の部品の場所> で声を入れた形も撮れる（話すボタン・会話の送る欄）。そのときは標準入力を開けておく
const voiceDir = process.env.SHOTS_VOICE;
let server;
let info;
try {
  server = spawn(exe, [dataDir, "0", "--sample", ...(voiceDir ? ["--voice", voiceDir] : [])], { stdio: [voiceDir ? "pipe" : "ignore", "pipe", "inherit"], windowsHide: true });
  info = await new Promise((resolve, reject) => {
    readline.createInterface({ input: server.stdout }).once("line", (l) => resolve(JSON.parse(l)));
    server.once("exit", (c) => reject(new Error(`dev_server が終わった（${c}）`)));
  });
} catch (e) {
  // 始められなかったときは、残さずに理由を返す
  server?.kill();
  removeDirBestEffort(dataDir);
  throw e;
}
const base = `http://127.0.0.1:${info.port}`;
const setLook = (look) =>
  fetch(`${base}/api/settings/look`, { method: "PUT", headers: { cookie: `altair_owner=${info.ownerKey}`, "x-altair": "1", "content-type": "application/json" }, body: JSON.stringify(look) });

// ---- 撮るもの ----
const PC = { w: 1280, h: 800 };
const NARROW = { w: 960, h: 700 };
const PHONE = { w: 390, h: 844 };
// 広い画面で最大化したとき（2026-12-01：端まで広がらなかった）
const WIDE = { w: 2560, h: 1440 };
const shots = [];
for (const theme of ["dark", "light"]) {
  for (const home of ["sky", "simple"]) {
    shots.push({ name: `pc-home-${home}-${theme}`, vega: false, size: PC, look: { home, icon: "B", theme }, hash: "#/" });
  }
}
for (const icon of ["A", "C"]) {
  shots.push({ name: `pc-home-simple-dark-icon${icon}`, vega: false, size: PC, look: { home: "simple", icon, theme: "dark" }, hash: "#/" });
  shots.push({ name: `vega-home-simple-light-icon${icon}`, vega: true, size: PHONE, look: { home: "simple", icon, theme: "light" }, hash: "#/" });
}
const screens = ["work", "work-detail", "memory", "spend", "settings/look", "settings/devices", "chat", "chat-detail", "tech", "notices"];
for (const s of screens) {
  shots.push({ name: `pc-${s.replace("/", "-")}`, vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: `#/${s}` });
}

// Vega の全画面（幅 390・360 × 明るい・暗い）。全部の画面で、はみ出し・重なり・48px・コントラストを測る
const PHONE360 = { w: 360, h: 800 };
const VEGA_SCREENS = [
  ["home-sky", "#/", "sky"],
  ["home-simple", "#/", "simple"],
  ["chat", "#/chat", "simple"],
  ["chat-detail", "#/chat-detail", "simple"],
  ["work", "#/work", "simple"],
  ["work-detail", "#/work-detail", "simple"],
  ["spend", "#/spend", "simple"],
  ["apps", "#/apps", "simple"],
  ["memory", "#/memory", "sky"],
  ["settings", "#/settings", "sky"],
  ["settings-look", "#/settings/look", "sky"],
  ["settings-voice", "#/settings/voice", "sky"],
  ["settings-devices", "#/settings/devices", "sky"],
  ["settings-agent", "#/settings/agent", "sky"],
  ["settings-models", "#/settings/models", "sky"],
  ["more", "#/more", "simple"],
  ["notices", "#/notices", "sky"],
  ["tech", "#/tech", "sky"],
  ["approvals", "#/approvals", "sky"],
];
for (const theme of ["dark", "light"]) {
  for (const [width, size] of [[390, PHONE], [360, PHONE360]]) {
    for (const [slug, hash, home] of VEGA_SCREENS) {
      shots.push({ name: `vega${width}-${slug}-${theme}`, vega: true, size, look: { home, icon: "B", theme }, hash, full: true });
    }
    shots.push({ name: `vega${width}-pair-${theme}`, vega: true, size, look: { home: "simple", icon: "B", theme }, hash: "#/", full: true, unpaired: true });
  }
}
// 設定の「見た目」のいちばん下（背景と音）
// 呼びかけを聞いた直後（早見盤の波が広がる途中・背景の針が大きく揺れる・太陽は考えている）
const WAKE = "window.dispatchEvent(new CustomEvent('altair:voice',{detail:{type:'state',state:'thinking',conversationId:null}}));window.dispatchEvent(new CustomEvent('altair:voice',{detail:{type:'wake'}}))";
shots.push({ name: "pc-home-sky-wake", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: WAKE, wait: 450 });
shots.push({ name: "pc-home-sky-wake-light", vega: false, size: PC, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/", eval: WAKE, wait: 700 });
// 字幕：声で言っていること（作業の知らせの問いかけ）を画面の下に出す
const CAPTION = "(()=>{const d=(x)=>window.dispatchEvent(new CustomEvent('altair:voice',{detail:x}));d({type:'state',state:'speaking',conversationId:'zz'});d({type:'reply',conversationId:'zz',text:'pnpm install を実行してよいですか？'});})()";
shots.push({ name: "pc-home-caption", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: CAPTION, wait: 500 });
shots.push({ name: "pc-home-caption-light", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/", eval: CAPTION, wait: 500 });
// 右下のキャラクター（絵は声の部品の VOICEVOX から読むので、SHOTS_VOICE のときだけ）：口の差分 3 つ・聞いている・考えている
const SAY = (sp, state, level) => `(()=>{const d=(x)=>window.dispatchEvent(new CustomEvent('altair:voice',{detail:x}));d({type:'state',state:'${state}',conversationId:'zz'});${state === "speaking" ? `d({type:'reply',conversationId:'zz',text:'東京は晴れです。明日の朝は冷えるので、上着を持っていってください。'});d({type:'mouth',speaker:${sp},atMs:Date.now()-200,stepMs:40,levels:Array(400).fill(${level})});` : ""}})()`;
if (voiceDir) {
  for (const [name, sp, state, level, theme] of [["14-open", 14, "speaking", 100, "dark"], ["14-half", 14, "speaking", 30, "light"], ["14-closed", 14, "speaking", 0, "dark"], ["14-listening", 14, "listening", 0, "dark"], ["53-open", 53, "speaking", 100, "light"], ["53-half", 53, "speaking", 30, "dark"], ["53-closed", 53, "speaking", 0, "light"]]) {
    shots.push({ name: `pc-character-${name}`, vega: false, size: PC, look: { home: "sky", icon: "B", theme }, hash: "#/", eval: SAY(sp, state, level), wait: 1500 });
  }
}
// 吹き出し（2026-12-03）：本物の会話の直近 2 往復と、いま話している返事。右下のキャラクターと一緒に
const TALK = SAY(14, "speaking", 60).replaceAll("zz", "__TALKED__");
shots.push({ name: "pc-home-talk", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: TALK, wait: 1500 });
shots.push({ name: "pc-work-talk-light", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/work-detail", eval: TALK, wait: 1500 });
shots.push({ name: "vega-home-caption", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: CAPTION, wait: 500 });
// 会話を下まで読んでも、左の会話の一覧は動かない
// 送る欄は下に止めたまま、会話の中身だけが動く。右のつまみ（2026-12-07）
shots.push({ name: "pc-chat-grip", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-detail", eval: "setTimeout(() => { const t = document.querySelector('.thread-scroll'); if (t) t.scrollTop = (t.scrollHeight - t.clientHeight) / 3; }, 600)", wait: 1200 });
shots.push({ name: "vega-chat-grip", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/chat-detail", eval: "setTimeout(() => { const t = document.querySelector('.thread-scroll'); if (t) t.scrollTop = (t.scrollHeight - t.clientHeight) / 3; }, 600)", wait: 1200 });
shots.push({ name: "pc-chat-detail-end", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-detail", end: true });
// 会話の流れに出る、この会話から頼んだ作業のカード（2026-12-04）
const CHAT_TASKS_END = "(() => { const go = () => { for (const sel of ['.thread-scroll', '.main']) { const s = document.querySelector(sel); if (s) s.scrollTop = 1e6; } }; go(); const t = setInterval(go, 100); setTimeout(() => { clearInterval(t); go(); }, 2200); })()";
const CHAT_TASKS_CHECK = "(async () => { const id = location.hash.split('/').pop(); const j = await (await fetch(`/api/conversations/${id}`)).json(); const want = Array.isArray(j.tasks) ? j.tasks.length : -1; const cards = document.querySelectorAll('.chat-tasks .chat-task').length; const t = document.querySelector('.thread-scroll'); const bottom = t ? t.scrollTop + t.clientHeight >= t.scrollHeight - 4 : null; return JSON.stringify({ tasks: want, cards, section: !!document.querySelector('.chat-tasks'), bottom }); })()";
shots.push({ name: "pc-chat-tasks", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-detail", eval: CHAT_TASKS_END, wait: 2400, check: CHAT_TASKS_CHECK });
shots.push({ name: "vega-chat-tasks", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/chat-detail", eval: CHAT_TASKS_END, wait: 2400, check: CHAT_TASKS_CHECK });
// GitHub から選ぶ（この PC の gh で読んだ一覧）
// リポジトリは設定の「リポジトリ」（2026-12-07 に PC の作業の一覧の画面をやめて設定に戻した）。GitHub から選ぶ
const OPEN_REPOS = "setTimeout(() => document.querySelector('.gh-pick .btn')?.click(), 400)";
shots.push({ name: "pc-settings-repos", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/repos", eval: OPEN_REPOS, wait: 1500 });
shots.push({ name: "pc-settings-repos-light", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/settings/repos", wait: 800 });
// 声を聞いている間、背景の星がきらめく（2026-12-02）
const HEARING = "window.dispatchEvent(new CustomEvent('altair:voice',{detail:{type:'state',state:'listening',conversationId:null}}))";
shots.push({ name: "pc-home-sky-listening", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: HEARING, wait: 1200 });
// ファイル：送ったものを開いたところと、送る欄に付けたところ
const FILE_OPEN = "document.querySelector('.msg-file > summary').click(); const dt = new DataTransfer(); dt.items.add(new File(['const a = 1;' + String.fromCharCode(10) + 'export default a;'], 'sample.ts')); const inp = document.querySelector('.composer input[type=file]'); inp.files = dt.files; inp.dispatchEvent(new Event('change', { bubbles: true }));";
shots.push({ name: "pc-chat-file", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-file", eval: FILE_OPEN, wait: 800 });
// 新しい作業は会話の「作業を頼む」形（2026-12-07）。サイドバーの「＋ 新しい作業」から開き、頼むことを書いて頼むと、有料のモデルを使う確認が出る（本物のモデルは呼ばない）
const NEW_WORK = "[...document.querySelectorAll('.side-act')].find((b) => b.textContent.includes('新しい作業'))?.click()";
const WORK_CONFIRM = `(async () => {
  ${NEW_WORK};
  // リポジトリの一覧が届くまで待つ
  await new Promise((r) => setTimeout(r, 1500));
  const ta = document.querySelector('form[aria-label="作業を頼む"] textarea');
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(ta, "一覧を日にちで分けて、行のどこを押しても開くようにして");
  ta.dispatchEvent(new Event("input", { bubbles: true }));
  await new Promise((r) => setTimeout(r, 300));
  document.querySelector('form[aria-label="作業を頼む"] button[type="submit"]')?.click();
})()`;
// 送る欄は、会話が空でも画面の下に止まっている（2026-12-07 ユーザーの希望「テキストボックスを固定で最下層に」）
const COMPOSER_BOTTOM = "(() => { const q = (s) => document.querySelector(s)?.getBoundingClientRect(); const c = q('.composer'), p = q('.chat-page'), t = q('.thread-scroll'), th = q('.thread'), m = q('.chat-main'); return JSON.stringify({ composerBottom: c && Math.round(c.bottom), pageBottom: p && Math.round(p.bottom), mainH: m && Math.round(m.height), threadH: th && Math.round(th.height), scrollH: t && Math.round(t.height) }); })()";
shots.push({ name: "pc-chat-new", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat", wait: 900, check: COMPOSER_BOTTOM });
shots.push({ name: "pc-chat-work", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/", eval: NEW_WORK, wait: 1500, check: COMPOSER_BOTTOM });
shots.push({ name: "pc-chat-work-light", vega: false, size: PC, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/", eval: NEW_WORK, wait: 900 });
shots.push({ name: "vega-chat-work", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/work", eval: "[...document.querySelectorAll('button')].find((b) => b.textContent.trim().startsWith('新しい作業'))?.click()", wait: 900 });
// 頼む先の選び口の「フォルダーを選ぶ…」「複数のリポジトリ…」（前の新しい作業の枠にあったもの）
const WORK_TARGET = (v) => `(async () => { ${NEW_WORK}; await new Promise((r) => setTimeout(r, 1500)); const sel = document.querySelector('form[aria-label="作業を頼む"] select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(sel, "${v}"); sel.dispatchEvent(new Event("change", { bubbles: true })); })()`;
shots.push({ name: "pc-chat-work-folder", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/", eval: WORK_TARGET("__folder"), wait: 2300 });
shots.push({ name: "pc-chat-work-multi", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/", eval: WORK_TARGET("__multi"), wait: 2300 });
shots.push({ name: "pc-chat-work-confirm", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/", eval: WORK_CONFIRM, wait: 2600 });
shots.push({ name: "pc-tech-flow", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/tech", eval: "document.getElementById(\"tech-chat\")?.scrollIntoView()", wait: 500 });
shots.push({ name: "vega-tech-flow", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/tech", eval: "document.getElementById(\"tech-listen\")?.scrollIntoView()", wait: 500 });
shots.push({ name: "pc-chat-image", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-image", end: true });
shots.push({ name: "pc-chat-image-zoom", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-image", eval: "document.querySelector(\".msg-image\")?.click()", wait: 600 });
shots.push({ name: "vega-chat-image", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/chat-image", end: true });
// 作業の途中でモデルを替える選び口（2026-12-06）
shots.push({ name: "pc-work-detail-model", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-detail", eval: "document.querySelector(\".model-switch\")?.scrollIntoView({ block: \"center\" })", wait: 600 });
shots.push({ name: "vega-work-detail-model", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/work-detail", eval: "document.querySelector(\".model-switch\")?.scrollIntoView({ block: \"center\" })", wait: 600 });
// エージェントの聞き返し（2026-12-06）：質問で止まっている作業の詳しい画面と、会話の作業のカード
const OPEN_QUESTION = "[...document.querySelectorAll('button,a')].find((e) => e.textContent.trim().startsWith('一覧に絞り込みを足す'))?.click()";
shots.push({ name: "pc-work-question", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/", eval: OPEN_QUESTION, wait: 3000 });
shots.push({ name: "vega-work-question", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/work", eval: OPEN_QUESTION, wait: 1500 });
// 決まった手順（2026-12-06）
// 無料枠のクラウドのモデル（道具を試す・学習に使われる。T2）と、あいまいな頼みは先に聞く（T1）
shots.push({ name: "pc-settings-models", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/settings/models", full: true });
shots.push({ name: "pc-settings-ask-first", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/settings/agent", eval: "document.getElementById('h-ask-first')?.scrollIntoView({ block: 'start' })", wait: 800 });
shots.push({ name: "pc-settings-steps", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/settings/agent", eval: "document.getElementById('h-steps')?.scrollIntoView({ block: 'start' })", wait: 800 });
shots.push({ name: "vega-settings-steps", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/settings/agent", eval: "document.getElementById('h-steps')?.scrollIntoView({ block: 'start' })", wait: 800 });
// フォルダーを選ぶ（2026-12-06。PC の窓だけ）：新しい作業の欄と、写しの作業の反映
const OPEN_FOLDER_TASK = "[...document.querySelectorAll('button,a')].find((b) => b.textContent.includes('見出しの色を直す'))?.click()";
shots.push({ name: "pc-work-folder-review", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/", eval: OPEN_FOLDER_TASK, wait: 3000 });
// 複数のリポジトリ（2026-12-06）：新しい作業の欄と、まとめた作業
const OPEN_GROUP = "[...document.querySelectorAll('button,a')].find((b) => b.textContent.includes('日付の書式を全体でそろえる'))?.click()";
shots.push({ name: "pc-work-group", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/", eval: OPEN_GROUP, wait: 3000 });
// Release する（2026-12-06。PC の窓だけ）：設定のエージェントの終わりと、確かめの枠
const OPEN_RELEASE = "document.getElementById('h-release')?.scrollIntoView({ block: 'start' }); setTimeout(() => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Release する')?.click(), 300)";
shots.push({ name: "pc-settings-release", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/settings/agent", eval: "document.getElementById('h-release')?.scrollIntoView({ block: 'center' })", wait: 800 });
shots.push({ name: "pc-settings-release-confirm", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/settings/agent", eval: OPEN_RELEASE, wait: 1200 });
shots.push({ name: "pc-chat-found", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-found", end: true });
shots.push({ name: "vega-chat-found", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/chat-found", end: true });
shots.push({ name: "vega-chat-file", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/chat-file", eval: FILE_OPEN, wait: 800 });
shots.push({ name: "pc-home-sky-calm", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", wait: 1200 });
shots.push({ name: "pc-settings-look-end", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/look", end: true });
shots.push({ name: "pc-settings-agent-end", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/settings/agent", end: true });
shots.push({ name: "vega-settings-agent-end", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/settings/agent", end: true });
// 設定の画面のブラックホールを押して、向こうの宇宙を開いたところ（明るい表示でも暗い宇宙）
shots.push({ name: "pc-settings-look-light", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/settings/look" });
// サイドバーを閉じた形（56px のアイコンの列）・持ち主のメニュー（2026-12-07。Claude の Windows 版の形）
shots.push({ name: "pc-side-collapsed", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: "document.querySelector('.side-head .side-icon')?.click()", wait: 500 });
// サイドバーの上のお知らせのベル（読んでいないものがあれば点）と、下の Deneb の行・設定の歯車（2026-12-07）
shots.push({ name: "pc-side-bell", vega: false, size: PC, look: { home: "simple", icon: "A", theme: "light" }, hash: "#/", wait: 800 });
// Deneb の左は Altair の左と同じ高さ・余白（2026-12-07 ユーザーの希望「Deneb を Altair に寄せて」）。いちばん下は「Altair に戻る」の行と設定の歯車
shots.push({ name: "pc-deneb-side", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "deneb/", wait: 1500 });
shots.push({ name: "pc-deneb-collapsed", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "deneb/", eval: "document.querySelector('.ds-head .ds-icon')?.click()", wait: 800 });
// サイドバーのいちばん下のブラックホールから Deneb（2026-12-07 に統合）へ。Deneb の画面は /deneb/（データは dev_server のフォルダーの中）
shots.push({ name: "pc-deneb-enter", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/", eval: "document.querySelector('.nav-deneb .blackhole')?.click()", wait: 450 });
for (const [screen, label] of [["chat", "チャット"], ["compare", "比較"], ["memory", "メモリ"], ["models", "モデル"], ["presets", "プリセット"], ["bench", "ベンチ"], ["settings", "設定"]]) {
  shots.push({ name: `pc-deneb-${screen}`, vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "deneb/", eval: `[...document.querySelectorAll('.rail-item')].find((b) => b.textContent.includes(${JSON.stringify(label)}))?.click()`, wait: 1200 });
}
for (const [name, hash, home] of [["work-detail", "#/work-detail", "simple"], ["chat", "#/chat-detail", "sky"], ["home-sky", "#/", "sky"], ["home-simple", "#/", "simple"]]) {
  shots.push({ name: `pc-wide-${name}`, vega: false, size: WIDE, look: { home, icon: "B", theme: "dark" }, hash });
}
shots.push({ name: "pc-narrow-home-simple", vega: false, size: NARROW, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/" });
shots.push({ name: "pc-narrow-work-detail", vega: false, size: NARROW, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/work-detail" });
shots.push({ name: "pc-narrow-home-sky", vega: false, size: NARROW, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/" });
// 計画の承認待ちと、止めて聞いている作業（M2-1）
// 設定の「モデル」（2026-12-04。能力の表・ローカルのモデルの準備）
shots.push({ name: "pc-settings-models", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/models", wait: 1500 });
shots.push({ name: "pc960-settings-models-light", vega: false, size: { w: 960, h: 800 }, look: { home: "simple", icon: "A", theme: "light" }, hash: "#/settings/models", wait: 1500 });
shots.push({ name: "pc-settings-models-end", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/models", end: true });
// 道具の設定（T5。探すフォルダー・天気の場所）
shots.push({ name: "pc-settings-tools", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/agent", eval: "[...document.querySelectorAll('h3')].find((h) => h.textContent === '道具の設定')?.scrollIntoView({ block: 'start' })", wait: 1500 });
// 左のナビの会話と作業の一覧（2026-12-06）。狭い窓・明るい表示・シンプル
shots.push({ name: "pc960-side-light", vega: false, size: { w: 960, h: 800 }, look: { home: "simple", icon: "A", theme: "light" }, hash: "#/chat-detail", wait: 1500 });
// 鍵の置き場（PC の窓だけ。ブラックホールを押して開く）。鍵ごとのサイトへのリンク（2026-12-06）
shots.push({ name: "pc-settings-keys", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/keys", wait: 800, eval: "document.getElementById('set-keys')?.scrollIntoView()" });
shots.push({ name: "vega-settings-models", vega: true, size: PHONE, look: { home: "simple", icon: "C", theme: "light" }, hash: "#/settings/models", wait: 1500 });
// 詳しい画面の「変えたファイル」タブ（2026-12-04：push 済みなら上に「GitHub で差分を見る」を出す）
shots.push({ name: "pc-work-files", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-detail", eval: "[...document.querySelectorAll('[role=tab]')].find((b) => b.textContent.includes('変えたファイル'))?.click()", wait: 1200 });
// 詳しい画面は、画面全体ではなく選んでいるタブの中身だけを動かす（2026-12-04：概要では頼んだことだけをスクロールし、右の列は止める）
const SCROLL_CHECK = `(async () => {
  const at = (sel) => { const el = document.querySelector(sel); if (!el) return null; return { scrolls: el.scrollHeight > el.clientHeight + 1, overflowY: getComputedStyle(el).overflowY }; };
  const tab = () => document.querySelector('[role=tab][aria-selected=true]')?.textContent.trim();
  const goal = document.querySelector(".request .goal");
  if (goal) goal.textContent = "頼んだことの文。".repeat(800);
  await new Promise((r) => setTimeout(r, 150));
  const request = { tab: tab(), grid: at(".detail > .detail-grid"), panel: at(".detail .tab-panel"), requestScroll: at(".request .request-scroll"), planInScroll: !!document.querySelector(".request-scroll .plan-more"), side: at(".detail .side") };
  [...document.querySelectorAll('[role=tab]')].find((b) => b.textContent.includes('やりとり'))?.click();
  await new Promise((r) => setTimeout(r, 800));
  const talk = { tab: tab(), grid: at(".detail > .detail-grid"), panel: at(".detail .tab-panel"), talk: at(".detail .talk-scroll") };
  return JSON.stringify({ request, talk });
})()`;
shots.push({ name: "pc-wide-work-detail-scroll", vega: false, size: WIDE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-talk", wait: 1200, check: SCROLL_CHECK });
shots.push({ name: "pc-work-plan", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/work-plan" });
shots.push({ name: "vega-work-plan", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/work-plan" });
shots.push({ name: "pc-work-stuck", vega: false, size: PC, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/work-stuck" });
shots.push({ name: "vega-work-stuck", vega: true, size: PHONE, look: { home: "sky", icon: "C", theme: "light" }, hash: "#/work-stuck" });
shots.push({ name: "pc-approvals", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/approvals" });
shots.push({ name: "vega-approvals", vega: true, size: PHONE, look: { home: "simple", icon: "A", theme: "light" }, hash: "#/approvals" });
shots.push({ name: "vega-work-new-btn", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work", click: ".page-head .btn.primary" });
shots.push({ name: "pc-work-queued", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-queued" });
shots.push({ name: "pc-work-money", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-money" });
shots.push({ name: "vega-work-money", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/work-money" });
shots.push({ name: "pc-work-review", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/work-review" });
shots.push({ name: "pc-work-transcript-light", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/work-talk" });
// 「やりとり」の上に出す、元の会話へのリンク（2026-12-04）
const TALK_TAB = "[...document.querySelectorAll('[role=tab]')].find((b) => b.textContent.includes('やりとり'))?.click()";
shots.push({ name: "pc-work-talk-link", vega: false, size: PC, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-talk", eval: TALK_TAB, wait: 1000 });
shots.push({ name: "vega-work-talk-link", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-talk", eval: TALK_TAB, wait: 1000 });
shots.push({ name: "vega-work-transcript", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-talk" });
shots.push({ name: "pc960-work-transcript", vega: false, size: { w: 960, h: 800 }, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/work-talk" });
shots.push({ name: "vega-work-workflow", vega: true, size: PHONE, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/work-workflow" });
shots.push({ name: "pc-notices", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/notices" });
shots.push({ name: "vega-notices", vega: true, size: PHONE, look: { home: "simple", icon: "C", theme: "light" }, hash: "#/notices" });
// アーティファクトとピン止め（2026-12-02）
const OPEN_CARD = "document.querySelector('.artifact-card').click()";
const OPEN_CODE = "document.querySelector('.artifact-card').click(); setTimeout(() => document.querySelectorAll('.artifact-tabs button')[1].click(), 400)";
shots.push({ name: "pc-chat-artifact-list", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-artifact" });
shots.push({ name: "pc-chat-artifact", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-artifact", eval: OPEN_CARD, wait: 1200 });
shots.push({ name: "pc-wide-chat-artifact", vega: false, size: WIDE, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-artifact", eval: OPEN_CARD, wait: 1200 });
shots.push({ name: "pc-narrow-chat-artifact", vega: false, size: NARROW, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/chat-artifact", eval: OPEN_CARD, wait: 1200 });
shots.push({ name: "pc-chat-artifact-code", vega: false, size: PC, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/chat-artifact", eval: OPEN_CODE, wait: 1500 });
shots.push({ name: "vega-chat-artifact-list", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-artifact" });
shots.push({ name: "vega-chat-artifact", vega: true, size: PHONE, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-artifact", eval: OPEN_CARD, wait: 1200 });
shots.push({ name: "vega-chat-list", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/chat", full: true });
// 見せる文書だけを開いて、中のスクリプトが動き、Cookie と通信には触れられないことを確かめる
shots.push({
  name: "pc-artifact-view",
  vega: false,
  size: PC,
  look: { home: "sky", icon: "B", theme: "dark" },
  hash: "#/artifact-view",
  check: "(async () => { document.querySelector('input').click(); await new Promise((r) => setTimeout(r, 100)); const msg = document.getElementById('msg').textContent; let cookie; try { cookie = document.cookie ? 'readable' : 'empty'; } catch { cookie = 'blocked'; } let net; try { await fetch('/api/conversations'); net = 'reached'; } catch { net = 'blocked'; } return JSON.stringify({ msg, cookie, net, origin: self.origin }); })()",
});
// 新しい種類（2026-12-02）：ライブラリがサンドボックスの中で読めて、React が動き、グラフ・文書・図が描けることを確かめる
const KIND_CHECK = "(async () => { for (let i = 0; i < 60 && document.readyState !== 'complete'; i++) await new Promise((r) => setTimeout(r, 250)); await new Promise((r) => setTimeout(r, 1500)); const inc = document.getElementById('inc'); if (inc) { inc.click(); await new Promise((r) => setTimeout(r, 200)); } return JSON.stringify({ ready: document.readyState, res: performance.getEntriesByType('resource').map((e) => e.name.split('/').pop() + ':' + Math.round(e.duration)).join(' '), libs: [typeof marked, typeof mermaid, typeof Chart].join(','), md: document.getElementById('md')?.innerHTML.slice(0, 80) ?? null, err: document.querySelector('.altair-error')?.textContent ?? null, button: inc?.textContent ?? null, canvas: !!document.querySelector('canvas'), svg: document.querySelectorAll('svg').length, h1: document.querySelector('h1')?.textContent ?? null, tw: document.querySelector('h1') ? getComputedStyle(document.querySelector('h1')).fontWeight : null }); })()";
for (const k of ["react", "markdown", "mermaid"]) {
  shots.push({ name: `pc-artifact-view-${k}`, vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: `#/artifact-${k}`, check: KIND_CHECK, wait: 3000, content: true });
}
shots.push({ name: "pc-chat-kinds", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat-kinds", eval: "document.querySelectorAll('.artifact-strip .chip')[0].click()", wait: 3500 });
shots.push({ name: "pc-chat-search", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/chat", eval: "(() => { const i = document.querySelector('.chat-search'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '手順'); i.dispatchEvent(new Event('input', { bubbles: true })); })()", wait: 1200 });
shots.push({ name: "pc-settings-boxes-light", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "light" }, hash: "#/settings/devices" });
shots.push({ name: "pc-memory-light", vega: false, size: PC, look: { home: "sky", icon: "A", theme: "light" }, hash: "#/memory" });
shots.push({ name: "vega-memory-light", vega: true, size: PHONE, look: { home: "simple", icon: "C", theme: "light" }, hash: "#/memory" });
shots.push({ name: "pc-settings-voice", vega: false, size: PC, look: { home: "sky", icon: "B", theme: "dark" }, hash: "#/settings/voice" });
shots.push({ name: "vega-settings-voice", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "light" }, hash: "#/settings/voice" });
shots.push({ name: "vega-more", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/more" });
shots.push({ name: "vega-pair", vega: true, size: PHONE, look: { home: "simple", icon: "B", theme: "dark" }, hash: "#/", unpaired: true });

// Vega を先に撮る（PC の「端末と Vega」の画面は、この PC の本物の Tailscale を読んで、受けるログインを本物に変えるため）
shots.sort((a, b) => Number(b.vega) - Number(a.vega));

// 作業の詳しい画面は、承認待ちの作業を開く
const tasks = await (await fetch(`${base}/api/tasks`, { headers: { cookie: `altair_owner=${info.ownerKey}` } })).json();
const waiting = tasks.tasks.find((t) => t.status === "approval");
const planned = tasks.tasks.find((t) => t.status === "plan");
const stuck = tasks.tasks.find((t) => t.status === "stuck" && t.stuckWhy === "check");
const money = tasks.tasks.find((t) => t.stuckWhy === "money");
const review = tasks.tasks.find((t) => t.status === "review");
const talked_task = tasks.tasks.find((t) => t.title === "ボタンの文言をそろえる") ?? review;
const queued = tasks.tasks.find((t) => t.status === "queued");
const workflow = tasks.tasks.find((t) => t.stuckWhy === "workflow");
const convs = await (await fetch(`${base}/api/conversations`, { headers: { cookie: `altair_owner=${info.ownerKey}` } })).json();
const talked = convs.conversations.find((c) => c.title === "ログの日付の書式について");
// アーティファクトの会話（2026-12-02。ピン止めしてある）
const drawn = convs.conversations.find((c) => c.title === "設定画面の案");
// ファイルを付けた会話（2026-12-02）
const filed = convs.conversations.find((c) => c.title === "Release ノートの見出し");
const imageConv = convs.conversations.find((c) => c.title === "エラーの画面の写し");
const foundConv = convs.conversations.find((c) => c.title === "テンキー付きのキーボード");
const drawnDetail = await (await fetch(`${base}/api/conversations/${drawn.id}`, { headers: { cookie: `altair_owner=${info.ownerKey}` } })).json();
const artPage = drawnDetail.artifacts.find((a) => a.kind === "html");
const kindsConv = convs.conversations.find((c) => c.title === "描き方の見本");
const kindsDetail = await (await fetch(`${base}/api/conversations/${kindsConv.id}`, { headers: { cookie: `altair_owner=${info.ownerKey}` } })).json();
const kindView = (k) => `api/artifacts/${kindsDetail.artifacts.find((a) => a.kind === k).id}/1/view`;

// ---- 測る（ページの中で動かす） ----
const MEASURE = `(() => {
  // 色は canvas に塗って RGBA に直す（color-mix や color(srgb …) もそのまま読める）
  const probe = document.createElement("canvas"); probe.width = probe.height = 1;
  const pctx = probe.getContext("2d", { willReadFrequently: true });
  const rgba = (c) => { pctx.clearRect(0, 0, 1, 1); pctx.fillStyle = "#000"; pctx.fillStyle = c; pctx.fillRect(0, 0, 1, 1); const d = pctx.getImageData(0, 0, 1, 1).data; return { r: d[0], g: d[1], b: d[2], a: d[3] / 255 }; };
  const lin = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
  const lumOf = (r, g, b) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  const lum = (c) => { const v = rgba(c); return v ? { r: v.r, g: v.g, b: v.b, a: v.a, l: lumOf(v.r, v.g, v.b) } : null; };
  // 地：後ろの空（canvas）の文字の四隅とまん中の画素（9×9 の中央値。細い線・星は地とみなさない）に、
  // 文字の後ろの半透明の面（膜・パネル）を外側から順に重ねて、本当に見える色にする
  const sky = document.querySelector(".cosmos");
  const skyCtx = sky && sky.width ? sky.getContext("2d") : null;
  const skyAt = (x, y) => { const sx = sky.width / sky.clientWidth, sy = sky.height / sky.clientHeight; const r = sky.getBoundingClientRect(); const px = Math.max(0, Math.min(sky.width - 9, Math.round((x - r.left) * sx) - 4)); const py = Math.max(0, Math.min(sky.height - 9, Math.round((y - r.top) * sy) - 4)); const d = skyCtx.getImageData(px, py, 9, 9).data; const rs = [], gs = [], bs = []; for (let i = 0; i < d.length; i += 4) { rs.push(d[i]); gs.push(d[i + 1]); bs.push(d[i + 2]); } const med = (a) => { a.sort((u, v) => u - v); return a[a.length >> 1]; }; return [med(rs), med(gs), med(bs)]; };
  const bgOf = (el) => {
    const b = el.getBoundingClientRect();
    const xs = [[b.left + 2, b.top + 2], [b.right - 2, b.top + 2], [b.left + 2, b.bottom - 2], [b.right - 2, b.bottom - 2], [(b.left + b.right) / 2, (b.top + b.bottom) / 2]];
    let bases;
    if (skyCtx) bases = xs.map(([x, y]) => skyAt(x, y));
    else { const v = lum(getComputedStyle(document.body).backgroundColor) || { r: 0, g: 0, b: 0 }; bases = xs.map(() => [v.r, v.g, v.b]); }
    const layers = [];
    for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
      const v = lum(getComputedStyle(e).backgroundColor);
      if (!v || v.a <= 0.01) continue;
      layers.push(v);
      if (v.a >= 0.999) break;
    }
    layers.reverse();
    return bases.map((base) => {
      let r = base[0], g = base[1], b2 = base[2];
      for (const L of layers) { r = L.r * L.a + r * (1 - L.a); g = L.g * L.a + g * (1 - L.a); b2 = L.b * L.a + b2 * (1 - L.a); }
      return lumOf(r, g, b2);
    });
  };
  const labelOf = (el) => (el.getAttribute("aria-label") || el.textContent || el.tagName || "").trim().replace(/\\s+/g, " ").slice(0, 40);
  const tagOf = (el) => el.tagName.toLowerCase() + (typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\\s+/).slice(0, 2).join(".") : "");
  const isVega = document.documentElement.dataset.surface === "vega";
  const bad = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const seen = new Set();
  while (walker.nextNode()) {
    const el = walker.currentNode.parentElement;
    if (!el || seen.has(el) || !walker.currentNode.textContent.trim()) continue;
    seen.add(el);
    if (el.closest("svg")) continue;
    const cs = getComputedStyle(el);
    if (cs.visibility === "hidden" || cs.display === "none" || el.getClientRects().length === 0) continue;
    const fg = lum(cs.color); if (!fg) continue;
    const ratio = Math.min(...bgOf(el).map((bg) => (Math.max(fg.l, bg) + 0.05) / (Math.min(fg.l, bg) + 0.05)));
    const size = parseFloat(cs.fontSize); const bold = Number(cs.fontWeight) >= 700;
    const need = size >= 24 || (size >= 18.66 && bold) ? 3 : 4.5;
    if (el.closest("button:disabled")) continue;
    if (ratio < need) bad.push({ kind: "contrast", text: walker.currentNode.textContent.trim().slice(0, 30), ratio: Math.round(ratio*100)/100, need });
    if (size < 13 && !el.closest(".nav-count, .tab-label, code")) bad.push({ kind: "font", text: walker.currentNode.textContent.trim().slice(0, 30), size });
  }
  const targets = [];
  if (isVega) {
    for (const el of document.querySelectorAll("button, a, input:not([type=radio]):not([type=checkbox]), select, [role=menuitem], [role=option]")) {
      if (el.closest("p, dd, .crumbs, .sub, .section-head, svg")) continue;
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      if (r.height < 47.5) targets.push({ kind: "target", text: (el.textContent || el.getAttribute("aria-label") || el.tagName).trim().slice(0, 30), h: Math.round(r.height) });
    }
  }
  const issues = [...bad, ...targets];
  const overflowPage = document.documentElement.scrollWidth > window.innerWidth + 1;
  if (overflowPage) issues.push({ kind: "overflow", what: "page", scrollWidth: document.documentElement.scrollWidth, innerWidth: window.innerWidth });
  // 画面の外へ出ている部品（ページ全体の横スクロールに効くものだけ。中でスクロールする箱の中は除く）
  const seenOff = new Set();
  for (const el of (isVega ? document.querySelectorAll("body *") : [])) {
    if (el.closest(".cosmos, svg")) continue;
    const cs = getComputedStyle(el);
    if (cs.visibility === "hidden" || cs.display === "none" || cs.position === "fixed") continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    if (r.left >= -1 && r.right <= window.innerWidth + 1) continue;
    let clipped = false;
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      if (/(auto|scroll|hidden)/.test(getComputedStyle(p).overflowX)) { clipped = true; break; }
    }
    if (clipped) continue;
    const key = labelOf(el) + "|" + Math.round(r.left) + "|" + Math.round(r.right);
    if (seenOff.has(key)) continue;
    seenOff.add(key);
    issues.push({ kind: "overflow", what: tagOf(el), text: labelOf(el), left: Math.round(r.left), right: Math.round(r.right) });
  }
  // 重なり（文字や押せる所の上に、別の不透明な部品が乗っている）
  const FIXED = ".tabs, .titlebar, .statusbar, .caption, .toast, .toast-host, .modal-scrim, .character, .vtalk-bubble";
  if (isVega) {
    // モーダルやブラックホールは画面全体をわざと覆うので、その中だけを見る
    const overlay = [...document.querySelectorAll(".modal-scrim, .void, .artifact-panel.sheet, .scrim")].filter((e) => { const cs = getComputedStyle(e); return cs.display !== "none" && cs.visibility !== "hidden" && Number(cs.opacity) > 0.05; }).pop() || null;
    // 閉じた詳細（details）の中身や aria-hidden の飾りは、配置だけ残って描かれないので数えない
    const painted = (el) => !el.closest("details:not([open]), [hidden], [aria-hidden='true']") && el.getClientRects().length && (!overlay || overlay.contains(el));
    const cands = new Set();
    const w2 = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (w2.nextNode()) { const el = w2.currentNode.parentElement; if (el && w2.currentNode.textContent.trim() && !el.closest("svg") && painted(el)) cands.add(el); }
    for (const el of document.querySelectorAll("button, a, input:not([type=radio]):not([type=checkbox]), select, textarea, [role=menuitem], [role=option], [role=tab], [role=button]")) { if (!el.closest(".cosmos") && painted(el)) cands.add(el); }
    // スクロールする箱の外へはみ出した中身は「隠れている」ではなく「切れている」ので、
    // 見えている所（祖先の overflow で切り取った後）だけで重なりを調べる
    const clipRect = (el) => {
      const b = el.getBoundingClientRect();
      const r = { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
      for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
        const ps = getComputedStyle(p);
        if (/(auto|scroll|hidden)/.test(ps.overflowX) || /(auto|scroll|hidden)/.test(ps.overflowY)) {
          const pr = p.getBoundingClientRect();
          r.left = Math.max(r.left, pr.left); r.top = Math.max(r.top, pr.top);
          r.right = Math.min(r.right, pr.right); r.bottom = Math.min(r.bottom, pr.bottom);
        }
      }
      return r;
    };
    const pts = (r) => {
      const w = r.right - r.left, h = r.bottom - r.top;
      return [[r.left + w/2, r.top + h/2], [r.left + w*0.25, r.top + h*0.25], [r.left + w*0.75, r.top + h*0.25], [r.left + w*0.25, r.top + h*0.75], [r.left + w*0.75, r.top + h*0.75]];
    };
    const seenOv = new Set();
    for (const el of cands) {
      if (el.closest(".cosmos")) continue;
      const r = clipRect(el);
      if (r.right - r.left < 1 || r.bottom - r.top < 1) continue;
      const interactive = el.matches("button, a, input, select, textarea, [role=menuitem], [role=option], [role=tab], [role=button]");
      let covered = 0, cover = null;
      for (const [x, y] of pts(r)) {
        if (x < 0 || y < 0 || x > window.innerWidth - 1 || y > window.innerHeight - 1) continue;
        for (const o of document.elementsFromPoint(x, y)) {
          if (o === el || el.contains(o) || o.contains(el)) break;
          if (o.closest(".cosmos")) continue;
          // 固定のバー・キャラ・トーストはわざと乗せているので重なりに数えない
          if (o.closest(FIXED)) continue;
          const oc = getComputedStyle(o);
          if (oc.pointerEvents === "none" || oc.visibility === "hidden" || oc.display === "none" || Number(oc.opacity) <= 0.05) continue;
          const ob = lum(oc.backgroundColor);
          if (!ob || ob.a < 0.1) continue;
          cover = o; covered++; break;
        }
      }
      if (!cover) continue;
      if (!interactive && covered < 5) continue;
      const key = labelOf(el) + "|" + tagOf(cover);
      if (seenOv.has(key)) continue;
      seenOv.add(key);
      issues.push({ kind: "overlap", text: labelOf(el), coveredBy: tagOf(cover), points: covered });
    }
  }
  const drawn = !!document.querySelector("#root > *");
  if (!drawn) issues.push({ kind: "not-drawn" });
  return JSON.stringify({ drawn, bad, targets, overflow: overflowPage, font: getComputedStyle(document.body).fontFamily, issues });
})()`;

// ---- Edge ----
function findEdge() {
  const c = [
    process.env.EDGE_PATH,
    path.join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft", "Edge", "Application", "msedge.exe"),
    path.join(process.env.ProgramFiles ?? "C:\\Program Files", "Microsoft", "Edge", "Application", "msedge.exe"),
  ].find((p) => p && fs.existsSync(p));
  if (!c) throw new Error("Edge（msedge.exe）が見つかりません");
  return c;
}
const profile = newTempDir(tmpBase, "profile-");
const report = {};
let edge = null;
try {
  edge = spawn(findEdge(), ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--proxy-server=http://127.0.0.1:9", "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "about:blank"], {
    stdio: "ignore",
    windowsHide: true,
  });
  let port;
  for (let i = 0; i < 100 && !port; i++) {
    await sleep(100);
    const f = path.join(profile, "DevToolsActivePort");
    if (fs.existsSync(f)) port = Number(fs.readFileSync(f, "utf8").split(/\r?\n/)[0]);
  }
  const page = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((res, rej) => ((ws.onopen = res), (ws.onerror = rej)));
  let id = 1;
  const pending = new Map();
  const pageErrors = [];
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === "Runtime.exceptionThrown") pageErrors.push(m.params.exceptionDetails.exception?.description?.split("\n")[0] ?? m.params.exceptionDetails.text);
    if (m.method === "Log.entryAdded" && m.params.entry.level === "error") pageErrors.push(m.params.entry.text.slice(0, 200));
    if (m.id && pending.has(m.id)) {
      pending.get(m.id)(m);
      pending.delete(m.id);
    }
  };
  const send = (method, params = {}) => new Promise((r) => ((pending.set(id, r), ws.send(JSON.stringify({ id: id++, method, params })))));
  await send("Network.enable");
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Log.enable");

  for (const s of shots) {
    if (only && !only.has(s.name)) continue;
    if (onlyVega && !s.vega) continue;
    if (onlyScreens && !onlyScreens.has(screenOf(s.hash))) continue;
    await setLook(s.look);
    await send("Network.clearBrowserCookies");
    await send("Storage.clearDataForOrigin", { origin: base, storageTypes: "local_storage,service_workers,cache_storage" });
    if (s.vega) {
      await send("Network.setExtraHTTPHeaders", { headers: { "Tailscale-User-Login": info.tailscaleLogin } });
      if (!s.unpaired) await send("Network.setCookie", { name: "altair_token", value: info.vegaKey, url: base, httpOnly: true });
    } else {
      await send("Network.setExtraHTTPHeaders", { headers: {} });
      await send("Network.setCookie", { name: "altair_owner", value: info.ownerKey, url: base });
    }
    await send("Emulation.setDeviceMetricsOverride", { width: s.size.w, height: s.size.h, deviceScaleFactor: 1, mobile: s.vega });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: s.look.theme === "light" ? "light" : "dark" }] });
    const hash = { "#/work-detail": `#/work/${waiting.id}`, "#/work-plan": `#/work/${planned.id}`, "#/work-stuck": `#/work/${stuck.id}`, "#/work-money": `#/work/${money.id}`, "#/work-review": `#/work/${review.id}`, "#/work-talk": `#/work/${talked_task.id}`, "#/work-queued": `#/work/${queued.id}`, "#/work-workflow": `#/work/${workflow.id}`, "#/chat-detail": `#/chat/${talked.id}`, "#/chat-artifact": `#/chat/${drawn.id}`, "#/chat-file": `#/chat/${filed.id}`, "#/chat-image": `#/chat/${imageConv.id}`, "#/chat-found": `#/chat/${foundConv.id}`, "#/artifact-view": `api/artifacts/${artPage.id}/2/view`, "#/artifact-react": kindView("react"), "#/artifact-markdown": kindView("markdown"), "#/artifact-mermaid": kindView("mermaid"), "#/chat-kinds": `#/chat/${kindsConv.id}` }[s.hash] ?? s.hash;
    // # の後ろだけが違うと読み直さないので、いったん空のページへ
    await send("Page.navigate", { url: "about:blank" });
    await sleep(100);
    await send("Page.navigate", { url: `${base}/${hash}` });
    await sleep(1500);
    // 本体からの知らせを真似る（呼びかけの波・考えている間の太陽）。wait ミリ秒後の途中の絵を撮る
    if (s.eval) {
      await send("Runtime.evaluate", { expression: s.eval.replaceAll("__TALKED__", talked.id) });
      await sleep(s.wait ?? 500);
    }
    if (s.check) {
      const r = await send("Runtime.evaluate", { expression: s.check, awaitPromise: true, returnByValue: true });
      console.log(`CHECK ${s.name}: ${r.result.result.value}${pageErrors.length ? ` errors=${JSON.stringify(pageErrors.splice(0))}` : ""}`);
    }
    if (s.click) {
      await send("Runtime.evaluate", { expression: `document.querySelector(${JSON.stringify(s.click)}).click()` });
      await sleep(1200);
      // ブラックホールの向こうが描かれて動いているか（その画面を開いたときだけ）
      if (s.name.includes("settings-void")) {
        const sum =
          "(()=>{const c=document.querySelector('.void-canvas');if(!c)return -1;const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data;let a=0;for(let i=0;i<d.length;i++)a+=d[i]*(i%997);return a})()";
        const a = (await send("Runtime.evaluate", { expression: sum, returnByValue: true })).result.result.value;
        await sleep(600);
        const b = (await send("Runtime.evaluate", { expression: sum, returnByValue: true })).result.result.value;
        console.log(`${a > 0 && a !== b ? "OK " : "NG "} ブラックホールの向こうが描かれて動いている（${a} → ${b}）`);
      }
    }
    if (s.end) {
      await send("Runtime.evaluate", { expression: "document.querySelector('.main').scrollTop = 1e6" });
      await sleep(200);
      // 背景の宇宙が動いているか（0.6 秒あけて canvas の中身を比べる）
      const sum =
        "(()=>{const c=document.querySelector('.cosmos');if(!c)return -1;const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data;let a=0;for(let i=0;i<d.length;i++)a+=d[i]*(i%997);return a})()";
      const a = (await send("Runtime.evaluate", { expression: sum, returnByValue: true })).result.result.value;
      await sleep(600);
      const b = (await send("Runtime.evaluate", { expression: sum, returnByValue: true })).result.result.value;
      console.log(`${a > 0 && a !== b ? "OK " : "NG "} 背景の宇宙が描かれて動いている（${a} → ${b}）`);
    }
    let clip;
    if (s.full) {
      const h = await send("Runtime.evaluate", { expression: "document.documentElement.scrollHeight", returnByValue: true });
      const fullH = Math.min(4000, Math.max(s.size.h, h.result.result.value));
      await send("Emulation.setDeviceMetricsOverride", { width: s.size.w, height: fullH, deviceScaleFactor: 1, mobile: s.vega });
      await sleep(400);
      clip = { x: 0, y: 0, width: s.size.w, height: fullH, scale: 1 };
    }
    const m = await send("Runtime.evaluate", { expression: MEASURE, returnByValue: true });
    const res = JSON.parse(m.result.result.value);
    const shot = await send("Page.captureScreenshot", { format: "png", ...(clip ? { clip } : {}) });
    fs.writeFileSync(path.join(out, `${s.name}.png`), Buffer.from(shot.result.data, "base64"));
    // どの画面の撮影か（Altair が issues を画面ごとにまとめる）・PC か Vega か・アーティファクトの中身か
    report[s.name] = { ...res, screen: screenOf(s.hash), surface: s.vega ? "vega" : "pc", content: !!s.content };
    // 途中で止まっても結果が残るように、1 枚ごとに書き出す
    fs.writeFileSync(path.join(out, "report.json"), JSON.stringify(report, null, 2));
    const overlap = (res.issues || []).filter((i) => i.kind === "overlap").length;
    const notes = [
      !res.drawn && !s.check && "画面が描けていない",
      !s.content && res.bad.length && `コントラスト・大きさ ${res.bad.length}`,
      res.targets.length && `押せる所 ${res.targets.length}`,
      res.overflow && "横にはみ出し",
      overlap && `重なり ${overlap}`,
    ].filter(Boolean);
    console.log(`${notes.length ? "NG " : "OK "} ${s.name}${notes.length ? "  " + notes.join("・") : ""}`);
  }
  const allIssues = [];
  for (const [name, r] of Object.entries(report)) for (const i of r.issues || []) allIssues.push({ shot: name, ...i });
  const byKind = {};
  for (const i of allIssues) byKind[i.kind] = (byKind[i.kind] || 0) + 1;
  report.__summary = { shots: Object.keys(report).length, total: allIssues.length, byKind };
  console.log(allIssues.length ? `合計 ${allIssues.length} 件（${Object.entries(byKind).map(([k, v]) => `${k} ${v}`).join("・")}）` : "合計 0 件");
  if (allIssues.length) process.exitCode = 1;
  ws.close();
} finally {
  // 子（Edge の表示のプロセス）まで止めてから消す。落ちても、消せないだけで確認は続ける
  await stopAndWait(edge);
  await stopAndWait(server);
  // 結果は、一時フォルダーを消す前に残す（消せなくても report.json を失わない）
  try {
    fs.writeFileSync(path.join(out, "report.json"), JSON.stringify(report, null, 2));
  } catch (e) {
    console.warn(`警告: report.json を書けません: ${e.message}`);
  }
  removeDirBestEffort(profile);
  removeDirBestEffort(dataDir);
}
// 直す前と後の画像を並べる（tools/out/ui-shots-before があるときだけ）
// 前の画像は PNG だけでよい（report.json がなくても、同じ名前の画像があれば並べる）
const before = path.join(path.dirname(out), "ui-shots-before");
if (path.resolve(before) !== path.resolve(out) && fs.existsSync(before)) {
  const beforePngs = new Set(fs.readdirSync(before).filter((f) => f.endsWith(".png")).map((f) => f.slice(0, -4)));
  const names = Object.keys(report).filter((n) => n !== "__summary" && beforePngs.has(n));
  const cell = (dir, n) => `<td><figure><img src="${dir}/${n}.png" alt="" loading="lazy"><figcaption>${n}</figcaption></figure></td>`;
  const rows = names.map((n) => `<tr><th>${n}</th>${cell("../ui-shots-before", n)}${cell(".", n)}</tr>`).join("\n");
  fs.writeFileSync(path.join(out, "compare.html"), `<!doctype html><meta charset="utf-8"><title>直す前と後</title><style>body{font:13px/1.5 system-ui;background:#101318;color:#eee;padding:16px}table{border-collapse:collapse}th{text-align:left;vertical-align:top;padding:8px;white-space:nowrap;position:sticky;top:0;background:#101318}td{padding:8px;vertical-align:top;border-top:1px solid #333}figure{margin:0}img{width:195px;max-height:520px;object-fit:contain;background:#222;border:1px solid #333}figcaption{font-size:11px;color:#aaa}</style><h1>直す前 → 直した後</h1><p>${names.length} 枚</p><table>${rows}</table>`);
  console.log(`比較: ${path.join(out, "compare.html")}`);
}
console.log(`→ ${out}`);
