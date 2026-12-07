// 内蔵サーバーの API が返す形（crates/altair-core/src/server の json! と db の Serialize に合わせる）

export interface Task {
  id: string;
  title: string;
  /** altair（Altair が動かす作業）・me（自分の TODO） */
  assignee: "altair" | "me";
  repoId: string | null;
  goal: string;
  /** todo・planning（計画中）・plan（計画の承認待ち）・running・approval・checking・done・failed・stuck（止めて聞く）・canceled */
  status: string;
  priority: number;
  dueMs: number | null;
  model: string;
  limitYen: number | null;
  /** 時間の上限（分。既定を入れて返る） */
  limitMin: number;
  /** 予約した開始の時刻（順番待ち。M2-5） */
  startAtMs?: number | null;
  /** 動かし始めた時刻（早見盤で開始から今までを弧で示す） */
  startedMs?: number;
  /** 止めて聞いているわけ（check・money・month・time） */
  stuckWhy?: string;
  /** 複数のリポジトリにまたがる作業（2026-12-06）。parent はまとめた作業、part はリポジトリごとの作業 */
  group?: {
    role: "parent" | "part";
    destination: string;
    repos?: string[];
    state?: "planning" | "running" | "stuck" | "done";
    children?: { id: string; title: string; status: string; repoName: string | null }[];
    parentId?: string;
    parentTitle?: string | null;
  };
  /** フォルダーを選んで頼んだ作業（2026-12-06）。kind は git（仮の登録）か copy（写し） */
  folder?: { kind: "git" | "copy"; source: string; record: { modified: string[]; added: string[]; deleted: string[]; atMs: number; undoneMs: number | null } | null };
  /** 上のモデルでのやり直しを勧めていて、まだ答えていない（3+2。本体が決める） */
  upgradeOffered?: boolean;
  worktree: string | null;
  branch: string | null;
  baseCommit: string | null;
  result: string;
  /** モデルが書いた計画（M2-1） */
  plan: string;
  /** 続けて確認に落ちた回数 */
  checkFails: number;
  createdMs: number;
  updatedMs: number;
  yen: number;
  repoName: string | null;
  /** リポジトリの送り先（作業のモデルを選ぶときに使う。2026-12-06） */
  repoDestination?: "open" | "no_retention" | "local" | null;
  /** 分けた作業の順番（何番目か・全部でいくつか・前の作業） */
  chain?: { afterId: string | null; batchId: string; seq: number; total: number };
  /** 分ける前の元の文章（分けた作業だけ。詳しい画面で返る） */
  original?: string;
  /** 計画の 1 行目の「解釈：」（依頼をどう受け取ったか） */
  interpretation?: string;
  /** 使ったトークンの合計（作業の一覧だけ） */
  tokens?: number;
  /** 変えたファイルの数と足した・消した行（作業の一覧だけ。まだ変えていなければ null） */
  lines?: { files: number; added: number; removed: number } | null;
  /** この作業を頼んだ会話（会話から頼んだとき。2026-12-04） */
  conversationId?: string | null;
}

/** 作業のやりとりの 1 つ（GET /api/tasks/{id}/talk） */
export interface TalkEntry {
  at: number;
  who: "owner" | "model" | "altair";
  /** text・think（考えたこと）・tool（道具）・note（印）・approval（承認待ち） */
  kind: "text" | "think" | "tool" | "note" | "approval";
  text: string;
  tool?: string;
  /** 道具の状態：pending・running・completed・error */
  status?: string;
  /** 道具がうまくいかなかったときの出力の終わり */
  detail?: string;
  /** 承認待ち・答えた承認（kind が approval のとき） */
  approval?: Approval;
}

export interface TaskEvent {
  atMs: number;
  /** started・failed・session.idle・session.error など */
  kind: string;
  body: unknown;
}

export interface ChangedFile {
  path: string;
  added: number;
  removed: number;
  untracked: boolean;
}

/** 取り込みの前に Altair が撮った画面（画像そのものは /api/tasks/{id}/shots/{id} で返る） */
export interface TaskShotInfo {
  id: string;
  name: string;
  screen: string;
  surface: "pc" | "vega";
  createdMs: number;
}

export interface TaskDetail extends Task {
  usage: { calls: number; hit: number; miss: number; cacheWrite: number; output: number };
  hitRate: number | null;
  events: TaskEvent[];
  approvals: Approval[];
  files: ChangedFile[] | null;
  /** 取り込みの前に撮った画面（古い作業や、web を変えていない作業では無い） */
  shots?: TaskShotInfo[];
  /** push 済みの作業の GitHub の比較のページ（GitHub でない origin なら null） */
  compareUrl?: string | null;
}

/** 能力の 1 つ（value が null なら「分からない」） */
export interface Fact<T> {
  value: T | null;
  source: "builtin" | "docs" | "owner" | "provider" | "probe";
  checkedMs: number | null;
  confidence: "low" | "medium" | "high";
}

/** モデルの能力の表の 1 行（GET /api/models） */
export interface ModelInfo {
  id: string;
  caps: {
    location: "cloud" | "local";
    toolCalling: Fact<boolean>;
    vision: Fact<boolean>;
    contextTokens: Fact<number>;
  };
  derived: boolean;
  preparable: boolean;
  /** 無料枠のクラウドのモデル（道具を試せる。T2） */
  probable?: boolean;
  /** 入力が学習に使われ得る（T2） */
  trainsOnInput?: boolean;
  task: { ok: boolean; reasons: string };
  localOnlyTask: { ok: boolean; reasons: string };
  chat: { ok: boolean; reasons: string };
}

export interface Approval {
  id: number;
  taskId: string | null;
  /** bash・edit・webfetch・external_directory など */
  kind: string;
  body: { command?: string; patterns?: string[]; directory?: string; [k: string]: unknown };
  status: string;
  createdMs: number;
  /** 「今後も許す」を出してよいか（覚えてよいコマンドだけ） */
  rememberable?: boolean;
}

export interface AgentStatus {
  version: string;
  status: { state: "stopped" | "starting" | "running" | "failed"; message?: string };
}

export interface Spend {
  month: string;
  budget: { monthlyYen: number; taskYen: number; taskMin: number };
  apiYen: number;
  subscriptionsYen: number;
  totalYen: number;
  remainingYen: number;
  usedRatio: number | null;
  hitRate: number | null;
  calls: number;
  uncounted: number;
  refused: number;
  errors: number;
  byDay: { day: string; yen: number }[];
  byModel: { provider: string; model: string; yen: number; calls: number; hitRate: number | null }[];
  byTask: { taskId: string; title: string; yen: number; calls: number }[];
  subscriptions: { id: number; name: string; monthlyYen: number; startedMs: number; endedMs: number | null }[];
  claudeWallet?: ClaudeWallet;
  claudeEffects?: ClaudeEffect[];
}

/** Claude 財布（T4。帳簿の上の数字だけ） */
export interface ClaudeWallet {
  enabled: boolean;
  month: string;
  startYen: number;
  spentYen: number;
  balanceYen: number;
  pace: number;
  planShare: number;
  planSpentYen: number;
  upgradeSpentYen: number;
  planBudgetYen: number;
  upgradeBudgetYen: number;
  monthsUsed: number;
  fixed: boolean;
  proposal: { month: string; planShare: number; decided: boolean } | null;
}

export interface ClaudeEffect {
  use: "plan" | "upgrade";
  size: "small" | "large" | "all";
  withN: number;
  withoutN: number;
  withRate: number | null;
  withoutRate: number | null;
  yenPerTask: number | null;
  perYen: number | null;
}

export interface Device {
  id: number;
  name: string;
  createdMs: number;
  lastUsedMs: number | null;
  current: boolean;
}

export interface TailscaleInfo {
  installed: boolean;
  running: boolean;
  login: string | null;
  url: string | null;
  serve: { state: "none" | "ours" | "other"; target?: string } | null;
  command: string;
}

/** 登録したフォルダー（設定の「フォルダー」。2026-12-08） */
export interface RepoFolder {
  path: string;
  destination: "open" | "no_retention" | "local";
}

export interface Repo {
  id: string;
  name: string;
  path: string;
  defaultBranch: string;
  checkCommand: string;
  allowCommands: string[];
  pushMode: "auto" | "review";
  destination: "open" | "no_retention" | "local";
  showDiff: boolean;
  needsRelease: boolean;
}
