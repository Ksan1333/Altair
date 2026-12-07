// 承認（仕様書 10 章の画面）：持ち主の答えを待っているものを 1 か所に集める。
// コマンドの許可・計画の承認・止めて聞いている作業（確認・上限・取り込み）・取り込みの承認（見てから push）。
import { ApprovalCard } from "../components/ApprovalCard";
import { MergeCard, PlanCard, StuckCard } from "../components/PlanCard";
import { useLive, visibleApprovals, waitingTasks } from "../lib/live";
import { routeHash } from "../lib/route";
import type { Task, TaskDetail } from "../lib/types";
import { useData } from "../lib/useData";
import { MergeAll } from "./Work";

function WaitingTask({ task }: { task: Task }) {
  const live = useLive();
  const { data, reload } = useData<TaskDetail>(`/api/tasks/${task.id}`, 0, "tasks");
  const done = () => {
    reload();
    live.reload();
  };
  return (
    <div className="waiting-item">
      <p className="waiting-title">
        <a href={routeHash({ name: "work-detail", id: task.id })}>{task.title}</a>
        {task.repoName && <span className="sub"> {task.repoName}</span>}
      </p>
      {!data ? (
        <p className="sub">読んでいます…</p>
      ) : data.status === "plan" ? (
        <PlanCard task={data} onDone={done} />
      ) : data.status === "stuck" ? (
        <StuckCard task={data} onDone={done} />
      ) : data.status === "review" ? (
        <MergeCard task={data} onDone={done} onFiles={() => (location.hash = routeHash({ name: "work-detail", id: task.id }))} />
      ) : (
        <p className="sub">もう答えを待っていません。</p>
      )}
    </div>
  );
}

export function Approvals() {
  const live = useLive();
  const asks = visibleApprovals(live);
  const tasks = waitingTasks(live);
  const byId = new Map(live.tasks.map((t) => [t.id, t]));
  const n = asks.length + tasks.length;
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>承認</h1>
          <p className="sub">{n === 0 ? "いま答えを待っているものはありません。" : `答えを待っているものが ${n} 件あります。ほかの作業は待たずに進みます。`}</p>
        </div>
        {/* まとめて取り込む（2026-12-07 に PC の作業の一覧の画面をやめたので、ここへ移した） */}
        <div className="head-actions">
          <MergeAll tasks={live.tasks.filter((t) => t.assignee === "altair" && t.status === "review" && !t.folder)} />
        </div>
      </header>
      {asks.length > 0 && (
        <section className="section" aria-labelledby="h-asks">
          <h2 id="h-asks">{asks.some((a) => a.kind === "question") ? "質問とコマンドの許可" : "コマンドの許可"}</h2>
          {asks.map((a) => {
            const t = a.taskId ? byId.get(a.taskId) : undefined;
            return <ApprovalCard key={a.id} approval={a} taskTitle={t?.title} repoName={t?.repoName} vega={live.vega} hidden={false} onHide={live.hide} onDone={live.reload} />;
          })}
        </section>
      )}
      {tasks.length > 0 && (
        <section className="section" aria-labelledby="h-tasks">
          <h2 id="h-tasks">作業の承認</h2>
          {tasks.map((t) => (
            <WaitingTask key={t.id} task={t} />
          ))}
        </section>
      )}
    </div>
  );
}
