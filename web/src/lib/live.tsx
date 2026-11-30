// 画面じゅうで使う、いま動いているもの（承認待ち・作業・OpenCode の様子）。5 秒ごとに読み直す。
// 承認を押してから答えを返すまでの 6 秒は、その承認を画面から隠しておく（hidden）。
import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";
import type { Look, Me } from "./api";
import type { AgentStatus, Approval, Task } from "./types";
import { useData } from "./useData";

export interface Live {
  me: Me;
  vega: boolean;
  look: Look;
  setLook: (l: Look) => void;
  approvals: Approval[];
  tasks: Task[];
  agent: AgentStatus | undefined;
  hidden: Set<number>;
  hide: (id: number, on: boolean) => void;
  reload: () => void;
}

const Ctx = createContext<Live | null>(null);

export function useLive(): Live {
  const v = useContext(Ctx);
  if (!v) throw new Error("LiveProvider の外です");
  return v;
}

export function LiveProvider({ me, vega, look, setLook, children }: { me: Me; vega: boolean; look: Look; setLook: (l: Look) => void; children: ReactNode }) {
  const approvals = useData<{ approvals: Approval[] }>("/api/approvals", 5000);
  const tasks = useData<{ tasks: Task[] }>("/api/tasks", 5000);
  const agent = useData<AgentStatus>("/api/agent", 10000);
  const [hidden, setHidden] = useState<Set<number>>(new Set());
  const hide = useCallback((id: number, on: boolean) => {
    setHidden((h) => {
      const n = new Set(h);
      if (on) n.add(id);
      else n.delete(id);
      return n;
    });
  }, []);
  const reloadA = approvals.reload;
  const reloadT = tasks.reload;
  const reload = useCallback(() => {
    reloadA();
    reloadT();
  }, [reloadA, reloadT]);

  const value = useMemo<Live>(
    () => ({
      me,
      vega,
      look,
      setLook,
      approvals: approvals.data?.approvals ?? [],
      tasks: tasks.data?.tasks ?? [],
      agent: agent.data,
      hidden,
      hide,
      reload,
    }),
    [me, vega, look, setLook, approvals.data, tasks.data, agent.data, hidden, hide, reload],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

/** 見えている承認待ち（隠したものを除く） */
export function visibleApprovals(l: Live): Approval[] {
  return l.approvals.filter((a) => !l.hidden.has(a.id));
}

/** 持ち主の答えを待っている作業（計画・止めて聞く・取り込みの承認） */
export const WAITING = ["plan", "stuck", "review"];

export function waitingTasks(l: Live): Task[] {
  return l.tasks.filter((t) => t.assignee === "altair" && WAITING.includes(t.status));
}

/** 承認の画面に出る数（コマンドの許可と、答えを待っている作業） */
export function waitingCount(l: Live): number {
  return visibleApprovals(l).length + waitingTasks(l).length;
}

export const RUNNING = ["planning", "plan", "running", "approval", "checking", "stuck", "merging", "review", "queued"];
/** 止められる状態（止めると中断。再開で続ける） */
export const STOPPABLE = ["planning", "plan", "running", "approval", "checking", "stuck", "merging", "review", "queued"];
