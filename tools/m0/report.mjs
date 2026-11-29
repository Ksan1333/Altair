#!/usr/bin/env node
// 中継の記録をまとめて出す。
// 使い方: node report.mjs [--file 記録.jsonl] [--label 名前] [--since 2026-12-01] [--json]
// 既定の記録は %USERPROFILE%\.ksanhub\Altair\m0\usage-*.jsonl（DeepSeek と Kimi）
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";
import { readJsonl, summarize, formatSummary } from "./lib/report.mjs";
import { m0DataDir } from "./lib/paths.mjs";

const { values } = parseArgs({
  options: {
    file: { type: "string", multiple: true },
    label: { type: "string" },
    since: { type: "string" },
    json: { type: "boolean", default: false },
  },
});
const files = values.file?.length
  ? values.file
  : fs.existsSync(m0DataDir())
    ? fs.readdirSync(m0DataDir()).filter((f) => /^usage-.*\.jsonl$/.test(f)).map((f) => path.join(m0DataDir(), f))
    : [];
let rows = files.flatMap((f) => readJsonl(f));
if (values.label) rows = rows.filter((r) => r.label === values.label);
if (values.since) {
  const since = new Date(`${values.since}T00:00:00+09:00`);
  rows = rows.filter((r) => new Date(r.start ?? r.time) >= since);
}
if (!rows.length) {
  console.log(`記録がない（${files.length ? files.join(", ") : m0DataDir()}）`);
  process.exit(0);
}
const s = summarize(rows);
console.log(values.json ? JSON.stringify(s, null, 2) : formatSummary(s));
