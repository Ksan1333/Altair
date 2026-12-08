// Kurashi のガイド（食事・運動の決まり）を Altair の画面で描く（2026-12-08。前は Kurashi の画面をそのまま開いていた）。
// 書き方は Kurashi と同じ：「・」で始まる行は箇条書き、「| A | B |」の行は表（1 行目が見出し）、「※」で始まる行は注意
import type { ReactNode } from "react";
import { DEFAULT_GUIDE, type GuideSection } from "../lib/kurashiGuide";
import { useData } from "../lib/useData";

export type GuideBlock = { k: "p"; text: string } | { k: "ul"; items: string[] } | { k: "table"; head: string[]; rows: string[][] } | { k: "note"; text: string };

export function parseGuide(body: string): GuideBlock[] {
  const out: GuideBlock[] = [];
  let para: string[] = [];
  let ul: string[] | null = null;
  let rows: string[][] | null = null;
  const flush = () => {
    if (para.length) out.push({ k: "p", text: para.join("\n") });
    if (ul) out.push({ k: "ul", items: ul });
    if (rows) out.push({ k: "table", head: rows[0], rows: rows.slice(1) });
    para = [];
    ul = null;
    rows = null;
  };
  for (const raw of body.split("\n")) {
    const t = raw.trim();
    if (!t) {
      flush();
      continue;
    }
    if (/^[・\-•]\s*/.test(t)) {
      if (!ul) flush();
      (ul ??= []).push(t.replace(/^[・\-•]\s*/, ""));
      continue;
    }
    if (t.startsWith("|")) {
      if (!rows) flush();
      const cells = t.replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
      if (cells.every((c) => /^:?-{2,}:?$/.test(c))) continue;
      (rows ??= []).push(cells);
      continue;
    }
    if (t.startsWith("※")) {
      flush();
      out.push({ k: "note", text: t });
      continue;
    }
    if (ul || rows) flush();
    para.push(t);
  }
  flush();
  return out;
}

/** 保存したガイドがあればそちら、なければ初期のガイド */
export function useGuideSections(): GuideSection[] {
  const st = useData<{ guide?: { sections?: GuideSection[] } | null }>("/api/kurashi/state");
  const saved = st.data?.guide?.sections;
  return Array.isArray(saved) && saved.length ? saved : DEFAULT_GUIDE;
}

export function KurashiGuide() {
  const sections = useGuideSections();
  return (
    <div className="kurashi-guide">
      {sections.map((s) => (
        <section key={s.id} id={`guide-${s.id}`} className="section">
          <h2>{s.title}</h2>
          {parseGuide(s.body).map((b, i): ReactNode => {
            if (b.k === "ul")
              return (
                <ul key={i}>
                  {b.items.map((x) => (
                    <li key={x}>{x}</li>
                  ))}
                </ul>
              );
            if (b.k === "table")
              return (
                <table key={i} className="guide-table">
                  <thead>
                    <tr>
                      {b.head.map((c) => (
                        <th key={c}>{c}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {b.rows.map((r, j) => (
                      <tr key={j}>
                        {r.map((c, n) => (
                          <td key={n}>{c}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              );
            if (b.k === "note")
              return (
                <p key={i} className="sub">
                  {b.text}
                </p>
              );
            return (
              <p key={i} className="guide-p">
                {b.text}
              </p>
            );
          })}
        </section>
      ))}
    </div>
  );
}
