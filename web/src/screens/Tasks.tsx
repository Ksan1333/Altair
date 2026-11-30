// タスク：自分の TODO（期限つき）。済みにする・消す。Altair の作業は「作業」の画面。
import { useState, type FormEvent } from "react";
import { Menu, useMenu } from "../components/Menu";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useLive } from "../lib/live";
import type { Task } from "../lib/types";

/** 期限の言葉（「今日中」「あすまで」「11/30 まで」「期限切れ」） */
export function dueLabel(dueMs: number | null, now = Date.now()): string {
  if (dueMs == null) return "";
  const day = (ms: number) => Math.floor((ms + 9 * 3600_000) / 86400_000);
  const diff = day(dueMs) - day(now);
  if (dueMs < now && diff < 0) return "期限切れ";
  if (diff === 0) return "今日中";
  if (diff === 1) return "あすまで";
  const d = new Date(dueMs);
  return `${d.getMonth() + 1}/${d.getDate()} まで`;
}

/** 日付の入力（YYYY-MM-DD）を、その日の終わり（23:59）の時刻に */
function endOfDay(v: string): number | null {
  if (!v) return null;
  const t = Date.parse(`${v}T23:59:00+09:00`);
  return Number.isFinite(t) ? t : null;
}

export function Tasks() {
  const live = useLive();
  const toast = useToast();
  const { menu, setMenu, bind } = useMenu();
  const [title, setTitle] = useState("");
  const [due, setDue] = useState("");
  const [error, setError] = useState("");
  const mine = live.tasks.filter((t) => t.assignee === "me");
  const open = mine.filter((t) => t.status !== "done").sort((a, b) => (a.dueMs ?? Infinity) - (b.dueMs ?? Infinity));
  const done = mine.filter((t) => t.status === "done");

  const add = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    try {
      await api("/api/tasks", { method: "POST", body: { kind: "todo", title: title.trim(), dueMs: endOfDay(due) } });
      setTitle("");
      setDue("");
      live.reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const setStatus = (t: Task, status: "todo" | "done") =>
    api(`/api/tasks/${t.id}`, { method: "PUT", body: { title: t.title, priority: t.priority, dueMs: t.dueMs, status } })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(live.reload);

  const remove = (t: Task) =>
    api(`/api/tasks/${t.id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${t.title}」を消しました` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(live.reload);

  const row = (t: Task) => (
    <li
      key={t.id}
      className="todo"
      {...bind(t.title, () => [
        { label: t.status === "done" ? "まだにする" : "済みにする", onSelect: () => void setStatus(t, t.status === "done" ? "todo" : "done") },
        { label: "消す", danger: true, onSelect: () => void remove(t) },
      ])}
      tabIndex={0}
      onKeyDown={(e) => e.key === "Delete" && void remove(t)}
    >
      <label className="check">
        <input type="checkbox" checked={t.status === "done"} onChange={(e) => void setStatus(t, e.target.checked ? "done" : "todo")} />
        <span className={t.status === "done" ? "sub" : undefined}>{t.title}</span>
      </label>
      <span className={`sub due${dueLabel(t.dueMs) === "期限切れ" ? " bad" : ""}`}>{dueLabel(t.dueMs)}</span>
    </li>
  );

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>タスク</h1>
          <p className="sub">自分でする TODO です。Altair に頼む作業は「作業」の画面から。</p>
        </div>
      </header>
      <form className="todo-add" onSubmit={add}>
        <input aria-label="新しいタスク" value={title} maxLength={120} onChange={(e) => setTitle(e.target.value)} placeholder="新しいタスク" />
        <input aria-label="期限" type="date" value={due} onChange={(e) => setDue(e.target.value)} />
        <button type="submit" className="btn primary" disabled={!title.trim()}>
          足す
        </button>
      </form>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <section className="section">
        <h2>まだのもの</h2>
        {open.length ? <ul className="rows">{open.map(row)}</ul> : <p className="sub">ありません。</p>}
      </section>
      {done.length > 0 && (
        <section className="section">
          <h2>済んだもの</h2>
          <ul className="rows">{done.map(row)}</ul>
        </section>
      )}
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </div>
  );
}
