// Vega の「その他」：承認・アプリ・記憶・端末・見た目
import { Icon, type IconName } from "../components/Icon";
import { routeHash, type Route } from "../lib/route";

const ITEMS: { label: string; note: string; icon: IconName; route: Route }[] = [
  { label: "承認", note: "コマンドの許可・計画・取り込みなど、答えを待っているもの", icon: "work", route: { name: "approvals" } },
  { label: "アプリ", note: "この PC の KsanHub のアプリ（公開ページはここから開けます）", icon: "apps", route: { name: "apps" } },
  { label: "記憶", note: "Altair が覚えていること", icon: "memory", route: { name: "memory" } },
  { label: "技術", note: "会話・アーティファクト・声・作業などの仕組みの詳しいこと", icon: "chip", route: { name: "tech" } },
  { label: "お知らせ", note: "これまでのお知らせ・この端末に届ける・種類", icon: "bell", route: { name: "notices" } },
  { label: "端末", note: "つないでいる端末と解除", icon: "phone", route: { name: "settings", section: "devices" } },
  { label: "見た目", note: "ホームの見た目・アイコン・明るさ", icon: "settings", route: { name: "settings", section: "look" } },
];

export function More() {
  return (
    <div className="page">
      <header className="page-head">
        <h1>その他</h1>
      </header>
      <ul className="rows">
        {ITEMS.map((it) => (
          <li key={it.label}>
            <a className="row-link" href={routeHash(it.route)}>
              <Icon name={it.icon} size={20} />
              <span className="row-main">
                <span className="strong">{it.label}</span>
                <span className="sub">{it.note}</span>
              </span>
            </a>
          </li>
        ))}
      </ul>
    </div>
  );
}
