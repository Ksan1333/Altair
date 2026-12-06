// モデルを選ぶときに見せる、ひと目で分かるスペック（Vitest で確かめる）。
import type { Fit, ModelInfo } from "./api";
import { FIT_VIEW, formatBytes } from "./text";

/** "hf.co/作者/名前-GGUF:Q4_K_M" → "名前"。それ以外（Ollama 公式の "qwen3.5:9b" など）はそのまま */
export function shortModelName(name: string): string {
  const m = name.match(/^hf\.co\/[^/]+\/([^:]+)(?::.*)?$/i);
  if (!m) return name;
  return m[1].replace(/(-i1)?-gguf$/i, "");
}

/** "8.95B" → "9B"、"1.7B" → "1.7B"、"500M" → "500M" */
export function formatParams(p: string | null): string | null {
  const m = p?.trim().match(/^([\d.]+)\s*([BM])$/i);
  if (!m) return p;
  const n = Number(m[1]);
  if (m[2].toUpperCase() === "M") return `${Math.round(n)}M`;
  return n < 2 ? `${Math.round(n * 10) / 10}B` : `${Math.round(n)}B`;
}

/** MoE で 1 文字ごとに動かす規模。名前の "35B-A3B" の "A3B" から読む（書いていなければ null） */
export function activeParams(name: string): string | null {
  const m = name.match(/(?:^|[-_./])A(\d+(?:\.\d+)?)B(?=$|[-_.:])/i);
  return m ? `${m[1]}B` : null;
}

/** 量子化（圧縮）のビット数の目安。"Q4_K_M" → 4、"IQ3_XXS" → 3、"F16" → 16 */
export function quantBits(q: string | null): number | null {
  const u = q?.toUpperCase().replace(/^UD-/, "");
  if (!u) return null;
  const m = u.match(/^I?Q(\d)/);
  if (m) return Number(m[1]);
  if (/^B?F16/.test(u)) return 16;
  if (/^F32/.test(u)) return 32;
  return null;
}

// ツール呼び出し（tools）はエージェントモードで使う
const CAPABILITY: Record<string, string> = { vision: "画像", thinking: "思考", tools: "道具" };

export function capabilityLabels(caps: string[]): string[] {
  return Object.keys(CAPABILITY)
    .filter((c) => caps.includes(c))
    .map((c) => CAPABILITY[c]);
}

/** GPU への載り方を短く。MoE は CPU に回しても遅くなりにくいので、そう添える */
export function fitShort(fit: Fit | null | undefined, moe: boolean): string | null {
  switch (fit) {
    case "comfortable":
      return "GPUに収まる";
    case "tight":
      return "GPUぎりぎり";
    case "cpu_mix":
      return moe ? "一部CPU（MoEなので影響小）" : "一部CPU（遅め）";
    case "impossible":
      return "メモリ不足";
    default:
      return null;
  }
}

function paramsPart(m: ModelInfo): string | null {
  const params = formatParams(m.parameterSize);
  if (!m.experts) return params;
  const active = activeParams(m.name);
  return `${params ?? ""} MoE${active ? `（使うのは${active}）` : ""}`.trim();
}

/** 1 行の要約。プルダウンの項目に使う。例: "9B・5ビット・6.7 GB・GPUに収まる" */
export function specSummary(m: ModelInfo): string {
  const bits = quantBits(m.quantization);
  return [paramsPart(m), bits ? `${bits}ビット` : m.quantization, m.size ? formatBytes(m.size) : null, fitShort(m.fit, !!m.experts)]
    .filter(Boolean)
    .join("・");
}

/** プルダウンの項目の文字。例: "Huihui-Qwen3.5-9B-abliterated ｜ 9B・5ビット・6.7 GB・GPUに収まる" */
export function modelOptionLabel(m: ModelInfo): string {
  const s = specSummary(m);
  return s ? `${shortModelName(m.name)} ｜ ${s}` : shortModelName(m.name);
}

export interface SpecItem {
  label: string;
  /** 項目の説明（マウスを載せると出る） */
  title: string;
  tone?: string;
}

/** 選んだモデルの詳しいスペック */
export function specDetails(m: ModelInfo): SpecItem[] {
  const items: SpecItem[] = [];
  const params = formatParams(m.parameterSize);
  if (params) items.push({ label: params, title: "パラメータ数（モデルの規模）。大きいほど賢い傾向だが、重く遅くなる" });
  if (m.experts) {
    const active = activeParams(m.name);
    items.push({
      label: active ? `MoE・使うのは約${active}` : "MoE",
      title: `専門家 ${m.experts.count} 個のうち ${m.experts.used} 個だけを使って 1 文字ずつ作る型。規模のわりに速いが、賢さは同じ規模の普通のモデルより控えめ`,
    });
  }
  if (m.quantization) {
    const bits = quantBits(m.quantization);
    items.push({ label: bits ? `${m.quantization}（${bits}ビット）` : m.quantization, title: "量子化（圧縮）。数字が小さいほど小さく速いが、質が落ちる。4ビット前後が目安" });
  }
  if (m.size) items.push({ label: formatBytes(m.size), title: "ファイルの大きさ。読み込みにかかる時間の目安にもなる" });
  if (m.fit) {
    const v = FIT_VIEW[m.fit];
    items.push({
      label: fitShort(m.fit, !!m.experts) ?? v.label,
      title: "既定のコンテキスト長（16k）で GPU のメモリに載るかの見積もり。載り切らない分は CPU で動くので遅くなる",
      tone: v.tone,
    });
  }
  for (const c of capabilityLabels(m.capabilities)) {
    items.push({ label: c, title: c === "画像" ? "画像を読み取れる" : "答える前に考える（思考オフのプリセットで止められる）" });
  }
  if (m.contextLength) {
    const k = m.contextLength >= 1000 ? `${Math.round(m.contextLength / 1000)}k` : String(m.contextLength);
    items.push({ label: `最大 ${k}`, title: "扱える会話の長さの上限（トークン）。Deneb の既定は 16k" });
  }
  return items;
}
