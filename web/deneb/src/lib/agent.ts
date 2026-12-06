// エージェントモードの表示に使う小さな関数（道具の名前・状態・差分の行の種類・記録の更新）。
import type { AgentStep, StepStatus } from "./api";

/** プリセットに指定がないときのコンテキスト長（agent::AGENT_NUM_CTX と揃える） */
export const AGENT_NUM_CTX = 32768;

const TOOL_LABELS: Record<string, string> = {
  list_dir: "一覧",
  read_file: "読む",
  search: "探す",
  write_file: "書く",
  edit_file: "直す",
  run_command: "コマンド",
};

export function toolLabel(tool: string): string {
  return TOOL_LABELS[tool] ?? tool;
}

function str(v: unknown): string {
  return typeof v === "string" ? v : v == null ? "" : JSON.stringify(v);
}

/** 道具の対象（パス・探す文字・コマンド）を 1 行で */
export function stepTarget(step: Pick<AgentStep, "tool" | "args">): string {
  const a = step.args ?? {};
  switch (step.tool) {
    case "run_command":
      return str(a.command);
    case "search": {
      const where = str(a.path);
      return where && where !== "." ? `「${str(a.pattern)}」（${where}）` : `「${str(a.pattern)}」`;
    }
    case "read_file": {
      const range = a.start_line != null || a.end_line != null ? `（${str(a.start_line) || "1"}〜${str(a.end_line) || "最後"} 行）` : "";
      return `${str(a.path)}${range}`;
    }
    case "list_dir":
      return str(a.path) || ".";
    default:
      return str(a.path) || JSON.stringify(a);
  }
}

const STATUS_LABELS: Record<StepStatus, string> = {
  running: "実行中",
  pending: "許可待ち",
  done: "完了",
  denied: "拒否",
  error: "エラー",
  cancelled: "停止",
};

export function statusLabel(status: StepStatus): string {
  return STATUS_LABELS[status] ?? status;
}

export type DiffLineKind = "head" | "hunk" | "add" | "del" | "ctx";

/** 許可を求める表示（agent::tools::preview）の 1 行の種類。1 行目は「〜を直します」などの見出し */
export function diffLineKind(line: string, index: number): DiffLineKind {
  if (index === 0) return "head";
  if (line.startsWith("@@")) return "hunk";
  if (line.startsWith("+ ")) return "add";
  if (line.startsWith("- ")) return "del";
  return "ctx";
}

/** 届いた道具の状態を記録の並びに入れる（同じ id は置き換え、新しいものは順に足す） */
export function mergeStep(list: AgentStep[], step: AgentStep): AgentStep[] {
  const i = list.findIndex((s) => s.id === step.id);
  if (i >= 0) {
    const next = list.slice();
    next[i] = step;
    return next;
  }
  return [...list, step].sort((a, b) => a.round - b.round || a.position - b.position);
}

/** 道具を呼ぶ新しい回の最初の記録か（そこまでに流れた文は、その回の前置きに移る） */
export function startsNewRound(list: AgentStep[], step: AgentStep): boolean {
  return step.position === 0 && !list.some((s) => s.id === step.id);
}
