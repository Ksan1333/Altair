// 会話から頼んだ作業を、会話の流れに出す（2026-12-04）。計画・コマンドの承認・取り込み・予約は、作業の画面と同じカードで答えられる。
import { statusLabel, yen } from "../lib/format";
import { useLive } from "../lib/live";
import type { Task, TaskDetail } from "../lib/types";
import { useData } from "../lib/useData";
import { ApprovalCard } from "./ApprovalCard";
import { MergeCard, PlanCard, QueuedCard, StuckCard } from "./PlanCard";

const WITH_CARD = new Set(["plan", "queued", "review", "stuck"]);
const HAS_RESULT = (s: string) => !["plan", "queued", "review", "stuck", "approval"].includes(s);

export function ChatTasks({ tasks, onChanged }: { tasks: Task[]; onChanged: () => void }) {
  if (tasks.length === 0) return null;
  return (
    <section className="chat-tasks" aria-label="この会話の作業">
      <div className="chat-tasks-head">
        <h2>この会話の作業</h2>
        <span className="sub">{tasks.length} 件</span>
      </div>
      <ul>
        {tasks.map((t) => (
          <ChatTask key={t.id} task={t} onChanged={onChanged} />
        ))}
      </ul>
    </section>
  );
}

function ChatTask({ task, onChanged }: { task: Task; onChanged: () => void }) {
  const live = useLive();
  // 質問は「止めて聞いている」のカード（StuckCard）で答えるので、承認のカードには重ねない（2026-12-06）
  const asks = live.approvals.filter((a) => a.taskId === task.id && a.kind !== "question");
  const withCard = WITH_CARD.has(task.status);
  const detail = useData<TaskDetail>(withCard ? `/api/tasks/${encodeURIComponent(task.id)}` : null, 0, "tasks");
  const d = detail.data;
  const done = () => {
    detail.reload();
    live.reload();
    onChanged();
  };
  return (
    <li className={`chat-task${withCard ? " with-card" : ""}`}>
      <div className="chat-task-head">
        <a className="chat-task-title" href={`#/work/${encodeURIComponent(task.id)}`}>
          {task.title}
        </a>
        <span className="sub">
          {statusLabel(task.status)}・{yen(task.yen)}
        </span>
      </div>
      {task.result && HAS_RESULT(task.status) && <p className="sub chat-task-result">{task.result}</p>}
      {asks.map((a) => (
        <ApprovalCard
          key={a.id}
          approval={a}
          taskTitle={task.title}
          repoName={task.repoName}
          vega={live.vega}
          hidden={live.hidden.has(a.id)}
          onHide={live.hide}
          onDone={done}
          openLink={false}
        />
      ))}
      {withCard && !d && !detail.error && <p className="sub">読み込んでいます…</p>}
      {withCard && detail.error && <p className="error">{detail.error.message}</p>}
      {d && d.status === "plan" && <PlanCard task={d} onDone={done} />}
      {d && d.status === "queued" && <QueuedCard task={d} onDone={done} />}
      {d && d.status === "review" && <MergeCard task={d} onDone={done} />}
      {d && d.status === "stuck" && <StuckCard task={d} onDone={done} />}
    </li>
  );
}
