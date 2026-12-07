// 知識（2026-12-07 ユーザーの希望「設定画面の技術とガイドを同じ画面にし、知識をサイドバーに」）：
// Altair の仕組み（技術）と、Kurashi のガイド（食事・運動の決まり。Kurashi の画面のガイドのタブを開く）をタブで切り替える。
import { go, type KnowledgeTab } from "../lib/route";
import { TechScreen } from "./Tech";

const TABS: { key: KnowledgeTab; label: string }[] = [
  { key: "tech", label: "技術" },
  { key: "guide", label: "Kurashi のガイド" },
];

export function KnowledgeScreen({ tab = "tech" }: { tab?: KnowledgeTab }) {
  return (
    <div className="knowledge-page">
      <div className="tabs-inline knowledge-tabs" role="tablist" aria-label="知識">
        {TABS.map((t) => (
          <button key={t.key} type="button" role="tab" aria-selected={tab === t.key} className={tab === t.key ? "on" : ""} onClick={() => go({ name: "knowledge", tab: t.key })}>
            {t.label}
          </button>
        ))}
      </div>
      {tab === "guide" ? (
        <div className="kurashi-page knowledge-guide">
          <iframe className="kurashi-frame" src="/kurashi/#guide" title="Kurashi のガイド" />
        </div>
      ) : (
        <TechScreen />
      )}
    </div>
  );
}
