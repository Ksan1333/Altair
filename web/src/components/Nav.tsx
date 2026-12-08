// ナビ。PC は左のサイドバー（幅 260px。閉じると 56px。Claude の Windows 版の形）、Vega は下の 5 つのタブ（design-system.md「PC と Vega で分けること」）。
import { useEffect, useState } from "react";
import type { HomeLook } from "../lib/api";
import { go, routeHash, type NavKey, type Route } from "../lib/route";
import { useData } from "../lib/useData";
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
// いちばん下に Deneb のブラックホールの行と設定の歯車。閉じると幅 56px のアイコンの列になる。
// 2026-12-08：リンクは毎日使う 3 つ（今日の空・アプリ・カレンダー）だけにし、記憶・ツール・知識・モデルとエージェントは歯車の隣の「…」のメニューへ。
// 承認は上の帯の「承認待ち」から開く（持ち主の希望「サイドバーがごちゃついてきた」）。
// 2026-12-07：持ち主の行はやめて設定の歯車にし、お知らせは左上のベル（読んでいないものがあれば差し色の点）、技術は設定の中へ（ユーザーの希望）。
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
    { key: "calendar", label: "カレンダー", icon: "calendar", route: { name: "calendar" } },
    { key: "apps", label: "アプリ", icon: "apps", route: { name: "apps" } },
  ];
  // たまに開く画面（歯車の隣の「…」）
  // 並びは持ち主の指定（2026-12-08）。Kurashi のガイドは知識（技術）から分けた
  const more: Item[] = [
    { key: "tools", label: "ツール", icon: "tools", route: { name: "tools" } },
    { key: "routines", label: "定期タスク", icon: "calendar", route: { name: "routines" } },
    { key: "ai", label: "モデルとエージェント", icon: "chip", route: { name: "ai" } },
    { key: "knowledge", label: "Kurashi のガイド", icon: "knowledge", route: { name: "knowledge", tab: "guide" } },
    { key: "memory", label: "記憶", icon: "memory", route: { name: "memory" } },
    { key: "knowledge", label: "知識", icon: "knowledge", route: { name: "knowledge", tab: "tech" } },
    { key: "work", label: `承認${waiting > 0 ? `（${waiting} 件）` : ""}`, icon: "work", route: { name: "approvals" } },
  ];
  const moreOn = more.some((it) => (it.key === "work" ? route.name === "approvals" : current === it.key));
  const { menu, setMenu } = useMenu();
  const [searching, setSearching] = useState(false);
  // 読んでいないお知らせの数（お知らせの画面を開くと既読になるので、画面が変わるたびに読み直す）
  const notices = useData<{ unread: number }>("/api/notices", 60_000);
  const reloadNotices = notices.reload;
  useEffect(() => {
    reloadNotices();
  }, [route.name, reloadNotices]);
  const unread = current === "notices" ? 0 : (notices.data?.unread ?? 0);
  const bellLabel = unread > 0 ? `お知らせ（読んでいないもの ${unread} 件）` : "お知らせ";
  // 承認の行は承認の画面のときだけ選んだ形にする（作業の画面は一覧の行で分かる）
  const on = (it: Item) => (it.key === "work" ? route.name === "approvals" : current === it.key);
  const setOn = current === "settings";
  const link = (it: Item) => (
    <a key={it.key} href={routeHash(it.route)} className={`nav-item${on(it) ? " on" : ""}`} aria-current={on(it) ? "page" : undefined} title={collapsed ? it.label : undefined}>
      <Icon name={it.icon} />
      <span className="nav-label">{it.label}</span>
      {it.key === "work" && waiting > 0 && <span className="nav-count" aria-label={`承認待ち ${waiting} 件`}>{waiting}</span>}
    </a>
  );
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
        <div className="side-head-tools">
          <a href={routeHash({ name: "notices" })} className={`side-icon side-bell${current === "notices" ? " on" : ""}`} aria-current={current === "notices" ? "page" : undefined} aria-label={bellLabel} title={bellLabel}>
            <Icon name="bell" />
            {unread > 0 && <span className="side-dot" aria-hidden="true" />}
          </a>
          {!collapsed && (
            <button
              type="button"
              className={`side-icon side-more-pages${moreOn ? " on" : ""}`}
              aria-label="ほかの画面（ツール・定期タスク・モデルとエージェント・Kurashi のガイド・記憶・知識・承認）"
              title="ほかの画面"
              onClick={(ev) => {
                const r = ev.currentTarget.getBoundingClientRect();
                setMenu({ x: r.left, y: r.bottom, title: "ほかの画面", items: more.map((it) => ({ label: it.label, onSelect: () => go(it.route) })) });
              }}
            >
              <Icon name="more" />
            </button>
          )}
          <a href={routeHash({ name: "settings" })} className={`side-icon side-settings${setOn ? " on" : ""}`} aria-current={setOn ? "page" : undefined} aria-label="設定" title="設定">
            <span className="glyph-icon" aria-hidden="true"></span>
          </a>
          {!collapsed && (
            <button type="button" className="side-icon" onClick={search} aria-label="会話と作業を探す（Ctrl+K）" title="会話と作業を探す（Ctrl+K）">
              <Icon name="search" />
            </button>
          )}
        </div>
      </div>
      <div className="side-acts">
        <button type="button" className="side-act" onClick={() => go({ name: "chat" })} title="新しい会話（Ctrl+N）。作業も会話で頼めます">
          <span className="side-plus" aria-hidden="true">
            <Icon name="plus" size={14} />
          </span>
          <span className="nav-label">新しい会話</span>
        </button>
      </div>
      <div className="nav-list">{items.map(link)}</div>
      {collapsed ? <div className="side-fill" /> : <SideList route={route} searching={searching} onSearchEnd={() => setSearching(false)} onSearch={search} />}
      <div className="side-foot">
        {/* いちばん下のブラックホールの行から Deneb（完全ローカルの会話）へ（2026-12-07。行のどこを押しても開く）。2026-12-08 から「…」と歯車は上のベルの並び */}
        <BlackHole />
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} />
    </nav>
  );
}

