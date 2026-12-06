// 作業に選べるモデル（2026-12-06）。選べるのは「自動」（Altair が決める）と、作業用に準備したローカルのモデル（0 円）だけ
import type { ModelInfo } from "./types";

/** 作業を頼む・途中で替えるときに選べる状態 */
export const MODEL_SWITCHABLE = ["queued", "planning", "plan", "running", "approval", "review", "stuck", "failed", "interrupted"];

export interface ModelChoice {
  id: string;
  label: string;
}

/** 送り先に合う、作業に使えるローカルのモデル（窓の長い順・名前の順） */
export function localTaskChoices(models: ModelInfo[], destination: string): ModelChoice[] {
  return models
    .filter((m) => m.id.startsWith("local/") && m.caps.location === "local")
    .filter((m) => (destination === "open" ? m.task.ok : m.localOnlyTask.ok))
    .sort((a, b) => (b.caps.contextTokens.value ?? 0) - (a.caps.contextTokens.value ?? 0) || a.id.localeCompare(b.id))
    .map((m) => {
      const ctx = m.caps.contextTokens.value;
      const name = m.id.slice("local/".length);
      return { id: m.id, label: ctx ? `${name}（窓 ${Math.round(ctx / 1024)}k・0 円）` : `${name}（0 円）` };
    });
}
