// S-01 チャット画面。添付（画像・文字・PDF）、一時チャット、会話ごとのメモリ、長い会話の引き継ぎもここで扱う。
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AppLogo } from "../components/AppLogo";
import { AttachmentList, AttachmentViewer, type AttachmentItem } from "../components/Attachments";
import { Icon } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { MenuButton, type MenuEntry } from "../components/Menu";
import { MessageView } from "../components/MessageView";
import { useUi } from "../components/Modal";
import { ModelSpecLine } from "../components/ModelSpec";
import { Segmented } from "../components/Page";
import { StarMap } from "../components/StarMap";
import { useLook } from "../lib/look";
import { readingIndex } from "../lib/starmap";
import { shortModelName, specSummary } from "../lib/modelSpec";
import {
  api,
  DEFAULT_NUM_CTX,
  inTauri,
  onConvUpdated,
  onMemoryUpdated,
  type AgentStep,
  type ChatEvent,
  type ConversationDetail,
  type ConvPatch,
  type MemoryNote,
  type ModelInfo,
  type NewAttachment,
  type PathMessage,
  type Preset,
  type Settings,
} from "../lib/api";
import { AGENT_NUM_CTX, mergeStep, startsNewRound } from "../lib/agent";
import { baseName, MAX_ATTACHMENTS, prepareAttachment } from "../lib/attach";
import { contextUsage, createBatcher, estimateTokens, formatCount, parseTags } from "../lib/text";

const LIMIT_REACHED_MESSAGE =
  "コンテキストの上限に達したため、応答が途中で止まりました。要約して新しい会話で続けるか、プリセットの num_ctx を増やしてください。";
const LIMIT_IN_THINKING_MESSAGE = "思考だけでコンテキストの上限に達したため、回答が出ませんでした。プリセットで思考をオフにするか、num_ctx を増やしてください。";

/** コンテキストのこの割合を超えたら、要約して引き継ぐことを勧める */
const HANDOFF_SUGGEST_RATIO = 0.75;

const ATTACH_FILTERS = [
  {
    name: "画像・文字・PDF",
    extensions: [
      "png", "jpg", "jpeg", "gif", "webp", "bmp", "pdf", "txt", "md", "markdown", "csv", "tsv", "json", "log", "xml", "html", "htm",
      "yaml", "yml", "toml", "ini", "py", "js", "ts", "tsx", "jsx", "rs", "go", "java", "c", "cpp", "h", "cs", "sh", "ps1", "sql",
    ],
  },
  { name: "すべてのファイル", extensions: ["*"] },
];

interface PendingUser {
  text: string;
  attachments: AttachmentItem[];
}

interface Stream {
  id: string | null;
  content: string;
  thinking: string;
  /** エージェントモードで使っている道具 */
  steps: AgentStep[];
  /** 送信直後、保存済みの一覧に載るまで見せる発言 */
  pendingUser: PendingUser | null;
}

interface Handoff {
  convId: string;
  step: number;
  total: number;
  text: string;
}

interface Props {
  visible: boolean;
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  /** 別の会話を開く（一時チャットを開いていれば、閉じてよいか確かめてから） */
  onNavigate: (id: string) => void;
  jump: { messageId: string; nonce: number } | null;
  settings: Settings;
  models: ModelInfo[];
  modelsLoaded: boolean;
  /** エンジンを使う直前に呼ぶ（Ollama が止まっていれば、設定に従って起動して待つ） */
  onNeedEngine: () => Promise<void>;
  presets: Preset[];
  onGoModels: () => void;
  onGoMemory: () => void;
  onListChanged: () => void;
  /** 開いている一時チャット（なければ null）を App に伝える */
  onTempChange: (id: string | null) => void;
  newNonce: number;
  /** 会話の一覧から変えた会話。開いている会話なら読み直す */
  touched: { id: string; nonce: number } | null;
}

/** 画面に出ていないと requestAnimationFrame は止まるので、そのときはタイマーで進める */
function nextFrame(cb: () => void) {
  if (document.hidden) setTimeout(cb, 100);
  else requestAnimationFrame(cb);
}

function pendingItems(list: NewAttachment[]): AttachmentItem[] {
  return list.map((a, i) => ({
    key: `p${i}`,
    kind: a.kind,
    name: a.name,
    size: a.size,
    thumb: a.thumb,
    chars: a.kind === "file" ? a.data.length : null,
    data: a.data,
    mime: a.mime,
  }));
}

export function ChatScreen({
  visible,
  selectedId,
  onSelect,
  onNavigate,
  jump,
  settings,
  models,
  modelsLoaded,
  onNeedEngine,
  presets,
  onGoModels,
  onGoMemory,
  onListChanged,
  onTempChange,
  newNonce,
  touched,
}: Props) {
  const { confirm, prompt, toast } = useUi();
  const [detail, setDetail] = useState<ConversationDetail | null>(null);
  const [streams, setStreams] = useState<Record<string, Stream>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [draftModel, setDraftModel] = useState("");
  const [draftPreset, setDraftPreset] = useState<string | null>("default");
  const [draftTemporary, setDraftTemporary] = useState(false);
  const [draftUseMemory, setDraftUseMemory] = useState(true);
  const [draftWorkspace, setDraftWorkspace] = useState<string | null>(null);
  const [draftAgentAuto, setDraftAgentAuto] = useState(false);
  const [input, setInput] = useState("");
  const [attachments, setAttachments] = useState<NewAttachment[]>([]);
  const [attaching, setAttaching] = useState(0);
  const [dragging, setDragging] = useState(false);
  const [viewer, setViewer] = useState<AttachmentItem | null>(null);
  const [handoff, setHandoff] = useState<Handoff | null>(null);
  const [summaryDraft, setSummaryDraft] = useState<string | null>(null);
  const [flashId, setFlashId] = useState<string | null>(null);
  // 会話の星図: 読んでいる発言（本文の送り位置から決める。星を押した発言もここになる）
  const sky = useLook().layout === "sky";
  const [readingId, setReadingId] = useState<string | null>(null);
  /** 星を押した直後は、送り位置から決め直さない（押した発言を読んでいる印のままにする） */
  const pinReading = useRef(0);
  const readingFrame = useRef(0);
  /** ほかの枝の星を押したとき、切り替えて読み直したらその発言へ移る */
  const focusAfterSwitch = useRef<string | null>(null);
  const [loadedCtx, setLoadedCtx] = useState<number | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const stick = useRef(true);
  const selectedRef = useRef(selectedId);
  selectedRef.current = selectedId;
  const attachmentsRef = useRef(attachments);
  attachmentsRef.current = attachments;

  const conv = detail?.conversation ?? null;
  const stream = selectedId ? streams[selectedId] : undefined;
  const busy = !!stream;
  const handingOff = !!handoff && handoff.convId === selectedId;
  const locked = busy || handingOff;
  const model = conv?.model ?? draftModel;
  const presetId = conv ? conv.presetId : draftPreset;
  const preset = presets.find((p) => p.id === presetId) ?? null;
  const modelInfo = models.find((m) => m.name === model);
  const modelMissing = modelsLoaded && !!model && !modelInfo;
  const temporary = conv ? conv.temporary : draftTemporary;
  const useMemory = conv ? conv.useMemory : draftUseMemory;
  const memoryActive = settings.memoryEnabled && useMemory && !temporary;
  // 対応の分からないモデル（llama.cpp など）では止めない
  const noVision = !!modelInfo && modelInfo.capabilities.length > 0 && !modelInfo.capabilities.includes("vision");
  const sendBlocked = noVision && attachments.some((a) => a.kind === "image");
  const workspace = conv ? conv.workspace : draftWorkspace;
  const agentAuto = conv ? conv.agentAuto : draftAgentAuto;
  // 道具の呼び出しに対応しないモデルでは、エージェントモードを始められない（対応の分からないモデルでは止めない）
  const noTools =
    settings.engineKind !== "ollama"
      ? "エージェントモードは Ollama でだけ使えます"
      : !!modelInfo && modelInfo.capabilities.length > 0 && !modelInfo.capabilities.includes("tools")
        ? "「" + model + "」は道具の呼び出し（tools）に対応していません。スペックに「道具」と出るモデルを選んでください"
        : null;

  const reload = useCallback(
    async (id: string) => {
      try {
        const d = await api.convGet(id);
        if (selectedRef.current === id) setDetail(d);
      } catch (e) {
        toast(String(e), "error");
      }
    },
    [toast],
  );

  // 会話を移ったとき、または検索から飛んできたときに読み直す（飛んだ先は分岐が変わっている）
  useEffect(() => {
    setFlashId(null);
    setSummaryDraft(null);
    if (selectedId) {
      stick.current = true;
      reload(selectedId);
    } else {
      setDetail(null);
    }
  }, [selectedId, jump?.nonce, reload]);

  // 開いているのが一時チャットかを App に伝える（離れるときに確かめるため）
  useEffect(() => {
    onTempChange(detail?.conversation.temporary ? detail.conversation.id : null);
    // 会話が変わったときだけ
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detail?.conversation.id, detail?.conversation.temporary]);

  // 会話から自動で覚えたら、その会話の「メモリを更新しました」を出す
  useEffect(
    () =>
      onMemoryUpdated((e) => {
        if (selectedRef.current === e.conversationId) reload(e.conversationId);
      }),
    [reload],
  );

  // 自動で付いたタイトル（応答のあとに届く）や、一覧から変えた名前・ピン留めを見出しに映す
  useEffect(
    () =>
      onConvUpdated((id) => {
        if (selectedRef.current === id) reload(id);
      }),
    [reload],
  );
  useEffect(() => {
    if (touched && selectedRef.current === touched.id) reload(touched.id);
  }, [touched, reload]);

  // 新しい会話の初期モデル: 前回のモデル → 一覧の先頭。
  // エンジンを起動する前（一覧がまだない）は前回のモデルのままにして、送るときに起動する
  const chooseDraftModel = useCallback(() => {
    const names = models.map((m) => m.name);
    const next = names.includes(settings.lastModel) || (!modelsLoaded && names.length === 0) ? settings.lastModel : names[0] ?? "";
    setDraftModel(next);
    return next;
  }, [models, modelsLoaded, settings.lastModel]);

  const applyModelPreset = useCallback(async (name: string) => {
    if (!name) return;
    const p = await api.presetForModel(name).catch(() => null);
    setDraftPreset(p?.id ?? "default");
  }, []);

  useEffect(() => {
    if (!selectedId && (!draftModel || !models.some((m) => m.name === draftModel))) {
      applyModelPreset(chooseDraftModel());
    }
  }, [selectedId, models, draftModel, chooseDraftModel, applyModelPreset]);

  useEffect(() => {
    if (newNonce > 0) {
      setInput("");
      setAttachments([]);
      setDraftTemporary(false);
      setDraftUseMemory(true);
      setDraftWorkspace(null);
      setDraftAgentAuto(false);
      applyModelPreset(chooseDraftModel());
      inputRef.current?.focus();
    }
    // 「新しい会話」を押したときだけ動かす
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [newNonce]);

  // 検索結果へのジャンプ（F-CONV-03）
  // 読み直しが終わるのを待って 1 回だけ動かす（以後の更新でスクロールを引き戻さない）
  const handledJump = useRef<number | null>(null);
  useEffect(() => {
    if (!jump || handledJump.current === jump.nonce || !detail?.messages.some((m) => m.id === jump.messageId)) return;
    handledJump.current = jump.nonce;
    stick.current = false;
    setFlashId(jump.messageId);
    requestAnimationFrame(() => {
      scrollRef.current?.querySelector(`[data-mid="${jump.messageId}"]`)?.scrollIntoView({ block: "center" });
    });
  }, [jump, detail]);

  // コンテキストの上限: プリセットの指定 → ロード中のモデルの値
  const refreshLoaded = useCallback(() => {
    api
      .modelPs()
      .then((ps) => setLoadedCtx(ps.find((p) => p.name === model)?.contextLength ?? null))
      .catch(() => setLoadedCtx(null));
  }, [model]);
  useEffect(refreshLoaded, [refreshLoaded, detail?.messages.length]);

  const maxCtx =
    preset?.params.num_ctx ?? (workspace ? AGENT_NUM_CTX : null) ?? loadedCtx ?? (settings.engineKind === "ollama" ? DEFAULT_NUM_CTX : null);
  const usedCtx = useMemo(() => contextUsage(detail?.messages ?? []), [detail?.messages]);
  const attachTokens = useMemo(() => attachments.reduce((n, a) => n + (a.kind === "file" ? estimateTokens(a.data) : 0), 0), [attachments]);
  const typedTokens = useMemo(() => estimateTokens(input), [input]);
  const inputTokens = typedTokens + attachTokens;
  const projectedCtx = (usedCtx ?? 0) + inputTokens;
  const overCtx = maxCtx != null && projectedCtx > maxCtx;
  // すでに引き継いだ会話では勧めない
  const nearLimit = maxCtx != null && usedCtx != null && usedCtx / maxCtx >= HANDOFF_SUGGEST_RATIO && !detail?.continuedBy;

  const memByMessage = useMemo(() => {
    const map = new Map<string, MemoryNote[]>();
    for (const n of detail?.memories ?? []) {
      const list = map.get(n.messageId);
      if (list) list.push(n);
      else map.set(n.messageId, [n]);
    }
    return map;
  }, [detail?.memories]);

  // 下にいるときだけ、届いた分に合わせて追いかける
  useEffect(() => {
    if (stick.current && scrollRef.current) scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
  }, [stream?.content, stream?.thinking, stream?.steps, detail?.messages.length, handoff?.text]);

  /** 生成を始める共通の流れ。`begin` はコマンドを呼び、応答の ID を返す。始められなければ false */
  const runStream = useCallback(
    async (convId: string, pendingUser: PendingUser | null, begin: (onEvent: (e: ChatEvent) => void) => Promise<string>) => {
      setErrors((e) => ({ ...e, [convId]: "" }));
      setStreams((s) => ({ ...s, [convId]: { id: null, content: "", thinking: "", steps: [], pendingUser } }));
      stick.current = true;
      let finished = false;
      let answered = false;
      const update = (fn: (st: Stream) => Stream) => setStreams((s) => (s[convId] ? { ...s, [convId]: fn(s[convId]) } : s));
      const tokens = createBatcher((t) => update((st) => ({ ...st, content: st.content + t })), nextFrame);
      const thoughts = createBatcher((t) => update((st) => ({ ...st, thinking: st.thinking + t })), nextFrame);
      const finish = async (error: string | null) => {
        finished = true;
        tokens.drain();
        thoughts.drain();
        if (error) setErrors((e) => ({ ...e, [convId]: error }));
        await reload(convId);
        setStreams((s) => {
          const { [convId]: _gone, ...rest } = s;
          return rest;
        });
        onListChanged();
        refreshLoaded();
      };
      try {
        // Ollama を必要なときにだけ起動する（起動の失敗は、続く送信のエラーとして出る）
        await onNeedEngine().catch(() => {});
        const id = await begin((ev) => {
          if (ev.type === "token") {
            answered = true;
            tokens.push(ev.text);
          } else if (ev.type === "thinking") thoughts.push(ev.text);
          else if (ev.type === "step") {
            // 道具を呼ぶ新しい回が始まったら、それまでの文はその回の前置き（step.preface）に移る
            tokens.drain();
            const step = ev.step;
            update((st) => ({ ...st, content: startsNewRound(st.steps, step) ? "" : st.content, steps: mergeStep(st.steps, step) }));
            if (step.position === 0) answered = false;
          } else if (ev.type === "done") finish(!ev.stats.limitReached ? null : answered ? LIMIT_REACHED_MESSAGE : LIMIT_IN_THINKING_MESSAGE);
          else finish(ev.message);
        });
        if (!finished) {
          update((st) => ({ ...st, id, pendingUser: null }));
          reload(convId);
          onListChanged();
        }
        return true;
      } catch (e) {
        finish(String(e));
        return false;
      }
    },
    [reload, onListChanged, refreshLoaded, onNeedEngine],
  );

  const send = useCallback(
    async (text: string, parentId: string | null, opts: { attachments?: NewAttachment[]; attachmentsFrom?: string | null } = {}) => {
      const files = opts.attachments ?? [];
      if ((!text.trim() && files.length === 0 && !opts.attachmentsFrom) || !model) return false;
      let convId = selectedId;
      try {
        if (!convId) {
          const c = await api.convCreate(model, draftPreset, {
            temporary: draftTemporary,
            useMemory: draftUseMemory,
            workspace: draftWorkspace,
            agentAuto: draftAgentAuto,
          });
          convId = c.id;
          selectedRef.current = c.id;
          if (c.temporary) onTempChange(c.id);
          onSelect(c.id);
        }
      } catch (e) {
        toast(String(e), "error");
        return false;
      }
      const id = convId;
      return runStream(id, { text, attachments: pendingItems(files) }, async (onEvent) => (await api.chatSend(id, text, parentId, onEvent, opts)).messageId);
    },
    [selectedId, model, draftPreset, draftTemporary, draftUseMemory, draftWorkspace, draftAgentAuto, onSelect, onTempChange, runStream, toast],
  );

  async function submit() {
    // モデルが決まっていない（エンジンをまだ起動していない）ときは、起動して一覧を取るところまで進める
    if (!model && !modelsLoaded) {
      onNeedEngine().catch(() => {});
      return;
    }
    if (locked || attaching > 0 || sendBlocked || (!input.trim() && attachments.length === 0) || !model) return;
    const last = detail?.messages[detail.messages.length - 1];
    const text = input;
    const files = attachments;
    setInput("");
    setAttachments([]);
    const ok = await send(text, last?.id ?? null, { attachments: files });
    // 送れなかったら、書きかけと添付を戻す（その間に書き足していれば、そちらを残す）
    if (!ok) {
      setInput((cur) => cur || text);
      setAttachments((cur) => (cur.length > 0 ? cur : files));
    }
  }

  // ---- 添付 ----

  const addPrepared = useCallback(
    async (jobs: { name: string; mime?: string; load: () => Promise<Uint8Array> }[]) => {
      const room = MAX_ATTACHMENTS - attachmentsRef.current.length;
      if (jobs.length > room) toast(`添付は 1 回に ${MAX_ATTACHMENTS} 個までです`, "error");
      for (const job of jobs.slice(0, Math.max(0, room))) {
        setAttaching((n) => n + 1);
        try {
          const a = await prepareAttachment(await job.load(), job.name, job.mime);
          setAttachments((list) => (list.length >= MAX_ATTACHMENTS ? list : [...list, a]));
        } catch (e) {
          toast(e instanceof Error ? e.message : String(e), "error");
        } finally {
          setAttaching((n) => n - 1);
        }
      }
    },
    [toast],
  );

  const addPaths = useCallback(
    (paths: string[]) => addPrepared(paths.map((p) => ({ name: baseName(p), load: async () => new Uint8Array(await api.fileRead(p)) }))),
    [addPrepared],
  );

  const addFiles = useCallback(
    (files: File[]) =>
      addPrepared(
        files.map((f, i) => ({
          name: f.name || `貼り付けた画像${files.length > 1 ? i + 1 : ""}.png`,
          mime: f.type,
          load: async () => new Uint8Array(await f.arrayBuffer()),
        })),
      ),
    [addPrepared],
  );

  async function pickFiles() {
    const picked = await open({ multiple: true, filters: ATTACH_FILTERS });
    if (!picked) return;
    addPaths(Array.isArray(picked) ? picked : [picked]);
  }

  // ファイルのドラッグ＆ドロップ（WebView にはパスで届く）
  useEffect(() => {
    if (!visible || !inTauri()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    getCurrentWebview()
      .onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "enter" || p.type === "over") setDragging(true);
        else if (p.type === "leave") setDragging(false);
        else if (p.type === "drop") {
          setDragging(false);
          if (p.paths.length > 0) addPaths(p.paths);
        }
      })
      .then((u) => {
        if (cancelled) u();
        else unlisten = u;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
      setDragging(false);
    };
  }, [visible, addPaths]);

  const regenerate = useCallback(
    (messageId: string) => {
      if (!selectedId) return;
      const id = selectedId;
      runStream(id, null, (onEvent) => api.chatRegenerate(messageId, onEvent));
    },
    [selectedId, runStream],
  );

  const stop = useCallback(() => {
    if (stream?.id) api.chatStop(stream.id);
  }, [stream?.id]);

  // 応答のないまま終わった発言には「やり直す」を出す
  const lastMessage = detail?.messages[detail.messages.length - 1];

  // Ctrl+R と Esc（SPEC §5.3）
  useEffect(() => {
    if (!visible) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && busy) {
        e.preventDefault();
        stop();
      } else if (e.ctrlKey && e.key.toLowerCase() === "r" && !locked && lastMessage) {
        e.preventDefault();
        regenerate(lastMessage.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [visible, busy, locked, stop, regenerate, lastMessage]);

  const patch = useCallback(
    async (p: ConvPatch) => {
      if (!conv) return;
      try {
        await api.convUpdate(conv.id, p);
        await reload(conv.id);
        onListChanged();
      } catch (e) {
        toast(String(e), "error");
      }
    },
    [conv, reload, onListChanged, toast],
  );

  async function changeModel(name: string) {
    const p = await api.presetForModel(name).catch(() => null);
    if (conv) patch(p ? { model: name, presetId: p.id } : { model: name });
    else {
      setDraftModel(name);
      setDraftPreset(p?.id ?? draftPreset);
    }
  }

  async function toggleAgent() {
    if (draftWorkspace) {
      setDraftWorkspace(null);
      return;
    }
    const picked = await open({ directory: true, title: "エージェントの作業フォルダを選ぶ" });
    if (typeof picked === "string") setDraftWorkspace(picked);
  }

  function setAgentAuto(auto: boolean) {
    if (conv) patch({ agentAuto: auto });
    else setDraftAgentAuto(auto);
  }

  const approve = useCallback(
    (stepId: string, allow: boolean) => {
      api.agentApprove(stepId, allow).catch((e) => toast(String(e), "error"));
    },
    [toast],
  );

  function toggleMemory() {
    if (conv) patch({ useMemory: !conv.useMemory });
    else setDraftUseMemory((v) => !v);
  }

  async function exportConv(format: "markdown" | "json") {
    if (!conv) return;
    const ext = format === "json" ? "json" : "md";
    const path = await save({
      defaultPath: `${conv.title.replace(/[\\/:*?"<>|]/g, "_")}.${ext}`,
      filters: [{ name: format === "json" ? "JSON" : "Markdown", extensions: [ext] }],
    });
    if (!path) return;
    try {
      await api.convExport(conv.id, format, path);
      toast("書き出しました");
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function remove() {
    if (!conv) return;
    if (conv.temporary) {
      const ok = await confirm({ title: "一時チャットを閉じますか？", body: "内容は消え、元に戻せません。", confirmLabel: "閉じる", danger: true });
      if (!ok) return;
      await api.convDelete(conv.id).catch((e) => toast(String(e), "error"));
      onTempChange(null);
      onSelect(null);
      return;
    }
    const ok = await confirm({
      title: "会話を削除しますか？",
      body: `「${conv.title}」をゴミ箱へ移します。30 日間は元に戻せます。`,
      confirmLabel: "削除",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.convDelete(conv.id);
      onSelect(null);
      onListChanged();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  // ---- 長い会話の引き継ぎ ----

  const startHandoff = useCallback(async () => {
    if (!conv || handoff) return;
    const ok = await confirm({
      title: "要約して新しい会話で続けますか？",
      body: `これまでの会話を「${conv.model}」で要約し、その要約を引き継いだ新しい会話を作ります。会話の長さによって、数十秒から数分かかります。\n元の会話はそのまま残ります。`,
      confirmLabel: "要約して引き継ぐ",
    });
    if (!ok) return;
    const from = conv;
    setHandoff({ convId: from.id, step: 0, total: 0, text: "" });
    stick.current = true;
    try {
      const next = await api.chatHandoff(from.id, (ev) => {
        if (ev.type === "progress") setHandoff((h) => h && { ...h, step: ev.step, total: ev.total, text: "" });
        else setHandoff((h) => h && { ...h, text: h.text + ev.text });
      });
      if (next) {
        // 一時チャットは続きも一時チャット。元は離れたら消える決まりなので、ここで消す
        if (from.temporary) {
          await api.convDelete(from.id).catch(() => {});
          onTempChange(next.id);
        }
        selectedRef.current = next.id;
        onSelect(next.id);
        onListChanged();
        toast("要約を引き継いだ新しい会話を作りました");
        inputRef.current?.focus();
      }
    } catch (e) {
      toast(String(e), "error");
    } finally {
      setHandoff(null);
    }
  }, [conv, handoff, confirm, onTempChange, onSelect, onListChanged, toast]);

  async function saveSummary() {
    if (summaryDraft === null) return;
    await patch({ handoffSummary: summaryDraft });
    setSummaryDraft(null);
  }

  const sendToKiln = useCallback(
    async (text: string, m: PathMessage) => {
      try {
        const path = await api.kilnSend(text, m.model, m.conversationId);
        toast(`Kiln へ送りました\n${path}`);
      } catch (e) {
        toast(String(e), "error");
      }
    },
    [toast],
  );

  const editMessage = useCallback(
    (m: PathMessage, text: string) => send(text, m.parentId, { attachmentsFrom: m.attachments.length > 0 ? m.id : null }),
    [send],
  );
  const switchBranch = useCallback(
    async (id: string) => {
      await api.convSwitchBranch(id).catch((e) => toast(String(e), "error"));
      if (selectedId) reload(selectedId);
    },
    [selectedId, reload, toast],
  );

  // ---- 会話の星図 ----
  const updateReading = useCallback(() => {
    readingFrame.current = 0;
    const box = scrollRef.current;
    if (!box || Date.now() < pinReading.current) return;
    const els = Array.from(box.querySelectorAll<HTMLElement>("[data-mid]"));
    const top = box.getBoundingClientRect().top;
    const atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 8;
    const i = readingIndex(
      els.map((el) => el.getBoundingClientRect().top - top),
      box.clientHeight,
      atBottom,
    );
    const id = i >= 0 ? (els[i].dataset.mid ?? null) : null;
    setReadingId((prev) => (prev === id ? prev : id));
  }, []);
  const scheduleReading = useCallback(() => {
    if (!readingFrame.current) readingFrame.current = requestAnimationFrame(updateReading);
  }, [updateReading]);
  useEffect(() => {
    if (sky) scheduleReading();
  }, [sky, detail, scheduleReading]);
  useEffect(() => () => cancelAnimationFrame(readingFrame.current), []);

  /** 発言のまわりに差し色の輪を出す（1.6 秒で消える）。同じ発言でも出し直す */
  const flash = useCallback((id: string) => {
    setFlashId(null);
    requestAnimationFrame(() => setFlashId(id));
  }, []);

  /** 星図の星を押した: その発言を本文の真ん中へ（送りは動かさず一度に） */
  const pickStar = useCallback(
    (id: string) => {
      pinReading.current = Date.now() + 500;
      setReadingId(id);
      stick.current = false;
      scrollRef.current?.querySelector(`[data-mid="${id}"]`)?.scrollIntoView({ block: "center" });
      flash(id);
    },
    [flash],
  );

  /** ほかの枝の星を押した: その枝に切り替え、読み直したらその発言へ移る */
  const switchStar = useCallback(
    (id: string) => {
      focusAfterSwitch.current = id;
      switchBranch(id);
    },
    [switchBranch],
  );
  useEffect(() => {
    const id = focusAfterSwitch.current;
    if (!id || !detail?.messages.some((m) => m.id === id)) return;
    focusAfterSwitch.current = null;
    requestAnimationFrame(() => pickStar(id));
  }, [detail, pickStar]);

  const error = selectedId ? errors[selectedId] : "";
  const messages = detail?.messages ?? [];
  const canRetry = !locked && lastMessage?.role === "user";
  const canHandoff = !!conv && !locked && messages.some((m) => m.role === "assistant" && m.content.trim() !== "");
  const composerItems = useMemo(() => pendingItems(attachments), [attachments]);

  const memoryTitle = temporary
    ? "一時チャットではメモリを使いません"
    : !settings.memoryEnabled
      ? "メモリは全体でオフになっています（メモリ画面で切り替えられます）"
      : useMemory
        ? "この会話でメモリを使っています。オフにすると、覚えたことを使わず、新しく覚えもしません"
        : "この会話ではメモリを使いません（押すとオン）";

  const handoffButton = (
    <button type="button" className="btn small" disabled={!canHandoff} onClick={startHandoff}>
      <Icon name="handoff" />
      要約して新しい会話で続ける
    </button>
  );

  async function renameConv() {
    if (!conv) return;
    const title = await prompt({ title: "会話の名前を変更", label: "名前", initial: conv.title, confirmLabel: "変更", required: true, maxLength: 120 });
    if (title !== null && title.trim() !== conv.title) patch({ title: title.trim() });
  }

  async function editTags() {
    if (!conv) return;
    const text = await prompt({
      title: "タグを編集",
      label: "タグ（読点で区切る）",
      initial: conv.tags.join("、"),
      placeholder: "例：仕事、調べもの",
      confirmLabel: "保存",
    });
    if (text === null) return;
    const next = parseTags(text);
    if (next.join("、") !== conv.tags.join("、")) patch({ tags: next });
  }

  const convMenu = (): MenuEntry[] => {
    if (!conv) return [];
    const list: MenuEntry[] = [];
    if (!conv.temporary) {
      list.push(
        { key: "rename", label: "名前を変更", icon: "rename", onSelect: renameConv },
        { key: "tags", label: "タグを編集", icon: "tag", onSelect: editTags },
        {
          key: "archive",
          label: conv.archived ? "アーカイブから戻す" : "アーカイブ",
          icon: conv.archived ? "restore" : "archive",
          onSelect: () => patch({ archived: !conv.archived }),
        },
        "separator",
      );
    }
    list.push(
      { key: "md", label: "Markdown で書き出す", icon: "export", onSelect: () => exportConv("markdown") },
      { key: "json", label: "JSON で書き出す", icon: "export", onSelect: () => exportConv("json") },
      "separator",
      conv.temporary
        ? { key: "close", label: "一時チャットを閉じる", icon: "close", danger: true, onSelect: remove }
        : { key: "delete", label: "削除", icon: "trash", danger: true, onSelect: remove },
    );
    return list;
  };

  const modelMenu = (): MenuEntry[] => {
    const list: MenuEntry[] = models.map((m) => ({
      key: m.name,
      label: shortModelName(m.name),
      detail: specSummary(m) || undefined,
      checked: m.name === model,
      onSelect: () => changeModel(m.name),
    }));
    if (!modelsLoaded) {
      // 一覧はエンジンを起動してから取る（開いたときに onNeedEngine で始める）
      if (model) list.push({ key: model, label: shortModelName(model), checked: true, onSelect: () => {} });
      list.push({ key: "__loading", label: "推論エンジンに繋がるとモデルの一覧が出ます", disabled: true, onSelect: () => {} });
      return list;
    }
    if (model && !modelInfo) list.unshift({ key: model, label: `${model}（未導入）`, checked: true, disabled: true, onSelect: () => {} });
    return list;
  };

  const choosePreset = (v: string | null) => {
    if (conv) patch({ presetId: v });
    else setDraftPreset(v);
  };
  const presetMenu = (): MenuEntry[] => [
    { key: "", label: "プリセットなし", checked: !preset, onSelect: () => choosePreset(null) },
    ...presets.map((p) => ({ key: p.id, label: p.name, checked: p.id === presetId, onSelect: () => choosePreset(p.id) })),
  ];

  const title = conv ? conv.title : draftTemporary ? "一時チャット" : "新しい会話";

  const body = (
    <>
      <header className="chat-head">
        <div className="chat-title-wrap">
          <h1 className={conv ? "chat-title" : "chat-title draft"} title={conv?.title}>
            {title}
          </h1>
          {conv?.workspace && (
            <span className="chip accent" title={"エージェントモード：" + conv.workspace + " の中で、ファイルを読み書きし、コマンドを動かします"}>
              <Icon name="code" />
              エージェント
            </span>
          )}
          {conv?.temporary && (
            <span className="chip accent" title="履歴に残らず、メモリも使いません。この会話を離れるか、アプリを閉じると消えます">
              <Icon name="temporary" />
              一時チャット
            </span>
          )}
          {conv &&
            !conv.temporary &&
            conv.tags.map((t) => (
              <span key={t} className="chip">
                #{t}
              </span>
            ))}
        </div>
        <div className="chat-actions">
          {!conv && (
            <button
              type="button"
              className="tool-btn"
              aria-pressed={!!draftWorkspace}
              disabled={locked || (!!noTools && !draftWorkspace)}
              title={
                noTools ??
                (draftWorkspace
                  ? "エージェントモードをやめます"
                  : "エージェントモード：フォルダを選び、その中で AI がファイルを読み書きし、コマンドを動かします")
              }
              onClick={toggleAgent}
            >
              <Icon name="code" />
              エージェント
            </button>
          )}
          {!conv && (
            <button
              type="button"
              className="tool-btn"
              aria-pressed={draftTemporary}
              disabled={locked}
              title="履歴に残さず、メモリも使わない会話にします。この会話を離れるか、アプリを閉じると消えます"
              onClick={() => setDraftTemporary((v) => !v)}
            >
              <Icon name="temporary" />
              一時チャット
            </button>
          )}
          {conv && (
            <>
              <button
                type="button"
                className="icon-btn"
                disabled={!canHandoff}
                aria-label="要約して新しい会話で続ける"
                title="引き継ぐ：会話を要約して、その要約を引き継いだ新しい会話で続けます"
                onClick={startHandoff}
              >
                <Icon name="handoff" />
              </button>
              {!conv.temporary && (
                <button
                  type="button"
                  className="icon-btn"
                  aria-pressed={conv.pinned}
                  aria-label="ピン留め"
                  title={conv.pinned ? "ピン留めを外す" : "ピン留め（一覧の先頭に出す）"}
                  onClick={() => patch({ pinned: !conv.pinned })}
                >
                  <Icon name={conv.pinned ? "pinned" : "pin"} />
                </button>
              )}
              <MenuButton label="会話の操作" title="その他の操作" entries={convMenu} />
            </>
          )}
        </div>
      </header>

      {workspace && (
        <div className="agent-bar">
          <Icon name="folder" />
          <span className="agent-path" title={workspace}>
            {workspace}
          </span>
          <span className="agent-mode">
            {agentAuto ? "書き換えとコマンドを、許可を求めずに行います" : "書き換えとコマンドの前に、許可を求めます"}
          </span>
          <Segmented
            label="書き換えとコマンドの許可"
            value={agentAuto ? "auto" : "ask"}
            options={[
              { value: "ask", label: "毎回聞く" },
              { value: "auto", label: "すべて自動" },
            ]}
            onChange={(v) => setAgentAuto(v === "auto")}
          />
        </div>
      )}
      {!conv && noTools && draftWorkspace && (
        <div className="banner" role="alert">
          <Icon name="warning" />
          <span className="grow">{noTools}</span>
        </div>
      )}

      {modelMissing && (
        <div className="banner" role="alert">
          <Icon name="warning" />
          <span className="grow">「{model}」は導入されていません。</span>
          <button className="btn small" onClick={onGoModels}>
            モデル画面へ
          </button>
        </div>
      )}

      <div
        ref={scrollRef}
        className="chat-scroll"
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
          if (sky) scheduleReading();
        }}
      >
        {messages.length === 0 && !stream && !conv?.handoffSummary ? (
          <div className="empty">
            <AppLogo className="empty-logo" />
            {models.length === 0 && modelsLoaded ? (
              <>
                <h2 className="empty-title">モデルがありません</h2>
                <p>モデルが導入されていません。モデル画面から取得してください。</p>
                <button type="button" className="btn primary" onClick={onGoModels}>
                  <Icon name="models" />
                  モデル画面へ
                </button>
              </>
            ) : (
              <>
                <h2 className="empty-title">{workspace ? "何をしましょう？" : temporary ? "一時チャット" : "何について話しましょう？"}</h2>
                <p>
                  {workspace
                    ? "選んだフォルダの中で、AI がファイルを読み、探し、書き換え、コマンドを動かします。フォルダの外には触れません。"
                    : temporary
                      ? "履歴に残らず、メモリも使いません。この会話を離れるか、アプリを閉じると消えます。"
                      : "会話は手元にだけ保存され、外部へは送信されません。"}
                </p>
                {workspace ? (
                  <p className="empty-hint">
                    <Icon name="info" />
                    「毎回聞く」なら、書き換えとコマンドの前に差分やコマンドを見せて許可を求めます。小さなモデルは間違えることがあるので、内容を確かめてから許可してください。
                  </p>
                ) : (
                  <p className="empty-hint">
                    <Icon name="attach" />
                    画像・文字・PDF のファイルは、クリップのボタン・貼り付け・ドラッグ＆ドロップで添えられます。
                  </p>
                )}
              </>
            )}
          </div>
        ) : (
          <div className="chat-column">
            {conv?.handoffSummary && (
              <div className="card continued">
                <div className="continued-head">
                  <Icon name="handoff" />
                  <div>
                    {detail?.continuedFrom ? (
                      <>
                        「
                        <button className="link" onClick={() => onNavigate(detail.continuedFrom!.id)}>
                          {detail.continuedFrom.title}
                        </button>
                        」の続きです。前の会話の要約を引き継いでいます。
                      </>
                    ) : (
                      "前の会話の要約を引き継いだ会話です。"
                    )}
                  </div>
                </div>
                <details open={summaryDraft !== null || undefined}>
                  <summary>
                    <Icon name="chevronRight" className="disclosure" />
                    引き継いだ要約
                  </summary>
                  {summaryDraft === null ? (
                    <>
                      <div className="continued-summary">
                        <Markdown text={conv.handoffSummary} streaming={false} />
                      </div>
                      <button className="btn ghost small" disabled={locked} onClick={() => setSummaryDraft(conv.handoffSummary ?? "")}>
                        <Icon name="edit" />
                        要約を直す
                      </button>
                    </>
                  ) : (
                    <>
                      <textarea
                        className="input"
                        rows={Math.min(14, summaryDraft.split("\n").length + 1)}
                        value={summaryDraft}
                        aria-label="引き継いだ要約"
                        onChange={(e) => setSummaryDraft(e.target.value)}
                      />
                      <div className="row">
                        <span className="sub grow">次の応答から、直した要約を使います。空にすると要約を使いません。</span>
                        <button className="btn small" onClick={() => setSummaryDraft(null)}>
                          キャンセル
                        </button>
                        <button className="btn small primary" onClick={saveSummary}>
                          保存
                        </button>
                      </div>
                    </>
                  )}
                </details>
              </div>
            )}
            {messages.map((m) => (
              <MessageView
                key={m.id}
                message={m}
                live={stream?.id === m.id ? stream : null}
                isLast={m === lastMessage}
                busy={locked}
                flash={flashId === m.id}
                memories={m.role === "assistant" && m.parentId ? memByMessage.get(m.parentId) : undefined}
                onRegenerate={regenerate}
                onSwitch={switchBranch}
                onEdit={editMessage}
                onSendToKiln={sendToKiln}
                onOpenAttachment={setViewer}
                onGoMemory={onGoMemory}
                onApprove={approve}
              />
            ))}
            {stream?.pendingUser && (
              <div className="msg user">
                <AttachmentList items={stream.pendingUser.attachments} onOpen={setViewer} align="end" />
                {stream.pendingUser.text && <div className="bubble">{stream.pendingUser.text}</div>}
              </div>
            )}
            {error && (
              <div className="card error" role="alert">
                <Icon name="error" />
                <div className="grow">
                  <div className="pre-wrap">{error}</div>
                  {error === LIMIT_REACHED_MESSAGE && conv && <div className="card-actions">{handoffButton}</div>}
                </div>
              </div>
            )}
            {canRetry && (
              <div>
                <button className="btn small" onClick={() => regenerate(lastMessage!.id)}>
                  <Icon name="regenerate" />
                  応答を生成し直す
                </button>
              </div>
            )}
            {handingOff && handoff && (
              <div className="card handoff-card" role="status">
                <div className="row nowrap">
                  <Icon name="handoff" />
                  <strong className="grow cursor">
                    会話を要約しています{handoff.total > 1 ? `（${handoff.step}/${handoff.total}）` : ""}
                  </strong>
                  <button className="btn small" onClick={() => api.chatHandoffCancel(handoff.convId)}>
                    中止
                  </button>
                </div>
                {handoff.total > 1 && handoff.step < handoff.total && (
                  <div className="sub">長い会話なので、{handoff.total} 回に分けて要約しています。</div>
                )}
                {handoff.text && <div className="handoff-preview">{handoff.text}</div>}
              </div>
            )}
            {detail?.continuedBy && (
              <div className="card continued">
                <div className="continued-head">
                  <Icon name="handoff" />
                  <div>
                    この会話は「
                    <button className="link" onClick={() => onNavigate(detail.continuedBy!.id)}>
                      {detail.continuedBy.title}
                    </button>
                    」に引き継ぎました。
                  </div>
                </div>
              </div>
            )}
          </div>
        )}
      </div>

      <div className="composer">
        <div className="chat-column">
          {sendBlocked && (
            <div className="notice warn" role="alert">
              <Icon name="warning" />
              <span className="grow">
                「{model}」は画像に対応していません。画像を外すか、画像に対応したモデル（スペックに「画像」と出るもの）を選んでください。
              </span>
            </div>
          )}
          {overCtx ? (
            <div className="notice warn" role="status">
              <Icon name="warning" />
              <span className="grow">
                上限を超えそうです。超えた分は先頭から読まれません。文章を分けるか、要約して新しい会話で続けるか、プリセットの num_ctx を増やしてください。
              </span>
              {canHandoff && handoffButton}
            </div>
          ) : (
            nearLimit &&
            canHandoff && (
              <div className="notice" role="status">
                <Icon name="info" />
                <span className="grow">会話が長くなってきました。古い部分が読まれなくなる前に、要約して新しい会話で続けられます。</span>
                {handoffButton}
              </div>
            )
          )}
          <div className="composer-box">
            {(attachments.length > 0 || attaching > 0) && (
              <div className="composer-attach">
                <AttachmentList
                  items={composerItems}
                  onOpen={setViewer}
                  onRemove={(it) => setAttachments((list) => list.filter((_, i) => `p${i}` !== it.key))}
                />
                {attaching > 0 && <span className="sub cursor">読み込んでいます</span>}
              </div>
            )}
            <textarea
              ref={inputRef}
              className="composer-input"
              rows={Math.min(8, Math.max(2, input.split("\n").length))}
              placeholder={
                workspace
                  ? "してほしいことを入力（例：テストを動かして、失敗したら直して）。Enterで送信、Shift+Enterで改行"
                  : temporary
                    ? "一時チャット（履歴に残りません）。Enterで送信、Shift+Enterで改行"
                    : "メッセージを入力（Enterで送信、Shift+Enterで改行）"
              }
              aria-label="メッセージ"
              value={input}
              onChange={(e) => setInput(e.target.value)}
              onPaste={(e) => {
                // 文字も一緒に入っているとき（表計算ソフトのセルなど）は、文字として貼る
                const files = Array.from(e.clipboardData.files);
                if (files.length === 0 || e.clipboardData.getData("text/plain")) return;
                e.preventDefault();
                addFiles(files);
              }}
              onKeyDown={(e) => {
                // 日本語入力の確定の Enter では送らない
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  submit();
                }
              }}
            />
            <div className="composer-tools">
              <button
                type="button"
                className="icon-btn"
                disabled={attachments.length >= MAX_ATTACHMENTS}
                aria-label="ファイルを添付"
                title="添付：画像・文字・PDF のファイルを添えます（貼り付け・ドラッグ＆ドロップでも添えられます）"
                onClick={pickFiles}
              >
                <Icon name="attach" />
              </button>
              <MenuButton
                label={`モデル：${model || "未選択"}`}
                title={modelInfo ? `モデル：${model}（${specSummary(modelInfo)}）` : "モデルを選ぶ"}
                entries={modelMenu}
                className="tool-btn"
                align="start"
                minWidth={280}
                disabled={locked || (modelsLoaded && models.length === 0 && !model)}
                onOpen={() => {
                  onNeedEngine().catch(() => {});
                }}
              >
                <Icon name="models" />
                <span className="tool-text">{model ? shortModelName(model) : modelsLoaded ? "モデルがありません" : "モデルを選ぶ"}</span>
                <Icon name="chevronDown" className="chev" />
              </MenuButton>
              <MenuButton
                label={`プリセット：${preset?.name ?? "なし"}`}
                title="プリセット（システムプロンプトと生成の設定）"
                entries={presetMenu}
                className="tool-btn"
                align="start"
                minWidth={200}
                disabled={locked}
              >
                <Icon name="presets" />
                <span className="tool-text">{preset?.name ?? "プリセットなし"}</span>
                <Icon name="chevronDown" className="chev" />
              </MenuButton>
              <button
                type="button"
                className="tool-btn"
                aria-pressed={memoryActive}
                disabled={locked || temporary || !settings.memoryEnabled}
                title={memoryTitle}
                onClick={toggleMemory}
              >
                <Icon name="memory" />
                <span className="tool-text">メモリ</span>
              </button>
              <span className="grow" />
              {busy ? (
                <button type="button" className="send-btn stop" onClick={stop} aria-label="停止" title="停止（Esc）">
                  <Icon name="stop" />
                </button>
              ) : (
                <button
                  type="button"
                  className="send-btn"
                  disabled={handingOff || attaching > 0 || sendBlocked || (!input.trim() && attachments.length === 0) || !model}
                  onClick={submit}
                  aria-label="送信"
                  title="送信（Enter）"
                >
                  <Icon name="send" />
                </button>
              )}
            </div>
          </div>
          <div className="composer-status">
            <ModelSpecLine model={modelInfo} compact />
            {(usedCtx != null || maxCtx != null) && (
              <div
                className="ctx"
                title="モデルが一度に扱える文章の量（トークン）です。左が今の会話で使っている量、右が上限です。日本語は 1 文字およそ 0.5 トークンで、上限を超えると古い部分から読まれなくなります。"
              >
                <span>コンテキスト</span>
                {maxCtx != null && (
                  <div className={overCtx ? "bar over" : "bar"}>
                    <span style={{ width: `${Math.min(100, (projectedCtx / maxCtx) * 100)}%` }} />
                  </div>
                )}
                <span className="ctx-num">
                  {usedCtx != null ? formatCount(usedCtx) : "0"}
                  {inputTokens > 0 && ` + 入力 約${formatCount(inputTokens)}`} / {maxCtx != null ? formatCount(maxCtx) : "不明"}
                </span>
              </div>
            )}
          </div>
        </div>
      </div>

      {dragging && (
        <div className="drop-overlay" aria-hidden="true">
          <Icon name="upload" />
          <div>ここにドロップして添付（画像・文字・PDF）</div>
        </div>
      )}
      {viewer && <AttachmentViewer item={viewer} onClose={() => setViewer(null)} />}
    </>
  );

  // 会話の見た目が星図のときは、会話の星図を本文の左に置く
  return (
    <div className="chat-layout">
      {sky && (
        <StarMap
          messages={messages}
          readingId={readingId ?? messages[messages.length - 1]?.id ?? null}
          busy={locked}
          onPick={pickStar}
          onSwitch={switchStar}
        />
      )}
      <div className="chat-main">{body}</div>
    </div>
  );
}
