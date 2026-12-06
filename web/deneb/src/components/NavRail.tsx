// 左端の画面の切り替え。アイコンの下に短い名前を出し、設定だけは下端に置く。
// Altair の中（2026-12-07 に統合）では、設定の上に「Altair に戻る」を置く。
import { AppLogo } from "./AppLogo";
import { Icon, type IconName } from "./Icon";

export type ScreenId = "chat" | "compare" | "memory" | "models" | "presets" | "bench" | "settings";

interface Item {
  id: ScreenId;
  label: string;
  icon: IconName;
  title: string;
}

const MAIN: Item[] = [
  { id: "chat", label: "チャット", icon: "chat", title: "チャット" },
  { id: "compare", label: "比較", icon: "compare", title: "比較：同じ入力を 2 つのモデルへ送って並べる" },
  { id: "memory", label: "メモリ", icon: "memory", title: "メモリ：AI が覚えていること" },
  { id: "models", label: "モデル", icon: "models", title: "モデル：導入済みの一覧と取得" },
  { id: "presets", label: "プリセット", icon: "presets", title: "プリセット：システムプロンプトと生成の設定" },
  { id: "bench", label: "ベンチ", icon: "bench", title: "ベンチマーク：問題セットで点数と速さを比べる" },
];

const SETTINGS: Item = { id: "settings", label: "設定", icon: "settings", title: "設定" };

export function NavRail({ screen, onScreen }: { screen: ScreenId; onScreen: (s: ScreenId) => void }) {
  const item = (s: Item) => (
    <button key={s.id} type="button" className="rail-item" aria-current={screen === s.id ? "page" : undefined} title={s.title} onClick={() => onScreen(s.id)}>
      <Icon name={s.icon} />
      <span className="rail-label">{s.label}</span>
    </button>
  );
  return (
    <nav className="rail" aria-label="画面">
      <AppLogo className="rail-logo" label="Deneb" />
      {MAIN.map(item)}
      <span className="rail-gap" />
      <button type="button" className="rail-item" title="Altair に戻る" onClick={() => window.location.assign("/")}>
        <Icon name="back" />
        <span className="rail-label">Altair</span>
      </button>
      {item(SETTINGS)}
    </nav>
  );
}
