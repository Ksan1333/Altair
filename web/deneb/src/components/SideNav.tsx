// Deneb の左のサイドバー（2026-12-07。Altair のサイドバーと同じ形：ユーザーの希望「デネブのサイドバーも Altair と同じようにして」）。
// 上から、サイドバーを閉じる・探す、「＋ 新しい会話」、画面の行（チャット・比較・メモリ・モデル・プリセット・ベンチ）、会話の一覧、
// いちばん下に「Altair に戻る」の行と設定の歯車（2026-12-07 に Altair の Deneb の行と設定の歯車に合わせた）。閉じると幅 56px のアイコンの列になる（一覧は隠す）。
import { useEffect, useState, type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { MenuButton, type MenuEntry } from "./Menu";
import type { ScreenId } from "./NavRail";

const KEY = "deneb.side.collapsed";

interface Item {
  id: ScreenId;
  label: string;
  icon: IconName;
  title: string;
}

// よく開く画面だけを行にし、ほかは上の「…」にまとめる（Altair の左と同じ形。2026-12-08）
const MAIN: Item[] = [
  { id: "chat", label: "チャット", icon: "chat", title: "チャット" },
  { id: "memory", label: "メモリ", icon: "memory", title: "メモリ：AI が覚えていること" },
  { id: "models", label: "モデル", icon: "models", title: "モデル：導入済みの一覧と取得" },
];
const MORE: Item[] = [
  { id: "compare", label: "比較", icon: "compare", title: "比較：同じ入力を 2 つのモデルへ送って並べる" },
  { id: "presets", label: "プリセット", icon: "presets", title: "プリセット：システムプロンプトと生成の設定" },
  { id: "bench", label: "ベンチ", icon: "bench", title: "ベンチマーク：問題セットで点数と速さを比べる" },
];

/** 一覧に出す会話（ふだん・アーカイブ・ゴミ箱） */
export type ConvView = "active" | "archived" | "trash";

export function useCollapsed(): [boolean, (v: boolean) => void] {
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem(KEY) === "1");
  useEffect(() => {
    localStorage.setItem(KEY, collapsed ? "1" : "0");
  }, [collapsed]);
  return [collapsed, setCollapsed];
}

export function SideNav({
  screen,
  onScreen,
  onNew,
  onView,
  collapsed,
  setCollapsed,
  children,
}: {
  screen: ScreenId;
  onScreen: (s: ScreenId) => void;
  onNew: () => void;
  /** 「…」からアーカイブ・ゴミ箱を開く */
  onView: (v: ConvView) => void;
  collapsed: boolean;
  setCollapsed: (v: boolean) => void;
  children: ReactNode;
}) {
  const row = (it: Item) => (
    <button key={it.id} type="button" className={`ds-item${screen === it.id ? " on" : ""}`} aria-current={screen === it.id ? "page" : undefined} title={it.title} onClick={() => onScreen(it.id)}>
      <Icon name={it.icon} />
      <span className="ds-label">{it.label}</span>
    </button>
  );
  const more: MenuEntry[] = [
    ...MORE.map((it) => ({ key: it.id, label: it.label, icon: it.icon, checked: screen === it.id, onSelect: () => onScreen(it.id) })),
    "separator",
    { key: "archived", label: "アーカイブ", icon: "archive", onSelect: () => onView("archived") },
    { key: "trash", label: "ゴミ箱", icon: "trash", onSelect: () => onView("trash") },
  ];
  return (
    <nav className={`dside${collapsed ? " collapsed" : ""}`} aria-label="画面と会話">
      <div className="ds-head">
        <button type="button" className="ds-icon" onClick={() => setCollapsed(!collapsed)} aria-label={collapsed ? "サイドバーを開く" : "サイドバーを閉じる"} title={collapsed ? "サイドバーを開く" : "サイドバーを閉じる"}>
          <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
            <path d="M3 4h14v12H3zM8 4v12" />
          </svg>
        </button>
        {!collapsed && (
          <span className="ds-head-right">
            <MenuButton label="ほかの画面" entries={more} className="ds-icon" title="ほかの画面（比較・プリセット・ベンチ・アーカイブ・ゴミ箱）" align="start" />
            <button type="button" className={`ds-icon${screen === "settings" ? " on" : ""}`} aria-current={screen === "settings" ? "page" : undefined} aria-label="設定" title="設定" onClick={() => onScreen("settings")}>
              <Icon name="settings" />
            </button>
          </span>
        )}
      </div>
      <button type="button" className="ds-act" onClick={onNew} title="新しい会話（Ctrl+N）">
        <span className="ds-plus" aria-hidden="true">
          <Icon name="add" />
        </span>
        <span className="ds-label">新しい会話</span>
      </button>
      <div className="ds-list">{MAIN.map(row)}</div>
      {collapsed ? <div className="ds-fill" /> : <div className="ds-convs">{children}</div>}
      <div className="ds-foot">
        <button type="button" className="ds-back" title="Altair に戻る" onClick={() => window.location.assign("/")}>
          <img src="/icons/altair-b.svg" width={32} height={32} alt="" className="ds-altair" />
          <span className="ds-label">Altair に戻る</span>
        </button>
        {/* 閉じているときは上の段の設定が隠れるので、ここに出す */}
        {collapsed && (
          <button type="button" className={`ds-icon${screen === "settings" ? " on" : ""}`} aria-label="設定" title="設定" onClick={() => onScreen("settings")}>
            <Icon name="settings" />
          </button>
        )}
      </div>
    </nav>
  );
}
