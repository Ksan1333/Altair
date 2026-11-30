// 中継の記録（JSONL）から、キャッシュの命中率と金額をまとめる。
import fs from "node:fs";
import { hitRate, isDeepSeekPeak } from "./pricing.mjs";

/** 仕様書 4 章の試算：この命中率を下回ると、11 月の使い方では Max より高くなる */
export const THRESHOLDS = { offPeak: 0.76, peak: 0.91 };
/** これより呼び出しが少ない区分は「参考」にする */
export const MIN_CALLS = 30;

const GAP_BUCKETS = [
  { name: "1 分未満", max: 60e3 },
  { name: "1〜5 分", max: 5 * 60e3 },
  { name: "5〜30 分", max: 30 * 60e3 },
  { name: "30 分〜2 時間", max: 2 * 3600e3 },
  { name: "2 時間以上", max: Infinity },
];

export function readJsonl(file) {
  if (!fs.existsSync(file)) return [];
  const rows = [];
  for (const line of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    if (!line.trim()) continue;
    try {
      rows.push(JSON.parse(line));
    } catch {
      // 書きかけの行は飛ばす
    }
  }
  return rows;
}

const empty = () => ({ calls: 0, prompt: 0, hit: 0, miss: 0, cacheWrite: 0, output: 0, reasoning: 0, costYen: 0, unpriced: 0 });
function add(a, r) {
  a.calls++;
  for (const k of ["prompt", "hit", "miss", "cacheWrite", "output", "reasoning"]) a[k] += r[k] ?? 0;
  if (typeof r.costYen === "number") a.costYen += r.costYen;
  else a.unpriced++;
  return a;
}
const finish = (a) => ({ ...a, hitRate: hitRate(a) });

const startOf = (r) => new Date(r.start ?? new Date(new Date(r.time).getTime() - (r.ms ?? 0)).toISOString());
const jstDay = (d) => new Date(d.getTime() + 9 * 3600e3).toISOString().slice(0, 10);

/**
 * @param {object[]} rows 中継の記録
 * @returns 全体・時間帯・日（日本時間）・モデル・名前・前の呼び出しからの間ごとの集計と、基準との比べ
 */
export function summarize(rows) {
  const ok = rows.filter((r) => r.status && r.status < 400 && typeof r.hit === "number");
  const s = {
    rows: rows.length,
    errors: rows.filter((r) => (r.status ?? 0) >= 400 || r.status === 0).length,
    capped: rows.filter((r) => r.event === "cap").length,
    unpriced: rows.filter((r) => r.event === "unpriced").length,
    unknownUsage: rows.filter((r) => r.status && r.status < 400 && r.usage === null).length,
    first: null,
    last: null,
    total: empty(),
    band: { offPeak: empty(), peak: empty() },
    byDay: {},
    byModel: {},
    byLabel: {},
    byGap: Object.fromEntries([["会話の最初", empty()], ...GAP_BUCKETS.map((b) => [b.name, empty()])]),
    afterFirst: empty(),
  };
  const lastByConv = new Map();
  for (const r of [...ok].sort((a, b) => startOf(a) - startOf(b))) {
    const t = startOf(r);
    if (!s.first || t < s.first) s.first = t;
    if (!s.last || t > s.last) s.last = t;
    add(s.total, r);
    const peak = r.peak ?? (r.provider === "deepseek" ? isDeepSeekPeak(t) : null);
    if (r.provider === "deepseek") add(s.band[peak ? "peak" : "offPeak"], r);
    add((s.byDay[jstDay(t)] ??= empty()), r);
    add((s.byModel[`${r.provider}/${r.model}`] ??= empty()), r);
    add((s.byLabel[r.label ?? "(なし)"] ??= empty()), r);
    // 会話（最初の 2 つのメッセージのハッシュ）の中で、前の呼び出しからどれだけ空いたか
    const conv = r.conv ? `${r.label}:${r.conv}` : null;
    const prev = conv ? lastByConv.get(conv) : undefined;
    if (conv) lastByConv.set(conv, t);
    if (prev === undefined) add(s.byGap["会話の最初"], r);
    else {
      const gap = t - prev;
      add(s.byGap[GAP_BUCKETS.find((b) => gap < b.max).name], r);
      add(s.afterFirst, r);
    }
  }
  const map = (o) => Object.fromEntries(Object.entries(o).map(([k, v]) => [k, finish(v)]));
  const out = {
    ...s,
    total: finish(s.total),
    band: map(s.band),
    byDay: map(s.byDay),
    byModel: map(s.byModel),
    byLabel: map(s.byLabel),
    byGap: map(s.byGap),
    afterFirst: finish(s.afterFirst),
  };
  out.verdict = {};
  for (const [band, threshold] of Object.entries(THRESHOLDS)) {
    const b = out.band[band];
    out.verdict[band] = {
      threshold,
      rate: b.hitRate,
      calls: b.calls,
      enough: b.calls >= MIN_CALLS,
      ok: b.hitRate === null ? null : b.hitRate >= threshold,
    };
  }
  return out;
}

const pct = (x) => (x === null || x === undefined ? "  -  " : `${(x * 100).toFixed(1)}%`);
const num = (x) => Math.round(x).toLocaleString("ja-JP");
const yen = (x) => `${x.toFixed(1)} 円`;
const fmtTime = (d) => (d ? new Date(d.getTime() + 9 * 3600e3).toISOString().slice(0, 16).replace("T", " ") : "-");
/** 等幅の画面での幅（全角は 2） */
const width = (s) => [...s].reduce((n, c) => n + (c.codePointAt(0) > 0xff ? 2 : 1), 0);
const padName = (s, w = 14) => s + " ".repeat(Math.max(0, w - width(s)));
const line = (name, a) =>
  `  ${padName(name)} ${pct(a.hitRate).padStart(6)}  呼び出し ${String(a.calls).padStart(4)}  入力 ${num(a.hit + a.miss + a.cacheWrite)}（命中 ${num(a.hit)}・命中なし ${num(a.miss)}${a.cacheWrite ? `・書き込み ${num(a.cacheWrite)}` : ""}）  出力 ${num(a.output)}  ${yen(a.costYen)}${a.unpriced ? `（金額の出せない ${a.unpriced} 回を除く）` : ""}`;

export function formatSummary(s) {
  const out = [];
  out.push(`使った量（日本時間 ${fmtTime(s.first)} 〜 ${fmtTime(s.last)}。記録 ${s.rows} 行、数の取れた呼び出し ${s.total.calls} 回、失敗 ${s.errors} 回、上限で止めた ${s.capped} 回、料金表にないので断った ${s.unpriced} 回、数の分からない呼び出し ${s.unknownUsage} 回）`);
  out.push("命中率は、入力のトークンのうちキャッシュに当たった割合");
  out.push(line("全体", s.total));
  out.push(line("空き時間帯", s.band.offPeak));
  out.push(line("混む時間帯", s.band.peak));
  out.push("");
  out.push("基準（仕様書 4 章。11 月の使い方なら、これを下回ると Max より高い）");
  for (const [band, name] of [["offPeak", "空き時間帯"], ["peak", "混む時間帯"]]) {
    const v = s.verdict[band];
    const judge = v.rate === null ? "まだ測っていない" : `${v.ok ? "上回る" : "下回る"}${v.enough ? "" : `（呼び出しが ${MIN_CALLS} 回未満なので参考）`}`;
    out.push(`  ${name}：${pct(v.rate)}／基準 ${pct(v.threshold)} → ${judge}`);
  }
  out.push("");
  out.push("前の呼び出しからの間（同じ会話の中）");
  for (const [k, v] of Object.entries(s.byGap)) if (v.calls) out.push(line(k, v));
  out.push(line("最初を除く", s.afterFirst));
  out.push("");
  out.push("日ごと（日本時間）");
  for (const [k, v] of Object.entries(s.byDay).sort()) out.push(line(k, v));
  out.push("");
  out.push("モデルごと");
  for (const [k, v] of Object.entries(s.byModel)) out.push(line(k, v));
  if (Object.keys(s.byLabel).length > 1) {
    out.push("");
    out.push("名前（--label）ごと");
    for (const [k, v] of Object.entries(s.byLabel)) out.push(line(k, v));
  }
  return out.join("\n");
}
