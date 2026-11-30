// M0 の比べ（実際の課題 5 件を DeepSeek・Kimi・Claude で）の部品。
// - 課題は「過去の本物の commit をやり直す」形。出発点は base の中身だけ（履歴を渡さないので答えを覗けない）
// - 確認は Altair（このスクリプト）が行う。reference の commit からテストを足してから、課題の確認のコマンドを動かす
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

export const MODELS = {
  deepseek: { provider: "deepseek", model: "deepseek-flash", upstream: "https://api.deepseek.com", credential: "altair.deepseek" },
  kimi: { provider: "moonshotai", model: "kimi-k3.1-pro", upstream: "https://api.moonshot.ai/v1", credential: "altair.moonshot" },
  claude: { manual: true },
};

/**
 * モデルの出来とは関係のない止まり方。結果は残すが「通らなかった」とは数えず、all はやり直す。
 * balance：残高切れ／auth：鍵が通らない／daily-limit：1 日の上限／rate-limit：上流が混んで（429 が続いて）止まった／
 * network：上流につながらなくなって止まった／setup：準備のコマンド（pnpm install など）に失敗
 */
export const NOT_COUNTED = new Set(["balance", "auth", "daily-limit", "rate-limit", "network", "setup"]);
/** 数えてよい結果か（通った、またはモデルの作業の結果として通らなかった） */
export const counted = (r) => Boolean(r) && (r.pass || !NOT_COUNTED.has(r.stoppedBy));

/**
 * 1 回の頼みが終わったあとの止まり方（null なら止まっていないので確認に進む）。
 * OpenCode は 429・つながらないときに何回かやり直してから session.error で止まる（時間切れとは限らない）ので、
 * 止まったときの最後の上流の状態（中継の lastStatus。つながらなければ 0）で見分ける。
 * @param {object} o
 * @param {boolean} o.timedOut  時間切れで止めたか
 * @param {object} o.relay      中継の state（fatal・lastStatus・blocked）
 * @param {object[]} [o.errors] OpenCode の session.error
 */
export function stopReason({ timedOut, relay, errors = [] }) {
  const ended = timedOut || errors.length > 0;
  if (relay.fatal) return relay.fatal.kind;
  if (ended && relay.lastStatus === 429) return "rate-limit";
  if (ended && relay.lastStatus === 0) return "network";
  if (timedOut) return "timeout";
  if (relay.blocked) return "cap";
  if (errors.length && !JSON.stringify(errors).includes("MessageAbortedError")) return "error";
  return null;
}

/** 課題のフォルダーの *.json（名前の順） */
export function taskFiles(dir) {
  return fs
    .readdirSync(dir)
    .filter((f) => f.endsWith(".json"))
    .sort()
    .map((f) => path.join(dir, f));
}

const GIT_READ = ["git status", "git diff", "git log", "git show", "git add", "git commit", "git restore", "git rev-parse"];
const TEST_FILE = /(^|\/)(tests?|__tests__|spec)\/|\.(test|spec)\.[cm]?[jt]sx?$|_test\.(rs|go|py)$|Tests?\.cs$/i;

/** 課題のファイルを読んで確かめる */
export function loadTask(file) {
  const t = JSON.parse(fs.readFileSync(file, "utf8"));
  const need = ["id", "repo", "base", "prompt", "check"];
  const missing = need.filter((k) => t[k] === undefined || t[k] === "");
  if (missing.length) throw new Error(`${file}: ${missing.join("・")} がない`);
  if (!/^[a-z0-9][a-z0-9-]*$/i.test(t.id)) throw new Error(`${file}: id は英数字とハイフンで`);
  if (t.hiddenTests?.length && !t.reference) throw new Error(`${file}: hiddenTests には reference が要る`);
  // 課題のファイルにユーザー名入りのパスを書かずに済むように
  t.repo = t.repo.replace(/%USERPROFILE%/gi, os.homedir()).replace(/^~(?=[\\/])/, os.homedir());
  return {
    allow: [],
    setup: [],
    hiddenTests: [],
    minutes: 30,
    checkMinutes: 20,
    capYen: 300,
    ...t,
    check: [t.check].flat(),
    setup: [t.setup ?? []].flat(),
  };
}

const sysTar = () => path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
const gitq = (cwd, ...args) => execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 64 * 1024 * 1024 });

/**
 * base の中身だけを新しいリポジトリにする（履歴・remote なし。push する先がない）。
 * @returns {{ dir, initial }} initial は出発点の commit
 */
export function makeSnapshot(task, dir) {
  fs.mkdirSync(dir, { recursive: true });
  if (fs.readdirSync(dir).length) throw new Error(`空ではない：${dir}`);
  const tar = path.join(os.tmpdir(), `altair-bench-${process.pid}-${Date.now()}.tar`);
  try {
    gitq(task.repo, "archive", "--format=tar", "-o", tar, task.base);
    execFileSync(process.platform === "win32" ? sysTar() : "tar", ["-xf", tar, "-C", dir]);
  } finally {
    fs.rmSync(tar, { force: true });
  }
  gitq(dir, "init", "-q", "-b", "main");
  gitq(dir, "config", "user.name", "Altair M0");
  gitq(dir, "config", "user.email", "altair-m0@localhost");
  gitq(dir, "config", "core.autocrlf", "false");
  gitq(dir, "add", "-A");
  gitq(dir, "commit", "-q", "--no-verify", "-m", `M0 の課題 ${task.id} の出発点`);
  return { dir, initial: gitq(dir, "rev-parse", "HEAD").trim() };
}

/** reference の commit から、隠したテストを上書きで置く */
export function applyHiddenTests(task, dir) {
  for (const rel of task.hiddenTests) {
    const buf = execFileSync("git", ["show", `${task.reference}:${rel.replace(/\\/g, "/")}`], { cwd: task.repo, maxBuffer: 64 * 1024 * 1024 });
    const to = path.join(dir, rel);
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.writeFileSync(to, buf);
  }
}

/** コマンドを 1 つずつ動かす（cmd.exe）。1 つでも 0 以外で止める。出力は file に書く */
export async function runCommands(commands, { cwd, minutes, logFile, env = process.env }) {
  const started = Date.now();
  let all = "";
  for (const command of commands) {
    all += `\n$ ${command}\n`;
    const r = await new Promise((resolve) => {
      const child = spawn(command, { cwd, env, shell: true, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
      let out = "";
      child.stdout.on("data", (d) => (out += d));
      child.stderr.on("data", (d) => (out += d));
      const timer = setTimeout(() => {
        out += `\n（${minutes} 分を超えたので止めた）\n`;
        if (process.platform === "win32") spawn("taskkill", ["/pid", String(child.pid), "/t", "/f"], { windowsHide: true });
        else child.kill("SIGKILL");
      }, minutes * 60e3);
      child.on("exit", (code) => {
        clearTimeout(timer);
        resolve({ code, out });
      });
    });
    all += r.out + `\n（終了コード ${r.code}）\n`;
    if (r.code !== 0) {
      if (logFile) fs.writeFileSync(logFile, all);
      return { ok: false, failed: command, code: r.code, ms: Date.now() - started, tail: all.slice(-4000) };
    }
  }
  if (logFile) fs.writeFileSync(logFile, all);
  return { ok: true, ms: Date.now() - started, tail: all.slice(-1500) };
}

/** エージェントに渡す頼み */
export function buildPrompt(task, dir) {
  const cmds = [...GIT_READ, ...task.allow].join("・");
  return [
    task.prompt.trim(),
    "",
    "---",
    "作業の決まり",
    `- この作業のフォルダー（${dir}）の中だけで作業する。git push・git tag・gh は使えない`,
    `- 聞かずに使えるコマンド：${cmds}`,
    "- ほかのコマンドは断られる。断られたら、使えるコマンドだけで進める",
    "- 終わったら、変更を git commit する",
    `- 確かめ方：作業のあとで ${task.check.join(" と ")} を動かす。課題に合ったテストが足されることがある`,
  ].join("\n");
}

export function buildRetryPrompt(task, check) {
  return [`確認（${check.failed}）に落ちた。出力の終わりの部分：`, "```", check.tail.trim(), "```", "直して、もう一度 git commit する。"].join("\n");
}

/** 最初の commit からの変更（まだ commit していないものも含める） */
export function collectDiff(dir, initial, patchFile, hiddenTests = []) {
  gitq(dir, "add", "-A");
  const names = gitq(dir, "diff", "--cached", "--name-only", initial).split("\n").filter(Boolean);
  const stat = gitq(dir, "diff", "--cached", "--shortstat", initial).trim();
  if (patchFile) fs.writeFileSync(patchFile, gitq(dir, "diff", "--cached", initial));
  const hidden = new Set(hiddenTests.map((p) => p.replace(/\\/g, "/")));
  return {
    files: names.filter((n) => !hidden.has(n)),
    stat,
    // 隠したテストのほかのテストを変えていたら、確認を緩めていないか目で見る
    testFilesChanged: names.filter((n) => !hidden.has(n) && TEST_FILE.test(n)),
  };
}

export const STOPPED = {
  timeout: "時間切れ",
  cap: "上限",
  error: "失敗",
  setup: "準備に失敗（数えない）",
  balance: "残高切れ（数えない）",
  auth: "鍵が通らない（数えない）",
  "daily-limit": "1 日の上限（数えない）",
  "rate-limit": "混んで止まった（数えない）",
  network: "つながらない（数えない）",
};
const mark = (r) => {
  if (!r) return "—";
  if (r.pass) return `○ ${r.passOn} 回目`;
  return `× ${STOPPED[r.stoppedBy] ?? "確認に落ちた"}`;
};
const detail = (r) => {
  if (!r) return "";
  const parts = [];
  if (typeof r.yen === "number") parts.push(`${r.yen.toFixed(0)} 円`);
  if (typeof r.minutes === "number") parts.push(`${r.minutes.toFixed(0)} 分`);
  if (r.testFilesChanged?.length) parts.push("テストを変えた");
  return parts.length ? `（${parts.join("・")}）` : "";
};

/**
 * 結果（bench.jsonl）から、課題 × モデルの表と、次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で通る）を出す。
 * 同じ課題とモデルを何度か回したら、最後の結果を使う。
 */
/**
 * 課題 × モデルの表と、次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で確認に通る）。
 * @param {object[]} results bench.jsonl の行（同じ課題とモデルは最後の行を使う）
 * @param {string[]} [taskIds] 課題の一覧。渡せば、結果のない課題も行にし、一覧にない課題の結果は数えない
 */
export function resultTable(results, taskIds) {
  const last = new Map();
  for (const r of results) last.set(`${r.task}\t${r.model}`, r);
  const tasks = taskIds ?? [...new Set(results.map((r) => r.task))];
  const rows = tasks.map((t) => ({ task: t, cells: Object.fromEntries(["deepseek", "kimi", "claude"].map((m) => [m, last.get(`${t}\t${m}`)])) }));
  const passedCheap = rows.filter((r) => r.cells.deepseek?.pass || r.cells.kimi?.pass).length;
  // まだ決まっていない課題：安いモデルで通っておらず、DeepSeek と Kimi の数える結果がそろっていない
  const unsettled = rows.filter((r) => !(r.cells.deepseek?.pass || r.cells.kimi?.pass) && !(counted(r.cells.deepseek) && counted(r.cells.kimi))).length;
  const met = tasks.length >= 5 && passedCheap >= 3;
  const verdict = met
    ? "次へ進む条件を満たす"
    : tasks.length < 5
      ? "まだ 5 件そろっていない"
      : passedCheap + unsettled < 3
        ? "次へ進む条件を満たさない（作らずに Max を続ける）"
        : `まだ決まらない（結果のそろっていない課題が ${unsettled} 件）`;
  const md = [
    "| 課題 | DeepSeek | Kimi | Claude |",
    "| --- | --- | --- | --- |",
    ...rows.map((r) => `| ${r.task} | ${["deepseek", "kimi", "claude"].map((m) => mark(r.cells[m]) + detail(r.cells[m])).join(" | ")} |`),
  ].join("\n");
  return { rows, passedCheap, unsettled, total: tasks.length, met, verdict, md };
}
