// エージェントの聞き返し（2026-12-06）
/** 問いが 1 つのときの選択肢の名前（いくつもの問いをまとめて聞かれたときは、文で答えてもらう） */
export function questionOptions(body: Record<string, unknown>): string[] {
  const qs = Array.isArray(body.questions) ? body.questions : [];
  if (qs.length !== 1) return [];
  const opts = (qs[0] as { options?: unknown }).options;
  if (!Array.isArray(opts)) return [];
  return opts.map((o) => (o as { label?: unknown }).label).filter((l): l is string => typeof l === "string" && l.trim() !== "");
}

/** 作業の result（「エージェントが聞いています：…」）から問いの文を取り出す */
export function questionFromResult(result: string): string {
  return result.replace(/^エージェントが聞いています：/, "").trim() || "エージェントが聞いています";
}
