// 会話（仕様書 10 章「会話」）。文字で話し、返事は流しながら出す。モデルを選べ、話した内容から作業を頼める。
// PC は左に会話の一覧・右に中身。Vega は一覧と中身を別の画面にする（#/chat と #/chat/<id>）。
// 声（M3）：PC で入れていれば送る欄の横に話すボタン（Vega は声を使わない）。声で頼まれた作業の提案は「頼む・やめる」で答えられる。返事の下に、使った記憶と覚えたこと（取り消せる）を出す（M4）。
// ピン止め（2026-12-02）：一覧の右クリック（Vega は長押し）と見出しのボタンで。ピン止めした会話は一覧の上にまとめる。
// アーティファクト（2026-12-02）：返事の中の印をカードにし、押すと PC は会話の右、Vega は画面いっぱいに中身を開く。返事で作ったら自動で開く。
import { Fragment, useCallback, useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { Modal } from "../components/Modal";
import { ArtifactCard, ArtifactDraft, ArtifactPanel } from "../components/ArtifactPanel";
import { ChatTasks } from "../components/ChatTasks";
import { Icon } from "../components/Icon";
import { Menu, useMenu } from "../components/Menu";
import { TalkButton, useVoiceStatus } from "../components/TalkButton";
import { useToast } from "../components/Toast";
import { conversationsChanged } from "../components/SideList";
import { api } from "../lib/api";
import { kindLabel, lastMark, segments, stripRuby, type Artifact } from "../lib/artifact";
import { binaryKind, dayGroups, FILE_MAX, fileParts, FILES_MAX, IMAGE_MAX, imageParts, isTextFile, PDF_MAX, say, toBase64, splitSources, toMarkdown, type Attached, type ChatMessage, type Conversation, type SearchResult } from "../lib/chat";
import { ago, clock, yen } from "../lib/format";
import { useLive } from "../lib/live";
import { go } from "../lib/route";
import type { ModelInfo, Repo, Task } from "../lib/types";
import { useData } from "../lib/useData";
import { takeWorkDraft, WORK_DRAFT } from "../lib/workDraft";
import { ScrollGrip } from "../components/ScrollGrip";
import { answerProposal, creditOf, focusConversation, STATE_LABEL, useVoice, type VoiceProposal } from "../lib/voice";
import { MODELS, requestNewWork } from "./Work";

const MODEL_KEY = "altair.chat.model";
/** 返事の最初の言葉がこれより遅いと謝る（本体の chat::SLOW_AFTER と同じ） */
const SLOW_MS = 6000;
const SLOW_LINE = "ごめんね、時間がかかってるよ。";
/** 「止める」で止めた返事の印（本体の chat::STOPPED_NOTE・STOPPED_EMPTY と同じ） */
const STOP_MARK = "（ここで止めました）";
const STOP_EMPTY = "（返事を書く前に止めました）";

/** 新しい会話で作ったアーティファクトは、会話の道に移ったあとで開く（画面が作り直されるため） */
let openAfterStart: { id: string; version: number } | null = null;

/** この PC のモデル（Ollama）の表示名 */
function localLabel(id: string): string {
  return `この PC：${id.replace(/^local\//, "")}`;
}

function modelLabel(id: string | null): string {
  if (id?.startsWith("local/")) return localLabel(id);
  return MODELS.find((m) => m.id === id)?.label ?? id ?? "";
}

export function Chat({ id }: { id?: string }) {
  const live = useLive();
  const list0 = useData<{ conversations: Conversation[] }>("/api/conversations", 15000);
  // 会話が変わったら、PC の左の一覧（SideList）にも読み直させる
  const list = { ...list0, reload: () => (list0.reload(), conversationsChanged()) };
  const convs = list.data?.conversations ?? [];
  const { menu, setMenu, bind } = useMenu();
  const toast = useToast();

  const [withPanel, setWithPanel] = useState(false);
  const pin = (c: Conversation, pinned: boolean) =>
    api(`/api/conversations/${c.id}/pin`, { method: "PUT", body: { pinned } })
      .then(() => toast({ text: pinned ? `「${c.title}」をピン止めしました` : `「${c.title}」のピン止めを外しました` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(list.reload);

  const remove = (c: Conversation) =>
    api(`/api/conversations/${c.id}`, { method: "DELETE" })
      .then(() => {
        toast({ text: `「${c.title}」を消しました` });
        if (c.id === id) go({ name: "chat" });
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(list.reload);

  // 会話を探す（題名とひとことの文字。2026-12-02）
  const [query, setQuery] = useState("");
  const q = query.trim();
  const found = useData<{ results: SearchResult[] }>(q ? `/api/conversations/search?q=${encodeURIComponent(q)}` : null);

  // 会話を Markdown に書き出す（アーティファクトは中身ごと）
  const exportMd = async (c: Conversation) => {
    try {
      const d = await api<{ messages: ChatMessage[]; artifacts?: Artifact[] }>(`/api/conversations/${c.id}`);
      const bodies: Record<string, { title: string; kind: string; body: string }> = {};
      for (const a of d.artifacts ?? []) {
        for (const ver of a.versions) {
          const b = await api<{ body: string }>(`/api/artifacts/${a.id}/${ver.version}`);
          bodies[`${a.id}:${ver.version}`] = { title: a.title, kind: a.kind, body: b.body };
        }
      }
      const md = toMarkdown(c.title, d.messages, bodies, (ms) => new Date(ms).toLocaleString("ja-JP"));
      const url = URL.createObjectURL(new Blob([md], { type: "text/markdown;charset=utf-8" }));
      const link = document.createElement("a");
      link.href = url;
      link.download = `${c.title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "").trim().slice(0, 60) || "会話"}.md`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      toast({ text: `「${c.title}」を Markdown で書き出しました` });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    }
  };

  const pinned = convs.filter((c) => c.pinnedMs != null);
  const others = convs.filter((c) => c.pinnedMs == null);
  const row = (c: Conversation) => (
    <li key={c.id}>
      <a
        href={`#/chat/${encodeURIComponent(c.id)}`}
        aria-current={c.id === id ? "page" : undefined}
        {...bind(c.title, () => [
          { label: "開く", onSelect: () => go({ name: "chat", id: c.id }) },
          c.pinnedMs != null ? { label: "ピン止めを外す", onSelect: () => void pin(c, false) } : { label: "ピン止めする", onSelect: () => void pin(c, true) },
          { label: "Markdown で書き出す", onSelect: () => void exportMd(c) },
          { label: "消す", danger: true, onSelect: () => void remove(c) },
        ])}
      >
        <span className="chat-title">
          {c.pinnedMs != null && <Icon name="pin" size={14} label="ピン止め" />}
          <span>{c.title}</span>
        </span>
        <span className="sub">
          {ago(c.updatedMs)}
          {c.origin === "vega" ? "・スマホ" : c.origin === "voice" ? "・声" : ""}
        </span>
      </a>
    </li>
  );

  const listView = (
    <nav className="chat-list" aria-label="会話の一覧">
      {/* Vega の一覧の画面は、上がそのまま新しい会話の欄なので出さない */}
      {!(live.vega && !id) && (
        <button type="button" className="btn" onClick={() => go({ name: "chat" })}>
          <Icon name="plus" /> 新しい会話
        </button>
      )}
      <input
        type="search"
        className="chat-search"
        aria-label="会話を探す"
        placeholder="会話を探す"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => e.key === "Escape" && setQuery("")}
      />
      {q ? (
        <>
          <h3 className="chat-group">「{q}」を探した結果</h3>
          {found.data && found.data.results.length === 0 && <p className="sub">見つかりませんでした。</p>}
          <ul>
            {(found.data?.results ?? []).map((r) => (
              <li key={r.conversation.id}>
                <a href={`#/chat/${encodeURIComponent(r.conversation.id)}`} aria-current={r.conversation.id === id ? "page" : undefined}>
                  <span className="chat-title">
                    <span>{r.conversation.title}</span>
                  </span>
                  <span className="sub">{r.message ? `${r.message.role === "user" ? "あなた" : "Altair"}：${r.message.snippet}` : ago(r.conversation.updatedMs)}</span>
                </a>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <>
      {convs.length === 0 && <p className="sub">まだ会話はありません。</p>}
      {pinned.length > 0 && (
        <>
          <h3 className="chat-group">ピン止め</h3>
          <ul>{pinned.map(row)}</ul>
        </>
      )}
      {/* ほかの会話は、最後に話した日で分ける */}
      {dayGroups(others).map((g) => (
        <Fragment key={g.label}>
          <h3 className="chat-group">{g.label}</h3>
          <ul>{g.items.map(row)}</ul>
        </Fragment>
      ))}
        </>
      )}
    </nav>
  );

  // Vega：会話を選んでいないときは一覧と、新しく話す欄
  if (live.vega && !id) {
    return (
      <div className="page chat-page chat-new">
        <header className="page-head">
          <div>
            <h1>会話</h1>
            <p className="sub">Altair と文字で話します。リポジトリのファイルを読んで答え、「作業にして」と頼めばそのまま作業を始めます。</p>
          </div>
        </header>
        <Thread key="new" onStarted={(c) => go({ name: "chat", id: c.id })} onChanged={list.reload} />
        <section className="section">
          <h2>前の会話</h2>
          {listView}
        </section>
        <Menu menu={menu} onClose={() => setMenu(null)} sheet />
      </div>
    );
  }

  const current = convs.find((c) => c.id === id);
  return (
    <div className={`page chat-page${withPanel ? " with-artifact" : ""}`}>
      <div className="chat-main">
        {live.vega && (
          <a className="back" href="#/chat">
            <Icon name="back" /> 会話
          </a>
        )}
        <header className="page-head">
          <div>
            <h1>{id ? (current?.title ?? "会話") : "新しい会話"}</h1>
            <p className="sub">送るのは会話の文字と、関係しそうな記憶だけです。リポジトリの中身は送りません。</p>
          </div>
          {current && (
            <div className="head-actions">
              <button type="button" className="btn" onClick={() => void exportMd(current)} title="会話を Markdown のファイルにする（アーティファクトは中身ごと）">
                <Icon name="file" />
                書き出す
              </button>
              <button
                type="button"
                className="btn"
                aria-pressed={current.pinnedMs != null}
                onClick={() => void pin(current, current.pinnedMs == null)}
                title={current.pinnedMs != null ? "ピン止めを外す" : "一覧の上に置いておく"}
              >
                <Icon name="pin" />
                {current.pinnedMs != null ? "ピン止め中" : "ピン止め"}
              </button>
            </div>
          )}
        </header>
        <Thread key={id ?? "new"} id={id} onStarted={(c) => go({ name: "chat", id: c.id })} onChanged={list.reload} onPanel={setWithPanel} />
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </div>
  );
}

/** 窓がその幅以上か（変わったら描き直す） */
function useWide(query: string): boolean {
  const [wide, setWide] = useState(() => window.matchMedia?.(query).matches ?? true);
  useEffect(() => {
    const mq = window.matchMedia?.(query);
    if (!mq) return;
    const on = () => setWide(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, [query]);
  return wide;
}

function Thread({ id, onStarted, onChanged, onPanel }: { id?: string; onStarted: (c: Conversation) => void; onChanged: () => void; onPanel?: (open: boolean) => void }) {
  const live = useLive();
  const detail = useData<{ conversation: Conversation; messages: ChatMessage[]; proposal: VoiceProposal | null; memories?: MemoryNotes; artifacts?: Artifact[]; tasks?: Task[] }>(id ? `/api/conversations/${id}` : null, 0, "tasks");
  const artifacts = detail.data?.artifacts ?? [];
  // 開いているアーティファクト（新しい会話で作ったものは、会話の道に移ってから開く）
  const [opened, setOpened] = useState<{ id: string; version: number } | null>(() => {
    const o = id ? openAfterStart : null;
    openAfterStart = null;
    return o;
  });
  const openArtifact = artifacts.find((a) => a.id === opened?.id);
  const panelOpen = !!openArtifact;
  useEffect(() => {
    onPanel?.(panelOpen);
  }, [panelOpen]);
  useEffect(() => () => onPanel?.(false), []);
  const closePanel = useCallback(() => setOpened(null), []);
  const toast = useToast();
  const forgetLearned = (m: { id: number; text: string }) =>
    api(`/api/memories/${m.id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${m.text}」を取り消しました` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(detail.reload);
  const voiceStatus = useVoiceStatus();
  const voiceOn = voiceStatus.data?.settings.enabled ?? false;
  const v = useVoice();
  const voiceHere = v.state !== "idle" && (v.conversationId === (id ?? null) || (!id && !v.conversationId));
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [streaming, setStreaming] = useState<string | null>(null);
  // Web を検索している言葉（返事を書いている間だけ）
  const [searching, setSearching] = useState<string | null>(null);
  // モデルが考えている（推論の途中）・返事の最初の言葉が遅い（6 秒。2026-12-02 ユーザーの希望「時間がかかるときは謝って」）
  const [thinking, setThinking] = useState(false);
  const [slow, setSlow] = useState(false);
  const [text, setText] = useState("");
  // 「作業にする」・知らせの提案から来たら、送る欄に「作業にして：…」を入れる（2026-12-07。作業は会話の流れで頼む。lib/workDraft）
  useEffect(() => {
    const on = () => {
      const d = takeWorkDraft(id);
      if (d?.goal) setText(`作業にして：${d.goal}`);
    };
    on();
    window.addEventListener(WORK_DRAFT, on);
    return () => window.removeEventListener(WORK_DRAFT, on);
  }, [id]);
  // 付けるファイル（文字のファイルだけ。2026-12-02 ユーザーの希望「ファイルを送る機能」）
  const [files, setFiles] = useState<Attached[]>([]);
  const [dragging, setDragging] = useState(false);
  // リサーチ（何度も調べて、出典の番号を付けた報告書にする。2026-12-03）。1 回送ると切れる
  const [research, setResearch] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const attach = async (list: FileList | File[]) => {
    const picked = Array.from(list);
    const next = [...files];
    for (const f of picked) {
      if (next.length >= FILES_MAX) {
        setError(`ファイルは 1 回に ${FILES_MAX} つまでです`);
        break;
      }
      // 画像と PDF は中身ごと送る（画像は Kimi が読み、PDF は Altair が文字を取り出す。2026-12-03）
      const binary = binaryKind(f);
      if (binary) {
        const max = binary === "image" ? IMAGE_MAX : PDF_MAX;
        if (f.size > max) {
          setError(`「${f.name}」が大きすぎます（${binary === "image" ? "画像は 1 枚 5MB" : "PDF は 20MB"} まで）`);
          continue;
        }
        const name = f.name || (binary === "image" ? "貼り付けた画像.png" : "文書.pdf");
        next.push({ name, text: "", data: await toBase64(f), preview: binary === "image" ? URL.createObjectURL(f) : undefined });
        continue;
      }
      // 4 倍より大きいものは読まずに断る（文字は 1 字 1〜4 バイト）
      if (f.size > FILE_MAX * 4) {
        setError(`「${f.name}」が大きすぎます（1 つ ${FILE_MAX.toLocaleString()} 文字まで）`);
        continue;
      }
      const body = await f.text();
      if (!isTextFile(body)) {
        setError(`「${f.name}」は送れません（送れるのは文字のファイル・画像（PNG・JPEG・WebP・GIF）・PDF です）`);
        continue;
      }
      if (body.length > FILE_MAX) {
        setError(`「${f.name}」が長すぎます（1 つ ${FILE_MAX.toLocaleString()} 文字まで）`);
        continue;
      }
      next.push({ name: f.name, text: body });
    }
    setFiles(next);
  };
  const [model, setModel] = useState(() => localStorage.getItem(MODEL_KEY) ?? MODELS[0].id);
  // この PC のモデル（Ollama）。会話に使えるものだけ選べる（2026-12-04。外へは送らない）
  const modelList = useData<{ models: ModelInfo[] }>("/api/models");
  const localModels = (modelList.data?.models ?? []).filter((m) => m.caps.location === "local" && m.chat.ok);
  const [error, setError] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const wideChat = useWide("(min-width: 1180px)");
  // 会話の中身だけを流す欄（右のつまみが動かす。2026-12-07）
  const scrollRef = useRef<HTMLDivElement>(null);
  const busy = streaming !== null;
  // 送ってから最初の言葉が来ないまま（調べている間は除く）6 秒たったら謝る
  const waiting = streaming === "" && !searching;
  useEffect(() => {
    if (!waiting) return;
    const t = setTimeout(() => setSlow(true), SLOW_MS);
    return () => clearTimeout(t);
  }, [waiting]);

  useEffect(() => {
    if (detail.data && !busy) setMessages(detail.data.messages);
  }, [detail.data, busy]);

  // 新しい文が来たら、いちばん下まで送る（送る欄は下に固定なので、その上に最後の文が来る）
  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end" });
  }, [messages.length, streaming, v.partial]);

  // PC の窓で開いた会話に、ホットキー・呼びかけの声を続ける
  useEffect(() => {
    if (id && !live.vega) focusConversation(id);
  }, [id, live.vega]);

  // 声のやりとりが進んだら（聞き取って考え始めた・話し始めた・終わった）、この会話を読み直す
  // 聞き取った文が入った・やりとりが終わった（版が上がった）ら必ず読み直す。様子だけが変わったときは、聞いている間を除いて読み直す
  const reloadDetail = detail.reload;
  const refresh = () => {
    if (id && v.conversationId === id) reloadDetail();
    // 一覧（題・新しい会話）も読み直す
    onChanged();
  };
  useEffect(() => {
    if (v.version > 0) refresh();
  }, [v.version]);
  useEffect(() => {
    if (v.state === "idle" || v.state === "listening" || v.state === "hearing") return;
    refresh();
  }, [v.state]);

  // 直して送り直すひとこと（2026-12-02）。押すとそのひとことを送る欄に入れる
  const [editing, setEditing] = useState<ChatMessage | null>(null);
  const abort = useRef<AbortController | null>(null);
  // 実行前に確かめる道具（2026-12-04）。押すか、声で「はい／いいえ」と答えるまで待つ
  const [confirms, setConfirms] = useState<{ id: string; tool: string; summary: string }[]>([]);
  // 道具 ask の問い（T1。2026-12-06）。選択肢を押すか、ほかの答えを書くか、声で選ぶまで返事は止まる
  const [asks, setAsks] = useState<{ id: string; question: string; options: string[] }[]>([]);
  const [askOther, setAskOther] = useState<Record<string, string>>({});
  // 今の返事の会話（新しい会話は、送ってから id が決まる）
  const streamConv = useRef<string | null>(null);
  const answerConfirm = (c: { id: string; tool: string; summary: string }, yes: boolean) => {
    setConfirms((cs) => cs.filter((x) => x.id !== c.id));
    const cid = id ?? streamConv.current;
    if (!cid) return;
    api(`/api/conversations/${cid}/confirm/${encodeURIComponent(c.id)}`, { method: "POST", body: { yes } }).catch((e: unknown) =>
      setError(e instanceof Error ? e.message : String(e)),
    );
  };

  const answerAsk = (askId: string, answer: string) => {
    if (!answer.trim()) return;
    setAsks((xs) => xs.filter((x) => x.id !== askId));
    const cid = id ?? streamConv.current;
    if (!cid) return;
    api(`/api/conversations/${cid}/ask/${encodeURIComponent(askId)}`, { method: "POST", body: { answer } }).catch((e: unknown) =>
      setError(e instanceof Error ? e.message : String(e)),
    );
  };

  /** 返事を流して受ける。how は「ふつうに送る」「直して送り直す」「作り直す」 */
  const run = async (how: { kind: "say"; text: string; files: Attached[]; editId?: number } | { kind: "regenerate" }) => {
    setError("");
    setStreaming("");
    localStorage.setItem(MODEL_KEY, model);
    const ctl = new AbortController();
    abort.current = ctl;
    setConfirms([]);
    setAsks([]);
    streamConv.current = null;
    let started: Conversation | null = null;
    // 直す・作り直すときは、その後ろを画面からも先に消す
    if (how.kind === "regenerate") {
      const lastUser = [...messages].reverse().find((m) => m.role === "user");
      if (lastUser) setMessages((ms) => ms.filter((m) => m.id <= lastUser.id));
    } else if (how.editId != null) {
      const editId = how.editId;
      setMessages((ms) => ms.filter((m) => m.id < editId));
    }
    try {
      const body = how.kind === "say" ? { conversationId: id, text: how.text, model, files: how.files.map((f) => ({ name: f.name, text: f.text, data: f.data })), editMessageId: how.editId, research: research || undefined } : { model };
      const url = how.kind === "say" ? "/api/chat" : `/api/conversations/${id}/regenerate`;
      await say(body, (ev) => {
        if (ev.type === "start") {
          started = ev.conversation;
          streamConv.current = ev.conversation.id;
          if (how.kind === "say") {
            setText("");
            setFiles([]);
            setResearch(false);
            setEditing(null);
            setMessages((m) => [...m, ev.message]);
          }
        } else if (ev.type === "searching") {
          setSearching(ev.query);
        } else if (ev.type === "thinking") {
          setThinking(true);
        } else if (ev.type === "ask") {
          setAsks((xs) => [...xs, { id: ev.id, question: ev.question, options: ev.options }]);
        } else if (ev.type === "confirm") {
          setConfirms((cs) => [...cs, { id: ev.id, tool: ev.tool, summary: ev.summary }]);
        } else if (ev.type === "delta") {
          setStreaming((s) => (s ?? "") + ev.text);
        } else if (ev.type === "done") {
          setMessages((m) => [...m, ev.message]);
          // 返事で作ったアーティファクトを開く
          const mark = lastMark(ev.message.text);
          if (mark) {
            if (id) setOpened(mark);
            else openAfterStart = mark;
          }
        } else if (ev.type === "error") {
          setError(ev.message);
        }
      }, ctl.signal, url);
    } catch (err) {
      // 止めたときは、本体が止めた所までを残す（読み直して出す）
      if (!ctl.signal.aborted) setError(err instanceof Error ? err.message : String(err));
    } finally {
      abort.current = null;
      setStreaming(null);
      setSearching(null);
      setThinking(false);
      setSlow(false);
      setConfirms([]);
      setAsks([]);
      // 使った記憶・覚えたことを読み直す
      if (id) detail.reload();
      onChanged();
      // 最初の返事のあと、本体が裏で題名を付ける。付いた頃に一覧を読み直す
      window.setTimeout(onChanged, 5000);
      if (!id && started) onStarted(started);
    }
  };

  const send = (e?: FormEvent) => {
    e?.preventDefault();
    const t = text.trim();
    if ((!t && files.length === 0) || busy) return;
    void run({ kind: "say", text: t, files, editId: editing?.id });
  };

  // 止める：本体に頼み（次の切れ目で止まり、そこまでを残す）、少し待っても終わらなければ受けるのをやめる
  const stop = () => {
    const cid = id ?? null;
    if (cid) void api(`/api/conversations/${cid}/stop`, { method: "POST" }).catch(() => undefined);
    const ctl = abort.current;
    window.setTimeout(() => ctl?.abort(), cid ? 4000 : 0);
  };

  const regenerate = () => {
    if (!id || busy) return;
    void run({ kind: "regenerate" });
  };

  const startEdit = (m: ChatMessage) => {
    setEditing(m);
    // 付けたファイルは書いた文だけを直す（ファイルはそのまま付け直す）
    const parts = fileParts(m.text);
    setText(parts.filter((p) => p.type === "text").map((p) => (p as { text: string }).text).join("").trim());
    setFiles(parts.flatMap((p) => (p.type === "file" ? [{ name: p.name, text: p.body }] : [])));
  };
  const cancelEdit = () => {
    setEditing(null);
    setText("");
    setFiles([]);
  };

  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter で送る。Shift+Enter は改行（日本語の変換中は送らない）
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
    }
  };

  // 作業の知らせ（notice）は作り直せないので、モデルの返事だけを最後の返事とみなす
  const lastAssistantId = [...messages].reverse().find((m) => m.role === "assistant" && m.status !== "notice")?.id;

  const toWork = (m: ChatMessage) => {
    const title = m.text.split("\n")[0].slice(0, 40);
    requestNewWork({ title, goal: m.text, conversationId: id });
  };

  // この会話から頼んだ作業を右の列に出すか（PC の広い窓で、作業があり、アーティファクトを開いていないとき。ユーザーの希望「作業を行った場合は右側に関連情報を」）
  const tasks = detail.data?.tasks ?? [];
  const sideTasks = !live.vega && wideChat && tasks.length > 0;
  const chatTasks = (
    <ChatTasks
      tasks={tasks}
      onChanged={() => {
        detail.reload();
        onChanged();
      }}
    />
  );

  const thread = (
    <div className="thread">
      {/* この会話で作ったファイル（アーティファクト）。会話が長くなっても埋もれないよう上に並べる（2026-12-02） */}
      {artifacts.length > 0 && (
        <nav className="artifact-strip" aria-label="この会話で作ったファイル">
          <span className="sub">ファイル {artifacts.length}</span>
          <ul>
            {artifacts.map((a) => {
              const last = a.versions[a.versions.length - 1]?.version ?? 1;
              const on = opened?.id === a.id;
              return (
                <li key={a.id}>
                  <button type="button" className="chip" aria-pressed={on} onClick={() => (on ? setOpened(null) : setOpened({ id: a.id, version: last }))} title={`${a.title}（${kindLabel(a.kind)}・版 ${last}）`}>
                    <Icon name="artifact" size={14} />
                    <span>{a.title}</span>
                    <span className="sub">{kindLabel(a.kind)}{last > 1 ? `・v${last}` : ""}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </nav>
      )}
      {/* 送る欄は下に止めておき、会話の中身だけを流す。右につまみ（2026-12-07 ユーザーの希望「ChatGPT や Grok みたいに」） */}
      <div className="thread-scroll-wrap">
      <div className="thread-scroll" ref={scrollRef}>
      <ol className="messages" aria-live="polite">
        {messages.map((m) => (
          <li key={m.id} className={`msg msg-${m.role}${m.status === "error" ? " msg-error" : ""}`}>
            <div className="msg-head">
              <span className="msg-who">{m.role === "user" ? "あなた" : "Altair"}</span>
              <span className="sub">
                {clock(m.createdMs)}
                {m.role === "assistant" && m.model ? `・${modelLabel(m.model)}` : ""}
                {m.yen != null ? `・${yen(m.yen)}` : ""}
                {m.status === "stopped" ? (m.text.endsWith(STOP_MARK) || m.text === STOP_EMPTY ? "・止めました" : "・途中で切れました") : ""}
              </span>
            </div>
            <MessageBody text={m.text} artifacts={artifacts} opened={opened} onOpen={setOpened} />
            {m.role === "assistant" && <MemoryLine used={detail.data?.memories?.used[m.id]} learned={detail.data?.memories?.learned[m.id]} onUndo={forgetLearned} />}
            {m.role === "user" && (
              <div className="msg-actions">
                <button type="button" className="link" onClick={() => toWork(m)}>
                  作業にする
                </button>
                {id && !busy && m.status !== "notice" && (
                  <button type="button" className="link" onClick={() => startEdit(m)}>
                    直して送り直す
                  </button>
                )}
              </div>
            )}
            {m.role === "assistant" && id && !busy && m.id === lastAssistantId && (
              <div className="msg-actions">
                <button type="button" className="link" onClick={regenerate} title="この返事を消して、もう一度作ります">
                  作り直す
                </button>
              </div>
            )}
          </li>
        ))}
        {!busy && voiceHere && v.partial && (
          <li className="msg msg-assistant">
            <div className="msg-head">
              <span className="msg-who">Altair</span>
              <span className="sub">{STATE_LABEL[v.state]}</span>
            </div>
            {/* 声の返事も、アーティファクトは書いている途中から中身を出さずにカードにする（2026-12-03。中身の文字がばーっと流れていた） */}
            <MessageBody text={v.partial} artifacts={artifacts} opened={opened} onOpen={setOpened} />
          </li>
        )}
        {busy && (
          <li className="msg msg-assistant">
            <div className="msg-head">
              <span className="msg-who">Altair</span>
              <span className="sub">{searching ? `「${searching}」を Web で調べています…` : thinking && !streaming ? "考えています…" : "返事を書いています…"}</span>
            </div>
            {slow && !streaming && <p className="msg-text msg-slow">{SLOW_LINE}</p>}
            <MessageBody text={streaming ?? ""} artifacts={artifacts} opened={opened} onOpen={setOpened} />
          </li>
        )}
        {asks.map((a) => (
          <li key={a.id} className="msg msg-assistant">
            <section className="approval" aria-label="Altair からの問い">
              <div className="approval-head">
                <span className="approval-tag">質問</span>
              </div>
              <p className="approval-q">{a.question}</p>
              <div className="approval-actions">
                {a.options.map((o) => (
                  <button key={o} type="button" className="btn" onClick={() => answerAsk(a.id, o)}>
                    {o}
                  </button>
                ))}
              </div>
              <label className="sub" htmlFor={`ask-${a.id}`}>
                ほかの答え
              </label>
              <div className="ask-other">
                <input
                  id={`ask-${a.id}`}
                  value={askOther[a.id] ?? ""}
                  onChange={(e) => setAskOther((m) => ({ ...m, [a.id]: e.target.value }))}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.nativeEvent.isComposing) answerAsk(a.id, askOther[a.id] ?? "");
                  }}
                />
                <button type="button" className="btn" disabled={!(askOther[a.id] ?? "").trim()} onClick={() => answerAsk(a.id, askOther[a.id] ?? "")}>
                  答える
                </button>
              </div>
              <p className="sub">声で選択肢を言っても同じです（5 分で答えなしとして続きます）。</p>
            </section>
          </li>
        ))}
        {confirms.map((c) => (
          <li key={c.id} className="msg msg-assistant">
            <section className="approval" aria-label="道具の確認">
              <div className="approval-head">
                <span className="approval-tag">確認</span>
                <span className="sub">{c.tool}</span>
              </div>
              {/* スクリプトなどは 1 行目が目的、空行のあとが中身（コードとして出す。T5） */}
              <p className="approval-q">{c.summary.split("\n\n")[0]}</p>
              {c.summary.includes("\n\n") && <pre className="code confirm-detail">{c.summary.slice(c.summary.indexOf("\n\n") + 2)}</pre>}
              <div className="approval-actions">
                <button type="button" className="btn primary" onClick={() => answerConfirm(c, true)}>
                  実行する
                </button>
                <button type="button" className="btn" onClick={() => answerConfirm(c, false)}>
                  やめる
                </button>
              </div>
              <p className="sub">{c.tool === "pc_script" ? "スクリプトは画面で中身を確かめてから押してください（声では答えられません）。" : "声で「はい」「いいえ」と答えても同じです。"}</p>
            </section>
          </li>
        ))}
      </ol>
      {/* この会話から頼んだ作業：PC の広い窓は会話の右の列に出す（2026-12-07）。Vega と狭い窓は会話の下 */}
      {id && !sideTasks && chatTasks}
      <div ref={endRef} className="thread-end" />
      {id && !detail.data && !detail.error && <p className="sub">読み込んでいます…</p>}
      {detail.error && (
        <p className="error" role="alert">
          {detail.error.message}
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {id && detail.data?.proposal && <ProposalCard conversationId={id} proposal={detail.data.proposal} onDone={() => { detail.reload(); onChanged(); }} />}
      {voiceHere && !v.partial && (
        <p className="voice-line sub" role="status">
          {STATE_LABEL[v.state]}
        </p>
      )}
      {v.error && v.state === "idle" && (v.conversationId === (id ?? null) || !id) && (
        <p className="error" role="alert">
          {v.error}
        </p>
      )}
      </div>
      <ScrollGrip target={scrollRef} />
      </div>
      <form
        className={`composer${dragging ? " dragging" : ""}`}
        onSubmit={send}
        onDragOver={(e) => {
          if (busy || !e.dataTransfer.types.includes("Files")) return;
          e.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          if (!busy && e.dataTransfer.files.length) void attach(e.dataTransfer.files);
        }}
      >
        {files.length > 0 && (
          <ul className="attached" aria-label="付けたファイル">
            {files.map((f, i) => (
              <li key={i} className="attached-item">
                {f.preview ? <img className="attached-thumb" src={f.preview} alt="" /> : <Icon name="file" size={14} />}
                <span>{f.name}</span>
                <span className="sub">{f.data ? (f.preview ? "画像" : "PDF") : `${f.text.split("\n").length} 行`}</span>
                <button type="button" className="link" aria-label={`${f.name} を外す`} onClick={() => setFiles(files.filter((_, j) => j !== i))}>
                  外す
                </button>
              </li>
            ))}
          </ul>
        )}
        {files.some((f) => f.preview) && !model.startsWith("moonshotai/") && !model.startsWith("local/") && (
          <p className="sub" role="status">
            画像は Kimi が読みます（DeepSeek は画像を読めないので、画像のある間は Kimi に頼みます。Kimi の料金がかかります）。
          </p>
        )}
        {files.some((f) => f.preview) && model.startsWith("local/") && (
          <p className="sub" role="status">
            この PC のモデルで話しているので、画像を外のモデルへは送りません（画像を読めないモデルなら、画像は読みません）。
          </p>
        )}
        {editing && (
          <p className="composer-editing sub" role="status">
            前のひとことを直しています。送ると、その後ろの会話は消えて返事を作り直します。
            <button type="button" className="link" onClick={cancelEdit}>
              やめる
            </button>
          </p>
        )}
        <textarea
          aria-label="Altair に話すこと"
          value={text}
          rows={live.vega ? 2 : 3}
          maxLength={8000}
          placeholder="話しかける（Enter で送る・Shift+Enter で改行）"
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKey}
          // 画面の写し（スクリーンショット）などを貼り付けて付ける
          onPaste={(e) => {
            const pasted = Array.from(e.clipboardData.files);
            if (pasted.length) {
              e.preventDefault();
              void attach(pasted);
            }
          }}
          disabled={busy}
        />
        <div className="composer-row">
          <select aria-label="モデル" value={model} onChange={(e) => setModel(e.target.value)} disabled={busy}>
            {MODELS.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
            {localModels.map((m) => (
              <option key={m.id} value={m.id}>
                {localLabel(m.id)}
              </option>
            ))}
            {/* 前に選んだローカルのモデルが一覧にない（Ollama が止まっている）ときも、選んだままにする */}
            {model.startsWith("local/") && !localModels.some((m) => m.id === model) && <option value={model}>{localLabel(model)}</option>}
          </select>
          <input
            ref={fileInput}
            type="file"
            multiple
            hidden
            accept="image/png,image/jpeg,image/webp,image/gif,application/pdf,text/*,.md,.json,.ts,.tsx,.js,.jsx,.rs,.py,.toml,.yaml,.yml,.css,.html,.csv,.log,.sql,.sh,.ps1,.cs,.kt,.java,.go,.c,.cpp,.h,.xml,.ini,.env"
            onChange={(e) => {
              if (e.target.files) void attach(e.target.files);
              e.target.value = "";
            }}
          />
          <button
            type="button"
            className="btn"
            onClick={() => fileInput.current?.click()}
            disabled={busy}
            aria-label="ファイルを付ける"
            title={live.vega ? "画像・PDF・文字のファイルを付ける" : "画像・PDF・文字のファイルを付ける（ここへ落とす・貼り付けるでも付けられます）"}
          >
            <Icon name="file" />
            {/* Vega は幅が足りないので記号だけ */}
            {!live.vega && "ファイル"}
          </button>
          <button
            type="button"
            className={research ? "btn research on" : "btn research"}
            aria-pressed={research}
            onClick={() => setResearch(!research)}
            disabled={busy}
            aria-label="リサーチ（何度も調べて報告書にする）"
            title="リサーチ：5〜10 回調べて、出典の番号を付けた報告書にします（数分かかり、検索の回数を多く使います）"
          >
            <Icon name="search" />
            {!live.vega && "リサーチ"}
          </button>
          {voiceOn && !live.vega && (
            <TalkButton className="btn talk-inline" conversationId={id} follow={!id}>
              <Icon name="mic" />
              話す
            </TalkButton>
          )}
          {busy ? (
            <button type="button" className="btn" onClick={stop} title="返事をここで止めます（書いた所までは残ります）">
              <Icon name="stop" />
              止める
            </button>
          ) : (
            <button type="submit" className="btn primary" disabled={!text.trim() && files.length === 0}>
              {editing ? "直して送る" : "送る"}
            </button>
          )}
        </div>
      </form>
      {voiceOn && !live.vega && <p className="credit sub">声：{creditOf(voiceStatus.data)}</p>}
    </div>
  );
  if (!openArtifact || !opened) {
    if (!sideTasks) return thread;
    return (
      <div className="thread-with-side">
        {thread}
        <aside className="chat-side" aria-label="この会話の作業">
          {chatTasks}
        </aside>
      </div>
    );
  }
  return (
    <div className="thread-with-artifact">
      {thread}
      <ArtifactPanel artifact={openArtifact} version={opened.version} onVersion={(v) => setOpened({ id: openArtifact.id, version: v })} onClose={closePanel} vega={live.vega} />
    </div>
  );
}

/** 返事の文：文の切れはし・アーティファクトのカード・書いている途中のカード */
/** 返事の下の写真。押すと大きく見られる（2026-12-03 ユーザーの希望「タップして拡大表示」）。左右のキーとボタンで前後の写真へ */
function FoundImages({ images }: { images: { src: string; href?: string; name?: string }[] }) {
  const [zoom, setZoom] = useState<number | null>(null);
  const [gone, setGone] = useState<string[]>([]);
  const shown = images.filter((u) => !gone.includes(u.src));
  const close = useCallback(() => setZoom(null), []);
  const step = (d: number) => setZoom((z) => (z == null ? z : (z + d + shown.length) % shown.length));
  if (shown.length === 0) return null;
  const at = zoom != null && zoom < shown.length ? zoom : null;
  return (
    <>
      <ul className="msg-images" aria-label="見つかった写真">
        {shown.map((u, i) => (
          <li key={u.src}>
            <button type="button" className="msg-image" aria-label={`${u.name ?? `写真 ${i + 1}`} を大きく見る`} title="大きく見る" onClick={() => setZoom(i)}>
              <img src={u.src} alt="" loading="lazy" onError={() => setGone((g) => [...g, u.src])} />
            </button>
          </li>
        ))}
      </ul>
      {at != null && (
        <Modal title={`写真（${at + 1} / ${shown.length}）`} onClose={close} wide>
          <div
            className="zoom"
            onKeyDown={(e) => {
              if (e.key === "ArrowLeft") step(-1);
              if (e.key === "ArrowRight") step(1);
            }}
          >
            <img src={shown[at].src} alt={shown[at].name ?? ""} />
            <div className="zoom-actions">
              {shown.length > 1 && (
                <>
                  <button type="button" className="btn" onClick={() => step(-1)}>
                    前へ
                  </button>
                  <button type="button" className="btn" onClick={() => step(1)}>
                    次へ
                  </button>
                </>
              )}
              {shown[at].href && (
                <a className="btn" href={shown[at].href} target="_blank" rel="noreferrer">
                  元の画像を開く
                </a>
              )}
            </div>
          </div>
        </Modal>
      )}
    </>
  );
}

function MessageBody(props: { text: string; artifacts: Artifact[]; opened: { id: string; version: number } | null; onOpen: (o: { id: string; version: number }) => void }) {
  // 付けた画像（印）は、文の下に写真として並べる（2026-12-03）
  const sent = imageParts(props.text);
  if (sent.images.length > 0) {
    return (
      <>
        {sent.text.trim() && <MessageBody {...props} text={sent.text} />}
        <FoundImages images={sent.images.map((i) => ({ src: `/api/uploads/${i.id}`, name: i.name }))} />
      </>
    );
  }
  // 調べたところ（出典と写真）は返事の下に分ける（2026-12-03）
  const { body, sources, images } = splitSources(props.text);
  if (sources.length > 0 || images.length > 0) {
    return (
      <>
        <MessageBody {...props} text={body} />
        {images.length > 0 && <FoundImages images={images.map((u) => ({ src: `/api/search-image?url=${encodeURIComponent(u)}`, href: u }))} />}
        {sources.length > 0 && (
          // ふだんは閉じておく（2026-12-03 ユーザーの希望「調べたところはデフォルトで閉じて」）
          <details className="msg-sources">
            <summary>調べたところ（{sources.length} 件）</summary>
            <ul>
              {sources.map((s) => (
                <li key={s.url}>
                  <a href={s.url} target="_blank" rel="noreferrer">
                    {s.title}
                  </a>
                </li>
              ))}
            </ul>
          </details>
        )}
      </>
    );
  }
  // 付けたファイルは、たためる囲みにする（名前と行数。開くと中身）
  const parts = fileParts(props.text);
  if (parts.length === 1 && parts[0].type === "text") return <TextBody {...props} />;
  return (
    <>
      {parts.map((p, i) =>
        p.type === "text" ? (
          <TextBody key={i} {...props} text={p.text} />
        ) : (
          <details key={i} className="msg-file">
            <summary>
              <Icon name="file" size={14} />
              <span>{p.name}</span>
              <span className="sub">{p.body.split("\n").length} 行</span>
            </summary>
            <pre>
              <code>{p.body}</code>
            </pre>
          </details>
        ),
      )}
    </>
  );
}

function TextBody({ text, artifacts, opened, onOpen }: { text: string; artifacts: Artifact[]; opened: { id: string; version: number } | null; onOpen: (o: { id: string; version: number }) => void }) {
  return (
    <>
      {segments(text).map((s, i) => {
        if (s.type === "text") {
          const t = stripRuby(s.text).replace(/^\n+|\n+$/g, "");
          return t ? (
            <p key={i} className="msg-text">
              {t}
            </p>
          ) : null;
        }
        if (s.type === "draft") return <ArtifactDraft key={i} title={s.title} lines={s.lines} closed={s.closed} edit={s.edit} />;
        return (
          <ArtifactCard
            key={i}
            artifact={artifacts.find((a) => a.id === s.id)}
            version={s.version}
            open={opened?.id === s.id && opened.version === s.version}
            onOpen={() => onOpen({ id: s.id, version: s.version })}
          />
        );
      })}
    </>
  );
}

/** 声で頼まれた作業の提案（VOICE-04）。声で「はい」と言うか、ここで「頼む」を押すと作業になる */
interface MemoryNotes {
  used: Record<string, { id: number; text: string }[]>;
  learned: Record<string, { id: number; text: string; source: "auto" | "manual" }[]>;
}

/** 返事の下の記憶：使ったもの（たたむ）と、会話から覚えたもの（取り消せる） */
function MemoryLine({ used, learned, onUndo }: { used?: { id: number; text: string }[]; learned?: { id: number; text: string; source: string }[]; onUndo: (m: { id: number; text: string }) => void }) {
  const auto = (learned ?? []).filter((m) => m.source === "auto");
  if (!used?.length && !auto.length) return null;
  return (
    <div className="msg-memory">
      {used && used.length > 0 && (
        <details className="more">
          <summary>記憶を {used.length} 件使いました</summary>
          <ul>
            {used.map((m) => (
              <li key={m.id}>{m.text}</li>
            ))}
          </ul>
        </details>
      )}
      {auto.map((m) => (
        <p key={m.id} className="sub learned">
          覚えました：「{m.text}」
          <button type="button" className="link" onClick={() => onUndo(m)}>
            取り消す
          </button>
        </p>
      ))}
    </div>
  );
}

function ProposalCard({ conversationId, proposal, onDone }: { conversationId: string; proposal: VoiceProposal; onDone: () => void }) {
  const toast = useToast();
  const repos = useData<{ repos: Repo[] }>(proposal.repoId ? null : "/api/repos");
  const [repoId, setRepoId] = useState("");
  const [busy, setBusy] = useState(false);
  const answer = (accept: boolean) => {
    setBusy(true);
    answerProposal(conversationId, accept, accept && !proposal.repoId ? repoId : undefined)
      .then((t) => {
        toast({ text: t ? `作業「${t.title}」を頼みました` : "作業の提案をやめました" });
        if (t) go({ name: "work-detail", id: t.id });
        onDone();
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => setBusy(false));
  };
  const choices = (repos.data?.repos ?? []).filter((r) => r.destination !== "local");
  return (
    <section className="approval" aria-label="作業の提案">
      <div className="approval-head">
        <span className="approval-tag">作業の提案</span>
        <span className="sub">声で頼まれました</span>
      </div>
      <p className="approval-q">「{proposal.title}」を作業として頼みますか？</p>
      <p className="sub approval-why">
        {proposal.repoId ? `リポジトリ：${proposal.repoName}。` : ""}
        {proposal.goal}
      </p>
      {!proposal.repoId && (
        <label className="field">
          <span>リポジトリ</span>
          <select value={repoId} onChange={(e) => setRepoId(e.target.value)}>
            <option value="">選んでください</option>
            {choices.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="approval-actions">
        <button type="button" className="btn primary" disabled={busy || (!proposal.repoId && !repoId)} onClick={() => answer(true)}>
          頼む
        </button>
        <button type="button" className="btn" disabled={busy} onClick={() => answer(false)}>
          やめる
        </button>
      </div>
      <p className="sub">声で「はい」「いいえ」と答えても同じです。</p>
    </section>
  );
}
