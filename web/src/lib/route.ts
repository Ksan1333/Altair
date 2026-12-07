// 画面の移動（#/作業 のようなハッシュ）。PC の窓と Vega で同じ道を使う。戻るボタン・ブラウザーの戻るで前の画面に戻れる。
import { useEffect, useState } from "react";

export type Route =
  | { name: "home" }
  | { name: "chat"; id?: string }
  | { name: "work" }
  | { name: "work-detail"; id: string }
  | { name: "apps" }
  | { name: "memory" }
  | { name: "kurashi"; at?: string }
  | { name: "calendar" }
  | { name: "tools" }
  | { name: "settings"; section?: SettingsSection }
  | { name: "notices" }
  | { name: "knowledge"; tab?: KnowledgeTab }
  | { name: "ai" }
  | { name: "approvals" };

export type SettingsSection = "look" | "voice" | "keys" | "repos";
const SECTIONS: SettingsSection[] = ["look", "voice", "keys", "repos"];
/** 知識の画面のタブ（2026-12-07：設定の技術と Kurashi のガイドをまとめた） */
export type KnowledgeTab = "tech" | "guide";

/** ナビの項目（どれを選んだ形にするか） */
export type NavKey = "home" | "chat" | "work" | "apps" | "spend" | "memory" | "calendar" | "tools" | "knowledge" | "ai" | "notices" | "settings";

export function parseRoute(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "chat":
      return parts[1] ? { name: "chat", id: parts[1] } : { name: "chat" };
    // 支出の画面は 2026-12-07 にやめ、カレンダーの枠で開く（前の道はカレンダーへ）
    case "spend":
      return { name: "calendar" };
    case "apps":
    case "memory":
    case "calendar":
    case "tools":
    case "notices":
    case "approvals":
      return { name: parts[0] };
    // 技術は 2026-12-07 に知識の画面のタブにした（前の道 #/tech もそちらへ）
    case "tech":
      return { name: "knowledge", tab: "tech" };
    case "ai":
      return { name: "ai" };
    case "knowledge":
      return parts[1] === "guide" || parts[1] === "tech" ? { name: "knowledge", tab: parts[1] } : { name: "knowledge" };
    case "kurashi":
      return parts[1] ? { name: "kurashi", at: parts[1] } : { name: "kurashi" };
    case "work":
      return parts[1] ? { name: "work-detail", id: parts[1] } : { name: "work" };
    case "settings": {
      // 知らせは 2026-12-02 に設定から別の画面にした（前の知らせの道 #/settings/notify もそちらへ）
      if (parts[1] === "notify") return { name: "notices" };
      // モデルとエージェントは 2026-12-08 に左のナビの 1 つの画面にした
      if (parts[1] === "agent" || parts[1] === "models") return { name: "ai" };
      // 道具は 2026-12-07 に左のナビの「ツール」へ移した
      if (parts[1] === "tools") return { name: "tools" };
      if (parts[1] === "tech") return { name: "knowledge", tab: "tech" };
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
    case "knowledge":
      return r.tab ? `#/knowledge/${r.tab}` : "#/knowledge";
    case "kurashi":
      return r.at ? `#/kurashi/${encodeURIComponent(r.at)}` : "#/kurashi";
    case "settings":
      return r.section ? `#/settings/${r.section}` : "#/settings";
    default:
      return `#/${r.name}`;
  }
}

/** その画面で、ナビのどれを選んだ形にするか（作業の詳しい画面は「作業」。Vega ではタスク・記憶・設定は「その他」） */
export function navKey(r: Route): NavKey {
  // Kurashi と支出は 2026-12-07 にカレンダーから開く形にした
  const key: NavKey = r.name === "work-detail" || r.name === "approvals" ? "work" : r.name === "kurashi" ? "calendar" : r.name;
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
