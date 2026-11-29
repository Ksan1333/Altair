// 料金と時間帯（仕様書 4 章）。Altair の「予算の番人」の下書きでもある。
// 値は 2026-11-29 に DeepSeek の料金のページと models.dev（OpenCode 1.19.6 の一覧）で確かめた。変わったらここを直す。

/** 100 万トークンあたりのドル。DeepSeek の混む時間帯は 2 倍（peakMultiplier） */
export const PRICES = {
  "deepseek/deepseek-flash": { hit: 0.003, miss: 0.15, output: 0.6, cacheWrite: 0, peakMultiplier: 2 },
  "deepseek/deepseek-v4-pro": { hit: 0.022, miss: 0.66, output: 1.98, cacheWrite: 0, peakMultiplier: 2 },
  // Kimi は公式の表が読めなかったので、models.dev（OpenCode）と BenchLM の値。キャッシュの書き込みは 5 分の値
  "moonshotai/kimi-k3.1-pro": { hit: 0.2, miss: 2.0, output: 10.0, cacheWrite: 2.0, peakMultiplier: 1 },
};

export const DEFAULT_YEN_PER_USD = 159;

/**
 * 中国の祝日（DeepSeek はこの日を一日中「空き」にする）。北京時間の日付。
 * 2027 年の休みの組み方は 2026-11-29 の時点で確かめていない。M0 の測る期間（12 月の上旬）には祝日がない。
 */
export const CN_HOLIDAYS = ["2027-01-01"];

const pad = (n) => String(n).padStart(2, "0");
const ymd = (d) => `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;

/**
 * DeepSeek の混む時間帯か。UTC の月〜金の 01:00〜04:00 と 06:00〜10:00（日本時間の 10〜13 時・15〜19 時）。
 * 始まりは含み、終わりは含まない（10:00 ちょうどは混む、13:00 ちょうどは空き）。中国の祝日は一日中空き。
 */
export function isDeepSeekPeak(date, holidays = CN_HOLIDAYS) {
  const d = new Date(date);
  const day = d.getUTCDay(); // 0 = 日
  if (day === 0 || day === 6) return false;
  const beijing = new Date(d.getTime() + 8 * 3600 * 1000);
  if (holidays.includes(ymd(beijing))) return false;
  const minutes = d.getUTCHours() * 60 + d.getUTCMinutes();
  return (minutes >= 60 && minutes < 240) || (minutes >= 360 && minutes < 600);
}

/**
 * 1 回の呼び出しの金額（ドル）。
 * @param {object} u { model, hit, miss, output, cacheWrite?, time }
 */
export function callCostUsd({ model, hit = 0, miss = 0, output = 0, cacheWrite = 0, time }, { holidays } = {}) {
  const p = PRICES[model];
  if (!p) throw new Error(`料金表にないモデル: ${model}`);
  const mult = p.peakMultiplier !== 1 && isDeepSeekPeak(time, holidays) ? p.peakMultiplier : 1;
  return ((hit * p.hit + miss * p.miss + output * p.output + cacheWrite * p.cacheWrite) * mult) / 1e6;
}

export const toYen = (usd, rate = DEFAULT_YEN_PER_USD) => usd * rate;

/**
 * DeepSeek・Moonshot の応答の usage から、命中・命中なし・書き込み・出力を取り出す。
 * DeepSeek：prompt_cache_hit_tokens・prompt_cache_miss_tokens（prompt_tokens = 2 つの和）
 * Moonshot：prompt_tokens_details.cached_tokens・cache_write_tokens（prompt_tokens = 命中＋書き込み＋残り）
 */
export function splitUsage(usage) {
  if (!usage) return null;
  const prompt = usage.prompt_tokens ?? 0;
  const output = usage.completion_tokens ?? 0;
  const reasoning = usage.completion_tokens_details?.reasoning_tokens ?? 0;
  if (usage.prompt_cache_hit_tokens !== undefined || usage.prompt_cache_miss_tokens !== undefined) {
    const hit = usage.prompt_cache_hit_tokens ?? 0;
    return { prompt, hit, miss: usage.prompt_cache_miss_tokens ?? prompt - hit, cacheWrite: 0, output, reasoning };
  }
  // Moonshot の名前は最初の本物の呼び出しで確かめる（中継は usage をそのまま記録する）。どちらの置き場所でも読む
  const hit = usage.prompt_tokens_details?.cached_tokens ?? usage.cached_tokens ?? 0;
  const cacheWrite = usage.prompt_tokens_details?.cache_write_tokens ?? usage.cache_write_tokens ?? 0;
  return { prompt, hit, miss: Math.max(0, prompt - hit - cacheWrite), cacheWrite, output, reasoning };
}

/** 命中率（入力のうちキャッシュに当たった割合）。入力がなければ null */
export function hitRate({ hit, miss, cacheWrite = 0 }) {
  const total = hit + miss + cacheWrite;
  return total ? hit / total : null;
}
