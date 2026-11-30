#!/usr/bin/env node
// M1-3：本物の OpenCode 1.19.6 を、Altair の Rust の作り（crates/altair-core/src/opencode。起こし方・中継・出来事・承認の API）で
// 動かして確かめる（鍵もお金も使わない。偽の上流だけ）。中身は crates/altair-core/examples/agent_probe.rs が動かし、ここは
// 偽の上流と作業のフォルダーを用意して、結果を確かめる。
// 使い方（先に cargo build -p altair-core --example agent_probe と、tools/m0 で npm ci）:
//   node probe-agent-rs.mjs [出力先]   （既定は tools/m0/out/probe-agent-rs）
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { opencodeBin, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo } from "./lib/fixture.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-agent-rs"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const summary = { opencodeVersion: OPENCODE_VERSION, checks: {}, findings: {} };
const check = (name, ok, detail) => {
  summary.checks[name] = { ok: Boolean(ok), detail };
  console.log(`${ok ? "OK  " : "NG  "} ${name}${detail !== undefined ? "  " + JSON.stringify(detail).slice(0, 300) : ""}`);
};

// ---- 偽の上流：場面ごとに 1 回目で 1 つのコマンドを呼び、2 回目で終わる ----
const COMMAND = {
  shell: 'echo "shell=$SHELL"',
  push: "git push origin main",
  reject: 'node -e "console.log(41+1)"',
  hooks: "git rev-parse --git-path hooks",
};
const scenarioOf = (body) => {
  const first = (body.messages ?? []).find((m) => m.role === "user");
  return JSON.stringify(first?.content ?? "").match(/\[scenario:([a-z]+)\]/)?.[1] ?? "none";
};
const mock = await startMockModel({
  prefixKey: (body) => `${scenarioOf(body)}:${body.tools?.length ? "agent" : "aux"}`,
  respond: (body, ctx) => {
    ctx.info.scenario = scenarioOf(body);
    if (!body.tools?.length) return { text: "試し" };
    const step = (body.messages ?? []).filter((m) => m.role === "tool").length;
    const command = COMMAND[ctx.info.scenario];
    return step || !command ? { text: "終わりました。" } : { toolCalls: [{ name: "bash", args: { command, description: "試し" } }] };
  },
});
const toolOutput = (scenario) => {
  const r = mock.requests.filter((m) => m.info.scenario === scenario && m.body.tools?.length).at(-1);
  const tool = (r?.body.messages ?? []).find((m) => m.role === "tool");
  return typeof tool?.content === "string" ? tool.content : JSON.stringify(tool?.content ?? "");
};
const systemOf = (scenario) => {
  const r = mock.requests.find((m) => m.info.scenario === scenario && m.body.tools?.length);
  return (r?.body.messages ?? []).filter((m) => m.role === "system").map((m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content))).join("\n");
};

const { worktree: wt } = makeSampleRepo(out);
const exe = path.join(repoRoot, "target", "debug", "examples", process.platform === "win32" ? "agent_probe.exe" : "agent_probe");
const dataDir = path.join(out, "altair");
const proc = spawn(exe, [dataDir, mock.url, opencodeBin(), wt], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
proc.stderr.on("data", (d) => fs.appendFileSync(path.join(out, "probe-stderr.log"), d));
const lines = [];
const done = await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(new Error("agent_probe が終わらない（probe-stderr.log を見る）")), 8 * 60 * 1000);
  readline.createInterface({ input: proc.stdout }).on("line", (l) => {
    const v = JSON.parse(l);
    lines.push(v);
    if (v.done) {
      clearTimeout(timer);
      resolve(v);
    }
  });
  proc.once("exit", (c) => reject(new Error(`agent_probe が終わった（${c}）。probe-stderr.log を見る`)));
}).catch((e) => {
  summary.error = String(e.stack ?? e);
  return null;
});
const by = Object.fromEntries(lines.filter((l) => l.scenario).map((l) => [l.scenario, l]));
const alive = (pid) => {
  try {
    return execFileSync("tasklist", ["/FI", `PID eq ${pid}`, "/NH"], { encoding: "utf8" }).includes(String(pid));
  } catch {
    return false;
  }
};

if (done) {
  const db = new DatabaseSync(path.join(dataDir, "altair.db"), { readOnly: true });
  const approvals = db.prepare("SELECT task_id, kind, status, decided_by, body FROM approvals ORDER BY id").all();
  const usage = db.prepare("SELECT task_id, oc_session, status FROM usage ORDER BY id").all();
  const events = db.prepare("SELECT task_id, kind FROM task_events ORDER BY id").all();
  db.close();
  check("Rust から OpenCode 1.19.6 を起こし、様子が running になる", done.agent?.status?.state === "running" && done.agent?.version === "1.19.6", done.agent);
  check(
    "規則にないコマンドは承認を待ち、内蔵サーバーの API で「許す」と答えると動く（SHELL は Git Bash）",
    by.shell?.asked?.[0] === "bash" && by.shell.answered[0]?.status === 204 && /shell=.*bash/i.test(toolOutput("shell")),
    { asked: by.shell?.asked, out: toolOutput("shell").slice(0, 160) },
  );
  check("同じ承認への 2 度目の答えは 409 で断る", by.shell?.answered[0]?.again === 409 && by.reject?.answered[0]?.again === 409, by.shell?.answered.map((a) => a.again));
  check(
    "「断る」と理由がモデルに届き、コマンドは動かない",
    by.reject?.answered[0]?.status === 204 && toolOutput("reject").includes("[断る理由]") && !/\b42\b/.test(toolOutput("reject")),
    toolOutput("reject").slice(0, 200),
  );
  check("git push は聞かずに断る（作業の規則で git を広く許しても）", by.push?.asked.length === 0 && !/Everything up-to-date|->/.test(toolOutput("push")) && /deny|rule|拒否|denied|prevent/i.test(toolOutput("push")), {
    asked: by.push?.asked,
    out: toolOutput("push").slice(0, 200),
  });
  check("エージェントの git のフックは Altair の空のフォルダーを向く", by.hooks?.asked.length === 0 && /no-hooks/.test(toolOutput("hooks")), toolOutput("hooks").slice(0, 200));
  check("頼むときの system（リポジトリの AGENTS.md の代わり）がモデルに届く", systemOf("shell").includes("[system:altair-probe]"), systemOf("shell").length);
  const shellApproval = approvals.find((a) => a.task_id === "task-shell");
  check(
    "承認は作業に結びつけて記録し、答えた端末と結果を書く",
    shellApproval?.status === "once" && shellApproval.decided_by === "この PC" && approvals.find((a) => a.task_id === "task-reject")?.status === "rejected" && !approvals.some((a) => a.task_id === "task-push"),
    approvals.map((a) => [a.task_id, a.kind, a.status, a.decided_by]),
  );
  check("承認の中身に作業のフォルダーとコマンドが入る", JSON.parse(shellApproval?.body ?? "{}").command === COMMAND.shell && JSON.parse(shellApproval?.body ?? "{}").directory === wt, shellApproval?.body);
  check(
    "呼び出しはどれもセッションから作業に結びつく",
    usage.length >= 8 && usage.filter((u) => u.oc_session).every((u) => u.task_id?.startsWith("task-") && u.status === "ok"),
    { rows: usage.length, tasks: [...new Set(usage.map((u) => u.task_id))] },
  );
  check("作業の記録に承認と終わりが入る", ["task-shell", "task-push", "task-reject", "task-hooks"].every((t) => events.some((e) => e.task_id === t && e.kind === "session.idle")) && events.some((e) => e.task_id === "task-shell" && e.kind === "approval.asked"), events.length);

  // Altair が落ちたとき（強く終わらせる）に、OpenCode が残らない（Job）
  check("終わらせる前は OpenCode が動いている", alive(done.pid), done.pid);
  proc.kill();
  await new Promise((r) => setTimeout(r, 3000));
  check("Altair を強く終わらせると OpenCode も止まる（Job）", !alive(done.pid), done.pid);
}
proc.kill();
await mock.close();
fs.writeFileSync(path.join(out, "lines.jsonl"), lines.map((l) => JSON.stringify(l)).join("\n"));
fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
const failed = Object.entries(summary.checks).filter(([, v]) => !v.ok);
if (summary.error) console.error("ERROR", summary.error);
console.log(`\n${Object.keys(summary.checks).length - failed.length}/${Object.keys(summary.checks).length} OK → ${path.join(out, "summary.json")}`);
process.exitCode = summary.error ? 2 : failed.length ? 1 : 0;
