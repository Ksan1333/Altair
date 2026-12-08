// PC の左のサイドバーの中の、会話と作業を 1 つにまとめた一覧（2026-12-06 ユーザーの希望「会話と作業を一つにまとめ、サイドバーに今までのツール群と会話一覧を載せたい」）。
// 2026-12-07 から Claude の Windows 版の形：題名を 1 行ずつ、見出しは「ピン止め」「動いている作業」と、ほかは最後に動いた日で「今日」「昨日」「この 7 日」「この 30 日」、それより前は月ごと
// （同じ日のユーザーの希望「日で分けたい」。分け方は Vega の会話の一覧・作業の一覧と同じ lib/chat の dayGroups）。作業は右に短い段階の字（色だけで分けない）。
// 乗せたとき・選んだときだけ右に … のボタン（右クリックと同じメニュー。会話は「開く・ピン止め・消す」、作業は作業の画面と同じもの）。
// 2026-12-08：動いている作業の欄はやめ、作業は頼んだ会話の行に短い段階の字を付ける（作業の中身は会話の右上の枠で見る）。
// 会話は「今日」「昨日」だけ開いておき、それより前の組は件数つきで畳む（押すと開く）。会話から頼んでいない作業は上の帯の「動いている作業」から
import { useEffect, useState } from "react";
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
import { taskMenu } from "../screens/Work";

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

/** 一覧に出す短い段階（長い名前は乗せたときの説明に出す） */
function shortStatus(t: Task): { text: string; tone: string } | null {
  if (isWaiting(t.status)) return { text: "待ち", tone: "wait" };
  if (t.status === "failed") return { text: "失敗", tone: "bad" };
  if (RUNNING.includes(t.status)) return { text: "実行中", tone: "good" };
  return null;
}

export function SideList({ route, searching, onSearch, onSearchEnd }: { route: Route; searching: boolean; onSearch: () => void; onSearchEnd: () => void }) {
  const live = useLive();
  const toast = useToast();
  const list = useData<{ conversations: Conversation[] }>("/api/conversations", 15000);
  const { menu, setMenu, bind } = useMenu();
  const [query, setQuery] = useState("");
  // 開いた古い組（今日・昨日より前）
  const [opened, setOpened] = useState<Set<string>>(() => new Set());
  const q = query.trim();
  const found = useData<{ results: SearchResult[] }>(q ? `/api/conversations/search?q=${encodeURIComponent(q)}` : null);
  const reload = list.reload;
  useEffect(() => {
    window.addEventListener(CONVERSATIONS_CHANGED, reload);
    return () => window.removeEventListener(CONVERSATIONS_CHANGED, reload);
  }, [reload]);
  // Ctrl+K で探す
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        onSearch();
      }
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, [onSearch]);
  const endSearch = () => {
    setQuery("");
    onSearchEnd();
  };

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
    const st = e.kind === "work" ? shortStatus(e.task) : chatStatus(e.id);
    const long = e.kind === "work" ? statusLabel(e.task.status) : e.pinned ? "ピン止めした会話" : "会話";
    return (
      <li key={`${e.kind}:${e.id}`} className="side-item">
        <a href={href} className="side-row" aria-current={current ? "page" : undefined} title={`${e.title}（${long}）`} {...bind(e.title, menuItems)}>
          <span className="side-title">{e.title}</span>
          {st && (
            <span className={`side-status ${st.tone}`} aria-label={long}>
              {st.text}
            </span>
          )}
        </a>
        <button
          type="button"
          className="side-more"
          aria-label={`「${e.title}」の操作`}
          title="操作"
          onClick={(ev) => {
            const r = ev.currentTarget.getBoundingClientRect();
            setMenu({ x: r.right, y: r.bottom, title: e.title, items: menuItems() });
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </li>
    );
  };

  // 会話から頼んだ作業のうち、いちばん気にするもの（待ち＞失敗＞実行中）
  const chatStatus = (id: string) => {
    const mine = live.tasks.filter((t) => t.conversationId === id).map(shortStatus).filter((x): x is { text: string; tone: string } => !!x);
    return mine.find((x) => x.tone === "wait") ?? mine.find((x) => x.tone === "bad") ?? mine[0] ?? null;
  };
  const { top, rest } = mergeEntries(list.data?.conversations ?? [], []);
  const pinned = top.filter((e) => e.kind === "chat");
  const ql = q.toLowerCase();
  const foundWorks = q ? live.tasks.filter((t) => t.assignee === "altair" && t.title.toLowerCase().includes(ql)) : [];

  return (
    <div className="side-list" aria-label="会話と作業">
      {searching && (
        <input type="search" className="chat-search side-search" autoFocus aria-label="会話と作業を探す" placeholder="会話と作業を探す（Esc で閉じる）" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && endSearch()} onBlur={() => !query && onSearchEnd()} />
      )}
      <div className="side-scroll">
        {q ? (
          <>
            <h3 className="side-group">「{q}」を探した結果</h3>
            <ul>
              {(found.data?.results ?? []).map((r) => row({ kind: "chat", id: r.conversation.id, title: r.conversation.title, updatedMs: r.conversation.updatedMs, pinned: r.conversation.pinnedMs != null, conv: r.conversation }))}
              {foundWorks.map((t) => row({ kind: "work", id: t.id, title: t.title, updatedMs: t.updatedMs, task: t }))}
            </ul>
            {found.data && found.data.results.length === 0 && foundWorks.length === 0 && <p className="sub">見つかりませんでした。</p>}
          </>
        ) : (
          <>
            {top.length === 0 && rest.length === 0 && <p className="sub">まだ会話も作業もありません。</p>}
            {pinned.length > 0 && (
              <>
                <h3 className="side-group">ピン止め</h3>
                <ul>{pinned.map(row)}</ul>
              </>
            )}
            {dayGroups(rest).map((g) => {
              const shown = g.label === "今日" || g.label === "昨日" || opened.has(g.label);
              return (
                <section key={g.label} aria-label={g.label}>
                  {g.label === "今日" || g.label === "昨日" ? (
                    <h3 className="side-group">{g.label}</h3>
                  ) : (
                    <button
                      type="button"
                      className="side-group side-fold"
                      aria-expanded={shown}
                      onClick={() => setOpened((o) => {
                        const n = new Set(o);
                        if (n.has(g.label)) n.delete(g.label);
                        else n.add(g.label);
                        return n;
                      })}
                    >
                      <span className={shown ? "fold-mark open" : "fold-mark"} aria-hidden="true"><Icon name="forward" size={12} /></span>
                      {g.label}（{g.items.length}）
                    </button>
                  )}
                  {shown && <ul>{g.items.map(row)}</ul>}
                </section>
              );
            })}
          </>
        )}
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} />
    </div>
  );
}
