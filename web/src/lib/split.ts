// 大きな頼みを分ける途中の状態。画面を移っても消えないよう、画面の外（このファイル）で持つ（2026-12-03）。
// 声の様子を lib/voice.ts で持っているのと同じ理由。分ける待ちもここで行うので、欄を閉じても結果は残る。
import { useSyncExternalStore } from "react";
import { api } from "./api";

export interface SplitPart {
  title: string;
  goal: string;
}

export interface SplitSnapshot {
  /** 分ける途中か（作業の画面に戻ったとき、新しい作業の欄を開き直す合図） */
  active: boolean;
  /** 分けている最中か */
  splitting: boolean;
  /** 分けた結果（まだ無ければ null） */
  parts: SplitPart[] | null;
  notes: string;
  error: string;
  /** 送るときに使う、頼んだときの設定（戻ったときに入れ直す） */
  repoId: string;
  limitYen: string;
  limitMin: string;
  title: string;
  goal: string;
  /** この作業を頼んだ会話（会話から頼んだとき） */
  conversationId: string;
}

export interface SplitInput {
  repoId: string;
  goal: string;
  title: string;
  limitYen: string;
  limitMin: string;
  conversationId: string;
}

const EMPTY: SplitSnapshot = {
  active: false,
  splitting: false,
  parts: null,
  notes: "",
  error: "",
  repoId: "",
  limitYen: "",
  limitMin: "",
  title: "",
  goal: "",
  conversationId: "",
};

let snap: SplitSnapshot = EMPTY;
const listeners = new Set<() => void>();
// 分ける頼みの世代（前の頼みが遅れて返ってきても、新しい結果を上書きしない）
let seq = 0;

function set(p: Partial<SplitSnapshot>) {
  snap = { ...snap, ...p };
  listeners.forEach((f) => f());
}

function subscribe(f: () => void) {
  listeners.add(f);
  return () => {
    listeners.delete(f);
  };
}

export function useSplit(): SplitSnapshot {
  return useSyncExternalStore(subscribe, () => snap);
}

export function splitSnapshot(): SplitSnapshot {
  return snap;
}

/** 「頼む」で、先に分けさせるか（2026-12-03 ユーザーの希望：ボタンは「頼む」1 つにし、長い頼みだけ自動で分ける）。
 * 短い頼みは分けずにそのまま頼む（分けるのにモデルを 1 回使うため）。長い・何行もある頼みは、いくつもの頼みを書いたことが多い */
export const SPLIT_MIN_CHARS = 60;
export function shouldSplit(goal: string): boolean {
  const g = goal.trim();
  const lines = g.split(/\r?\n/).filter((l) => l.trim()).length;
  return [...g].length >= SPLIT_MIN_CHARS || lines >= 2;
}

/** 作業の名前を空のまま頼んだときの題名（2026-12-04 ユーザーの希望：作業名の入力を免除）。
 * 頼むことの最初の行の頭を使う。会話の題名（chat::title_of）と同じ長さにそろえる */
export const TITLE_MAX_CHARS = 30;
export function titleFromGoal(goal: string): string {
  const line = goal
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => l.length > 0) ?? "";
  const chars = [...line];
  return chars.length > TITLE_MAX_CHARS ? `${chars.slice(0, TITLE_MAX_CHARS).join("")}…` : line;
}

type Fetch =(input: string, init?: RequestInit) => Promise<Response>;

/** 分けるのを始める。部品が消えても続くよう、ここで待つ（画面を移っても結果は残る） */
export async function runSplit(input: SplitInput, fetcher: Fetch = fetch): Promise<void> {
  const my = ++seq;
  set({ ...input, active: true, splitting: true, parts: null, notes: "", error: "" });
  try {
    const r = await api<{ parts: SplitPart[]; notes: string }>(
      "/api/tasks/split",
      { method: "POST", body: { repoId: input.repoId, goal: input.goal.trim() } },
      fetcher,
    );
    if (my !== seq || !snap.active) return;
    set({ splitting: false, parts: r.parts, notes: r.notes });
  } catch (err) {
    if (my !== seq || !snap.active) return;
    set({ splitting: false, error: err instanceof Error ? err.message : String(err) });
  }
}

/** 分けた案を直す（題名・中身の変更や、要らないものを外す）。画面を移しても残す */
export function editParts(parts: SplitPart[]) {
  set({ parts });
}

/** 分けるのをやめる・閉じる。分けた結果も消し、遅れて来る返事は捨てる */
export function clearSplit() {
  seq++;
  if (!snap.active && !snap.splitting && snap.parts === null) return;
  snap = EMPTY;
  listeners.forEach((f) => f());
}
