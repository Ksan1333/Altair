// 会話の星図（設定の「会話の見た目」が星図のとき、左の帯に出す）の並べ方。
// 今たどっている枝の発言を上から順に縦に並べ、作り直した答え・言い直した質問（同じ親を持つほかの発言）は、
// 親の星から横へずらした星で置く。値は docs/design/design-system.md の「③（会話の星図）の値」。
import type { PathMessage } from "./api";

/** 今たどっている枝の星の横の位置（帯の中の px） */
export const MAIN_X = 20;
/** ほかの枝の星の横の位置 */
export const ALT_X = 44;
/** 最初の星の高さ */
export const TOP = 16;
/** 発言と発言の間 */
const STEP = 64;
/** ほかの枝の星 1 つ分の高さ */
const ALT_STEP = 40;
/** 最後の星の下の余白 */
const BOTTOM = 24;

export interface StarNode {
  /** main: 今たどっている枝の発言、alt: ほかの枝の発言（押すとその枝に切り替える） */
  kind: "main" | "alt";
  id: string;
  role: "user" | "assistant";
  x: number;
  y: number;
  /** 1 行目（質問・答え・別の答え・直す前の質問など） */
  label: string;
  /** 2 行目（質問は本文の最初の 1 行、答えはモデル名） */
  title: string;
}

/** ほかの枝への線（親の星から斜めに下り、ほかの枝の星を縦につなぐ） */
export interface BranchLine {
  /** 親の星の高さ（根を言い直したときは帯の上端） */
  fromY: number;
  /** 最初のほかの枝の星の高さ */
  firstY: number;
  /** 最後のほかの枝の星の高さ */
  toY: number;
}

export interface StarLayout {
  nodes: StarNode[];
  branches: BranchLine[];
  /** 今たどっている枝の線の上端と下端（星が 1 つもなければ null） */
  trunk: { top: number; bottom: number } | null;
  height: number;
  /** 発言の数（今たどっている枝） */
  count: number;
  /** ほかの枝の数 */
  altCount: number;
}

/** 本文の最初の 1 行（Rust の preview_line と同じ決め方） */
export function firstLine(content: string, max = 40): string {
  const end = content.lastIndexOf("</think>");
  const body = end >= 0 ? content.slice(end + "</think>".length) : content;
  const line = body
    .split("\n")
    .map((l) => l.trim())
    .find((l) => l !== "") ?? "";
  const words = line.split(/\s+/).filter(Boolean).join(" ");
  const chars = Array.from(words);
  return chars.length > max ? chars.slice(0, max).join("") + "…" : words;
}

/** 根の発言を言い直したときの、枝の出どころ（帯の上端） */
const ANCHOR = 4;

export function layoutStars(messages: PathMessage[]): StarLayout {
  const nodes: StarNode[] = [];
  const branches: BranchLine[] = [];
  let prevY: number | null = null;
  let trunkTop: number | null = null;
  let altCount = 0;
  let count = 0;
  for (const m of messages) {
    if (m.role === "system") continue;
    count += 1;
    const role = m.role;
    const alts = m.siblings.filter((s) => s.id !== m.id);
    let y: number = prevY === null ? TOP : prevY + STEP;
    if (alts.length > 0) {
      const own = m.siblings.findIndex((s) => s.id === m.id);
      const fromY = prevY ?? ANCHOR;
      const firstY = prevY === null ? TOP : prevY + ALT_STEP;
      let ay = firstY;
      for (const s of alts) {
        const before = m.siblings.findIndex((x) => x.id === s.id) < own;
        nodes.push({
          kind: "alt",
          id: s.id,
          role,
          x: ALT_X,
          y: ay,
          label: role === "user" ? (before ? "直す前の質問" : "直したあとの質問") : "別の答え",
          title: role === "user" ? s.preview || "（文字なし）" : s.model ?? "モデル不明",
        });
        ay += ALT_STEP;
      }
      branches.push({ fromY, firstY, toY: ay - ALT_STEP });
      altCount += alts.length;
      // 今の発言は、ほかの枝の星を並べ終えた下に置く
      y = Math.max(y, ay);
      if (prevY === null) trunkTop = ANCHOR;
    }
    nodes.push({
      kind: "main",
      id: m.id,
      role,
      x: MAIN_X,
      y,
      label: role === "user" ? "質問" : "答え",
      title:
        role === "user"
          ? firstLine(m.content) || ((m.attachments ?? []).length > 0 ? "（添付だけ）" : "（文字なし）")
          : m.model ?? "モデル不明",
    });
    if (trunkTop === null) trunkTop = y;
    prevY = y;
  }
  return {
    nodes,
    branches,
    trunk: prevY === null || trunkTop === null ? null : { top: trunkTop, bottom: prevY },
    height: prevY === null ? 0 : prevY + BOTTOM,
    count,
    altCount,
  };
}

/**
 * 読んでいる発言を決める。本文の送り位置から、上から 35% の線より上に頭が出ている発言のうち最後のもの。
 * `tops` は発言の頭の位置（送る箱の上端からの px）。一番下まで送っていれば最後の発言。
 */
export function readingIndex(tops: number[], viewport: number, atBottom: boolean): number {
  if (tops.length === 0) return -1;
  if (atBottom) return tops.length - 1;
  const line = viewport * 0.35;
  let found = 0;
  tops.forEach((t, i) => {
    if (t <= line) found = i;
  });
  return found;
}
