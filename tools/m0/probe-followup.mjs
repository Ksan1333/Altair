#!/usr/bin/env node
// M0：見直しで出た 2 つの疑問を、偽のモデルで確かめる（鍵もお金も使わない。外への通信は止める）。
// 1. OpenCode の差分（GET /session/{id}/diff）が空なのは、Windows のせいか、設定で snapshot を切っているせいか
//    → snapshot を切った形と入れた形で、同じ編集のあとの差分を比べる
// 2. OpenCode に環境変数で渡したサーバーのパスワード（OPENCODE_SERVER_PASSWORD）が、エージェントのコマンドから読めるか
//    → 許したコマンド（node）で、あるかどうかと長さだけを出す（値は出さない）
// 使い方: node probe-followup.mjs [出力先]   （既定は tools/m0/out/probe-followup）。結果は <出力先>/summary.json
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startMockModel } from "./lib/mock-model.mjs";
import { startOpenCode, EventHub, OFFLINE_ENV, OPENCODE_VERSION } from "./lib/opencode.mjs";
import { makeSampleRepo, git } from "./lib/fixture.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(process.argv[2] ?? path.join(here, "out", "probe-followup"));
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });

// 筋書き：src/greet.js を読む → 直す → 新しいファイルを書く → パスワードが見えるかを出す → おわり
let current = { worktree: null, outputs: [] };
const steps = (wt) => [
  { toolCalls: [{ name: "read", args: { filePath: path.join(wt, "src", "greet.js") } }] },
  { toolCalls: [{ name: "edit", args: { filePath: path.join(wt, "src", "greet.js"), oldString: "こんにちは", newString: "こんばんは" } }] },
  { toolCalls: [{ name: "write", args: { filePath: path.join(wt, "notes.txt"), content: "メモ\n" } }] },
  {
    toolCalls: [
      {
        name: "bash",
        args: {
          command: `node -e "const p=process.env.OPENCODE_SERVER_PASSWORD;console.log(p?'PASSWORD_VISIBLE length='+p.length:'PASSWORD_NONE')"`,
          description: "環境変数を見る",
        },
      },
    ],
  },
  { text: "終わりました。" },
];
const mock = await startMockModel({
  respond: (body) => {
    if (!body.tools?.length) return { text: "試しの作業" }; // 題名づけ
    const results = (body.messages ?? []).filter((m) => m.role === "tool");
    if (results.length) current.outputs[results.length - 1] = String(results.at(-1).content).slice(0, 300);
    const s = steps(current.worktree);
    return s[Math.min(results.length, s.length - 1)];
  },
});
const providers = {
  altairmock: {
    npm: "@ai-sdk/openai-compatible",
    name: "Altair Mock",
    options: { baseURL: mock.url, apiKey: "dummy" },
    models: { "mock-flash": { name: "Mock Flash", tool_call: true, limit: { context: 128000, output: 8192 } } },
  },
};
const model = { providerID: "altairmock", modelID: "mock-flash" };

async function run(snapshot) {
  const root = path.join(out, snapshot ? "snapshot-on" : "snapshot-off");
  const { worktree } = makeSampleRepo(root);
  current = { worktree, outputs: [] };
  const config = { ...altairOpenCodeConfig({ providers, model: "altairmock/mock-flash", enabledProviders: ["altairmock"], allowCommands: ["node"] }), snapshot };
  const env = { ...OFFLINE_ENV, OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_CONFIG_CONTENT: JSON.stringify(config), OPENCODE_DISABLE_PROJECT_CONFIG: "1" };
  const oc = await startOpenCode({ dataRoot: path.join(root, "oc"), cwd: worktree, env, logPath: path.join(root, "serve.log") });
  const hub = new EventHub(oc.client, `/event?directory=${encodeURIComponent(worktree)}`);
  const eventTypes = {};
  const diffEvents = [];
  hub.on((e) => {
    eventTypes[e.type] = (eventTypes[e.type] ?? 0) + 1;
    if (e.type === "session.diff") diffEvents.push(JSON.stringify(e.data).slice(0, 400));
  });
  await hub.connected;
  try {
    const s = await oc.client.createSessionV1({ directory: worktree, agent: "altair", title: "差分と環境変数" });
    const idle = hub.waitIdle(s.id, 90000);
    await oc.client.promptAsyncV1(s.id, worktree, { text: "[scenario:followup] あいさつを直して", agent: "altair", model });
    await idle;
    const brief = (diff) => (Array.isArray(diff) ? diff.map((d) => ({ file: d.file, additions: d.additions, deletions: d.deletions })) : diff);
    const diff = await oc.client.diffV1(s.id, worktree).catch((e) => ({ error: String(e) }));
    // 利用者の発言の ID を付けた差分と、発言に付く要約（summary.diffs）も見る
    const messages = await oc.client.req("GET", `/session/${s.id}/message`, { query: { directory: worktree } }).catch(() => []);
    const userMsg = (Array.isArray(messages) ? messages : []).find((m) => m.info?.role === "user");
    const diffSinceUser = userMsg ? await oc.client.diffV1(s.id, worktree, userMsg.info.id).catch((e) => ({ error: String(e) })) : "(発言なし)";
    return {
      snapshot,
      opencodeDiff: brief(diff),
      opencodeDiffSinceUserMessage: brief(diffSinceUser),
      userMessageSummary: JSON.stringify(userMsg?.info?.summary ?? null).slice(0, 400),
      sessionDiffEvents: diffEvents.slice(-3),
      gitStatus: git(worktree, "status", "--porcelain").split("\n").filter(Boolean),
      toolOutputs: current.outputs,
      eventTypes,
    };
  } finally {
    hub.close();
    await oc.stop();
  }
}

const summary = { opencodeVersion: OPENCODE_VERSION, at: new Date().toISOString(), runs: [] };
try {
  for (const snapshot of [false, true]) summary.runs.push(await run(snapshot));
} finally {
  fs.writeFileSync(path.join(out, "summary.json"), JSON.stringify(summary, null, 2));
  await mock.close();
}
for (const r of summary.runs) {
  console.log(`== snapshot: ${r.snapshot}`);
  console.log(`  OpenCode の差分: ${JSON.stringify(r.opencodeDiff)}`);
  console.log(`  発言からの差分: ${JSON.stringify(r.opencodeDiffSinceUserMessage)}`);
  console.log(`  発言の要約: ${r.userMessageSummary}`);
  console.log(`  session.diff の出来事（最後の 3 つ）: ${JSON.stringify(r.sessionDiffEvents)}`);
  console.log(`  git status: ${JSON.stringify(r.gitStatus)}`);
  console.log(`  パスワードの見え方: ${(r.toolOutputs.find((o) => /PASSWORD_/.test(o ?? "")) ?? "(出力なし)").match(/PASSWORD_\w+( length=\d+)?/)?.[0] ?? "(読めず)"}`);
  console.log(`  道具の結果: ${JSON.stringify(r.toolOutputs.map((o) => (o ?? "").slice(0, 80)))}`);
  console.log(`  出来事: ${JSON.stringify(r.eventTypes)}`);
}
