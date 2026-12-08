// 知識（2026-12-07 ユーザーの希望「設定画面の技術とガイドを同じ画面にし、知識をサイドバーに」）。
// 2026-12-08：設定と同じく内側にサイドバーを置き、技術と Kurashi のガイドに分ける。ガイドは Altair の画面で描く
import { useState } from "react";
import { go, type KnowledgeTab } from "../lib/route";
import { KurashiGuide, useGuideSections } from "./KurashiGuide";
import { TECH_PARTS, TechScreen } from "./Tech";

const jump = (id: string) => document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" });

export function KnowledgeScreen({ tab = "tech" }: { tab?: KnowledgeTab }) {
  const guide = useGuideSections();
  const [part, setPart] = useState(TECH_PARTS[0]?.id ?? "");
  const partTitle = TECH_PARTS.find((p) => p.id === part)?.title;
  const sub = tab === "tech" ? TECH_PARTS.map((p) => ({ id: `tech-${p.id}`, title: p.title })) : guide.map((g) => ({ id: `guide-${g.id}`, title: g.title }));
  return (
    <div className="page settings-page knowledge-page">
      <header className="page-head">
        <h1>{tab === "tech" ? `技術${partTitle ? `：${partTitle}` : ""}` : "Kurashi のガイド"}</h1>
      </header>
      <aside className="settings-side">
        <nav className="tabs-inline settings-toc" aria-label="知識の項目">
          {(["tech", "guide"] as const).map((k) => (
            <div key={k} className="toc-group">
              <a
                href={k === "tech" ? "#/knowledge/tech" : "#/knowledge/guide"}
                className={tab === k ? "on" : undefined}
                aria-current={tab === k ? "page" : undefined}
                onClick={(e) => {
                  e.preventDefault();
                  go({ name: "knowledge", tab: k });
                }}
              >
                {k === "tech" ? "技術" : "Kurashi のガイド"}
              </a>
              {tab === k &&
                sub.map((s) => (
                  <a
                    key={s.id}
                    href={`#${s.id}`}
                    className={tab === "tech" && s.id === `tech-${part}` ? "toc-sub on" : "toc-sub"}
                    aria-current={tab === "tech" && s.id === `tech-${part}` ? "true" : undefined}
                    onClick={(e) => {
                      e.preventDefault();
                      if (tab === "tech") {
                        setPart(s.id.slice(5));
                        document.querySelector(".settings-body")?.scrollTo({ top: 0 });
                      } else jump(s.id);
                    }}
                  >
                    {s.title}
                  </a>
                ))}
            </div>
          ))}
        </nav>
      </aside>
      <div className="settings-body">{tab === "tech" ? <TechScreen embedded part={part} /> : <KurashiGuide />}</div>
    </div>
  );
}
