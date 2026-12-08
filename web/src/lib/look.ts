// 見た目（ホームの見た目・アイコン・明るさ）を <html> の 4 つの属性に置き、tokens.css の変数を切り替える。
//   data-style   = "sky" | "simple"
//   data-theme   = "dark" | "light"（設定が「Windows／端末に合わせる」なら prefers-color-scheme から決める）
//   data-surface = "altair"（2026-12-07 に Vega をやめたので、いつも PC の窓）
//   data-icon    = "B" | "A" | "C"
//   data-palette = "sky"（今の夜空・昼の空） | "chart"（昼の星図。明るい） | "blueprint"（青焼きの星図。暗い）
//   data-accent  = "auto" | "cyan" | "white" | "gold" | "ice"（主なボタンの色。どの色でも選べる）
// 正は設定。次に開いたときに最初から同じ見た目で出せるよう、localStorage にも写す。
import type { AccentSetting, AppIcon, HomeLook, Look, ThemeSetting } from "./api";

export const DEFAULT_LOOK: Look = { home: "sky", icon: "B", theme: "dark", accent: "auto", motion: true, sound: true, volume: 80 };
const KEY = "altair.look";
const HOMES: HomeLook[] = ["sky", "simple"];
const ICONS: AppIcon[] = ["B", "A", "C"];
const THEMES: ThemeSetting[] = ["system", "dark", "light", "chart", "blueprint"];
export const ACCENTS: AccentSetting[] = ["auto", "cyan", "white", "gold", "ice"];

/** 写しが壊れていても、知らない値は既定に戻して読む */
export function parseLook(raw: unknown): Look {
  const v = (raw && typeof raw === "object" ? raw : {}) as Partial<Record<keyof Look, unknown>>;
  return {
    home: HOMES.includes(v.home as HomeLook) ? (v.home as HomeLook) : DEFAULT_LOOK.home,
    icon: ICONS.includes(v.icon as AppIcon) ? (v.icon as AppIcon) : DEFAULT_LOOK.icon,
    theme: THEMES.includes(v.theme as ThemeSetting) ? (v.theme as ThemeSetting) : DEFAULT_LOOK.theme,
    accent: ACCENTS.includes(v.accent as AccentSetting) ? (v.accent as AccentSetting) : DEFAULT_LOOK.accent,
    motion: typeof v.motion === "boolean" ? v.motion : DEFAULT_LOOK.motion,
    sound: typeof v.sound === "boolean" ? v.sound : DEFAULT_LOOK.sound,
    volume: typeof v.volume === "number" && Number.isFinite(v.volume) ? Math.round(Math.min(100, Math.max(0, v.volume))) : DEFAULT_LOOK.volume,
  };
}

export function resolveTheme(theme: ThemeSetting, systemDark: boolean): "dark" | "light" {
  if (theme === "system") return systemDark ? "dark" : "light";
  if (theme === "chart") return "light";
  if (theme === "blueprint") return "dark";
  return theme;
}

/** 色の組（tokens.css の data-palette）。「暗い」「明るい」「合わせる」は今の夜空・昼の空 */
// 昼の空は 2026-12-08 にやめ（ユーザーの希望）、明るいときは昼の星図にする
export function resolvePalette(theme: ThemeSetting, systemDark = true): "sky" | "chart" | "blueprint" {
  if (theme === "chart" || theme === "blueprint") return theme;
  if (theme === "light" || (theme === "system" && !systemDark)) return "chart";
  return "sky";
}

/** 主なボタンの色：「色に合わせる」と水色は 2026-12-08 にやめ、氷の青にする */
export function resolveAccent(accent: AccentSetting): AccentSetting {
  return accent === "auto" || accent === "cyan" ? "ice" : accent;
}

export function lookAttributes(look: Look, systemDark: boolean): Record<string, string> {
  return {
    "data-style": look.home,
    "data-theme": resolveTheme(look.theme, systemDark),
    "data-surface": "altair",
    "data-icon": look.icon,
    "data-palette": resolvePalette(look.theme, systemDark),
    "data-accent": resolveAccent(look.accent),
  };
}

let current: Look = DEFAULT_LOOK;

function systemDark(): boolean {
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true;
}

/** 前に写した見た目（なければ既定） */
export function savedLook(): Look {
  try {
    return parseLook(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return DEFAULT_LOOK;
  }
}

/** 見た目を画面に当てる */
export function applyLook(look: Look) {
  current = look;
  const attrs = lookAttributes(look, systemDark());
  for (const [k, v] of Object.entries(attrs)) document.documentElement.setAttribute(k, v);
  try {
    localStorage.setItem(KEY, JSON.stringify(look));
  } catch {
    // 写せなくても、今の画面には当たっている
  }
}

/** 「合わせる」のあいだに Windows（端末）の明るさが変わったら当て直す */
export function watchSystemTheme() {
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener("change", () => applyLook(current));
}
