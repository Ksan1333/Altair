#!/usr/bin/env node
// M0：DeepSeek のキャッシュの命中率を、ふだんの使い方で測る（3 日）。
// 中継（127.0.0.1）を立て、そこを通す OpenCode の TUI をこの窓で開く。閉じると集計を出す。
// 使い方（PowerShell の窓で。Claude Code の ! では TUI が動かない）:
//   node measure.mjs --dir <リポジトリ> [--cap 500] [--label 名前] [--model deepseek-flash] [--allow-net]
//   --cap は起動ごとの上限（円）。中継を起こすたびに 0 から数える（3 日の合計の上限ではない）
// 鍵は資格情報マネージャーの altair.deepseek から読む（登録：cmdkey /generic:altair.deepseek /user:altair /pass）。
// 試すとき：--upstream <偽の上流> --log <記録> --run "<頼み>"（鍵を読まず、TUI の代わりに opencode run で 1 回だけ）
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";
import { readCredential } from "./lib/credential.mjs";
import { startUsageRelay } from "./lib/usage-relay.mjs";
import { opencodeBin, realRunEnv } from "./lib/opencode.mjs";
import { altairOpenCodeConfig } from "./lib/altair-config.mjs";
import { m0DataDir, openCodeDataRoot, rgDir } from "./lib/paths.mjs";
import { summarize, formatSummary, readJsonl } from "./lib/report.mjs";

const { values } = parseArgs({
  options: {
    dir: { type: "string" },
    cap: { type: "string", default: "500" },
    label: { type: "string" },
    model: { type: "string", default: "deepseek-flash" },
    "allow-net": { type: "boolean", default: false },
    upstream: { type: "string" },
    log: { type: "string" },
    run: { type: "string" },
    "data-root": { type: "string" },
  },
});
const dir = path.resolve(values.dir ?? process.cwd());
const capYen = Number(values.cap);
const label = values.label ?? `measure-${new Date(Date.now() + 9 * 3600e3).toISOString().slice(0, 10)}`;
const testing = Boolean(values.upstream);
if (!fs.existsSync(path.join(dir, ".git"))) {
  console.error(`git のリポジトリではない：${dir}`);
  process.exit(1);
}
if (!Number.isFinite(capYen) || capYen <= 0) {
  console.error("--cap は 0 より大きい円の数で");
  process.exit(1);
}
const dataRoot = path.resolve(values["data-root"] ?? openCodeDataRoot());
const rgPath = path.join(dataRoot === openCodeDataRoot() ? rgDir() : path.join(dataRoot, "cache", "opencode", "bin"), "rg.exe");
if (!testing && !values["allow-net"] && !fs.existsSync(rgPath)) {
  console.error(`ripgrep がない（${rgPath}）。先に node setup.mjs を動かす（GitHub から ripgrep を取って置く）。`);
  process.exit(1);
}
let key = "test-key-not-secret";
if (!testing) {
  key = await readCredential("altair.deepseek");
  if (!key) {
    console.error("資格情報マネージャーに altair.deepseek がない。PowerShell で次を打ち、聞かれたら DeepSeek の鍵を貼る：");
    console.error("  cmdkey /generic:altair.deepseek /user:altair /pass");
    process.exit(1);
  }
}
const logPath = path.resolve(values.log ?? path.join(m0DataDir(), "usage-deepseek.jsonl"));
const relay = await startUsageRelay({ upstream: values.upstream ?? "https://api.deepseek.com", provider: "deepseek", apiKey: key, logPath, capYen, label });
const agentsMd = path.join(dir, "AGENTS.md");
const config = altairOpenCodeConfig({
  // 組み込みの deepseek の宛先だけを中継に替える。OpenCode には鍵を渡さない（中継が付ける）
  providers: { deepseek: { options: { baseURL: relay.url, apiKey: "via-altair-relay" } } },
  model: `deepseek/${values.model}`,
  smallModel: `deepseek/${values.model}`,
  enabledProviders: ["deepseek"],
  // リポジトリの opencode.json は読ませないので、AGENTS.md はここで渡す
  instructions: fs.existsSync(agentsMd) ? [agentsMd] : [],
});
console.log(`中継 ${relay.url} → ${values.upstream ?? "api.deepseek.com"}（上限 ${capYen} 円、名前 ${label}）。記録：${logPath}`);
console.log(values["allow-net"] ? "OpenCode は外へ出られる（--allow-net）" : "OpenCode は中継のほかへ出られない（コマンドの npm install なども通らない）");
const args = values.run ? ["run", "--model", `deepseek/${values.model}`, values.run] : [dir];
const child = spawn(opencodeBin(), args, {
  cwd: dir,
  env: realRunEnv({ dataRoot, config, rgDir: path.dirname(rgPath), allowNet: values["allow-net"] }),
  stdio: "inherit",
});
const code = await new Promise((r) => child.on("exit", r));
await relay.close();
const rows = readJsonl(logPath).filter((r) => r.label === label);
console.log("\n" + formatSummary(summarize(rows)));
if (relay.state.blocked) console.log(`\n上限 ${capYen} 円に達して、${relay.state.blocked} 回断った。続けるなら --cap を上げて開き直す。`);
if (relay.state.unpriced) console.log(`\n料金表にないモデルへの呼び出しを ${relay.state.unpriced} 回断った（使った額を数えられないため）。モデルは --model で料金表にあるものを選ぶ。`);
process.exitCode = code ?? 0;
