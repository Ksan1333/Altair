#!/usr/bin/env node
// M0：実際の課題 5 件を DeepSeek・Kimi・Claude で比べる（docs/m0/README.md の 3 章）。
// 使い方（PowerShell の窓で、tools/m0 で）:
//   node bench.mjs all
//       tasks/ の課題を全部流す。DeepSeek で解かせ、通らなかった課題だけ Kimi で解かせる。済んだ組み合わせは飛ばすので、
//       途中で止まっても（残高切れ・Ctrl+C など）もう一度打てば続きから。最初と最後に残高、最後に結果の表・次へ進む条件・
//       キャッシュの命中率を出す
//   node bench.mjs verify --task <課題.json>
//       お金を使う前に：出発点＋隠したテストで落ち、答えの commit で通るかを確かめる（AI は動かさない）
//   node bench.mjs run --task <課題.json> --model deepseek|kimi [--cap 300] [--minutes 30]
//       1 件だけ：作業の場所を作る → OpenCode に頼む → Altair が確認する。落ちたら 1 回だけ出力を渡して直させる
//   node bench.mjs prepare --task <課題.json> --model claude
//       Claude 用の作業の場所と頼みの文を作る（Claude Code は手で開く。Altair からは動かさない）
//   node bench.mjs check --run <作業の場所>
//       Claude の作業を確かめて記録する（2 回まで）
//   node bench.mjs table
//       結果の表と、次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で通る）
// 1 件ごとの上限は課題の capYen（--cap で変えられる）。全体の上限は、各社に前払いした残高（尽きると上流が断り、止まる）。
// 鍵は資格情報マネージャーの altair.deepseek・altair.moonshot から中継が読む。OpenCode には渡さない。
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import {
  MODELS,
  NOT_COUNTED,
  STOPPED,
  counted,
  stopReason,
  taskFiles,
  loadTask,
  makeSnapshot,
  applyHiddenTests,
  runCommands,
  buildPrompt,
  buildRetryPrompt,
  collectDiff,
  resultTable,
} from "./lib/bench.mjs";
import { readCredential } from "./lib/credential.mjs";
import { fetchBalance } from "./lib/balance.mjs";
import { startUsageRelay } from "./lib/usage-relay.mjs";
import { startOpenCode, EventHub, realRunEnv } from "./lib/opencode.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";
import { m0DataDir, m0WorkDir, openCodeDataRoot, rgDir } from "./lib/paths.mjs";
import { readJsonl, summarize, THRESHOLDS } from "./lib/report.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: {
    task: { type: "string" },
    tasks: { type: "string" },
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
const tasksDir = path.resolve(values.tasks ?? path.join(here, "tasks"));
const resultsFile = path.join(dataDir, "bench.jsonl");
const testing = Boolean(values.upstream);
const NAME = { deepseek: "DeepSeek", kimi: "Kimi", claude: "Claude" };
const SITE = { deepseek: "https://platform.deepseek.com", kimi: "https://platform.kimi.ai" };
const stamp = () => new Date(Date.now() + 9 * 3600e3).toISOString().slice(0, 19).replace(/[-:T]/g, "");
const save = (r) => {
  fs.mkdirSync(dataDir, { recursive: true });
  fs.appendFileSync(resultsFile, JSON.stringify(r) + "\n");
};
const die = (msg) => {
  console.error(msg);
  process.exit(1);
};
/** --cap・--minutes で、課題の上限と時間を変える */
const overrides = () => ({ ...(values.cap ? { capYen: Number(values.cap) } : {}), ...(values.minutes ? { minutes: Number(values.minutes) } : {}) });
const keyHelp = (model) => `資格情報マネージャーに ${MODELS[model].credential} がない。PowerShell で次を打ち、聞かれたら鍵を貼る：\n  cmdkey /generic:${MODELS[model].credential} /user:altair /pass`;

// 鍵は PowerShell で読むので遅い。1 回の起動で、モデルごとに 1 回だけ読む
const keys = new Map();
async function keyFor(model) {
  if (testing) return "test-key-not-secret";
  if (!keys.has(model)) keys.set(model, await readCredential(MODELS[model].credential));
  return keys.get(model);
}

/** 本物で動かす前の確かめ。問題があれば、利用者がすることを返す */
function preflight() {
  if (!testing && !fs.existsSync(path.join(rgDir(), "rg.exe"))) return `ripgrep がない（${rgDir()}）。先に node setup.mjs を動かす。`;
  return null;
}

/** 数えない止まり方のときに、利用者がすること */
function stopHelp(r) {
  const n = NAME[r.model];
  return {
    balance: `${n} の残高が尽きた。${SITE[r.model]} で足してから、同じコマンドをもう一度打つ（済んだものは飛ばして続きから）`,
    auth: `${n} の鍵が通らない（401）。鍵を作り直して登録し直してから、同じコマンドをもう一度打つ：\n  cmdkey /generic:${MODELS[r.model].credential} /user:altair /pass`,
    "daily-limit": `${n} の 1 日の上限に当たった。明日、同じコマンドをもう一度打つ`,
    "rate-limit": `${n} が混んでいて（429 が続いて）止まった。しばらくおいて、同じコマンドをもう一度打つ`,
    network: `${n} につながらなくなって止まった。ネットにつながっているか確かめて、同じコマンドをもう一度打つ`,
    setup: `準備のコマンド（pnpm install など）に失敗した。${path.join(r.runDir, "setup.log")} を見て直してから、同じコマンドをもう一度打つ`,
  }[r.stoppedBy];
}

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

/**
 * 1 件を 1 つのモデル（deepseek・kimi）で解かせ、Altair が確かめる。結果は bench.jsonl に足して返す。
 * 失敗してもプロセスは終えない（all が続けられるように）。stoppedBy が NOT_COUNTED なら、モデルの出来としては数えない
 */
async function runOne(task, model, key, { capYen = task.capYen, minutes = task.minutes } = {}) {
  const m = MODELS[model];
  const dataRoot = path.resolve(values["data-root"] ?? openCodeDataRoot());
  const meta = await prepareRun(task, model);
  const result = { time: new Date().toISOString(), task: task.id, model, runDir: meta.runDir, attempts: [], asks: [], pass: false, passOn: null, stoppedBy: null };
  if (meta.setupFailed) {
    Object.assign(result, { stoppedBy: "setup", setup: meta.setupFailed.failed });
    save(result);
    console.log(`${task.id} × ${NAME[model]}：準備のコマンドに失敗した（${meta.setupFailed.failed}）。${path.join(meta.runDir, "setup.log")}`);
    return result;
  }
  const label = `bench-${task.id}-${model}-${path.basename(meta.runDir).split("-").at(-1)}`;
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
  let oc = null;
  let hub = null;
  const events = fs.createWriteStream(path.join(meta.runDir, "events.jsonl"));
  const started = Date.now();
  try {
    oc = await startOpenCode({ dataRoot, cwd: meta.runDir, env: realRunEnv({ dataRoot, config, rgDir: rgDir() }), logPath: path.join(meta.runDir, "serve.log") });
    hub = new EventHub(oc.client, `/event?directory=${encodeURIComponent(meta.repoDir)}`);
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
      let timedOut = false;
      try {
        await idle;
      } catch {
        timedOut = true;
        await oc.client.abortV1(session.id, meta.repoDir).catch(() => {});
        await hub.waitIdle(session.id, 30000).catch(() => {});
      }
      result.stoppedBy = stopReason({ timedOut, relay: relay.state, errors });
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
    if (relay.state.fatal) result.upstream = { status: relay.state.fatal.status, message: relay.state.fatal.message };
  } finally {
    hub?.close();
    events.end();
    await oc?.stop();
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
  const why = STOPPED[result.stoppedBy] ?? "確認に落ちた";
  console.log(`${task.id} × ${NAME[model]}：${result.pass ? `確認に通った（${result.passOn} 回目）` : `通らなかった（${why}）`}。${result.yen.toFixed(1)} 円・${result.minutes.toFixed(1)} 分・命中率 ${(result.hitRate * 100).toFixed(1)}%・断った ${result.asks.length} 回`);
  if (result.testFilesChanged.length) console.log(`テストのファイルを変えている：${result.testFilesChanged.join(", ")}（確認を緩めていないか見る）`);
  console.log(`作業の場所：${meta.runDir}（差分は final.patch、確認の出力は check-*.log）`);
  return result;
}

async function cmdRun() {
  if (!values.task) die("--task <課題.json> を付ける");
  const task = loadTask(values.task);
  const model = values.model;
  if (!MODELS[model] || MODELS[model].manual) die("--model は deepseek か kimi（Claude は prepare と check で手で）");
  const problem = preflight();
  if (problem) die(problem);
  const key = await keyFor(model);
  if (!key) die(keyHelp(model));
  const r = await runOne(task, model, key, overrides());
  if (!r.pass && NOT_COUNTED.has(r.stoppedBy)) {
    console.log(`モデルの出来とは関係なく止まったので、この結果は数えない。${stopHelp(r)}`);
    process.exitCode = 1;
  }
}

/** 残高を出す（試すときは出さない） */
async function showBalances(title) {
  if (testing) return;
  console.log(title);
  for (const model of ["deepseek", "kimi"]) {
    const key = await keyFor(model);
    console.log(`  ${NAME[model]}：${key ? await fetchBalance(model, key) : "鍵がない"}`);
  }
}

/** 比べの呼び出しの、キャッシュの命中率（中継の記録のうち、名前が bench- で始まるもの） */
function showHitRates() {
  const pct = (x) => (x === null || x === undefined ? "-" : `${(x * 100).toFixed(1)}%`);
  console.log("\nキャッシュの命中率（比べの呼び出しの分。本番の使い方とは違うので参考。基準は仕様書 4 章の DeepSeek の分）");
  for (const model of ["deepseek", "kimi"]) {
    const rows = readJsonl(path.join(dataDir, `usage-${MODELS[model].provider}.jsonl`)).filter((r) => String(r.label ?? "").startsWith("bench-"));
    const s = summarize(rows);
    if (!s.total.calls) {
      console.log(`  ${NAME[model]}：まだ呼び出しがない`);
      continue;
    }
    let line = `  ${NAME[model]}：全体 ${pct(s.total.hitRate)}（呼び出し ${s.total.calls} 回・${s.total.costYen.toFixed(1)} 円）`;
    if (model === "deepseek") line += `。空き時間帯 ${pct(s.band.offPeak.hitRate)}（基準 ${pct(THRESHOLDS.offPeak)}）・混む時間帯 ${pct(s.band.peak.hitRate)}（基準 ${pct(THRESHOLDS.peak)}）`;
    console.log(line);
  }
}

/** 課題を全部流す：DeepSeek → 通らなかったものだけ Kimi。済んだ組み合わせ（数える結果があるもの）は飛ばす */
async function cmdAll() {
  if (!fs.existsSync(tasksDir)) die(`課題のフォルダーがない（${tasksDir}）`);
  const tasks = taskFiles(tasksDir).map((f) => loadTask(f));
  if (!tasks.length) die(`課題がない（${tasksDir}）`);
  const problem = preflight();
  if (problem) die(problem);
  console.log(`課題 ${tasks.length} 件（${tasksDir}）。DeepSeek で解かせ、通らなかった課題だけ Kimi で解かせる。済んだものは飛ばす`);
  await showBalances("\n始める前の残高");
  const lastOf = (id, model) =>
    readJsonl(resultsFile)
      .filter((r) => r.task === id && r.model === model)
      .at(-1);
  const paused = new Map(); // この回ではもう使わないモデル → 利用者がすること
  let halted = null; // 全体を止めた理由
  for (const model of ["deepseek", "kimi"]) {
    for (const task of tasks) {
      if (halted || paused.has(model)) break;
      const mine = lastOf(task.id, model);
      if (counted(mine)) {
        console.log(`${task.id} × ${NAME[model]}：済み（${mine.pass ? `確認に通った・${mine.passOn} 回目` : `通らなかった・${STOPPED[mine.stoppedBy] ?? "確認に落ちた"}`}）`);
        continue;
      }
      if (model === "kimi") {
        const ds = lastOf(task.id, "deepseek");
        // DeepSeek で通った課題は要らない。DeepSeek の結果がまだの課題（残高切れなど）は、DeepSeek を先にする
        if (ds?.pass || !counted(ds)) continue;
      }
      const key = await keyFor(model);
      if (!key) {
        paused.set(model, keyHelp(model));
        break;
      }
      const o = overrides();
      console.log(`\n${task.id} × ${NAME[model]}：始める（上限 ${o.capYen ?? task.capYen} 円・${o.minutes ?? task.minutes} 分）`);
      let r;
      try {
        r = await runOne(task, model, key, o);
      } catch (e) {
        halted = `${task.id} × ${NAME[model]} の途中で、思わぬ失敗で止めた（${e?.message ?? e}）。同じコマンドをもう一度打つと、この組み合わせからやり直す`;
        break;
      }
      if (r.pass || !NOT_COUNTED.has(r.stoppedBy)) continue;
      if (r.stoppedBy === "setup" || r.stoppedBy === "network") halted = stopHelp(r);
      else paused.set(model, stopHelp(r));
    }
  }
  await showBalances("\n終わったあとの残高");
  const t = resultTable(readJsonl(resultsFile), tasks.map((x) => x.id));
  console.log(`\n${t.md}`);
  console.log(`\nDeepSeek か Kimi で確認に通った課題：${t.passedCheap} / ${t.total} 件 → ${t.verdict}`);
  showHitRates();
  const left = [halted, ...paused.values()].filter(Boolean);
  if (left.length) {
    console.log("\n途中で止まった（数えていない）：");
    for (const s of left) console.log(`- ${s}`);
    process.exitCode = 1;
  }
}

async function cmdPrepare() {
  if (!values.task) die("--task <課題.json> を付ける");
  if (values.model !== "claude") die("prepare は --model claude だけ（DeepSeek・Kimi は run か all）");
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
  const ids = fs.existsSync(tasksDir) ? taskFiles(tasksDir).map((f) => loadTask(f).id) : undefined;
  const results = readJsonl(resultsFile);
  const t = resultTable(results, ids);
  console.log(t.md);
  console.log(`\nDeepSeek か Kimi で確認に通った課題：${t.passedCheap} / ${t.total} 件 → ${t.verdict}`);
  const others = ids ? [...new Set(results.map((r) => r.task).filter((id) => !ids.includes(id)))] : [];
  if (others.length) console.log(`課題のフォルダー（${tasksDir}）にない課題の結果は数えない：${others.join("・")}`);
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

const cmds = { all: cmdAll, run: cmdRun, prepare: cmdPrepare, check: cmdCheck, table: cmdTable, verify: cmdVerify };
if (!cmds[cmd]) die("使い方：node bench.mjs all|verify|run|prepare|check|table …（ファイルの先頭の説明）");
await cmds[cmd]();
