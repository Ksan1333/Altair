// 画面じゅうで使う、いま動いているもの（承認待ち・作業・OpenCode の様子）。
// 5 秒ごとの読み直しに加えて、本体の `GET /api/live`（SSE）で変わった側だけをすぐ読み直す。
// 承認を押してから答えを返すまでのあいだ（断るときは 2 秒）は、その承認を画面から隠しておく（hidden）。
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import type { Look, Me } from "./api";
import { parseLiveFrame } from "./liveFrame";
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
  const approvals = useData<{ approvals: Approval[] }>("/api/approvals", 5000, "approvals");
  const tasks = useData<{ tasks: Task[] }>("/api/tasks", 5000, "tasks");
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

  // 本体が「作業か承認が変わった」と言ったら、変わった側だけを 5 秒待たずに読み直す（PC も Vega も）
  useEffect(() => {
    if (typeof EventSource === "undefined") return;
    const es = new EventSource("/api/live");
    es.onmessage = (ev) => {
      const frame = parseLiveFrame(ev.data);
      if (!frame) return;
      if (frame.approvals !== undefined) window.dispatchEvent(new Event("altair:reload:approvals"));
      if (frame.tasks !== undefined) window.dispatchEvent(new Event("altair:reload:tasks"));
    };
    return () => es.close();
  }, []);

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
  // エージェントの質問で止まっている作業は、質問のカード（承認と同じ一覧）で答えるので、作業の承認には重ねて出さない（2026-12-06）
  const asked = new Set(l.approvals.filter((a) => a.kind === "question").map((a) => a.taskId));
  return l.tasks.filter((t) => t.assignee === "altair" && WAITING.includes(t.status) && !(t.status === "stuck" && asked.has(t.id)));
}

/** 承認の画面に出る数（コマンドの許可と、答えを待っている作業） */
export function waitingCount(l: Live): number {
  return visibleApprovals(l).length + waitingTasks(l).length;
}

export const RUNNING = ["planning", "plan", "running", "approval", "checking", "stuck", "merging", "review", "queued"];
/** 止められる状態（止めると中断。再開で続ける） */
export const STOPPABLE = ["planning", "plan", "running", "approval", "checking", "stuck", "review", "queued"];
/** 止めて聞いている理由のうち、上限を上げれば「再開」で続けられるもの（確認に落ちたものは「やり直す」） */
export const RESUMABLE_WHY = ["money", "month", "time", "approvals"];
