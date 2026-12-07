// 見た目（明るさ・会話の見た目・アイコン）。<html> の data-theme・data-palette・data-layout・data-icon に置き、theme.css の変数を切り替える。
// 正は DB の設定。起動してすぐの画面（ロック画面など、設定を読む前）も同じ見た目で出せるよう、localStorage にも写しておく。
import { useSyncExternalStore } from "react";
import type { AppIcon, Layout, Settings, Theme } from "./api";

export interface Look {
  theme: Theme;
  layout: Layout;
  icon: AppIcon;
}

const KEY = "deneb.look";
export const DEFAULT_LOOK: Look = { theme: "system", layout: "sky", icon: "b" };

const THEMES: Theme[] = ["system", "dark", "light", "chart", "blueprint"];
const LAYOUTS: Layout[] = ["sky", "simple"];
const ICONS: AppIcon[] = ["b", "a", "c"];

/** 写しが壊れていても、知らない値は既定に戻して読む */
export function parseLook(raw: unknown): Look {
  const v = (raw && typeof raw === "object" ? raw : {}) as Partial<Record<keyof Look, unknown>>;
  return {
    theme: THEMES.includes(v.theme as Theme) ? (v.theme as Theme) : DEFAULT_LOOK.theme,
    layout: LAYOUTS.includes(v.layout as Layout) ? (v.layout as Layout) : DEFAULT_LOOK.layout,
    icon: ICONS.includes(v.icon as AppIcon) ? (v.icon as AppIcon) : DEFAULT_LOOK.icon,
  };
}

function readSaved(): Look {
  try {
    return parseLook(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return DEFAULT_LOOK;
  }
}

let current: Look = readSaved();
const listeners = new Set<() => void>();

export const lookOf = (s: Settings): Look => ({ theme: s.theme, layout: s.layout, icon: s.icon });

/** Windows が暗い表示か（「Windows に合わせる」のとき） */
export function systemDark(): boolean {
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true;
}

/** 見た目を画面に当てる。同じ値でも当て直す（Windows の明るさが変わったときに使う） */
export function applyLook(next: Look = current) {
  current = next;
  const root = document.documentElement;
  root.dataset.theme = next.theme === "dark" || next.theme === "blueprint" || (next.theme === "system" && systemDark()) ? "dark" : "light";
  // 色の組（theme.css の data-palette）。昼の星図は明るい、青焼きは暗い表示の決まりに乗せる
  root.dataset.palette = next.theme === "chart" || next.theme === "blueprint" ? next.theme : "sky";
  root.dataset.layout = next.layout;
  root.dataset.icon = next.icon;
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // 写せなくても、今の画面には当たっている
  }
  listeners.forEach((l) => l());
}

function subscribe(cb: () => void) {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** 今の見た目（変わると描き直す） */
export function useLook(): Look {
  return useSyncExternalStore(subscribe, () => current);
}

export const logoSrc = (icon: AppIcon) => `/deneb-${icon}.svg`;
