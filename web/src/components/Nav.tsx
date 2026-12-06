// ナビ。PC は左の縦の一覧（幅 220px、いちばん下に設定）、Vega は下の 5 つのタブ（design-system.md「PC と Vega で分けること」）。
import type { HomeLook } from "../lib/api";
import { routeHash, type NavKey, type Route } from "../lib/route";
import { BlackHole } from "./BlackHole";
import { Icon, type IconName } from "./Icon";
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

// 2026-12-06：会話と作業は、道具の下の 1 つの一覧にまとめた（SideList）。承認待ちの数は「承認」の行に出す
export function SideNav({ current, home, waiting, route }: { current: NavKey; home: HomeLook; waiting: number; route: Route }) {
  const items: Item[] = [
    homeItem(home),
    { key: "work", label: "承認", icon: "work", route: { name: "approvals" } },
    { key: "apps", label: "アプリ", icon: "apps", route: { name: "apps" } },
    { key: "spend", label: "支出", icon: "spend", route: { name: "spend" } },
    { key: "memory", label: "記憶", icon: "memory", route: { name: "memory" } },
  ];
  // 技術はお知らせの上、お知らせは設定の上（2026-12-02・03 ユーザーの希望）
  const bottom: Item[] = [
    { key: "tech", label: "技術", icon: "chip", route: { name: "tech" } },
    { key: "notices", label: "お知らせ", icon: "bell", route: { name: "notices" } },
    { key: "settings", label: "設定", icon: "settings", route: { name: "settings" } },
  ];
  // 承認の行は承認の画面のときだけ選んだ形にする（作業の画面は左の一覧の行で分かる）
  const on = (it: Item) => (it.key === "work" ? route.name === "approvals" : current === it.key);
  const link = (it: Item) => (
    <a key={it.key} href={routeHash(it.route)} className={`nav-item${on(it) ? " on" : ""}`} aria-current={on(it) ? "page" : undefined}>
      <Icon name={it.icon} />
      <span>{it.label}</span>
      {it.key === "work" && waiting > 0 && <span className="nav-count" aria-label={`承認待ち ${waiting} 件`}>{waiting}</span>}
    </a>
  );
  return (
    <nav className="sidenav" aria-label="画面">
      <div className="nav-list">{items.map(link)}</div>
      <SideList route={route} />
      <div className="nav-list">{bottom.map(link)}</div>
      {/* いちばん下のブラックホールから Deneb（完全ローカルの会話）へ（2026-12-07） */}
      <div className="nav-deneb">
        <BlackHole />
        <span>Deneb</span>
      </div>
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
