#!/usr/bin/env node
// Altair の使い方の記録を集計する（段階 6 の下地。docs/AI_SYSTEM.md 6 章）。DB は読むだけで、何も書き換えない。
//
// 出すのは数と合計と、決まった形のわけ（止めて聞いたわけ・出来事の種類・中継の note）だけ。
// 作業の題名・頼んだこと・結果の文・会話の中身・記憶の中身・リポジトリの名前と場所は出さない（リポジトリは番号にする）。
// 出力を外の AI（Claude など）に渡して分析しても、仕事のコードや中身が出ないようにするため。
//
// 使い方：node tools/analyze-usage.mjs [DB のパス] [--days 30] [--json] [--out ファイル]
//   DB の既定は %KSANHUB_HOME%\Altair\altair.db（なければ %USERPROFILE%\.ksanhub\Altair\altair.db）
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const opt = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : def;
};
const home = process.env.KSANHUB_HOME || path.join(os.homedir(), ".ksanhub");
const dbPath = args.find((a, i) => !a.startsWith("--") && !["--days", "--out"].includes(args[i - 1])) ?? path.join(home, "Altair", "altair.db");
// PowerShell のパイプやリダイレクトは文字を化かすので、ファイルに書くときは --out を使う（UTF-8）
const outPath = opt("--out", null);
const emit = (text) => (outPath ? (fs.writeFileSync(outPath, text + "\n", "utf8"), console.error(`書きました: ${outPath}`)) : console.log(text));
const days = Number(opt("--days", "30"));
if (!fs.existsSync(dbPath)) {
  console.error(`DB がありません: ${dbPath}`);
  process.exit(2);
}
const db = new DatabaseSync(dbPath, { readOnly: true });
const now = Date.now();
const since = now - days * 86_400_000;
const has = (t) => !!db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?").get(t);
const cols = (t) => (has(t) ? db.prepare(`PRAGMA table_info(${t})`).all().map((c) => c.name) : []);
const all = (sql, ...p) => db.prepare(sql).all(...p);
const one = (sql, ...p) => db.prepare(sql).get(...p);
const parse = (s) => {
  try {
    return JSON.parse(s ?? "{}") ?? {};
  } catch {
    return { __bad: true };
  }
};
const count = (list, key) => list.reduce((m, x) => ((m[key(x)] = (m[key(x)] ?? 0) + 1), m), {});
const pct = (a, b) => (b ? Math.round((a / b) * 1000) / 10 : null);
const median = (xs) => {
  const s = [...xs].filter(Number.isFinite).sort((a, b) => a - b);
  if (!s.length) return null;
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};

// 円の換算（設定になければ既定の 159）
let yenPerUsd = 159;
try {
  const s = JSON.parse(fs.readFileSync(path.join(path.dirname(dbPath), "settings.json"), "utf8"));
  if (Number.isFinite(s.yenPerUsd) && s.yenPerUsd > 0) yenPerUsd = s.yenPerUsd;
} catch {}

const out = {
  db: { version: one("PRAGMA user_version").user_version, days, from: new Date(since).toISOString(), to: new Date(now).toISOString(), yenPerUsd },
  quality: {},
};

// ---- リポジトリ（名前は番号に） ----
const repos = has("repos") ? all("SELECT id, destination FROM repos ORDER BY created_ms") : [];
const repoAlias = new Map(repos.map((r, i) => [r.id, { alias: `repo#${i + 1}`, destination: r.destination }]));
out.repos = repos.map((r) => ({ repo: repoAlias.get(r.id).alias, destination: r.destination }));

// ---- 作業 ----
const tasks = has("tasks") ? all("SELECT id, repo_id, status, model, spent_usd, created_ms, updated_ms, limit_yen, limit_min FROM tasks WHERE assignee = 'altair' AND created_ms >= ? ORDER BY created_ms", since) : [];
const evs = has("task_events") ? all("SELECT task_id, at_ms, kind, body FROM task_events WHERE at_ms >= ? ORDER BY id", since - 86_400_000) : [];
const byTask = new Map();
for (const e of evs) {
  if (!byTask.has(e.task_id)) byTask.set(e.task_id, []);
  byTask.get(e.task_id).push({ ...e, body: parse(e.body) });
}
const FINISHED = ["done", "failed", "canceled"];
const taskRows = tasks.map((t, i) => {
  const ev = byTask.get(t.id) ?? [];
  const k = (kind) => ev.filter((e) => e.kind === kind);
  const started = ev.find((e) => e.kind === "started")?.at_ms ?? null;
  const ended = ev.findLast((e) => ["merged", "merge.nothing", "done", "failed", "discarded", "stopped"].includes(e.kind))?.at_ms ?? null;
  const failedEv = k("failed").at(-1)?.body ?? {};
  const failKind =
    t.status !== "failed" ? null : failedEv.unchanged ? "何も変えずに終わった" : ev.some((e) => e.kind === "preflight" && e.body.passed === false) ? "作業の前の確かめ" : ev.some((e) => e.kind === "session.error") ? "セッションのエラー" : "そのほか";
  return {
    task: `task#${i + 1}`,
    status: t.status,
    model: t.model || "(なし)",
    destination: repoAlias.get(t.repo_id)?.destination ?? "(不明)",
    repo: repoAlias.get(t.repo_id)?.alias ?? "(不明)",
    yen: (t.spent_usd ?? 0) * yenPerUsd,
    minutes: started && ended && ended >= started ? (ended - started) / 60_000 : null,
    fixes: k("fix").length,
    autofix: k("merge.autofix").length,
    stuck: k("stuck").map((e) => e.body.why ?? "(不明)"),
    planRevise: k("plan.revise").length,
    escalation: { requested: k("model.escalation_requested").length, approved: k("model.escalation_approved").length, rejected: k("model.escalation_rejected").length },
    fallbacks: k("model.fallback").map((e) => `${e.body.from} → ${e.body.to}（${e.body.reason}）`),
    unavailable: k("model.unavailable").map((e) => `${e.body.model}（${e.body.reason}）`),
    rejected: k("model.capability_rejected").map((e) => `${e.body.model}（${e.body.reasons}）`),
    selectedWhy: k("model.selected").at(-1)?.body?.why ?? null,
    failKind,
    hasStarted: started != null,
    badEvents: ev.filter((e) => e.body.__bad).length,
  };
});
const finished = taskRows.filter((t) => FINISHED.includes(t.status));
const done = taskRows.filter((t) => t.status === "done");
const groupRate = (key) => {
  const g = {};
  for (const t of taskRows) {
    const k = key(t);
    g[k] ??= { tasks: 0, finished: 0, done: 0, yen: 0, fixes: 0 };
    g[k].tasks++;
    g[k].yen += t.yen;
    g[k].fixes += t.fixes;
    if (FINISHED.includes(t.status)) g[k].finished++;
    if (t.status === "done") g[k].done++;
  }
  for (const v of Object.values(g)) {
    v.doneRate = pct(v.done, v.finished);
    v.yen = Math.round(v.yen * 10) / 10;
    v.yenPerTask = v.tasks ? Math.round((v.yen / v.tasks) * 10) / 10 : null;
  }
  return g;
};
out.tasks = {
  count: taskRows.length,
  byStatus: count(taskRows, (t) => t.status),
  finished: finished.length,
  doneRate: pct(done.length, finished.length),
  failKinds: count(taskRows.filter((t) => t.failKind), (t) => t.failKind),
  byModel: groupRate((t) => t.model),
  byDestination: groupRate((t) => t.destination),
  byRepo: groupRate((t) => t.repo),
  minutes: { median: median(done.map((t) => t.minutes)), max: Math.max(0, ...done.map((t) => t.minutes ?? 0)) },
  yen: { total: Math.round(taskRows.reduce((s, t) => s + t.yen, 0) * 10) / 10, medianDone: median(done.map((t) => t.yen)) },
  fixes: { tasksWithFix: taskRows.filter((t) => t.fixes > 0).length, total: taskRows.reduce((s, t) => s + t.fixes, 0) },
  stuckWhy: count(taskRows.flatMap((t) => t.stuck.map((w) => ({ w }))), (x) => x.w),
  stuckByTask: taskRows
    .filter((t) => t.stuck.length > 0)
    .map((t) => ({ task: t.task, total: t.stuck.length, byWhy: count(t.stuck, (w) => w) })),
  planRevise: taskRows.reduce((s, t) => s + t.planRevise, 0),
  escalation: {
    requested: taskRows.reduce((s, t) => s + t.escalation.requested, 0),
    approved: taskRows.reduce((s, t) => s + t.escalation.approved, 0),
    rejected: taskRows.reduce((s, t) => s + t.escalation.rejected, 0),
  },
  selectedWhy: count(taskRows.filter((t) => t.selectedWhy), (t) => t.selectedWhy),
  fallbacks: count(taskRows.flatMap((t) => t.fallbacks.map((f) => ({ f }))), (x) => x.f),
  unavailable: count(taskRows.flatMap((t) => t.unavailable.map((f) => ({ f }))), (x) => x.f),
  capabilityRejected: count(taskRows.flatMap((t) => t.rejected.map((f) => ({ f }))), (x) => x.f),
};
const autofixTasks = taskRows.filter((t) => t.autofix > 0);
out.autofix = {
  count: taskRows.reduce((s, t) => s + t.autofix, 0),
  tasks: autofixTasks.length,
  merged: autofixTasks.filter((t) => t.status === "done").length,
  blocked: autofixTasks.filter((t) => t.status === "stuck").length,
};
out.quality.tasksWithoutStart = taskRows.filter((t) => !t.hasStarted && !["queued", "todo"].includes(t.status)).length;
out.quality.badEventBodies = taskRows.reduce((s, t) => s + t.badEvents, 0);

// ---- 承認 ----
if (has("approvals")) {
  const ap = all("SELECT kind, status, decided_by, created_ms, decided_ms, body FROM approvals WHERE created_ms >= ?", since);
  const danger = ap
    .map((a) => ({ a, d: a.kind === "bash" ? parse(a.body).danger : null }))
    .filter((x) => typeof x.d === "string" && x.d);
  const dangerByWhy = {};
  for (const { d } of danger) {
    for (const w of d.split("。").map((s) => s.trim()).filter(Boolean)) dangerByWhy[w] = (dangerByWhy[w] ?? 0) + 1;
  }
  const latency = evs
    .filter((e) => e.kind === "approval.latency" && e.at_ms >= since)
    .map((e) => ({ task: e.task_id, ...parse(e.body) }))
    .filter((e) => typeof e.phase === "string" && Number.isFinite(e.ms));
  const lat = {};
  for (const phase of ["shown", "answered"]) {
    const byApproval = new Map();
    for (const e of latency) {
      if (e.phase !== phase) continue;
      const key = `${e.task}|${e.approvalId}`;
      if (!byApproval.has(key) || e.ms < byApproval.get(key)) byApproval.set(key, e.ms);
    }
    const xs = [...byApproval.values()];
    lat[phase] = { count: xs.length, medianMs: median(xs), maxMs: xs.length ? Math.max(...xs) : null };
  }
  out.approvals = {
    count: ap.length,
    byKind: count(ap, (a) => a.kind),
    byStatus: count(ap, (a) => a.status),
    waitMinutesMedian: median(ap.filter((a) => a.decided_ms).map((a) => (a.decided_ms - a.created_ms) / 60_000)),
    danger: { count: danger.length, byWhy: dangerByWhy },
    latency: lat,
  };
}

// ---- 中継の呼び出し ----
if (has("usage")) {
  const uc = cols("usage");
  const u = all(`SELECT provider, model, status, note, usd, ${uc.includes("ms") ? "ms" : "0 AS ms"}, input_hit, input_miss, output, task_id IS NOT NULL AS task, conversation_id IS NOT NULL AS conv FROM usage WHERE at_ms >= ?`, since);
  const g = {};
  for (const r of u) {
    const k = `${r.provider}/${r.model}`;
    g[k] ??= { calls: 0, ok: 0, error: 0, refused: 0, uncounted: 0, unpriced: 0, yen: 0, msMedian: [], hit: 0, miss: 0, output: 0, notes: {} };
    const x = g[k];
    x.calls++;
    x[r.status] = (x[r.status] ?? 0) + 1;
    x.yen += (r.usd ?? 0) * yenPerUsd;
    if (r.ms > 0) x.msMedian.push(r.ms);
    x.hit += r.input_hit ?? 0;
    x.miss += r.input_miss ?? 0;
    x.output += r.output ?? 0;
    if (r.note) x.notes[r.note] = (x.notes[r.note] ?? 0) + 1;
  }
  for (const x of Object.values(g)) {
    x.msMedian = median(x.msMedian);
    x.yen = Math.round(x.yen * 10) / 10;
    x.cacheHitRate = pct(x.hit, x.hit + x.miss);
    x.errorRate = pct(x.error ?? 0, x.calls);
  }
  out.calls = { count: u.length, byModel: g, forTasks: u.filter((r) => r.task).length, forConversations: u.filter((r) => r.conv).length, other: u.filter((r) => !r.task && !r.conv).length };
  out.quality.negativeOrNaNCost = u.filter((r) => !(r.usd >= 0)).length;
}

// ---- Model Router の判断 ----
if (has("routing_decisions")) {
  const d = all("SELECT kind, chosen, why, candidates FROM routing_decisions WHERE at_ms >= ?", since);
  const rejects = {};
  for (const r of d) for (const c of parse(r.candidates) ?? []) if (c && c.ok === false) rejects[`${c.model}（${c.why}）`] = (rejects[`${c.model}（${c.why}）`] ?? 0) + 1;
  out.routing = { count: d.length, byKind: count(d, (r) => r.kind), chosen: count(d, (r) => `${r.kind}: ${r.chosen ?? "(なし)"}`), why: count(d, (r) => `${r.kind}: ${r.why}`), rejectedCandidates: rejects };
}

// ---- 会話 ----
if (has("messages")) {
  const mc = cols("messages");
  const m = all(`SELECT role, ${mc.includes("model") ? "model" : "NULL AS model"}, ${mc.includes("status") ? "status" : "'ok' AS status"} FROM messages WHERE created_ms >= ?`, since);
  const replies = m.filter((x) => x.role === "assistant");
  out.conversations = {
    conversations: one("SELECT COUNT(*) AS n FROM conversations WHERE created_ms >= ?", since).n,
    userMessages: m.filter((x) => x.role === "user").length,
    replies: replies.length,
    repliesByModel: count(replies, (x) => x.model ?? "(なし)"),
    replyErrors: count(replies.filter((x) => x.status && x.status !== "ok"), (x) => `${x.model ?? "(なし)"}: ${x.status}`),
  };
}

// ---- 会話の道具（2026-12-04：名前・回数・所要・結果の大きさ・成否だけ。本文と引数は残していない） ----
if (has("tool_events")) {
  const te = all("SELECT name, elapsed_ms, result_len, ok FROM tool_events WHERE started_ms >= ?", since);
  const by = new Map();
  for (const e of te) {
    if (!by.has(e.name)) by.set(e.name, []);
    by.get(e.name).push(e);
  }
  out.tools = {
    count: te.length,
    okRate: pct(te.filter((x) => x.ok).length, te.length),
    byName: [...by.entries()]
      .map(([name, xs]) => ({
        name,
        calls: xs.length,
        okRate: pct(xs.filter((x) => x.ok).length, xs.length),
        elapsedMsMedian: median(xs.map((x) => x.elapsed_ms)),
        resultLenMedian: median(xs.map((x) => x.result_len)),
      }))
      .sort((a, b) => b.calls - a.calls || a.name.localeCompare(b.name)),
  };
}

// ---- 知らせ（1.0 の条件：「もう知らせない」が多い種類を直す） ----
if (has("notifications")) {
  const n = all("SELECT kind, urgent, read_ms, state FROM notifications WHERE at_ms >= ?", since);
  const g = {};
  for (const x of n) {
    g[x.kind] ??= { sent: 0, read: 0, urgent: 0 };
    g[x.kind].sent++;
    if (x.read_ms) g[x.kind].read++;
    if (x.urgent) g[x.kind].urgent++;
  }
  for (const v of Object.values(g)) v.readRate = pct(v.read, v.sent);
  out.notices = { count: n.length, byKind: g, byState: count(n, (x) => x.state) };
  try {
    const s = JSON.parse(fs.readFileSync(path.join(path.dirname(dbPath), "settings.json"), "utf8"));
    out.notices.mutedKinds = s.notify?.muted ?? s.notify?.mutedKinds ?? null;
  } catch {}
}

// ---- 記憶（1.0 の条件：取り消しが多い種類を直す） ----
if (has("memories")) {
  out.memory = {
    total: one("SELECT COUNT(*) AS n FROM memories").n,
    addedInPeriod: count(all("SELECT kind, source FROM memories WHERE created_ms >= ?", since), (x) => `${x.source}/${x.kind}`),
    rejectsInPeriod: has("memory_rejects") ? one("SELECT COUNT(*) AS n FROM memory_rejects WHERE at_ms >= ?", since).n : null,
    usedInPeriod: one("SELECT COUNT(*) AS n FROM memories WHERE used_ms >= ?", since).n,
  };
}

// ---- 能力の表 ----
if (has("model_capabilities")) {
  out.capabilities = all("SELECT model, source, checked_ms FROM model_capabilities ORDER BY model").map((r) => ({ model: r.model, source: r.source, checked: new Date(r.checked_ms).toISOString() }));
}

if (flag("--json")) {
  emit(JSON.stringify(out, null, 2));
} else {
  const lines = [];
  const p = (s = "") => lines.push(s);
  const table = (obj, head) => {
    const rows = Object.entries(obj ?? {}).sort((a, b) => (typeof b[1] === "number" ? b[1] - a[1] : 0));
    if (!rows.length) return p("（なし）");
    if (typeof rows[0][1] !== "object") {
      p(`| ${head[0]} | ${head[1]} |`);
      p("| --- | --- |");
      for (const [k, v] of rows) p(`| ${k} | ${v} |`);
      return;
    }
    const keys = Object.keys(rows[0][1]).filter((k) => typeof rows[0][1][k] !== "object");
    p(`| ${head[0]} | ${keys.join(" | ")} |`);
    p(`| --- | ${keys.map(() => "---").join(" | ")} |`);
    for (const [k, v] of rows) p(`| ${k} | ${keys.map((x) => v[x] ?? "").join(" | ")} |`);
  };
  p(`# Altair の使い方の集計（${days} 日・DB 版 ${out.db.version}）`);
  p(`期間：${out.db.from} 〜 ${out.db.to}　換算 ${yenPerUsd} 円/ドル`);
  p();
  p(`## 作業（${out.tasks.count} 件・終わった ${out.tasks.finished} 件・取り込めた率 ${out.tasks.doneRate ?? "—"}%）`);
  table(out.tasks.byStatus, ["状態", "件"]);
  p("### モデル別");
  table(out.tasks.byModel, ["モデル"]);
  p("### 送り先別");
  table(out.tasks.byDestination, ["送り先"]);
  p("### リポジトリ別（番号）");
  table(out.tasks.byRepo, ["リポジトリ"]);
  p(`- かかった時間（取り込めた作業の中央値）：${out.tasks.minutes.median?.toFixed?.(1) ?? "—"} 分、最大 ${out.tasks.minutes.max.toFixed(1)} 分`);
  p(`- 金額：合計 ${out.tasks.yen.total} 円、取り込めた作業の中央値 ${out.tasks.yen.medianDone?.toFixed?.(1) ?? "—"} 円`);
  p(`- 確認に落ちて直させた：${out.tasks.fixes.tasksWithFix} 件（合計 ${out.tasks.fixes.total} 回）、計画を直させた：${out.tasks.planRevise} 回`);
  p(`- 上のモデルへの格上げ：聞いた ${out.tasks.escalation.requested}・承認 ${out.tasks.escalation.approved}・選ばない ${out.tasks.escalation.rejected}`);
  p("### 失敗のわけ");
  table(out.tasks.failKinds, ["わけ", "件"]);
  p("### 止めて聞いたわけ");
  table(out.tasks.stuckWhy, ["わけ", "回"]);
  p("### 止めて聞いた回数（作業ごと）");
  if (!out.tasks.stuckByTask.length) p("（なし）");
  for (const t of out.tasks.stuckByTask) {
    p(`- ${t.task}：${t.total} 回（${Object.entries(t.byWhy).map(([w, n]) => `${w} ${n}`).join("、")}）`);
  }
  p("### モデルを選んだわけ");
  table(out.tasks.selectedWhy, ["わけ", "件"]);
  p("### 予備のモデルへの切り替え・使えなかったモデル・能力で外したモデル");
  table(out.tasks.fallbacks, ["切り替え", "回"]);
  table(out.tasks.unavailable, ["使えなかった", "回"]);
  table(out.tasks.capabilityRejected, ["外した", "回"]);
  p("### 衝突の自動の直し（merge.autofix）");
  p(`- 回数：${out.autofix.count}、直した作業：${out.autofix.tasks} 件（取り込めた ${out.autofix.merged}・止まった ${out.autofix.blocked}）`);
  if (out.approvals) {
    p(`## コマンドの承認（${out.approvals.count} 件・答えるまでの中央値 ${out.approvals.waitMinutesMedian?.toFixed?.(1) ?? "—"} 分）`);
    table(out.approvals.byStatus, ["状態", "件"]);
    p("### 危ないコマンドとして聞いた承認");
    p(`- 件数：${out.approvals.danger.count}`);
    table(out.approvals.danger.byWhy, ["わけ", "回"]);
    if (out.approvals.latency) {
      const line = (label, x) => p(`- ${label}：中央値 ${x.medianMs?.toFixed?.(0) ?? "—"} ms、最大 ${x.maxMs ?? "—"} ms（${x.count} 件）`);
      line("承認が画面に出るまで", out.approvals.latency.shown);
      line("押してから続きが始まるまで", out.approvals.latency.answered);
    }
  }
  if (out.calls) {
    p(`## 中継の呼び出し（${out.calls.count} 回：作業 ${out.calls.forTasks}・会話 ${out.calls.forConversations}・ほか ${out.calls.other}）`);
    table(out.calls.byModel, ["モデル"]);
    p("### note（失敗・断ったわけ）");
    for (const [m, x] of Object.entries(out.calls.byModel)) if (Object.keys(x.notes).length) p(`- ${m}：${Object.entries(x.notes).map(([k, v]) => `${k} ${v}`).join("、")}`);
  }
  if (out.routing) {
    p(`## Model Router の判断（${out.routing.count} 回）`);
    table(out.routing.chosen, ["選んだモデル", "回"]);
    table(out.routing.why, ["わけ", "回"]);
    p("### 外した候補");
    table(out.routing.rejectedCandidates, ["候補（わけ）", "回"]);
  }
  if (out.conversations) {
    p(`## 会話（${out.conversations.conversations} 件・話しかけ ${out.conversations.userMessages}・返事 ${out.conversations.replies}）`);
    table(out.conversations.repliesByModel, ["返事のモデル", "回"]);
    table(out.conversations.replyErrors, ["失敗した返事", "回"]);
  }
  if (out.tools) {
    p(`## 会話の道具（${out.tools.count} 回・成功 ${out.tools.okRate ?? "—"}%）`);
    table(Object.fromEntries(out.tools.byName.map((t) => [t.name, t.calls])), ["道具", "回"]);
    for (const t of out.tools.byName) p(`- ${t.name}：成功 ${t.okRate ?? "—"}%、所要 ${t.elapsedMsMedian ?? "—"} ms、結果 ${t.resultLenMedian ?? "—"} 字`);
  }
  if (out.notices) {
    p(`## 知らせ（${out.notices.count} 件）`);
    table(out.notices.byKind, ["種類"]);
    p(`- 止めている種類：${JSON.stringify(out.notices.mutedKinds ?? null)}`);
  }
  if (out.memory) {
    p(`## 記憶（全部 ${out.memory.total}・期間に使った ${out.memory.usedInPeriod}・取り消し ${out.memory.rejectsInPeriod ?? "—"}）`);
    table(out.memory.addedInPeriod, ["出どころ/種類", "件"]);
  }
  p("## データの質");
  p(`- 始まりの記録がない作業：${out.quality.tasksWithoutStart}、読めない出来事の本文：${out.quality.badEventBodies}、金額が負・数でない呼び出し：${out.quality.negativeOrNaNCost ?? "—"}`);
  emit(lines.join("\n"));
}
