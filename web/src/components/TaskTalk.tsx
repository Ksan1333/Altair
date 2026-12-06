// 作業のやりとり（2026-12-02 ユーザーの希望「作業も会話みたいにログが流れるように。話しかけられるように」）。
// モデルの文・考えたこと・道具の使い方・持ち主の一言を、会話の画面と同じ行の形で流し、下の欄から作業に話しかける。
import { type FormEvent, type KeyboardEvent, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { clock } from "../lib/format";
import type { TalkEntry, TaskDetail } from "../lib/types";
import { useData } from "../lib/useData";
import { useLive } from "../lib/live";
import { ApprovalCard } from "./ApprovalCard";
import { Markdown } from "./Markdown";
import { useToast } from "./Toast";

/** 話しかけたときの意味（状態ごと）。null なら話しかけられない */
export function sayHint(status: string): { placeholder: string; button: string } | null {
  switch (status) {
    case "plan":
      return { placeholder: "計画を直してほしい点を書く（承認は上の「この計画で進める」）", button: "直してもらう" };
    case "planning":
    case "running":
    case "approval":
      return { placeholder: "作業に一言送る（例：テストも足して）", button: "送る" };
    case "review":
    case "stuck":
    case "failed":
    case "interrupted":
      return { placeholder: "一言で続きを頼む（例：一覧は名前の順にして）", button: "続きを頼む" };
    default:
      return null;
  }
}

const WHO: Record<TalkEntry["who"], string> = { owner: "あなた", model: "モデル", altair: "Altair" };

/** 続けて使った道具は 1 つの行にまとめる（多いときは最後の 3 つだけを見せ、残りはたたむ） */
type Row = { kind: "entry"; e: TalkEntry } | { kind: "tools"; list: TalkEntry[] };

export function groupRows(entries: TalkEntry[]): Row[] {
  const rows: Row[] = [];
  for (const e of entries) {
    const last = rows[rows.length - 1];
    if (e.kind === "tool" && last?.kind === "tools") last.list.push(e);
    else if (e.kind === "tool") rows.push({ kind: "tools", list: [e] });
    else rows.push({ kind: "entry", e });
  }
  return rows;
}

const TOOLS_SHOWN = 3;

function ToolLine({ e }: { e: TalkEntry }) {
  const bad = e.status === "error";
  const busy = e.status === "running" || e.status === "pending";
  return (
    <li className={`talk-tool${bad ? " bad" : ""}`}>
      <span className="sub time">{clock(e.at)}</span>
      <span>
        {e.text}
        {busy && <span className="sub">（動いています）</span>}
        {bad && <span className="bad-text">（うまくいきませんでした）</span>}
        {e.detail && (
          <details className="check-tail">
            <summary>出力</summary>
            <pre>{e.detail}</pre>
          </details>
        )}
      </span>
    </li>
  );
}

function Tools({ list }: { list: TalkEntry[] }) {
  const hidden = list.length > TOOLS_SHOWN ? list.slice(0, list.length - TOOLS_SHOWN) : [];
  const shown = list.slice(hidden.length);
  return (
    <li className="msg talk-tools">
      {hidden.length > 0 && (
        <details>
          <summary className="sub">ほかに {hidden.length} 回、道具を使いました</summary>
          <ol className="talk-tool-list">
            {hidden.map((e, i) => (
              <ToolLine key={i} e={e} />
            ))}
          </ol>
        </details>
      )}
      <ol className="talk-tool-list">
        {shown.map((e, i) => (
          <ToolLine key={i} e={e} />
        ))}
      </ol>
    </li>
  );
}

const DECIDED: Record<string, string> = {
  once: "1 回だけ許しました",
  always: "今後も許します",
  rejected: "断りました",
  dropped: "答えられなくなりました",
  answered: "答えました",
};

function Entry({
  e,
  vega,
  hidden,
  onHide,
  onDone,
}: {
  e: TalkEntry;
  vega: boolean;
  hidden: boolean;
  onHide: (id: number, hide: boolean) => void;
  onDone: () => void;
}) {
  if (e.kind === "approval") {
    const a = e.approval;
    if (!a) return null;
    return (
      <li className="msg talk-approval">
        <div className="msg-head">
          <span className="msg-who">Altair</span>
          <span className="sub">{clock(e.at)}</span>
        </div>
        {a.kind === "question" ? (
          // 質問は作業の画面の上のカードで答える（下の入力欄に書いても答えになる。2026-12-06）
          <p className="msg-text">
            質問：{String(a.body.text ?? "")}
            <span className="sub">{a.status === "pending" ? "（上の「質問」のカードか、下の入力欄で答えてください）" : `（${DECIDED[a.status] ?? a.status}）`}</span>
          </p>
        ) : a.status === "pending" ? (
          <ApprovalCard approval={a} vega={vega} hidden={hidden} onHide={onHide} onDone={onDone} openLink={false} />
        ) : (
          <p className="msg-text sub">{DECIDED[a.status] ?? a.status}</p>
        )}
      </li>
    );
  }
  if (e.kind === "note") {
    return (
      <li className="msg talk-note sub">
        {clock(e.at)}　{e.text}
      </li>
    );
  }
  if (e.kind === "think") {
    return (
      <li className="msg talk-think">
        <details>
          <summary className="sub">
            {clock(e.at)}　モデルが考えたこと
          </summary>
          <p className="msg-text sub">{e.text}</p>
        </details>
      </li>
    );
  }
  // Altair が頼んだ文は長いので、頭だけ見せてたたむ
  if (e.who === "altair") {
    const head = e.text.split("\n")[0].slice(0, 80);
    return (
      <li className="msg talk-altair">
        <details>
          <summary>
            <span className="msg-who">Altair</span> <span className="sub">{clock(e.at)}　頼んだ文：{head}</span>
          </summary>
          <p className="msg-text">{e.text}</p>
        </details>
      </li>
    );
  }
  return (
    <li className={`msg ${e.who === "owner" ? "msg-user" : "msg-assistant"}`}>
      <div className="msg-head">
        <span className="msg-who">{WHO[e.who]}</span>
        <span className="sub">{clock(e.at)}</span>
      </div>
      {e.who === "model" ? <Markdown text={e.text} /> : <p className="msg-text">{e.text}</p>}
    </li>
  );
}

export function TaskTalk({ task, live, onSaid }: { task: TaskDetail; live: boolean; onSaid: () => void }) {
  const toast = useToast();
  const { vega } = useLive();
  const d = useData<{ entries: TalkEntry[]; live: boolean }>(`/api/tasks/${encodeURIComponent(task.id)}/talk`, live ? 3000 : 0, "tasks");
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [answered, setAnswered] = useState<Record<number, boolean>>({});
  const scroller = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  const [away, setAway] = useState(false);
  const entries = d.data?.entries ?? [];
  const hint = sayHint(task.status);

  // 下のほうを見ているときだけ、新しい行や高さの変化に合わせて下へ送る
  useEffect(() => {
    if (!atBottom.current) return;
    const raf = requestAnimationFrame(() => {
      const el = scroller.current;
      if (el) el.scrollTop = el.scrollHeight;
    });
    return () => cancelAnimationFrame(raf);
  }, [d.data]);

  // 承認カードや Markdown・道具の出力が開いて高さが変わっても、下のほうを見ていれば送る
  useEffect(() => {
    const el = scroller.current;
    const inner = el?.firstElementChild;
    if (!el || !inner || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      if (atBottom.current) el.scrollTop = el.scrollHeight;
    });
    ro.observe(inner);
    return () => ro.disconnect();
  }, [d.data]);

  const jumpToLatest = () => {
    atBottom.current = true;
    setAway(false);
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  };

  const send = async (e?: FormEvent) => {
    e?.preventDefault();
    const t = text.trim();
    if (!t || !hint) return;
    setBusy(true);
    try {
      await api(`/api/tasks/${encodeURIComponent(task.id)}/say`, { method: "POST", body: { text: t } });
      setText("");
      toast({ text: task.status === "plan" ? "計画を直してもらっています" : "作業に伝えました" });
      atBottom.current = true;
      setAway(false);
      d.reload();
      onSaid();
    } catch (err) {
      toast({ text: err instanceof Error ? err.message : String(err) });
    } finally {
      setBusy(false);
    }
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void send();
  };

  return (
    <div className="task-talk">
      <div className="talk-view">
        <div
          className="talk-scroll"
          ref={scroller}
          tabIndex={0}
          role="log"
          aria-label="作業のやりとり"
          onScroll={(e) => {
            const el = e.currentTarget;
            const bottom = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
            atBottom.current = bottom;
            setAway(!bottom);
          }}
        >
          {d.error && !d.data && <p className="error">{d.error.message}</p>}
          {!d.data && !d.error && <p className="sub">読み込んでいます</p>}
          {d.data && entries.length === 0 && <p className="sub">まだやりとりはありません。始まると、モデルの文と道具の使い方がここに流れます。</p>}
          <ol className="messages">
            {groupRows(entries).map((r, i) =>
              r.kind === "tools" ? (
                <Tools key={i} list={r.list} />
              ) : (
                <Entry
                  key={i}
                  e={r.e}
                  vega={vega}
                  hidden={r.e.approval ? !!answered[r.e.approval.id] : false}
                  onHide={(id, h) => setAnswered((prev) => ({ ...prev, [id]: h }))}
                  onDone={() => {
                    d.reload();
                    onSaid();
                  }}
                />
              ),
            )}
          </ol>
        </div>
        {away && (
          <button type="button" className="btn small talk-latest" onClick={jumpToLatest}>
            最新へ
          </button>
        )}
      </div>
      {hint ? (
        <form className="composer" onSubmit={(e) => void send(e)} aria-label="作業に話しかける">
          <textarea value={text} rows={2} maxLength={5000} placeholder={hint.placeholder} onChange={(e) => setText(e.target.value)} onKeyDown={onKey} aria-label="作業に話しかける" />
          <div className="composer-row">
            <span className="sub">Ctrl+Enter で送る</span>
            <button type="submit" className="btn primary" disabled={busy || !text.trim()}>
              {busy ? "送っています" : hint.button}
            </button>
          </div>
        </form>
      ) : (
        <p className="sub talk-closed">
          {task.status === "queued" ? "始まると話しかけられます。" : task.status === "checking" || task.status === "merging" ? "確認・取り込みの途中です。終わったら話しかけられます。" : "終わった作業です。続きは新しい作業として頼んでください。"}
        </p>
      )}
    </div>
  );
}
