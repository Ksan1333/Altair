// 記憶（仕様書 9 章・VEGA-08）：Altair が覚えていること。探す・足す・直す・固定する・消す。PC と Vega で同じ画面。
// 固定したものは毎回の頼みごとに添え、ほかは頼みごとに関係しそうなものだけを添える（最大 8 件）。
import { useState, type FormEvent } from "react";
import { Menu, useMenu } from "../components/Menu";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useLive } from "../lib/live";
import { useData } from "../lib/useData";

export type MemoryKind = "preference" | "decision" | "fact" | "project";

export interface Memory {
  id: number;
  kind: MemoryKind;
  text: string;
  pinned: boolean;
  source: "auto" | "manual";
  conversationId: string | null;
  createdMs: number;
  updatedMs: number;
  usedMs: number | null;
  useCount: number;
}

export const KIND_LABEL: Record<MemoryKind, string> = {
  preference: "好み",
  decision: "決めたこと",
  fact: "自分のこと",
  project: "プロジェクトの事情",
};
const KINDS = Object.keys(KIND_LABEL) as MemoryKind[];

/** 「覚えた日・使った回数」の小さな文 */
export function memoryNote(m: Memory): string {
  const d = new Date(m.createdMs);
  const parts = [`${d.getMonth() + 1}/${d.getDate()} に${m.source === "auto" ? "会話から" : ""}覚えた`];
  if (m.useCount > 0) parts.push(`${m.useCount} 回使った`);
  return parts.join("・");
}

export function MemoryScreen() {
  const live = useLive();
  const toast = useToast();
  const { menu, setMenu, bind } = useMenu();
  const [q, setQ] = useState("");
  const list = useData<{ items: Memory[] }>(`/api/memories${q.trim() ? `?q=${encodeURIComponent(q.trim())}` : ""}`);
  const [text, setText] = useState("");
  const [kind, setKind] = useState<MemoryKind | "">("");
  const [error, setError] = useState("");
  const [editing, setEditing] = useState<{ id: number; text: string; kind: MemoryKind } | null>(null);

  const fail = (e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) });

  const add = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    try {
      await api("/api/memories", { method: "POST", body: { text: text.trim(), kind: kind || undefined } });
      setText("");
      setKind("");
      list.reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const update = (m: Memory, body: { text?: string; kind?: MemoryKind; pinned?: boolean }) =>
    api(`/api/memories/${m.id}`, { method: "PUT", body }).catch(fail).finally(list.reload);

  const remove = (m: Memory) =>
    api(`/api/memories/${m.id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${m.text}」を忘れました` }))
      .catch(fail)
      .finally(list.reload);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!editing) return;
    try {
      await api(`/api/memories/${editing.id}`, { method: "PUT", body: { text: editing.text.trim(), kind: editing.kind } });
      setEditing(null);
      list.reload();
    } catch (err) {
      fail(err);
    }
  };

  const items = list.data?.items ?? [];
  const pinned = items.filter((m) => m.pinned);
  const rest = items.filter((m) => !m.pinned);

  const row = (m: Memory) =>
    editing?.id === m.id ? (
      <li key={m.id} className="memory">
        <form className="memory-edit" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && setEditing(null)}>
          <input aria-label="中身" value={editing.text} maxLength={200} autoFocus onChange={(e) => setEditing({ ...editing, text: e.target.value })} />
          <select aria-label="種類" value={editing.kind} onChange={(e) => setEditing({ ...editing, kind: e.target.value as MemoryKind })}>
            {KINDS.map((k) => (
              <option key={k} value={k}>
                {KIND_LABEL[k]}
              </option>
            ))}
          </select>
          <button type="submit" className="btn primary" disabled={!editing.text.trim()}>
            保存
          </button>
          <button type="button" className="btn" onClick={() => setEditing(null)}>
            やめる
          </button>
        </form>
      </li>
    ) : (
      <li
        key={m.id}
        className="memory"
        tabIndex={0}
        {...bind(m.text, () => [
          { label: "直す", onSelect: () => setEditing({ id: m.id, text: m.text, kind: m.kind }) },
          { label: m.pinned ? "固定を外す" : "固定する（毎回使う）", onSelect: () => void update(m, { pinned: !m.pinned }) },
          { label: "忘れる", danger: true, onSelect: () => void remove(m) },
        ])}
        onKeyDown={(e) => {
          if (e.key === "Delete") void remove(m);
          if (e.key === "Enter" || e.key === "F2") setEditing({ id: m.id, text: m.text, kind: m.kind });
        }}
      >
        <div className="memory-main">
          <p className="memory-text">{m.text}</p>
          <p className="sub memory-note">
            <span className="memory-kind">{KIND_LABEL[m.kind] ?? m.kind}</span>・{memoryNote(m)}
          </p>
        </div>
        <button type="button" className={m.pinned ? "pin on" : "pin"} aria-pressed={m.pinned} onClick={() => void update(m, { pinned: !m.pinned })}>
          {m.pinned ? "固定中" : "固定する"}
        </button>
      </li>
    );

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>記憶</h1>
          <p className="sub">Altair が覚えていることです。頼みごとに関係しそうなものを添えて答えます。会話で「〜を覚えて」「〜を忘れて」とも言えます。</p>
        </div>
      </header>
      <form className="todo-add" onSubmit={add}>
        <input aria-label="覚えること" value={text} maxLength={200} onChange={(e) => setText(e.target.value)} placeholder="覚えること（1 文で）" />
        <select aria-label="種類" value={kind} onChange={(e) => setKind(e.target.value as MemoryKind | "")}>
          <option value="">種類はおまかせ</option>
          {KINDS.map((k) => (
            <option key={k} value={k}>
              {KIND_LABEL[k]}
            </option>
          ))}
        </select>
        <button type="submit" className="btn primary" disabled={!text.trim()}>
          覚える
        </button>
      </form>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <input className="memory-search" type="search" aria-label="記憶を探す" value={q} onChange={(e) => setQ(e.target.value)} placeholder="探す" />
      {list.error && (
        <p className="error" role="alert">
          {list.error.message}
        </p>
      )}
      {pinned.length > 0 && (
        <section className="section">
          <h2>固定（毎回使う）</h2>
          <ul className="rows">{pinned.map(row)}</ul>
        </section>
      )}
      <section className="section">
        <h2>{q.trim() ? "見つかったもの" : pinned.length ? "そのほか" : "覚えていること"}</h2>
        {rest.length ? (
          <ul className="rows">{rest.map(row)}</ul>
        ) : (
          <p className="sub">{list.data ? (q.trim() ? "見つかりません。" : "まだありません。会話が 5 分止まると、覚えておくとよいことを会話から選んで覚えます。") : "読み込んでいます…"}</p>
        )}
      </section>
      <p className="sub">鍵・パスワードらしいものと、送り先が「ローカルだけ」のリポジトリの会話は覚えません。</p>
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </div>
  );
}
