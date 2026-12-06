// メモリ（覚えたこと）の上限と、会話に渡る件数の見積もり。

/** 1 件の上限（db::memory::MAX_MEMORY_CHARS と揃える） */
export const MAX_MEMORY_CHARS = 300;
/** 会話へ渡す量の上限（chat::MEMORY_PROMPT_BUDGET と揃える） */
export const MEMORY_PROMPT_BUDGET = 1500;

/** Rust の chars().count() と同じ数え方（サロゲートペアも 1 字） */
export const charCount = (s: string) => [...s].length;

/**
 * 会話へ渡る件数。Rust の memory_prompt と同じく、新しいものから順に
 * 「内容 + 3 字（行頭の "- " と改行）」を足し、上限を超えたところで止める
 */
export function memoriesInPrompt(list: readonly { content: string }[], budget = MEMORY_PROMPT_BUDGET): number {
  let used = 0;
  let n = 0;
  for (const m of list) {
    const size = charCount(m.content) + 3;
    if (used + size > budget) break;
    used += size;
    n++;
  }
  return n;
}
