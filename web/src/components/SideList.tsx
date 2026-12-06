// PC の左のナビの中の、会話と作業を 1 つにまとめた一覧（2026-12-06 ユーザーの希望「会話と作業を一つにまとめ、サイドバーに今までのツール群と会話一覧を載せたい」）。
// 会話も作業も、最後に動いた日の新しい順に混ぜて並べる。ピン止めした会話と、動いている作業はいちばん上。
// 作業には段階（実行中・承認待ちなど）を文字で添える（色だけで分けない）。右クリックのメニューは会話が「開く・ピン止め・消す」、作業は作業の画面と同じもの。
import { Fragment, useEffect, useState } from "react";
import { api } from "../lib/api";
import { dayGroups, type Conversation, type SearchResult } from "../lib/chat";
import { isWaiting, statusLabel } from "../lib/format";
import { RUNNING, useLive } from "../lib/live";
import { go, type Route } from "../lib/route";
import type { Task } from "../lib/types";
import { useData } from "../lib/useData";
import { Icon } from "./Icon";
import { Menu, useMenu } from "./Menu";
import { useToast } from "./Toast";
import { requestNewWork, taskMenu } from "../screens/Work";

/** 会話の一覧が変わったとき（送った・ピン止め・消した）に投げる知らせ。左の一覧が読み直す */
export const CONVERSATIONS_CHANGED = "altair:conversations";

export function conversationsChanged() {
  window.dispatchEvent(new Event(CONVERSATIONS_CHANGED));
}

type Entry = { kind: "chat"; id: string; title: string; updatedMs: number; pinned: boolean; conv: Conversation } | { kind: "work"; id: string; title: string; updatedMs: number; task: Task };

/** 会話と作業を 1 つの並びにする（純粋な関数。上に置くもの・日にちで分けるもの） */
export function mergeEntries(convs: Conversation[], tasks: Task[]): { top: Entry[]; rest: Entry[] } {
  const chats: Entry[] = convs.map((c) => ({ kind: "chat", id: c.id, title: c.title, updatedMs: c.updatedMs, pinned: c.pinnedMs != null, conv: c }));
  const works: Entry[] = tasks.filter((t) => t.assignee === "altair" && t.group?.role !== "part").map((t) => ({ kind: "work", id: t.id, title: t.title, updatedMs: t.updatedMs, task: t }));
  const isTop = (e: Entry) => (e.kind === "chat" ? e.pinned : RUNNING.includes(e.task.status));
  const all = [...chats, ...works].sort((a, b) => b.updatedMs - a.updatedMs);
  return { top: all.filter(isTop), rest: all.filter((e) => !isTop(e)) };
}

function selectedOf(route: Route): { kind: "chat" | "work"; id: string } | null {
  if (route.name === "chat" && route.id) return { kind: "chat", id: route.id };
  if (route.name === "work-detail") return { kind: "work", id: route.id };
  return null;
}

export function SideList({ route }: { route: Route }) {
  const live = useLive();
  const toast = useToast();
  const list = useData<{ conversations: Conversation[] }>("/api/conversations", 15000);
  const { menu, setMenu, bind } = useMenu();
  const [query, setQuery] = useState("");
  const q = query.trim();
  const found = useData<{ results: SearchResult[] }>(q ? `/api/conversations/search?q=${encodeURIComponent(q)}` : null);
  const reload = list.reload;
  useEffect(() => {
    window.addEventListener(CONVERSATIONS_CHANGED, reload);
    return () => window.removeEventListener(CONVERSATIONS_CHANGED, reload);
  }, [reload]);

  const sel = selectedOf(route);
  const pin = (c: Conversation, pinned: boolean) =>
    api(`/api/conversations/${c.id}/pin`, { method: "PUT", body: { pinned } })
      .then(() => toast({ text: pinned ? `「${c.title}」をピン止めしました` : `「${c.title}」のピン止めを外しました` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reload);
  const remove = (c: Conversation) =>
    api(`/api/conversations/${c.id}`, { method: "DELETE" })
      .then(() => {
        toast({ text: `「${c.title}」を消しました` });
        if (sel?.kind === "chat" && sel.id === c.id) go({ name: "chat" });
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reload);

  const row = (e: Entry) => {
    const current = sel?.kind === e.kind && sel.id === e.id;
    const href = e.kind === "chat" ? `#/chat/${encodeURIComponent(e.id)}` : `#/work/${encodeURIComponent(e.id)}`;
    const menuItems = () =>
      e.kind === "chat"
        ? [
            { label: "開く", onSelect: () => go({ name: "chat", id: e.id }) },
            e.pinned ? { label: "ピン止めを外す", onSelect: () => void pin(e.conv, false) } : { label: "ピン止めする", onSelect: () => void pin(e.conv, true) },
            { label: "消す", danger: true, onSelect: () => void remove(e.conv) },
          ]
        : taskMenu(e.task, live.reload, toast);
    const status = e.kind === "work" ? e.task.status : null;
    return (
      <li key={`${e.kind}:${e.id}`}>
        <a href={href} className="side-row" aria-current={current ? "page" : undefined} {...bind(e.title, menuItems)}>
          <Icon name={e.kind === "chat" ? (e.pinned ? "pin" : "chat") : "work"} size={14} label={e.kind === "chat" ? (e.pinned ? "ピン止めした会話" : "会話") : "作業"} />
          <span className="side-title">{e.title}</span>
          {status && <span className={`side-status ${isWaiting(status) ? "wait" : status === "failed" ? "bad" : RUNNING.includes(status) ? "good" : "sub"}`}>{statusLabel(status)}</span>}
        </a>
      </li>
    );
  };

  const { top, rest } = mergeEntries(list.data?.conversations ?? [], live.tasks);
  const ql = q.toLowerCase();
  const foundWorks = q ? live.tasks.filter((t) => t.assignee === "altair" && t.title.toLowerCase().includes(ql)) : [];

  return (
    <div className="side-list" aria-label="会話と作業">
      <div className="side-new">
        <button type="button" className="btn" onClick={() => go({ name: "chat" })} title="新しい会話">
          <Icon name="plus" /> 会話
        </button>
        <button type="button" className="btn" onClick={() => requestNewWork()} title="新しい作業（Ctrl+N）">
          <Icon name="plus" /> 作業
        </button>
      </div>
      <input type="search" className="chat-search" aria-label="会話と作業を探す" placeholder="会話と作業を探す" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setQuery("")} />
      <div className="side-scroll">
        {q ? (
          <>
            <h3 className="chat-group">「{q}」を探した結果</h3>
            <ul>
              {(found.data?.results ?? []).map((r) => row({ kind: "chat", id: r.conversation.id, title: r.conversation.title, updatedMs: r.conversation.updatedMs, pinned: r.conversation.pinnedMs != null, conv: r.conversation }))}
              {foundWorks.map((t) => row({ kind: "work", id: t.id, title: t.title, updatedMs: t.updatedMs, task: t }))}
            </ul>
            {found.data && found.data.results.length === 0 && foundWorks.length === 0 && <p className="sub">見つかりませんでした。</p>}
          </>
        ) : (
          <>
            {top.length === 0 && rest.length === 0 && <p className="sub">まだ会話も作業もありません。</p>}
            {top.length > 0 && (
              <>
                <h3 className="chat-group">ピン止め・動いている作業</h3>
                <ul>{top.map(row)}</ul>
              </>
            )}
            {dayGroups(rest).map((g) => (
              <Fragment key={g.label}>
                <h3 className="chat-group">{g.label}</h3>
                <ul>{g.items.map(row)}</ul>
              </Fragment>
            ))}
          </>
        )}
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={false} />
    </div>
  );
}
