// エージェントの聞き返し（2026-12-06）。承認と同じく目立たせ、選択肢か答えの文で答える。答えたら作業は続く
import { isSendKey } from "../lib/sendKey";
import { useState } from "react";
import { api } from "../lib/api";
import { ago, clock } from "../lib/format";
import { routeHash } from "../lib/route";
import { useToast } from "./Toast";

export function QuestionCard({
  taskId,
  question,
  options = [],
  createdMs,
  taskTitle,
  onDone,
  openLink = true,
}: {
  taskId: string;
  question: string;
  options?: string[];
  createdMs?: number;
  taskTitle?: string;
  onDone: () => void;
  openLink?: boolean;
}) {
  const toast = useToast();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const send = (answer: string) => {
    const a = answer.trim();
    if (!a || busy) return;
    setBusy(true);
    api(`/api/tasks/${encodeURIComponent(taskId)}/answer`, { method: "POST", body: { text: a } })
      .then(() => {
        toast({ text: "答えました。作業を続けます" });
        setText("");
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  return (
    <section className="approval" aria-label="エージェントからの質問">
      <div className="approval-head">
        <span className="approval-tag">質問</span>
        {createdMs != null && (
          <span className="sub">
            {clock(createdMs)}（{ago(createdMs)}）
          </span>
        )}
      </div>
      <p className="approval-q question-text">{question}</p>
      {taskTitle && <p className="sub approval-why">作業「{taskTitle}」のエージェントが聞いています。答えると続けます（待っている間は時間の上限を数えません）。</p>}
      {options.length > 0 && (
        <div className="approval-actions question-options">
          {options.map((o) => (
            <button key={o} type="button" className="btn" disabled={busy} onClick={() => send(o)}>
              {o}
            </button>
          ))}
        </div>
      )}
      <label className="approval-reason">
        <span className="sub">{options.length > 0 ? "ほかの答え" : "答え"}</span>
        <textarea value={text} rows={2} maxLength={5000} disabled={busy} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => {
          if (isSendKey(e)) {
            e.preventDefault();
            send(text);
          }
        }} aria-label="質問への答え" />
      </label>
      <div className="approval-actions">
        <button type="button" className="btn primary" disabled={busy || !text.trim()} onClick={() => send(text)}>
          {busy ? "答えています" : "答える"}
        </button>
        {openLink && (
          <a className="approval-open" href={routeHash({ name: "work-detail", id: taskId })}>
            作業を開く
          </a>
        )}
      </div>
    </section>
  );
}
