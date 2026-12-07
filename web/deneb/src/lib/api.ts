// Rust 側（src-tauri/src/lib.rs）のコマンドとイベントを呼ぶための薄い層。
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type EngineKind = "ollama" | "llamacpp";
/** 明るさ。system は Windows の設定に合わせる */
/** 明るさと色の組。chart（昼の星図）と blueprint（青焼きの星図）は 2026-12-07 に足した */
export type Theme = "light" | "dark" | "system" | "chart" | "blueprint";
/** 会話の見た目。sky は会話の星図（既定）、simple は会話の一覧と本文だけ */
export type Layout = "sky" | "simple";
/** アプリのアイコン。差し色もアイコンの星の色になる */
export type AppIcon = "b" | "a" | "c";

export interface Settings {
  engineKind: EngineKind;
  engineUrl: string;
  engineAutostart: boolean;
  theme: Theme;
  layout: Layout;
  icon: AppIcon;
  vramGbManual: number;
  keepAlive: string;
  kilnOutbox: string;
  lastModel: string;
  /** メモリを使う（全体の切り替え） */
  memoryEnabled: boolean;
  /** 会話から自動で覚える */
  memoryAuto: boolean;
}

export const DEFAULT_SETTINGS: Settings = {
  engineKind: "ollama",
  engineUrl: "http://127.0.0.1:11434",
  engineAutostart: true,
  theme: "system",
  layout: "sky",
  icon: "b",
  vramGbManual: 0,
  keepAlive: "5m",
  kilnOutbox: "",
  lastModel: "",
  memoryEnabled: true,
  memoryAuto: true,
};

export interface AppStatus {
  startupError: string | null;
  locked: boolean;
  dbPath: string | null;
  version: string;
}

export interface EngineInfo {
  kind: EngineKind;
  version: string | null;
}

export type EngineStartResult =
  | { status: "running" | "started" | "disabled" | "notFound" }
  | { status: "modelsDirMissing"; path: string }
  | { status: "failed"; message: string };

export interface ModelsDirInfo {
  path: string;
  isDefault: boolean;
  exists: boolean;
  usedBytes: number;
  freeBytes: number | null;
}

export type MoveProgress =
  | { phase: "stopping" | "starting" | "cleaning" }
  | { phase: "copying"; done: number; total: number };

/** done: 移動完了。needsAppSetting: Ollama アプリが自分の設定で別の場所を読んでいる（kept は元のモデルを残した場所） */
export type MoveOutcome = { kind: "done" } | { kind: "needsAppSetting"; path: string; kept: string | null };

export interface Conversation {
  id: string;
  title: string;
  model: string;
  presetId: string | null;
  activeLeafId: string | null;
  pinned: boolean;
  archived: boolean;
  deletedAt: number | null;
  createdAt: number;
  updatedAt: number;
  tags: string[];
  kind: "chat" | "compare";
  /** この会話でメモリを使うか */
  useMemory: boolean;
  /** 一時チャット（履歴に残さず、アプリを閉じると消える） */
  temporary: boolean;
  /** 引き継ぎ元の会話 */
  continuedFrom: string | null;
  /** 引き継いだときの要約 */
  handoffSummary: string | null;
  /** エージェントモードの作業フォルダ。null は普通のチャット */
  workspace: string | null;
  /** 書き換えとコマンドを許可を求めずに行う */
  agentAuto: boolean;
}

/** 添付（表示用。中身は持たない） */
export interface Attachment {
  id: string;
  messageId: string;
  kind: "image" | "file";
  name: string;
  mime: string;
  size: number;
  /** 縮小画像（data URL） */
  thumb: string | null;
  /** ファイルから取り出した文字の数 */
  chars: number | null;
}

/** 送るときの添付。画像は base64（前置きなし）、ファイルは取り出した文字 */
export interface NewAttachment {
  kind: "image" | "file";
  name: string;
  mime: string;
  data: string;
  thumb: string | null;
  size: number;
}

export interface AttachmentData {
  id: string;
  kind: "image" | "file";
  name: string;
  mime: string;
  data: string;
}

export interface Memory {
  id: string;
  content: string;
  source: "auto" | "manual";
  conversationId: string | null;
  conversationTitle: string | null;
  messageId: string | null;
  createdAt: number;
  updatedAt: number;
}

/** この会話の発言から覚えたこと */
export interface MemoryNote {
  id: string;
  content: string;
  messageId: string;
}

export interface ConvLink {
  id: string;
  title: string;
}

export type HandoffEvent = { type: "progress"; step: number; total: number } | { type: "token"; text: string };

export interface MemoryUpdated {
  conversationId: string;
  added: string[];
}

export interface Message {
  id: string;
  conversationId: string;
  parentId: string | null;
  role: "system" | "user" | "assistant";
  content: string;
  thinking: string | null;
  model: string | null;
  paramsJson: string | null;
  promptTokens: number | null;
  completionTokens: number | null;
  tokensPerSec: number | null;
  durationMs: number | null;
  stopped: boolean;
  createdAt: number;
}

/** 分岐の兄弟の 1 件（会話の星図の名前に出す分だけ） */
export interface SiblingInfo {
  id: string;
  model: string | null;
  /** 本文の最初の 1 行（長ければ 40 字で切ってある） */
  preview: string;
}

export interface PathMessage extends Message {
  siblingIndex: number;
  siblingCount: number;
  prevSiblingId: string | null;
  nextSiblingId: string | null;
  /** 兄弟の全員（自分を含む、作った順）。兄弟がいなければ空 */
  siblings: SiblingInfo[];
  attachments: Attachment[];
  /** エージェントモードで使った道具 */
  steps: AgentStep[];
}

/** 道具の状態。running・pending は応答の途中だけ流れてくる */
export type StepStatus = "running" | "pending" | "done" | "denied" | "error" | "cancelled";

/** エージェントモードで道具を 1 回使った記録 */
export interface AgentStep {
  id: string;
  messageId: string;
  round: number;
  position: number;
  /** その回に道具を呼ぶ前に AI が書いた文 */
  preface: string;
  tool: string;
  args: Record<string, unknown>;
  /** 許可を求めるときに見せる差分やコマンド */
  preview: string | null;
  result: string;
  status: StepStatus;
  createdAt: number;
}

export interface ConversationDetail {
  conversation: Conversation;
  messages: PathMessage[];
  memories: MemoryNote[];
  continuedFrom: ConvLink | null;
  continuedBy: ConvLink | null;
}

export interface ConvFilter {
  tag?: string | null;
  archived?: boolean;
  trash?: boolean;
}

export interface ConvPatch {
  title?: string;
  model?: string;
  presetId?: string | null;
  pinned?: boolean;
  archived?: boolean;
  tags?: string[];
  useMemory?: boolean;
  /** 空にすると要約を外す */
  handoffSummary?: string;
  /** エージェントモードの「すべて自動」 */
  agentAuto?: boolean;
}

export interface SearchHit {
  messageId: string;
  conversationId: string;
  title: string;
  role: string;
  snippet: string;
  createdAt: number;
}

export interface ChatStats {
  promptTokens: number;
  completionTokens: number;
  tps: number;
  durationMs: number;
  limitReached?: boolean;
}

/** プリセットで指定がないときのコンテキスト長（engine::DEFAULT_NUM_CTX と揃える） */
export const DEFAULT_NUM_CTX = 16384;

export type ChatEvent =
  | { type: "token"; text: string }
  | { type: "thinking"; text: string }
  | { type: "done"; stats: ChatStats; stopped: boolean }
  | { type: "error"; message: string }
  | { type: "step"; step: AgentStep };

export interface ChatStart {
  userMessageId: string;
  messageId: string;
}

export interface ModelInfo {
  name: string;
  size: number;
  quantization: string | null;
  parameterSize: string | null;
  family: string | null;
  contextLength: number | null;
  capabilities: string[];
  /** MoE のときの専門家の数と、1 文字ごとに使う数 */
  experts?: { count: number; used: number } | null;
  /** 既定のコンテキスト長で GPU に載るかの見積もり */
  fit?: Fit | null;
}

export interface LoadedModel {
  name: string;
  size: number;
  sizeVram: number;
  contextLength: number | null;
  expiresAt: string | null;
}

export interface PullProgress {
  status: string;
  total: number | null;
  completed: number | null;
}

export interface HfModel {
  id: string;
  downloads: number;
  likes: number;
  abliterated: boolean;
}

export interface HfFile {
  label: string;
  quant: string | null;
  sizeBytes: number;
  parts: number;
  pullRef: string;
}

export type Fit = "comfortable" | "tight" | "cpu_mix" | "impossible" | "unknown";

export interface VramEstimate {
  requiredBytes: number;
  fileBytes: number;
  kvBytes: number;
  fromMetadata: boolean;
  nCtx: number;
  vramBytes: number | null;
  ramFreeBytes: number | null;
  fit: Fit;
  message: string;
}

export type ModelRef = { kind: "local"; name: string } | { kind: "file"; sizeBytes: number };

export interface GpuStatus {
  detected: { name: string; vramTotal: number; vramFree: number } | null;
  vramBytes: number | null;
  ramFreeBytes: number;
}

export interface GenParams {
  temperature: number | null;
  top_p: number | null;
  top_k: number | null;
  repeat_penalty: number | null;
  num_ctx: number | null;
  seed: number | null;
  think: boolean | null;
  num_predict: number | null;
}

export interface PresetInput {
  name: string;
  systemPrompt: string;
  params: GenParams;
  defaultForModel: string | null;
}

export interface Preset extends PresetInput {
  id: string;
  createdAt: number;
  updatedAt: number;
}

export interface CompareRun {
  id: string;
  prompt: string;
  left: Message | null;
  right: Message | null;
  verdict: "left" | "right" | "tie" | null;
  note: string | null;
  createdAt: number;
}

export interface CompareStartInfo {
  runId: string;
  leftMessageId: string;
  rightMessageId: string;
  mode: "parallel" | "sequential";
}

export interface Question {
  id: string;
  category: string;
  prompt: string;
  answers: string[];
  rubric: string | null;
}

export interface Suite {
  id: string;
  name: string;
  questions: Question[];
}

export type BenchEvent =
  | { type: "progress"; index: number; total: number; question_id: string }
  | { type: "token"; text: string }
  | { type: "done"; run_id: string; cancelled: boolean }
  | { type: "error"; message: string };

export interface BenchRun {
  id: string;
  model: string;
  suite: string;
  avgTps: number | null;
  score: number | null;
  createdAt: number;
  answered: number;
}

export interface BenchResult {
  id: string;
  runId: string;
  questionId: string;
  answer: string;
  autoScore: number | null;
  manualScore: number | null;
  tokensPerSec: number | null;
}

export interface BenchRunDetail {
  run: BenchRun;
  results: BenchResult[];
}

function channel<T>(onEvent: (e: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = onEvent;
  return ch;
}

/** 外と通信している処理の種類（状態の帯に出す） */
export type NetKind = "huggingface" | "github" | "model-pull";

export const api = {
  appStatus: () => invoke<AppStatus>("app_status"),
  /** 今、外と通信している処理の種類。空なら外部とつながっていない */
  netActivity: () => invoke<NetKind[]>("net_activity"),
  engineHealth: () => invoke<EngineInfo>("engine_health"),
  engineStart: () => invoke<EngineStartResult>("engine_start"),
  modelsDirGet: () => invoke<ModelsDirInfo>("models_dir_get"),
  modelsDirChange: (path: string | null, moveExisting: boolean, onProgress: (p: MoveProgress) => void) =>
    invoke<MoveOutcome>("models_dir_change", { path, moveExisting, channel: channel(onProgress) }),
  appForceQuit: () => invoke<void>("app_force_quit"),

  chatSend: (
    conversationId: string,
    content: string,
    parentId: string | null,
    onEvent: (e: ChatEvent) => void,
    opts: { attachments?: NewAttachment[]; attachmentsFrom?: string | null } = {},
  ) =>
    invoke<ChatStart>("chat_send", {
      conversationId,
      content,
      parentId,
      attachments: opts.attachments ?? [],
      attachmentsFrom: opts.attachmentsFrom ?? null,
      channel: channel(onEvent),
    }),
  chatRegenerate: (messageId: string, onEvent: (e: ChatEvent) => void) =>
    invoke<string>("chat_regenerate", { messageId, channel: channel(onEvent) }),
  chatStop: (messageId: string) => invoke<void>("chat_stop", { messageId }),
  /** エージェントモードの書き換え・コマンドを許可する（false は拒否） */
  agentApprove: (stepId: string, allow: boolean) => invoke<void>("agent_approve", { stepId, allow }),
  /** 長い会話を要約して続きの会話を作る。止めたら null */
  chatHandoff: (conversationId: string, onEvent: (e: HandoffEvent) => void) =>
    invoke<Conversation | null>("chat_handoff", { conversationId, channel: channel(onEvent) }),
  chatHandoffCancel: (conversationId: string) => invoke<void>("chat_handoff_cancel", { conversationId }),

  /** 添付するファイルの中身（バイト列） */
  fileRead: (path: string) => invoke<ArrayBuffer>("file_read", { path }),
  attachmentGet: (id: string) => invoke<AttachmentData>("attachment_get", { id }),

  memoryList: () => invoke<Memory[]>("memory_list"),
  memoryAdd: (content: string) => invoke<Memory>("memory_add", { content }),
  memoryUpdate: (id: string, content: string) => invoke<Memory>("memory_update", { id, content }),
  memoryDelete: (id: string) => invoke<void>("memory_delete", { id }),
  memoryClear: () => invoke<number>("memory_clear"),

  convCreate: (
    model: string,
    presetId: string | null,
    opts: { temporary?: boolean; useMemory?: boolean; workspace?: string | null; agentAuto?: boolean } = {},
  ) =>
    invoke<Conversation>("conv_create", {
      model,
      presetId,
      temporary: opts.temporary ?? false,
      useMemory: opts.useMemory ?? true,
      workspace: opts.workspace ?? null,
      agentAuto: opts.agentAuto ?? false,
    }),
  convList: (filter: ConvFilter) => invoke<Conversation[]>("conv_list", { filter }),
  convGet: (id: string) => invoke<ConversationDetail>("conv_get", { id }),
  convSearch: (query: string) => invoke<SearchHit[]>("conv_search", { query }),
  convUpdate: (id: string, patch: ConvPatch) => invoke<void>("conv_update", { id, patch }),
  convDelete: (id: string) => invoke<void>("conv_delete", { id }),
  convRestore: (id: string) => invoke<void>("conv_restore", { id }),
  convDeleteForever: (id: string) => invoke<void>("conv_delete_forever", { id }),
  convSwitchBranch: (messageId: string) => invoke<void>("conv_switch_branch", { messageId }),
  convTags: () => invoke<string[]>("conv_tags"),
  convExport: (id: string, format: "markdown" | "json", path: string) => invoke<void>("conv_export", { id, format, path }),

  modelList: () => invoke<ModelInfo[]>("model_list"),
  modelPs: () => invoke<LoadedModel[]>("model_ps"),
  modelPull: (name: string, onProgress: (p: PullProgress) => void) =>
    invoke<void>("model_pull", { name, channel: channel(onProgress) }),
  modelPullCancel: (name: string) => invoke<void>("model_pull_cancel", { name }),
  modelDelete: (name: string) => invoke<void>("model_delete", { name }),
  hfSearch: (query: string) => invoke<HfModel[]>("hf_search", { query }),
  hfFiles: (repo: string) => invoke<HfFile[]>("hf_files", { repo }),
  vramEstimate: (modelRef: ModelRef, nCtx: number) => invoke<VramEstimate>("vram_estimate", { modelRef, nCtx }),
  gpuInfo: () => invoke<GpuStatus>("gpu_info"),

  presetList: () => invoke<Preset[]>("preset_list"),
  presetSave: (id: string | null, input: PresetInput) => invoke<Preset>("preset_save", { id, input }),
  presetDelete: (id: string) => invoke<void>("preset_delete", { id }),
  presetForModel: (model: string) => invoke<Preset | null>("preset_for_model", { model }),
  presetExport: (path: string) => invoke<void>("preset_export", { path }),
  presetImport: (path: string) => invoke<number>("preset_import", { path }),

  settingsGet: () => invoke<Settings>("settings_get"),
  settingsSet: (settings: Settings) => invoke<void>("settings_set", { settings }),

  compareStart: (
    prompt: string,
    leftModel: string,
    rightModel: string,
    presetId: string | null,
    onLeft: (e: ChatEvent) => void,
    onRight: (e: ChatEvent) => void,
  ) =>
    invoke<CompareStartInfo>("compare_start", {
      prompt,
      leftModel,
      rightModel,
      presetId,
      left: channel(onLeft),
      right: channel(onRight),
    }),
  compareList: () => invoke<CompareRun[]>("compare_list"),
  compareVerdict: (runId: string, verdict: string | null, note: string | null) =>
    invoke<void>("compare_verdict", { runId, verdict, note }),
  compareDelete: (runId: string) => invoke<void>("compare_delete", { runId }),

  benchSuites: () => invoke<Suite[]>("bench_suites"),
  benchStart: (suiteId: string, model: string, onEvent: (e: BenchEvent) => void) =>
    invoke<void>("bench_start", { suiteId, model, channel: channel(onEvent) }),
  benchStop: () => invoke<void>("bench_stop"),
  benchList: () => invoke<BenchRun[]>("bench_list"),
  benchDetail: (runId: string) => invoke<BenchRunDetail>("bench_detail", { runId }),
  benchScore: (resultId: string, score: number | null) => invoke<void>("bench_score", { resultId, score }),
  benchDelete: (runId: string) => invoke<void>("bench_delete", { runId }),

  kilnSend: (prompt: string, model: string | null, conversationId: string | null) =>
    invoke<string>("kiln_send", { prompt, model, conversationId }),
  kilnOutbox: () => invoke<string>("kiln_outbox"),

  dataBackup: (path: string) => invoke<void>("data_backup", { path }),
  dataBackupToHub: (stamp: string) => invoke<string>("data_backup_to_hub", { stamp }),
  dataMove: (path: string) => invoke<void>("data_move", { path }),

  lockUnlock: (code: string) => invoke<boolean>("lock_unlock", { code }),
  lockSet: (current: string | null, code: string) => invoke<void>("lock_set", { current, code }),
  lockClear: (current: string) => invoke<void>("lock_clear", { current }),
};

export function onConvUpdated(cb: (conversationId: string) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen<string>("conv-updated", (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** 会話から自動で覚えたとき */
export function onMemoryUpdated(cb: (e: MemoryUpdated) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen<MemoryUpdated>("memory-updated", (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** モデルの移動中に閉じようとしたとき */
export function onMoveCloseBlocked(cb: () => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen("move-close-blocked", () => cb()).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** 外と通信し始めた・終えたとき（今通信している種類の一覧が届く） */
export function onNetActivity(cb: (kinds: NetKind[]) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen<NetKind[]>("net-activity", (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Tauri の外（`npm run dev` をブラウザで開いたとき）か */
export function inTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}
