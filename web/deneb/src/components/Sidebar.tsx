// 会話の一覧（チャットの画面のときだけ出す）: 新規、検索、会話／アーカイブ／ゴミ箱、タグの絞り込み、日付ごとの一覧。
// 項目は「⋯」か右クリックで、名前の変更・ピン留め・アーカイブ・削除ができる。
import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from "react";
import { api, onConvUpdated, type ConvPatch, type Conversation, type SearchHit } from "../lib/api";
import { GROUP_LABEL, groupConversations, shortWhen } from "../lib/dateGroups";
import { trashDaysLeft } from "../lib/text";
import { Icon } from "./Icon";
import { MenuButton, MenuPopup, type MenuAnchor, type MenuEntry } from "./Menu";
import { useUi } from "./Modal";
import { SearchField, Segmented } from "./Page";

type View = "active" | "archived" | "trash";

/** この件数から、画面の外の項目の描画を省く */
const CONTAIN_FROM = 60;

export interface SidebarHandle {
  focusSearch: () => void;
  refresh: () => void;
}

interface Props {
  hidden: boolean;
  /** Altair と同じ形のサイドバーの中に入れる（見出しと「新しい会話」はサイドバーの上にあるので出さない。2026-12-07） */
  embedded?: boolean;
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  onNew: () => void;
  onJump: (hit: SearchHit) => void;
  /** 一覧から会話を変えたとき（開いている会話なら、チャットの画面に読み直してもらう） */
  onChanged: (id: string) => void;
}

export const Sidebar = forwardRef<SidebarHandle, Props>(function Sidebar({ hidden, embedded, selectedId, onSelect, onNew, onJump, onChanged }, ref) {
  const { confirm, prompt, toast } = useUi();
  const [view, setView] = useState<View>("active");
  const [tag, setTag] = useState<string | null>(null);
  const [tags, setTags] = useState<string[]>([]);
  const [list, setList] = useState<Conversation[]>([]);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [context, setContext] = useState<{ conv: Conversation; anchor: MenuAnchor; from: HTMLElement } | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const refresh = useCallback(() => {
    api
      .convList({ tag, archived: view === "archived", trash: view === "trash" })
      .then(setList)
      .catch(() => setList([]));
    api
      .convTags()
      .then(setTags)
      .catch(() => setTags([]));
  }, [tag, view]);

  useEffect(refresh, [refresh]);
  useEffect(() => onConvUpdated(refresh), [refresh]);

  useImperativeHandle(ref, () => ({ focusSearch: () => searchRef.current?.focus(), refresh }), [refresh]);

  // 打ち終わるのを少し待って検索する
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    let alive = true;
    const t = setTimeout(() => {
      api
        .convSearch(q)
        .then((h) => alive && setHits(h))
        .catch((e) => toast(String(e), "error"));
    }, 150);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [query, toast]);

  async function update(c: Conversation, patch: ConvPatch) {
    try {
      await api.convUpdate(c.id, patch);
      onChanged(c.id);
    } catch (e) {
      toast(String(e), "error");
    }
    refresh();
  }

  async function rename(c: Conversation) {
    const title = await prompt({ title: "会話の名前を変更", label: "名前", initial: c.title, confirmLabel: "変更", required: true, maxLength: 120 });
    if (title === null || title.trim() === c.title) return;
    await update(c, { title: title.trim() });
  }

  async function remove(c: Conversation) {
    const ok = await confirm({
      title: "会話を削除しますか？",
      body: `「${c.title}」をゴミ箱へ移します。30 日間は元に戻せます。`,
      confirmLabel: "削除",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.convDelete(c.id);
      if (c.id === selectedId) onSelect(null);
    } catch (e) {
      toast(String(e), "error");
    }
    refresh();
  }

  async function removeForever(c: Conversation) {
    const ok = await confirm({
      title: "完全に削除しますか？",
      body: `「${c.title}」を削除します。元に戻せません。`,
      confirmLabel: "完全に削除",
      danger: true,
    });
    if (!ok) return;
    await api.convDeleteForever(c.id).catch((e) => toast(String(e), "error"));
    refresh();
  }

  const entriesFor = (c: Conversation): MenuEntry[] => [
    { key: "rename", label: "名前を変更", icon: "rename", onSelect: () => rename(c) },
    { key: "pin", label: c.pinned ? "ピン留めを外す" : "ピン留め", icon: c.pinned ? "unpin" : "pin", onSelect: () => update(c, { pinned: !c.pinned }) },
    {
      key: "archive",
      label: c.archived ? "アーカイブから戻す" : "アーカイブ",
      icon: c.archived ? "restore" : "archive",
      onSelect: () => update(c, { archived: !c.archived }),
    },
    "separator",
    { key: "delete", label: "削除", icon: "trash", danger: true, onSelect: () => remove(c) },
  ];

  const contextFrom = useRef<HTMLElement | null>(null);
  contextFrom.current = context?.from ?? contextFrom.current;
  const closeContext = useCallback((restore: boolean) => {
    setContext(null);
    if (restore) contextFrom.current?.focus();
  }, []);

  const now = Date.now();

  function row(c: Conversation) {
    const current = selectedId === c.id;
    return (
      <div key={c.id} className={current ? "conv-row current" : "conv-row"}>
        <button
          type="button"
          className="conv-item"
          aria-current={current ? "true" : undefined}
          onClick={() => onSelect(c.id)}
          onContextMenu={(e) => {
            e.preventDefault();
            setContext({ conv: c, anchor: { kind: "point", x: e.clientX, y: e.clientY }, from: e.currentTarget });
          }}
        >
          <span className="conv-title">{c.title}</span>
          <span className="conv-meta">
            <span>{shortWhen(c.updatedAt, now)}</span>
            <span className="conv-model">{c.model}</span>
          </span>
        </button>
        <MenuButton label={`「${c.title}」の操作`} title="その他の操作" entries={() => entriesFor(c)} className="icon-btn small conv-more" />
      </div>
    );
  }

  let body;
  if (hits !== null) {
    body =
      hits.length === 0 ? (
        <div className="side-empty">見つかりませんでした</div>
      ) : (
        hits.map((h) => (
          <div key={h.messageId} className="conv-row">
            <button type="button" className="conv-item" onClick={() => onJump(h)}>
              <span className="conv-title">{h.title}</span>
              <span className="conv-snippet">{h.snippet}</span>
            </button>
          </div>
        ))
      );
  } else if (view === "trash") {
    body =
      list.length === 0 ? (
        <div className="side-empty">ゴミ箱は空です。削除した会話は 30 日間ここに残ります</div>
      ) : (
        list.map((c) => (
          <div key={c.id} className="conv-row trash">
            <div className="conv-item static">
              <span className="conv-title">{c.title}</span>
              <span className="conv-meta">あと {trashDaysLeft(c.deletedAt ?? 0, now)} 日で消えます</span>
            </div>
            <div className="conv-trash-actions">
              <button
                type="button"
                className="btn small"
                onClick={async () => {
                  await api.convRestore(c.id).catch((e) => toast(String(e), "error"));
                  refresh();
                }}
              >
                <Icon name="restore" />
                戻す
              </button>
              <button type="button" className="btn small danger" onClick={() => removeForever(c)}>
                完全に削除
              </button>
            </div>
          </div>
        ))
      );
  } else if (list.length === 0) {
    body = <div className="side-empty">{view === "archived" ? "アーカイブした会話はありません" : tag ? "このタグの会話はありません" : "まだ会話がありません"}</div>;
  } else {
    body = groupConversations(list, now).map((g) => (
      <section key={g.group} className="conv-group" aria-label={GROUP_LABEL[g.group]}>
        <h3 className="conv-group-title">{GROUP_LABEL[g.group]}</h3>
        {g.items.map(row)}
      </section>
    ));
  }

  return (
    <aside className={embedded ? "sidebar embedded" : "sidebar"} hidden={hidden} aria-label="会話">
      <div className="side-head" hidden={embedded}>
        <h2 className="side-title">会話</h2>
        <button type="button" className="btn small" onClick={onNew} title="新しい会話（Ctrl+N）">
          <Icon name="add" />
          新しい会話
        </button>
      </div>
      <SearchField ref={searchRef} value={query} onChange={setQuery} placeholder="会話を検索（Ctrl+K）" label="会話を検索" />
      {hits === null && (
        <Segmented
          tabs
          label="表示する会話"
          value={view}
          onChange={setView}
          options={[
            { value: "active", label: "会話" },
            { value: "archived", label: "アーカイブ" },
            { value: "trash", label: "ゴミ箱" },
          ]}
        />
      )}
      {hits === null && view !== "trash" && tags.length > 0 && (
        <div className="tag-row" role="group" aria-label="タグで絞り込む">
          {tags.map((t) => (
            <button key={t} type="button" className="chip tag" aria-pressed={tag === t} onClick={() => setTag(tag === t ? null : t)}>
              #{t}
            </button>
          ))}
        </div>
      )}
      {/* 件数が多いときだけ、画面の外の項目の描画を省く（content-visibility） */}
      <div className={list.length >= CONTAIN_FROM ? "conv-list many" : "conv-list"}>{body}</div>
      {context && <MenuPopup label={`「${context.conv.title}」の操作`} entries={entriesFor(context.conv)} anchor={context.anchor} onClose={closeContext} />}
    </aside>
  );
});
