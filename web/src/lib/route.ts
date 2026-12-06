// 画面の移動（#/作業 のようなハッシュ）。PC の窓と Vega で同じ道を使う。戻るボタン・ブラウザーの戻るで前の画面に戻れる。
import { useEffect, useState } from "react";

export type Route =
  | { name: "home" }
  | { name: "chat"; id?: string }
  | { name: "work" }
  | { name: "work-detail"; id: string }
  | { name: "spend" }
  | { name: "apps" }
  | { name: "memory" }
  | { name: "settings"; section?: SettingsSection }
  | { name: "more" }
  | { name: "notices" }
  | { name: "tech" }
  | { name: "approvals" };

export type SettingsSection = "look" | "voice" | "devices" | "agent" | "models" | "tools" | "keys";
const SECTIONS: SettingsSection[] = ["look", "voice", "devices", "agent", "models", "tools", "keys"];

/** ナビの項目（どれを選んだ形にするか） */
export type NavKey = "home" | "chat" | "work" | "apps" | "spend" | "memory" | "tech" | "notices" | "settings" | "more";

export function parseRoute(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "chat":
      return parts[1] ? { name: "chat", id: parts[1] } : { name: "chat" };
    case "spend":
    case "apps":
    case "memory":
    case "more":
    case "notices":
    case "tech":
    case "approvals":
      return { name: parts[0] };
    case "work":
      return parts[1] ? { name: "work-detail", id: parts[1] } : { name: "work" };
    case "settings": {
      // 知らせは 2026-12-02 に設定から別の画面にした（前の知らせの道 #/settings/notify もそちらへ）
      if (parts[1] === "notify") return { name: "notices" };
      // リポジトリは 2026-12-02 に作業の画面の下へ移した
      if (parts[1] === "repos") return { name: "work" };
      const s = parts[1] as SettingsSection | undefined;
      return s && SECTIONS.includes(s) ? { name: "settings", section: s } : { name: "settings" };
    }
    default:
      return { name: "home" };
  }
}

export function routeHash(r: Route): string {
  switch (r.name) {
    case "home":
      return "#/";
    case "work-detail":
      return `#/work/${encodeURIComponent(r.id)}`;
    case "chat":
      return r.id ? `#/chat/${encodeURIComponent(r.id)}` : "#/chat";
    case "settings":
      return r.section ? `#/settings/${r.section}` : "#/settings";
    default:
      return `#/${r.name}`;
  }
}

/** その画面で、ナビのどれを選んだ形にするか（作業の詳しい画面は「作業」。Vega ではタスク・記憶・設定は「その他」） */
export function navKey(r: Route, vega: boolean): NavKey {
  const key: NavKey = r.name === "work-detail" || r.name === "approvals" ? "work" : r.name;
  if (vega && (key === "apps" || key === "memory" || key === "tech" || key === "notices" || key === "settings")) return "more";
  return key;
}

export function go(r: Route) {
  const h = routeHash(r);
  if (location.hash !== h) location.hash = h;
}

export function useRoute(): Route {
  const [route, setRoute] = useState(() => parseRoute(location.hash));
  useEffect(() => {
    const on = () => {
      setRoute(parseRoute(location.hash));
      window.scrollTo(0, 0);
    };
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);
  return route;
}
