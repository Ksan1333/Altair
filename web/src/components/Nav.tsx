// ナビ。PC は左のサイドバー（幅 260px。閉じると 56px。Claude の Windows 版の形）、Vega は下の 5 つのタブ（design-system.md「PC と Vega で分けること」）。
import { useEffect, useRef, useState } from "react";
import type { HomeLook } from "../lib/api";
import { go, routeHash, type NavKey, type Route } from "../lib/route";
import { requestNewWork } from "../screens/Work";
import { BlackHole } from "./BlackHole";
import { Icon, type IconName } from "./Icon";
import { Menu, useMenu } from "./Menu";
import { SideList } from "./SideList";

interface Item {
  key: NavKey;
  label: string;
  icon: IconName;
  route: Route;
}

function homeItem(home: HomeLook): Item {
  return home === "sky" ? { key: "home", label: "今日の空", icon: "sky", route: { name: "home" } } : { key: "home", label: "ホーム", icon: "home", route: { name: "home" } };
}

// 2026-12-07：Claude の Windows 版の形にした（ユーザーの希望「サイドバーを Claude の画面にしてほしい」）。
// 上から、サイドバーを閉じる・探す、「＋ 新しい会話」「＋ 新しい作業」、道具の行、会話と作業の題名の一覧（ピン止め・動いている作業・最近）、
// いちばん下に Deneb のブラックホールと持ち主の行（押すと技術・お知らせ・設定のメニュー）。閉じると幅 56px のアイコンの列になる。
const SIDE_KEY = "altair.side.collapsed";

export function useSideCollapsed(): [boolean, (v: boolean) => void] {
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem(SIDE_KEY) === "1");
  useEffect(() => {
    localStorage.setItem(SIDE_KEY, collapsed ? "1" : "0");
  }, [collapsed]);
  return [collapsed, setCollapsed];
}

export function SideNav({ current, home, waiting, route, collapsed, setCollapsed }: { current: NavKey; home: HomeLook; waiting: number; route: Route; collapsed: boolean; setCollapsed: (v: boolean) => void }) {
  const items: Item[] = [
    homeItem(home),
    { key: "work", label: "承認", icon: "work", route: { name: "approvals" } },
    { key: "apps", label: "アプリ", icon: "apps", route: { name: "apps" } },
    { key: "spend", label: "支出", icon: "spend", route: { name: "spend" } },
    { key: "memory", label: "記憶", icon: "memory", route: { name: "memory" } },
  ];
  const [searching, setSearching] = useState(false);
  const owner = useRef<HTMLButtonElement>(null);
  const { menu, setMenu } = useMenu();
  // 承認の行は承認の画面のときだけ選んだ形にする（作業の画面は一覧の行で分かる）
  const on = (it: Item) => (it.key === "work" ? route.name === "approvals" : current === it.key);
  const footOn = current === "tech" || current === "notices" || current === "settings";
  const link = (it: Item) => (
    <a key={it.key} href={routeHash(it.route)} className={`nav-item${on(it) ? " on" : ""}`} aria-current={on(it) ? "page" : undefined} title={collapsed ? it.label : undefined}>
      <Icon name={it.icon} />
      <span className="nav-label">{it.label}</span>
      {it.key === "work" && waiting > 0 && <span className="nav-count" aria-label={`承認待ち ${waiting} 件`}>{waiting}</span>}
    </a>
  );
  const openOwner = () => {
    const r = owner.current?.getBoundingClientRect();
    if (!r) return;
    setMenu({
      x: r.left + 8,
      y: r.top - 4,
      title: "持ち主",
      items: [
        { label: "技術", onSelect: () => go({ name: "tech" }) },
        { label: "お知らせ", onSelect: () => go({ name: "notices" }) },
        { label: "設定", onSelect: () => go({ name: "settings" }) },
      ],
    });
  };
  const search = () => {
    setCollapsed(false);
    setSearching(true);
  };
  return (
    <nav className={`sidenav${collapsed ? " collapsed" : ""}`} aria-label="画面">
      <div className="side-head">
        <button type="button" className="side-icon" onClick={() => setCollapsed(!collapsed)} aria-label={collapsed ? "サイドバーを開く" : "サイドバーを閉じる"} title={collapsed ? "サイドバーを開く" : "サイドバーを閉じる"}>
          <Icon name="panel" />
        </button>
        {!collapsed && (
          <button type="button" className="side-icon" onClick={search} aria-label="会話と作業を探す（Ctrl+K）" title="会話と作業を探す（Ctrl+K）">
            <Icon name="search" />
          </button>
        )}
      </div>
      <div className="side-acts">
        <button type="button" className="side-act" onClick={() => go({ name: "chat" })} title="新しい会話">
          <span className="side-plus" aria-hidden="true">
            <Icon name="plus" size={14} />
          </span>
          <span className="nav-label">新しい会話</span>
        </button>
        <button type="button" className="side-act" onClick={() => requestNewWork()} title="新しい作業（Ctrl+N）">
          <span className="side-plus quiet" aria-hidden="true">
            <Icon name="plus" size={14} />
          </span>
          <span className="nav-label">新しい作業</span>
        </button>
      </div>
      <div className="nav-list">{items.map(link)}</div>
      {collapsed ? <div className="side-fill" /> : <SideList route={route} searching={searching} onSearchEnd={() => setSearching(false)} onSearch={search} />}
      <div className="side-foot">
        {/* いちばん下のブラックホールから Deneb（完全ローカルの会話）へ（2026-12-07） */}
        <div className="nav-deneb">
          <BlackHole />
          <span className="nav-label">Deneb</span>
        </div>
        <button ref={owner} type="button" className={`side-owner${footOn ? " on" : ""}`} onClick={openOwner} aria-haspopup="menu" title="技術・お知らせ・設定">
          <span className="side-avatar" aria-hidden="true">
            持
          </span>
          <span className="nav-label side-owner-name">
            持ち主
            <span className="side-owner-sub">技術・お知らせ・設定</span>
          </span>
        </button>
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={false} />
    </nav>
  );
}

export function BottomTabs({ current, home, waiting }: { current: NavKey; home: HomeLook; waiting: number }) {
  const items: Item[] = [
    homeItem(home),
    { key: "chat", label: "会話", icon: "chat", route: { name: "chat" } },
    { key: "work", label: "作業", icon: "work", route: { name: "work" } },
    { key: "spend", label: "支出", icon: "spend", route: { name: "spend" } },
    { key: "more", label: "その他", icon: "more", route: { name: "more" } },
  ];
  return (
    <nav className="tabs" aria-label="画面">
      {items.map((it) => (
        <a key={it.key} href={routeHash(it.route)} className={`tab${current === it.key ? " on" : ""}`} aria-current={current === it.key ? "page" : undefined}>
          <span className="tab-icon">
            <Icon name={it.icon} size={22} />
            {it.key === "work" && waiting > 0 && <span className="tab-badge" aria-label={`承認待ち ${waiting} 件`} />}
          </span>
          <span className="tab-label">{it.label}</span>
        </a>
      ))}
    </nav>
  );
}
