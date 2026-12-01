// Vega の「その他」：タスク・記憶・端末・見た目・リポジトリ
import { Icon, type IconName } from "../components/Icon";
import { routeHash, type Route } from "../lib/route";

const ITEMS: { label: string; note: string; icon: IconName; route: Route }[] = [
  { label: "承認", note: "コマンドの許可・計画・取り込みなど、答えを待っているもの", icon: "work", route: { name: "approvals" } },
  { label: "タスク", note: "自分の TODO と期限", icon: "tasks", route: { name: "tasks" } },
  { label: "記憶", note: "Altair が覚えていること", icon: "memory", route: { name: "memory" } },
  { label: "知らせ", note: "これまでの知らせ・この端末に届ける・種類", icon: "settings", route: { name: "settings", section: "notify" } },
  { label: "声", note: "キャラクターと速さ・クレジット（入れるのは PC から）", icon: "mic", route: { name: "settings", section: "voice" } },
  { label: "端末", note: "つないでいる端末と解除", icon: "phone", route: { name: "settings", section: "devices" } },
  { label: "見た目", note: "ホームの見た目・アイコン・明るさ", icon: "settings", route: { name: "settings", section: "look" } },
  { label: "リポジトリ", note: "登録したリポジトリ（登録は PC から）", icon: "work", route: { name: "settings", section: "repos" } },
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
