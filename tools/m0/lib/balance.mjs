// 残高の問い合わせ（お金はかからない）。鍵は送るだけで、画面・ファイルには出さない。出すのは残高と HTTP の状態だけ。
import { DEFAULT_YEN_PER_USD } from "./pricing.mjs";

export const BALANCE_URL = {
  deepseek: "https://api.deepseek.com/user/balance",
  kimi: "https://api.moonshot.ai/v1/users/me/balance",
};

/**
 * 残高の答えを 1 行にする。
 * DeepSeek：{ is_available, balance_infos: [{ currency, total_balance, … }] }
 * Moonshot（api.moonshot.ai は米ドル）：{ data: { available_balance, voucher_balance, cash_balance } }
 */
export function balanceText(model, body, rate = DEFAULT_YEN_PER_USD) {
  const yen = (usd) => `約 ${Math.round(Number(usd) * rate).toLocaleString("ja-JP")} 円`;
  if (model === "deepseek") {
    const infos = body?.balance_infos ?? [];
    if (!infos.length) return "残高の情報がない";
    const text = infos.map((b) => `${b.currency} ${b.total_balance}${b.currency === "USD" ? `（${yen(b.total_balance)}）` : ""}`).join("・");
    return body.is_available === false ? `${text}（使えない状態）` : text;
  }
  const d = body?.data;
  if (!d) return "残高の情報がない";
  return `USD ${d.available_balance}（${yen(d.available_balance)}。現金 ${d.cash_balance}・クーポン ${d.voucher_balance}）`;
}

/** 残高を 1 行で返す（失敗しても例外にせず、理由を返す） */
export async function fetchBalance(model, key, { timeoutMs = 20000 } = {}) {
  try {
    const res = await fetch(BALANCE_URL[model], { headers: { authorization: `Bearer ${key}` }, signal: AbortSignal.timeout(timeoutMs) });
    const text = await res.text();
    let body = null;
    try {
      body = JSON.parse(text);
    } catch {
      // 読めなければ状態だけ出す
    }
    if (!res.ok) return `問い合わせに失敗（HTTP ${res.status}${body?.error?.message ? `：${String(body.error.message).slice(0, 120)}` : ""}）`;
    return balanceText(model, body);
  } catch (e) {
    return `問い合わせに失敗（${e.cause?.code ?? e.name ?? e.message}）`;
  }
}
