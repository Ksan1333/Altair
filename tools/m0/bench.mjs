#!/usr/bin/env node
// M0：実際の課題 5 件を DeepSeek・Kimi・Claude で比べる（docs/m0/bench.md）。
// 使い方（PowerShell の窓で）:
//   node bench.mjs verify --task <課題.json>
//       お金を使う前に：出発点＋隠したテストで落ち、答えの commit で通るかを確かめる（AI は動かさない）
//   node bench.mjs run --task <課題.json> --model deepseek|kimi [--cap 300] [--minutes 30]
//       作業の場所を作る → OpenCode に頼む → Altair が確認する。落ちたら 1 回だけ出力を渡して直させる
//   node bench.mjs prepare --task <課題.json> --model claude
//       Claude 用の作業の場所と頼みの文を作る（Claude Code は手で開く。Altair からは動かさない）
//   node bench.mjs check --run <作業の場所>
//       Claude の作業を確かめて記録する（2 回まで）
//   node bench.mjs table
//       結果の表と、次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で通る）
// 鍵は資格情報マネージャーの altair.deepseek・altair.moonshot から中継が読む。OpenCode には渡さない。
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";
import { MODELS, loadTask, makeSnapshot, applyHiddenTests, runCommands, buildPrompt, buildRetryPrompt, collectDiff, resultTable } from "./lib/bench.mjs";
import { readCredential } from "./lib/credential.mjs";
import { startUsageRelay } from "./lib/usage-relay.mjs";
import { startOpenCode, EventHub, realRunEnv } from "./lib/opencode.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";
import { m0DataDir, m0WorkDir, openCodeDataRoot, rgDir } from "./lib/paths.mjs";
import { readJsonl } from "./lib/report.mjs";

const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: {
    task: { type: "string" },
    model: { type: "string" },
    run: { type: "string" },
    cap: { type: "string" },
    minutes: { type: "string" },
    // 試すとき（偽の上流・一時の場所）
    upstream: { type: "string" },
    data: { type: "string" },
    work: { type: "string" },
    "data-root": { type: "string" },
  },
});
const cmd = positionals[0];
const dataDir = path.resolve(values.data ?? m0DataDir());
const workDir = path.resolve(values.work ?? path.join(m0WorkDir(), "bench"));
const resultsFile = path.join(dataDir, "bench.jsonl");
const stamp = () => new Date(Date.now() + 9 * 3600e3).toISOString().slice(0, 19).replace(/[-:T]/g, "");
const save = (r) => {
  fs.mkdirSync(dataDir, { recursive: true });
  fs.appendFileSync(resultsFile, JSON.stringify(r) + "\n");
};
const die = (msg) => {
  console.error(msg);
  process.exit(1);
};

/** 作業の場所を作り、準備のコマンドを動かす。準備で変わったものは出発点に含める */
async function prepareRun(task, model) {
  const runDir = path.join(workDir, `${task.id}-${model}-${stamp()}`);
  const repoDir = path.join(runDir, "repo");
  fs.mkdirSync(runDir, { recursive: true });
  fs.writeFileSync(path.join(runDir, "task.json"), JSON.stringify(task, null, 2));
  let { initial } = makeSnapshot(task, repoDir);
  if (task.setup.length) {
    const s = await runCommands(task.setup, { cwd: repoDir, minutes: task.checkMinutes, logFile: path.join(runDir, "setup.log") });
    if (!s.ok) return { runDir, repoDir, initial, setupFailed: s };
    const { execFileSync } = await import("node:child_process");
    execFileSync("git", ["add", "-A"], { cwd: repoDir });
    const dirty = execFileSync("git", ["diff", "--cached", "--name-only"], { cwd: repoDir, encoding: "utf8" }).trim();
    if (dirty) {
      execFileSync("git", ["commit", "-q", "--no-verify", "-m", "M0 の準備のコマンドで変わったもの"], { cwd: repoDir });
      initial = execFileSync("git", ["rev-parse", "HEAD"], { cwd: repoDir, encoding: "utf8" }).trim();
    }
  }
  const prompt = buildPrompt(task, repoDir);
  fs.writeFileSync(path.join(runDir, "prompt.md"), prompt);
  const meta = { task: task.id, model, runDir, repoDir, initial, prepared: new Date().toISOString() };
  fs.writeFileSync(path.join(runDir, "meta.json"), JSON.stringify(meta, null, 2));
  return { ...meta, prompt };
}

async function check(task, meta, attempt) {
  applyHiddenTests(task, meta.repoDir);
  return runCommands(task.check, { cwd: meta.repoDir, minutes: task.checkMinutes, logFile: path.join(meta.runDir, `check-${attempt}.log`) });
}

async function cmdRun() {
  if (!values.task) die("--task <課題.json> を付ける");
  const task = loadTask(values.task);
  const m = MODELS[values.model];
  if (!m || m.manual) die("--model は deepseek か kimi（Claude は prepare と check で手で）");
  const testing = Boolean(values.upstream);
  const dataRoot = path.resolve(values["data-root"] ?? openCodeDataRoot());
  if (!testing && !fs.existsSync(path.join(rgDir(), "rg.exe"))) die(`ripgrep がない（${rgDir()}）。先に node setup.mjs を動かす。`);
  let key = "test-key-not-secret";
  if (!testing) {
    key = await readCredential(m.credential);
    if (!key) die(`資格情報マネージャーに ${m.credential} がない。PowerShell で次を打ち、聞かれたら鍵を貼る：\n  cmdkey /generic:${m.credential} /user:altair /pass`);
  }
  const capYen = Number(values.cap ?? task.capYen);
  const minutes = Number(values.minutes ?? task.minutes);
  const meta = await prepareRun(task, values.model);
  const result = { time: new Date().toISOString(), task: task.id, model: values.model, runDir: meta.runDir, attempts: [], asks: [], pass: false, passOn: null, stoppedBy: null };
  if (meta.setupFailed) {
    save({ ...result, stoppedBy: "setup", setup: meta.setupFailed.failed });
    die(`準備のコマンドに失敗した（${meta.setupFailed.failed}）。${path.join(meta.runDir, "setup.log")}`);
  }
  const label = `bench-${task.id}-${values.model}-${path.basename(meta.runDir).split("-").at(-1)}`;
  const relay = await startUsageRelay({ upstream: values.upstream ?? m.upstream, provider: m.provider, apiKey: key, logPath: path.join(dataDir, `usage-${m.provider}.jsonl`), capYen, label });
  const agentsMd = path.join(meta.repoDir, "AGENTS.md");
  const config = altairOpenCodeConfig({
    providers: { [m.provider]: { options: { baseURL: relay.url, apiKey: "via-altair-relay" } } },
    model: `${m.provider}/${m.model}`,
    smallModel: `${m.provider}/${m.model}`,
    enabledProviders: [m.provider],
    instructions: fs.existsSync(agentsMd) ? [agentsMd] : [],
    allowCommands: task.allow,
  });
  const oc = await startOpenCode({ dataRoot, cwd: meta.runDir, env: realRunEnv({ dataRoot, config, rgDir: rgDir() }), logPath: path.join(meta.runDir, "serve.log") });
  const events = fs.createWriteStream(path.join(meta.runDir, "events.jsonl"));
  const hub = new EventHub(oc.client, `/event?directory=${encodeURIComponent(meta.repoDir)}`);
  const started = Date.now();
  try {
    await hub.connected;
    const session = await oc.client.createSessionV1({ directory: meta.repoDir, agent: "altair", model: { providerID: m.provider, id: m.model }, title: `M0 ${task.id}` });
    const errors = [];
    hub.on(async (e) => {
      events.write(JSON.stringify(e) + "\n");
      if (e.data?.sessionID !== session.id) return;
      if (e.type === "session.error") errors.push(e.data.error);
      if (e.type === "permission.asked") {
        // 人がいない比べなので、規則にないものは理由を付けて断る（モデルはそのまま続けられる）
        result.asks.push({ permission: e.data.permission, patterns: e.data.patterns });
        const allowed = ["git status", "git diff", "git log", "git show", "git add", "git commit", ...task.allow].join("・");
        await oc.client.replyPermissionV1(e.data.id, meta.repoDir, "reject", `この比べでは使えない。使えるのは ${allowed}`).catch(() => {});
      }
    });
    const deadline = started + minutes * 60e3;
    let text = meta.prompt;
    for (let attempt = 1; attempt <= 2; attempt++) {
      const idle = hub.waitIdle(session.id, Math.max(1000, deadline - Date.now()));
      await oc.client.promptAsyncV1(session.id, meta.repoDir, { text, agent: "altair", model: { providerID: m.provider, modelID: m.model } });
      try {
        await idle;
      } catch {
        result.stoppedBy = "timeout";
        await oc.client.abortV1(session.id, meta.repoDir).catch(() => {});
        await hub.waitIdle(session.id, 30000).catch(() => {});
      }
      if (!result.stoppedBy && relay.state.blocked) result.stoppedBy = "cap";
      if (!result.stoppedBy && errors.length && !JSON.stringify(errors).includes("MessageAbortedError")) result.stoppedBy = "error";
      const c = await check(task, meta, attempt);
      result.attempts.push({ attempt, pass: c.ok, failed: c.failed, checkMs: c.ms });
      if (c.ok) {
        result.pass = true;
        result.passOn = attempt;
        break;
      }
      if (result.stoppedBy || attempt === 2) break;
      text = buildRetryPrompt(task, c);
    }
    result.errors = errors.map((e) => JSON.stringify(e).slice(0, 300));
  } finally {
    hub.close();
    events.end();
    await oc.stop();
    await relay.close();
  }
  result.minutes = (Date.now() - started) / 60e3;
  result.yen = relay.state.spentYen;
  const rows = readJsonl(path.join(dataDir, `usage-${m.provider}.jsonl`)).filter((r) => r.label === label && typeof r.hit === "number");
  const sum = (k) => rows.reduce((n, r) => n + (r[k] ?? 0), 0);
  result.tokens = { calls: rows.length, hit: sum("hit"), miss: sum("miss"), cacheWrite: sum("cacheWrite"), output: sum("output") };
  result.hitRate = result.tokens.hit / Math.max(1, result.tokens.hit + result.tokens.miss + result.tokens.cacheWrite);
  Object.assign(result, collectDiff(meta.repoDir, meta.initial, path.join(meta.runDir, "final.patch"), task.hiddenTests));
  save(result);
  console.log(`${task.id} × ${values.model}：${result.pass ? `確認に通った（${result.passOn} 回目）` : `通らなかった（${result.stoppedBy ?? "確認に落ちた"}）`}。${result.yen.toFixed(1)} 円・${result.minutes.toFixed(1)} 分・命中率 ${(result.hitRate * 100).toFixed(1)}%・断った ${result.asks.length} 回`);
  if (result.testFilesChanged.length) console.log(`テストのファイルを変えている：${result.testFilesChanged.join(", ")}（確認を緩めていないか見る）`);
  console.log(`作業の場所：${meta.runDir}（差分は final.patch、確認の出力は check-*.log）`);
}

async function cmdPrepare() {
  if (!values.task) die("--task <課題.json> を付ける");
  if (values.model !== "claude") die("prepare は --model claude だけ（DeepSeek・Kimi は run）");
  const task = loadTask(values.task);
  const meta = await prepareRun(task, "claude");
  if (meta.setupFailed) die(`準備のコマンドに失敗した（${meta.setupFailed.failed}）。${path.join(meta.runDir, "setup.log")}`);
  console.log(`作業の場所：${meta.repoDir}`);
  console.log(`頼みの文：${path.join(meta.runDir, "prompt.md")}`);
  console.log("PowerShell の窓で次を打ち、Claude Code に頼みの文を貼る。終わったら check を動かす：");
  console.log(`  cd "${meta.repoDir}"; claude`);
  console.log(`  node bench.mjs check --run "${meta.runDir}"`);
}

async function cmdCheck() {
  if (!values.run) die("--run <作業の場所> を付ける");
  const runDir = path.resolve(values.run);
  const meta = JSON.parse(fs.readFileSync(path.join(runDir, "meta.json"), "utf8"));
  const task = loadTask(path.join(runDir, "task.json"));
  const before = readJsonl(resultsFile).filter((r) => r.runDir === runDir);
  const attempt = before.length + 1;
  if (attempt > 2) die("この作業はもう 2 回確かめた（2 回落ちたら止める決まり）");
  const c = await check(task, meta, attempt);
  const result = {
    time: new Date().toISOString(),
    task: task.id,
    model: meta.model,
    runDir,
    attempts: [...(before.at(-1)?.attempts ?? []), { attempt, pass: c.ok, failed: c.failed, checkMs: c.ms }],
    pass: c.ok,
    passOn: c.ok ? attempt : null,
    stoppedBy: null,
    minutes: values.minutes ? Number(values.minutes) : null,
    ...collectDiff(meta.repoDir, meta.initial, path.join(runDir, "final.patch"), task.hiddenTests),
  };
  save(result);
  console.log(`${task.id} × ${meta.model}：${c.ok ? `確認に通った（${attempt} 回目）` : `確認に落ちた（${c.failed}）。出力：${path.join(runDir, `check-${attempt}.log`)}`}`);
  if (!c.ok && attempt === 1) console.log("出力の終わりを Claude に渡して直してもらい、もう一度 check を動かしてよい（2 回まで）");
  if (result.testFilesChanged.length) console.log(`テストのファイルを変えている：${result.testFilesChanged.join(", ")}`);
}

function cmdTable() {
  const t = resultTable(readJsonl(resultsFile));
  console.log(t.md);
  console.log(`\nDeepSeek か Kimi で確認に通った課題：${t.passedCheap} / ${t.total} 件 → ${t.met ? "次へ進む条件を満たす" : t.total < 5 ? "まだ 5 件そろっていない" : "次へ進む条件を満たさない（作らずに Max を続ける）"}`);
}

/** お金を使う前に課題の定義を確かめる：出発点＋隠したテストは落ち、reference では通るはず（AI は動かさない） */
async function cmdVerify() {
  if (!values.task) die("--task <課題.json> を付ける");
  const task = loadTask(values.task);
  if (!task.reference) die("verify には reference（答えの commit）が要る");
  const results = {};
  for (const [name, t, expectPass] of [
    ["出発点＋隠したテスト", task, false],
    ["答えの commit", { ...task, id: `${task.id}-ref`, base: task.reference }, true],
  ]) {
    const meta = await prepareRun(t, "verify");
    if (meta.setupFailed) die(`${name}：準備のコマンドに失敗した（${meta.setupFailed.failed}）。${path.join(meta.runDir, "setup.log")}`);
    const c = await check(task, meta, 1);
    results[name] = c.ok === expectPass;
    console.log(`${name}：${c.ok ? "通った" : `落ちた（${c.failed}）`} → ${c.ok === expectPass ? "想定どおり" : "想定と違う"}（${path.join(meta.runDir, "check-1.log")}）`);
  }
  const ok = Object.values(results).every(Boolean);
  console.log(ok ? "課題の定義は使える" : "課題の定義を見直す（隠したテスト・確認のコマンド・base と reference）");
  process.exitCode = ok ? 0 : 1;
}

const cmds = { run: cmdRun, prepare: cmdPrepare, check: cmdCheck, table: cmdTable, verify: cmdVerify };
if (!cmds[cmd]) die("使い方：node bench.mjs verify|run|prepare|check|table …（ファイルの先頭の説明）");
await cmds[cmd]();
