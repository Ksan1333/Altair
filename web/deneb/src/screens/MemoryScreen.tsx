// メモリ画面。AI が会話から覚えたこと・自分で書き足したことを見直す。
import { useCallback, useEffect, useMemo, useState } from "react";
import { Icon } from "../components/Icon";
import { useUi } from "../components/Modal";
import { PageHead, SearchField, Section, SwitchRow } from "../components/Page";
import { api, onMemoryUpdated, type Memory, type Settings } from "../lib/api";
import { charCount, MAX_MEMORY_CHARS, MEMORY_PROMPT_BUDGET, memoriesInPrompt } from "../lib/memory";
import { formatDate } from "../lib/text";

interface Props {
  visible: boolean;
  settings: Settings;
  onSettings: (s: Settings) => Promise<void>;
  onOpenConversation: (id: string) => void;
}

function MemoryItem({
  memory: m,
  passed,
  onSaved,
  onDelete,
  onOpenConversation,
}: {
  memory: Memory;
  passed: boolean;
  onSaved: () => void;
  onDelete: (m: Memory) => void;
  onOpenConversation: (id: string) => void;
}) {
  const { toast } = useUi();
  const [editing, setEditing] = useState<string | null>(null);

  async function save() {
    if (editing === null) return;
    if (editing.trim() === m.content) {
      setEditing(null);
      return;
    }
    try {
      await api.memoryUpdate(m.id, editing);
      setEditing(null);
      onSaved();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  return (
    <li className={passed ? "memory-item" : "memory-item unused"}>
      <div className="memory-main">
        {editing === null ? (
          <div className="memory-content">{m.content}</div>
        ) : (
          <div className="memory-edit">
            <textarea
              className="input"
              rows={3}
              autoFocus
              aria-label="メモリを編集"
              value={editing}
              onChange={(e) => setEditing(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  save();
                } else if (e.key === "Escape") {
                  e.stopPropagation();
                  setEditing(null);
                }
              }}
            />
            <div className="row">
              <span className={charCount(editing) > MAX_MEMORY_CHARS ? "sub bad grow" : "sub grow"}>
                {charCount(editing)} / {MAX_MEMORY_CHARS} 字（Enter で保存、Esc でやめる）
              </span>
              <button className="btn small" onClick={() => setEditing(null)}>
                キャンセル
              </button>
              <button className="btn small primary" disabled={!editing.trim() || charCount(editing) > MAX_MEMORY_CHARS} onClick={save}>
                保存
              </button>
            </div>
          </div>
        )}
        <div className="memory-meta">
          <span>{m.source === "auto" ? "会話から自動で覚えた" : "手で追加"}</span>
          <span>· {formatDate(m.updatedAt)}</span>
          {m.conversationId && m.conversationTitle && (
            <span className="memory-conv">
              · 「
              <button className="link" onClick={() => onOpenConversation(m.conversationId!)}>
                {m.conversationTitle}
              </button>
              」から
            </span>
          )}
          {!passed && <span className="chip">AI に渡していない</span>}
        </div>
      </div>
      {editing === null && (
        <div className="memory-actions">
          <button className="icon-btn small" aria-label="このメモリを編集" title="編集" onClick={() => setEditing(m.content)}>
            <Icon name="edit" />
          </button>
          <button className="icon-btn small danger" aria-label="このメモリを削除" title="削除" onClick={() => onDelete(m)}>
            <Icon name="trash" />
          </button>
        </div>
      )}
    </li>
  );
}

export function MemoryScreen({ visible, settings, onSettings, onOpenConversation }: Props) {
  const { confirm, toast } = useUi();
  const [list, setList] = useState<Memory[] | null>(null);
  const [draft, setDraft] = useState("");
  const [query, setQuery] = useState("");

  const refresh = useCallback(() => {
    api
      .memoryList()
      .then(setList)
      .catch((e) => {
        setList([]);
        toast(String(e), "error");
      });
  }, [toast]);

  useEffect(() => {
    if (visible) refresh();
  }, [visible, refresh]);
  useEffect(() => onMemoryUpdated(refresh), [refresh]);

  const passedCount = useMemo(() => memoriesInPrompt(list ?? []), [list]);
  const passedIds = useMemo(() => new Set((list ?? []).slice(0, passedCount).map((m) => m.id)), [list, passedCount]);
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return q ? (list ?? []).filter((m) => m.content.toLowerCase().includes(q)) : list ?? [];
  }, [list, query]);

  async function commit(patch: Partial<Settings>) {
    try {
      await onSettings({ ...settings, ...patch });
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function add() {
    const text = draft.trim();
    if (!text) return;
    try {
      await api.memoryAdd(text);
      setDraft("");
      refresh();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function remove(m: Memory) {
    const ok = await confirm({ title: "このメモリを削除しますか？", body: m.content, confirmLabel: "削除", danger: true });
    if (!ok) return;
    try {
      await api.memoryDelete(m.id);
      refresh();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function clearAll() {
    const ok = await confirm({
      title: "メモリをすべて削除しますか？",
      body: `覚えたこと ${list?.length ?? 0} 件をすべて削除します。元に戻せません。`,
      confirmLabel: "すべて削除",
      danger: true,
    });
    if (!ok) return;
    try {
      const n = await api.memoryClear();
      toast(`${n} 件を削除しました`);
      refresh();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  const total = list?.length ?? 0;
  const draftChars = charCount(draft.trim());

  return (
    <div className="page narrow">
      <PageHead
        title="メモリ"
        desc="会話の中で分かった、あなたの好みや前提（呼ばれ方・使っている道具・回答の書き方の希望など）を覚えておき、次からの会話で AI に伝えます。"
      />
      <p className="note">
        <Icon name="lock" />
        覚えたことはこの PC のデータベースにだけ保存され、外部へは送信されません。
      </p>

      <Section>
        <div className="group">
          <SwitchRow
            title="メモリを使う"
            desc="覚えたことを会話に渡します。"
            checked={settings.memoryEnabled}
            onChange={(v) => commit({ memoryEnabled: v })}
          />
          <SwitchRow
            title="会話から自動で覚える"
            desc="応答のあとに、あなたの発言をその会話のモデルにもう一度読ませて、覚えておくとよいことを取り出します（少しの間 GPU を使います）。添付ファイル、一時チャット、比較、ベンチの内容からは覚えません。"
            checked={settings.memoryAuto}
            disabled={!settings.memoryEnabled}
            onChange={(v) => commit({ memoryAuto: v })}
          />
        </div>
        <p className="note">
          <Icon name="info" />
          会話ごとにオフにするときは、入力欄の「メモリ」を押してください。
        </p>
        {!settings.memoryEnabled && (
          <div className="notice warn">
            <Icon name="warning" />
            <span>メモリはオフです。覚えたことは残っていますが、AI には渡さず、新しく覚えもしません。</span>
          </div>
        )}
      </Section>

      <Section title="自分で書き足す">
        <div className="card stack">
          <div className="row nowrap top">
            <textarea
              className="input grow"
              rows={2}
              placeholder="例：回答は箇条書きで短めにしてほしい"
              aria-label="覚えてほしいこと"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  add();
                }
              }}
            />
            <button className="btn primary" disabled={!draft.trim() || draftChars > MAX_MEMORY_CHARS} onClick={add}>
              <Icon name="add" />
              追加
            </button>
          </div>
          <span className={draftChars > MAX_MEMORY_CHARS ? "sub bad" : "sub"}>
            1 件 {MAX_MEMORY_CHARS} 字まで（いま {draftChars} 字）。Enter で追加、Shift+Enter で改行（改行は空白になります）。
          </span>
        </div>
      </Section>

      <Section
        title={`覚えていること（${total} 件）`}
        actions={
          total > 0 && (
            <>
              <SearchField className="compact" placeholder="絞り込み" label="メモリを絞り込む" value={query} onChange={setQuery} />
              <button className="btn small danger" onClick={clearAll}>
                <Icon name="trash" />
                すべて削除
              </button>
            </>
          )
        }
      >
        <p className="note">
          会話には、新しく覚えた・直したものから合わせて約 {MEMORY_PROMPT_BUDGET.toLocaleString()} 字までを渡します。
          {passedCount < total && `いまは ${total} 件のうち新しい ${passedCount} 件を渡しています。要らないものを削除すると、古いものも渡せるようになります。`}
        </p>
        {list === null ? (
          <div className="empty-note">読み込んでいます…</div>
        ) : total === 0 ? (
          <div className="empty-note">
            まだ何も覚えていません。{settings.memoryEnabled && settings.memoryAuto ? "会話をすると、覚えておくとよいことを自動で書き留めます。" : ""}
          </div>
        ) : shown.length === 0 ? (
          <div className="empty-note">「{query.trim()}」を含むメモリはありません</div>
        ) : (
          <ul className="memory-list group">
            {shown.map((m) => (
              <MemoryItem
                key={`${m.id}:${m.updatedAt}`}
                memory={m}
                passed={passedIds.has(m.id)}
                onSaved={refresh}
                onDelete={remove}
                onOpenConversation={onOpenConversation}
              />
            ))}
          </ul>
        )}
      </Section>
    </div>
  );
}
