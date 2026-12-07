// 内蔵サーバーの API を呼ぶ。PC の窓も Vega も、同じ場所（自分のサーバー）を呼ぶ。
// 状態を変える呼び出しには X-Altair のヘッダーを付ける（サーバーは付いていないと断る。仕様書 11 章）。

export type HomeLook = "sky" | "simple";
export type AppIcon = "B" | "A" | "C";
/** 明るさと色の組。chart（昼の星図）と blueprint（青焼きの星図）は 2026-12-07 に足した */
export type ThemeSetting = "system" | "dark" | "light" | "chart" | "blueprint";

/** 主なボタンの色。auto は「色」とアイコンで決まる（2026-12-07 に足した） */
export type AccentSetting = "auto" | "cyan" | "white" | "gold" | "ice";

export interface Look {
  home: HomeLook;
  icon: AppIcon;
  theme: ThemeSetting;
  accent: AccentSetting;
  /** 背景の宇宙をゆっくり動かすか */
  motion: boolean;
  /** PC の窓が見えている間、宇宙の BGM を小さく流すか（Vega では流さない） */
  sound: boolean;
  /** BGM の音量（0〜100） */
  volume: number;
}

export interface Me {
  /** PC の窓か */
  owner: boolean;
  /** 端末の名前（PC の窓は「この PC」） */
  deviceName: string;
  version: string;
}

/** KsanHub のアプリ（GET /api/ksanhub の 1 件） */
export interface KsanHubApp {
  id: string;
  name: string;
  description: string;
  kind: string;
  /** 入っているか（launch が無ければ null＝分からない） */
  installed: boolean | null;
  /** kind が pages のときの公開の URL */
  url?: string;
}

/** サーバーが断ったとき。message は画面にそのまま出せる日本語 */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

export async function api<T>(path: string, opts: { method?: string; body?: unknown } = {}, fetcher: Fetch = fetch): Promise<T> {
  const method = opts.method ?? "GET";
  const headers: Record<string, string> = {};
  if (method !== "GET" && method !== "HEAD") headers["X-Altair"] = "1";
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  let res: Response;
  try {
    res = await fetcher(path, {
      method,
      headers,
      body: opts.body === undefined ? undefined : JSON.stringify(opts.body),
      credentials: "same-origin",
    });
  } catch {
    throw new ApiError(0, "offline", "Altair につながりません。PC の Altair が動いているか確かめてください");
  }
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (!res.ok) {
    const err = (data as { error?: { code?: string; message?: string } } | null)?.error;
    throw new ApiError(res.status, err?.code ?? "http", err?.message ?? `Altair が答えませんでした（${res.status}）`);
  }
  return data as T;
}
