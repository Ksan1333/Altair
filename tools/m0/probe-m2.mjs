#!/usr/bin/env node
// M2 の条件（仕様書 15 章）を通しで確かめる：「1 時間以上の作業を上限つきで任せ、結果をスマホで受け取って取り込める」。
// 本物の OpenCode 1.19.6 と偽の上流（鍵もお金も使わない）。Vega は Tailscale のヘッダーと端末の鍵で操作する。
//   作業 1：Vega が上限（200 円・90 分）つきで頼む → 計画 → 止める → 再開 → 計画を承認 → モデルが変えてコミット →
//          Altair が確認のコマンドを回す → 取り込みの承認待ち（見てから）→ Vega が取り込む → origin に push される
//   作業 2：時間の上限 1 分で頼み、モデルが止まったまま → 見張りが止めて聞く（時間）
//   どちらも知らせの履歴に出る（Vega の Web Push の配達そのものは本物のスマホが要るので、ここでは確かめない）
// 中身は crates/altair-core/examples/edit_probe.rs（窓なしの Altair。watch で見張りも動かす）。
// 使い方（先に cargo build -p altair-core --example edit_probe と、tools/m0 で npm ci）:
//   node probe-m2.mjs [出力先]   （既定は tools/m0/out/probe-m2。2〜3 分かかる）
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { opencodeBin, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-m2"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, checks: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// リポジトリの確認のコマンド。作業の前の確かめ（仕様書 4 章）は、手を入れる前のコードでも通ることを求めるので、
// 作業で足すファイル（src/vega.js）ではなく元からあるものを見る。変えた中身は push 後の origin で確かめる
const CHECK = "test -f README.md";

// 短い頼み（100 文字・2 行まで）は計画を省き、文書（.txt など）だけの変更は「見てから」でも聞かずに取り込む（仕様書 4 章・6 章）。
// 計画と取り込みの承認を通すため、3 行で頼み、コードのファイル（src/vega.js）を足させる
const GOAL1 = "src/vega.js を新しく足してください。\n中身は Vega から任せたことが分かる 1 行の export にしてください。\n確認のコマンドが通ることを確かめてください。";
const GOAL2 = "ゆっくり考えてください。\n急がなくてかまいません。\n終わったら知らせてください。";

// ---- 偽の上流 ----
const textOf = (m) => (typeof m.content === "string" ? m.content : (m.content ?? []).map((p) => p.text ?? "").join(""));
const systemText = (body) => (body.messages ?? []).filter((m) => m.role === "system").map(textOf).join("\n");
let releaseSlow = false;
const mock = await startMockModel({
  respond: async (body) => {
    if (!body.tools?.length) return { text: "題名" };
    const msgs = body.messages ?? [];
    const lastUser = msgs.findLastIndex((m) => m.role === "user");
    const ask = lastUser >= 0 ? textOf(msgs[lastUser]) : "";
    const step = msgs.slice(lastUser + 1).filter((m) => m.role === "tool").length;
    const all = msgs.map(textOf).join("\n");
    if (ask.includes("計画だけを書いてください")) {
      return { text: "1. 変えるファイル：src/vega.js（新しく作る）\n2. 手順：src/vega.js を書いてコミットする\n3. 確かめ方：確認のコマンドが通ること\n4. 気になること：ありません" };
    }
    if (all.includes("ゆっくり")) {
      // 作業 2：上限まで止まったまま（見張りが止めたら返す）
      for (let i = 0; i < 300 && !releaseSlow; i++) await sleep(500);
      return { text: "止まりました" };
    }
    const wt = systemText(body).match(/git の worktree「([^」]+)」/)?.[1];
    if (!wt) return { text: "worktree が分かりません" };
    if (step === 0) return { toolCalls: [{ name: "write", args: { filePath: path.join(wt, "src", "vega.js"), content: "export const vega = \"Vega から任せました\";\n" } }] };
    if (step === 1) return { toolCalls: [{ name: "bash", args: { command: 'git add src/vega.js && git commit -q -m "vega を足す"', description: "コミット" } }] };
    return { text: "src/vega.js を足してコミットしました。" };
  },
});

// 見本のリポジトリと、その origin（bare）
const { repo } = makeSampleRepo(out);
const origin = path.join(out, "repos", "origin.git");
execFileSync("git", ["clone", "-q", "--bare", repo, origin]);
const git = (dir, ...args) => execFileSync("git", ["-C", dir, ...args], { encoding: "utf8" }).trim();
git(repo, "remote", "add", "origin", origin);
git(repo, "fetch", "-q", "origin");
const originHead0 = git(origin, "rev-parse", "main");

const workRoot = path.join(out, "altair-work");
const exe = path.join(process.env.CARGO_TARGET_DIR || path.join(repoRoot, "target"), "debug", "examples", process.platform === "win32" ? "edit_probe.exe" : "edit_probe");
const proc = spawn(exe, [path.join(out, "altair"), mock.url, opencodeBin(), workRoot, "watch"], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
proc.stderr.on("data", (d) => fs.appendFileSync(path.join(out, "probe-stderr.log"), d));
const { port, ownerKey, tailscaleLogin } = await new Promise((resolve, reject) => {
  readline.createInterface({ input: proc.stdout }).once("line", (l) => resolve(JSON.parse(l)));
  proc.once("exit", (c) => reject(new Error(`edit_probe が終わった（${c}）`)));
});
const base = `http://127.0.0.1:${port}`;
let vegaCookie = "";
const api = async (who, method, p, body) => {
  const res = await fetch(base + p, {
    method,
    headers: {
      ...(who === "pc" ? { cookie: `altair_owner=${ownerKey}` } : { "tailscale-user-login": tailscaleLogin, ...(vegaCookie ? { cookie: vegaCookie } : {}) }),
      "x-altair": "1",
      ...(body ? { "content-type": "application/json" } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = text;
  }
  // 失敗した応答は状態と本文を残す（形の違う応答を後ろの確かめで読み違えないように）
  if (res.status >= 400) {
    (summary.httpErrors ??= []).push({ who, method, path: p, status: res.status, body: json });
    console.error(`HTTP ${res.status} ${method} ${p}  ${JSON.stringify(json).slice(0, 300)}`);
  }
  return { status: res.status, headers: res.headers, json };
};
/** 2xx で、オブジェクトの本文があること（なければ状態と本文を書いて止める） */
const ok = (r, what) => {
  if (r.status < 200 || r.status >= 300 || r.json === null || typeof r.json !== "object") {
    throw new Error(`${what}: HTTP ${r.status} ${JSON.stringify(r.json).slice(0, 500)}`);
  }
  return r.json;
};
/** 作業が want のどれかになるまで待つ */
const waitFor = async (id, want, ms) => {
  if (!id) throw new Error("作業の id がありません（作業を作れていない）");
  const until = Date.now() + ms;
  let t;
  while (Date.now() < until) {
    t = ok(await api("vega", "GET", `/api/tasks/${id}`), `作業 ${id} の詳しい情報`);
    if (want.includes(t.status)) return t;
    await sleep(500);
  }
  return t;
};
/** 知らせの履歴に title を含むものが出るまで待つ（見張りは 30 秒ごと） */
const waitNotice = async (title, ms = 40_000) => {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const n = ok(await api("vega", "GET", "/api/notices"), "知らせの履歴");
    if (!Array.isArray(n.items)) throw new Error(`知らせの履歴の形が違います: ${JSON.stringify(n).slice(0, 300)}`);
    const hit = n.items.find((x) => x.title.includes(title));
    if (hit) return hit;
    await sleep(1000);
  }
  return null;
};

try {
  // ---- PC の窓：リポジトリ（確認のコマンドあり・見てから push）とペアリング ----
  const reg = await api("pc", "POST", "/api/repos", { path: repo, defaultBranch: "main", checkCommand: CHECK, allowCommands: [], pushMode: "review", destination: "open" });
  check("PC の窓でリポジトリを登録する（確認のコマンド・見てから push）", reg.status === 201 && reg.json.pushMode === "review", reg.status);
  const code = await api("pc", "POST", "/api/pairing");
  const paired = await api("vega", "POST", "/api/pair", { code: code.json.code, name: "[端末名]" });
  vegaCookie = (paired.headers.get("set-cookie") ?? "").split(";")[0];
  check("Vega をペアリングする", paired.status === 201 && vegaCookie.startsWith("altair_token="), paired.status);

  // ---- 作業 1 ----
  const made = await api("vega", "POST", "/api/tasks", { kind: "edit", repoId: reg.json.id, title: "[vega を足す]", goal: GOAL1, limitYen: 200, limitMin: 90 });
  check("Vega から上限つき（200 円・90 分）で頼むと、計画から始まる", made.status === 201 && made.json.status === "planning" && made.json.limitYen === 200 && made.json.limitMin === 90, {
    status: made.json?.status,
    limitYen: made.json?.limitYen,
    limitMin: made.json?.limitMin,
    ...(made.status >= 300 ? { http: made.status, body: made.json } : {}),
  });
  const id = ok(made, "作業を頼む").id;
  let t = await waitFor(id, ["plan", "failed"], 60_000);
  check("モデルが計画を書き、計画の承認待ちになる（まだファイルは変えない）", t.status === "plan" && t.plan.includes("src/vega.js") && !fs.existsSync(path.join(t.worktree, "src", "vega.js")), { status: t.status, plan: t.plan?.slice(0, 40) });
  const n1 = await waitNotice("計画の承認待ち");
  check("計画の承認待ちが知らせ（急ぎ）になり、Vega の知らせの履歴に出る", n1?.urgent === true && n1.link === `#/work/${id}`, n1);

  const stopped = await api("vega", "POST", `/api/tasks/${id}/stop`);
  check("Vega から止めると中断になる（worktree は残る）", stopped.json.status === "interrupted" && fs.existsSync(t.worktree), stopped.json.status);
  const resumed = await api("vega", "POST", `/api/tasks/${id}/resume`, {});
  check("再開すると、止めたときの段階（計画の承認待ち）に戻る", resumed.json.status === "plan", resumed.json.status);

  const approved = await api("vega", "POST", `/api/tasks/${id}/plan`, { approve: true });
  check("Vega が計画を承認すると実行に進む", approved.status === 200 && ["running", "approval", "checking"].includes(approved.json.status), approved.json.status);
  t = await waitFor(id, ["review", "done", "failed", "stuck"], 120_000);
  if (!Array.isArray(t.events)) throw new Error(`作業の詳しい情報に events がありません: ${JSON.stringify(t).slice(0, 300)}`);
  const checkEv = t.events.find((e) => e.kind === "check");
  check("Altair が確認のコマンドを自分で回して通る", checkEv?.body?.passed === true && checkEv.body.command === CHECK, checkEv?.body);
  check("見てからのリポジトリなので、取り込みの承認待ちで止まり、まだ push しない", t.status === "review" && git(origin, "rev-parse", "main") === originHead0, { status: t.status, result: t.result });
  const n2 = await waitNotice("取り込みの承認待ち");
  check("取り込みの承認待ちが Vega の知らせの履歴に出る", n2?.urgent === true, n2?.title);

  const merged = await api("vega", "POST", `/api/tasks/${id}/merge`);
  const originHead = git(origin, "rev-parse", "main");
  check("【M2 の条件】Vega が取り込むと、Altair が origin の main に push し、手元とそろう", merged.json.status === "done" && originHead !== originHead0 && git(origin, "show", "main:src/vega.js").includes("Vega"), {
    status: merged.json.status,
    result: merged.json.result,
  });
  check("元の clone が古いことを書く", merged.json.result.includes("古くなっています"), merged.json.result);
  // push のあと、裏で worktree とブランチを消す（2026-12-04。HEAD が push したコミットのままで変更がないとき）
  let after = merged.json;
  for (let i = 0; i < 60 && after.worktree; i++) {
    await sleep(500);
    after = ok(await api("vega", "GET", `/api/tasks/${id}`), "取り込んだ作業");
  }
  const branchLeft = git(repo, "branch", "--list", t.branch ?? "altair/*");
  check(
    "push のあと裏で worktree とブランチを消す（状態は終わりのまま）",
    after.worktree === null && !fs.existsSync(t.worktree) && branchLeft === "" && after.status === "done",
    { worktree: after.worktree, exists: fs.existsSync(t.worktree), branch: branchLeft, status: after.status },
  );
  const cleanedEv = (after.events ?? []).find((e) => e.kind === "cleaned");
  check("後片付けを出来事に残す", cleanedEv?.body?.worktreeRemoved === true, cleanedEv?.body);
  // worktree を消したあとも、変えたファイルと差分を手元の git から見られる（origin は GitHub でないのでリンクはない）
  const files = (after.files ?? []).map((f) => f.path);
  const diff = await api("vega", "GET", `/api/tasks/${id}/diff?path=${encodeURIComponent("src/vega.js")}`);
  check(
    "worktree を消したあとも、変えたファイルと差分を手元の git から見られる",
    files.includes("src/vega.js") && diff.status === 200 && diff.json.diff.includes("Vega") && after.compareUrl == null,
    { files, diffStatus: diff.status, compareUrl: after.compareUrl },
  );
  const discarded = await api("vega", "POST", `/api/tasks/${id}/discard`);
  check("取り込んだ作業は捨てても「終わり」のままで、push の結果の文が残る",
    discarded.status === 200 && discarded.json?.status === "done" && discarded.json.result.includes("push しました"),
    { http: discarded.status, status: discarded.json?.status });
  check("使った金額が円で出て、上限より下", merged.json.yen > 0 && merged.json.yen < 200, { yen: merged.json.yen });
  const n3 = await waitNotice("終わりました");
  check("終わったことが Vega の知らせの履歴に出る", n3?.body.includes("push しました"), n3?.body);

  // ---- 作業 2：時間の上限 ----
  const slow = await api("vega", "POST", "/api/tasks", { kind: "edit", repoId: reg.json.id, title: "[遅い作業]", goal: GOAL2, limitMin: 1 });
  const sid = slow.json.id;
  await waitFor(sid, ["plan"], 60_000);
  await api("vega", "POST", `/api/tasks/${sid}/plan`, { approve: true });
  const s = await waitFor(sid, ["stuck", "done", "failed"], 150_000);
  releaseSlow = true;
  check("時間の上限（1 分）を過ぎると、見張りがモデルを止めて「止めて聞く」にする", s.status === "stuck" && s.stuckWhy === "time", { status: s.status, why: s.stuckWhy, result: s.result });
  const n4 = await waitNotice("止めて聞いています");
  check("止めて聞いていることが知らせ（急ぎ）になる", n4?.urgent === true && n4.body.includes("時間の上限"), n4?.body);
  const dropped = await api("vega", "POST", `/api/tasks/${sid}/discard`);
  check("止めた作業は捨てられる", dropped.status === 200, dropped.json?.status);
} catch (e) {
  summary.error = String(e.stack ?? e);
  console.error("ERROR", e);
} finally {
  releaseSlow = true;
  proc.kill();
  await mock.close();
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
}
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
