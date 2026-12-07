// 会話から作業を頼む下書き（2026-12-07 ユーザーの希望「新しい作業を押したら会話が出るように（会話で作業を振りたい）」）。
// 「＋ 新しい作業」・Ctrl+N・会話の「作業にする」・知らせの提案から、会話の画面を「作業を頼む」形で開く。
// 会話の画面（Thread）が開いたときに 1 回だけ受け取る（画面の外で持つのは、道が変わってから部品ができるため）。

export interface WorkDraft {
  /** 頼むことに先に入れておく文（会話の「作業にする」・知らせの提案から） */
  goal: string;
  /** 先に選んでおくリポジトリ */
  repoId?: string;
  /** この会話の続きで頼む（なければ新しい会話） */
  conversationId?: string;
}

/** 下書きが置かれたときに投げる知らせ（同じ会話をもう開いているときに、その場で作業の形に替えるため） */
export const WORK_DRAFT = "altair:work-draft";

let draft: WorkDraft | null = null;

export function setWorkDraft(d: WorkDraft) {
  draft = d;
  if (typeof window !== "undefined") window.dispatchEvent(new Event(WORK_DRAFT));
}

/** その会話（新しい会話は undefined）あての下書きを受け取って消す。あてが違えば null */
export function takeWorkDraft(conversationId: string | undefined): WorkDraft | null {
  if (!draft || (draft.conversationId ?? undefined) !== conversationId) return null;
  const d = draft;
  draft = null;
  return d;
}

/** 前に頼んだリポジトリ（並びの先頭のまま違うリポジトリに頼んでしまったため。2026-12-01） */
export const LAST_REPO = "altair.work.lastRepo";

/** 有料のモデルを使う頼みか。送り先が「ローカルだけ」のリポジトリと、この PC のモデルを選んだときは 0 円 */
export function usesPaidModel(destination: string, model: string): boolean {
  if (model.startsWith("local/")) return false;
  return destination !== "local";
}
