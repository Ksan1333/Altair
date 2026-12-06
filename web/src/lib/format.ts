// 画面に出す数と時刻の書き方。時刻は日本時間（Altair は日本の PC で動く）。

const yenFmt = new Intl.NumberFormat("ja-JP", { maximumFractionDigits: 0 });

/** 「1,284 円」。1 円より小さい金額は「1 円未満」（0 は「0 円」） */
export function yen(v: number): string {
  if (v > 0 && v < 1) return "1 円未満";
  return `${yenFmt.format(Math.round(v))} 円`;
}

export function percent(ratio: number): string {
  return `${Math.round(ratio * 100)}%`;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** 「22:38」 */
export function clock(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 「2 分前」「3 時間前」「11/28」 */
export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return "いま";
  if (s < 3600) return `${Math.floor(s / 60)} 分前`;
  if (s < 86400) return `${Math.floor(s / 3600)} 時間前`;
  const d = new Date(ms);
  return `${d.getMonth() + 1}/${d.getDate()}`;
}

/** かかった時間「18 分」「1 時間 5 分」 */
export function duration(fromMs: number, toMs: number): string {
  const m = Math.max(0, Math.round((toMs - fromMs) / 60000));
  if (m < 60) return `${m} 分`;
  return m % 60 === 0 ? `${m / 60} 時間` : `${Math.floor(m / 60)} 時間 ${m % 60} 分`;
}

/** 「こんばんは」など（時刻で変える） */
export function greeting(now = new Date()): string {
  const h = now.getHours();
  if (h < 4 || h >= 18) return "こんばんは";
  if (h < 11) return "おはようございます";
  return "こんにちは";
}

// DeepSeek の混む時間帯（仕様書 3 章）：平日の 10〜13 時と 15〜19 時（日本時間）。土日は空き時間帯。中国の祝日は見ない
const PEAKS: [number, number][] = [
  [10, 13],
  [15, 19],
];

/** 日本時間の曜日（0=日）と時・分 */
function jst(ms: number) {
  const d = new Date(ms + 9 * 3600_000);
  return { day: d.getUTCDay(), h: d.getUTCHours(), m: d.getUTCMinutes() };
}

export function deepseekPeak(ms: number): boolean {
  const { day, h } = jst(ms);
  if (day === 0 || day === 6) return false;
  return PEAKS.some(([a, b]) => h >= a && h < b);
}

/** 今の時間帯と、次に変わる時刻（「DeepSeek は空き時間帯（あす 10:00 まで）」の材料） */
export function deepseekBand(now: number): { peak: boolean; untilMs: number } {
  const peak = deepseekPeak(now);
  // 15 分ずつ先を見て、変わる所を探す（最大 3 日）
  const step = 15 * 60_000;
  let t = Math.floor(now / step) * step + step;
  for (let i = 0; i < 3 * 96; i++, t += step) {
    if (deepseekPeak(t) !== peak) return { peak, untilMs: t };
  }
  return { peak, untilMs: t };
}

/** 「10:00」「あす 10:00」「月曜 10:00」 */
export function whenLabel(ms: number, now: number): string {
  const a = jst(now);
  const b = jst(ms);
  const days = Math.round((Math.floor((ms + 9 * 3600_000) / 86400_000) - Math.floor((now + 9 * 3600_000) / 86400_000)));
  const hm = `${pad(b.h)}:${pad(b.m)}`;
  if (days === 0) return hm;
  if (days === 1) return `あす ${hm}`;
  void a;
  return `${"日月火水木金土"[b.day]}曜 ${hm}`;
}

/** 作業の状態の言葉 */
export function statusLabel(status: string): string {
  return (
    {
      todo: "まだ",
      queued: "順番待ち",
      planning: "計画中",
      plan: "計画の承認待ち",
      running: "実行中",
      approval: "承認待ち",
      checking: "確認中",
      merging: "取り込み中",
      review: "取り込みの承認待ち",
      done: "完了",
      failed: "失敗",
      canceled: "止めました",
      stuck: "止めて聞いています",
      interrupted: "中断しています",
    } as Record<string, string>
  )[status] ?? status;
}

/** 作業の段階（計画・実行・確認・取り込み）のどこまで来たか。0〜3 が今の段階、4 は全部済み */
export function stageOf(status: string, why?: string): number {
  // 上限で止めたものは実行の途中（確認に落ちたものだけが確認の段階）
  if (status === "stuck" && (why === "conflict" || why === "workflow" || why === "push" || why === "folder_changed")) return 3;
  if (status === "stuck" && why && why !== "check") return 1;
  switch (status) {
    case "todo":
    case "queued":
      return -1;
    case "planning":
    case "plan":
      return 0;
    case "stuck":
      return 2;
    case "running":
    case "approval":
    case "failed":
    case "canceled":
      return 1;
    case "checking":
      return 2;
    case "merging":
    case "review":
      return 3;
    case "done":
      return 4;
    default:
      return 1;
  }
}

/** 持ち主の答えを待っている状態（承認待ち・計画の承認待ち・止めて聞いている） */
export function isWaiting(status: string): boolean {
  return status === "approval" || status === "plan" || status === "stuck" || status === "review";
}

/** 承認待ちで何を聞いているかの 1 行（コマンドはコードの囲みに出すので、ここでは種類だけ） */
export function approvalQuestion(kind: string): string {
  switch (kind) {
    case "bash":
      return "コマンドを実行してよいですか？";
    case "edit":
      return "ファイルを書き換えてよいですか？";
    case "webfetch":
      return "ページを読みに行ってよいですか？";
    case "external_directory":
      return "作業の場所の外を使ってよいですか？";
    default:
      return `「${kind}」を使ってよいですか？`;
  }
}

/** 承認待ちの中身（コマンドなど）。なければ空 */
export function approvalDetail(body: { command?: string; patterns?: string[]; directory?: string }): string {
  if (typeof body.command === "string") return body.command;
  if (Array.isArray(body.patterns) && body.patterns.length) return body.patterns.join(" ");
  if (typeof body.directory === "string") return body.directory;
  return "";
}

/** トークンの数「860」「1.2 万」「35 万」 */
export function tokens(n: number): string {
  if (n < 10_000) return n.toLocaleString("ja-JP");
  const man = n / 10_000;
  return `${man < 100 ? man.toFixed(1).replace(/\.0$/, "") : Math.round(man).toLocaleString("ja-JP")} 万`;
}
