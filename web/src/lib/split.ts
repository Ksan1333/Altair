// 頼みを分けるかと、空のときの題名（2026-12-03・12-04）。分けるのは会話の「作業を頼む」形（components/WorkComposer）が `/api/tasks/split` で行う。
// 前は「新しい作業」の枠で分ける途中の状態をここで持っていたが、2026-12-07 に枠をやめたので外した。

export interface SplitPart {
  title: string;
  goal: string;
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
