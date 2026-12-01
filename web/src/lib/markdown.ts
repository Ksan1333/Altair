// モデルが書く計画などの Markdown を、表示のための塊に分ける（2026-12-01 に「計画が md のまま出て下地が見えている」と言われた）。
// HTML は作らない（画面は React の要素で組み立てる。モデルの書いたものをそのまま差し込まない）。
// 扱うのは計画に出るものだけ：見出し・段落・箇条書き・番号付きの手順・コードの塊・行の中のコードと太字。

export type Block =
  | { type: "h"; level: number; text: string }
  | { type: "p"; text: string }
  | { type: "ul"; items: string[] }
  | { type: "ol"; items: string[]; start: number }
  | { type: "code"; text: string };

export type Inline = { type: "text" | "code" | "bold"; text: string };

export function parseBlocks(src: string): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ type: "p", text: para.join("\n") });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const t = line.trim();
    const fence = /^(`{3,}|~{3,})/.exec(t);
    if (fence) {
      flush();
      const body: string[] = [];
      for (i++; i < lines.length && !lines[i].trim().startsWith(fence[1]); i++) body.push(lines[i]);
      out.push({ type: "code", text: dedent(body).join("\n") });
      continue;
    }
    if (t === "") {
      flush();
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(t);
    if (h) {
      flush();
      out.push({ type: "h", level: h[1].length, text: h[2].replace(/\s+#+$/, "") });
      continue;
    }
    const ul = /^[-*+]\s+(.*)$/.exec(t);
    const ol = /^(\d+)[.)]\s+(.*)$/.exec(t);
    if (ul || ol) {
      flush();
      const type = ul ? "ul" : "ol";
      const last = out[out.length - 1];
      const item = ul ? ul[1] : ol![2];
      if (last && last.type === type) last.items.push(item);
      // 番号は書いてあるものから続ける（コードの塊を挟んでも 1 に戻らない）
      else out.push(ul ? { type: "ul", items: [item] } : { type: "ol", items: [item], start: Number(ol![1]) || 1 });
      continue;
    }
    // 箇条書きの続きの行（字下げしてある）は、その項目に足す
    const last = out[out.length - 1];
    if (para.length === 0 && /^\s+/.test(line) && last && (last.type === "ul" || last.type === "ol")) {
      last.items[last.items.length - 1] += ` ${t}`;
      continue;
    }
    para.push(t);
  }
  flush();
  return out;
}

/** 行の中：`コード` と **太字** を分ける */
export function parseInline(text: string): Inline[] {
  const out: Inline[] = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*/g;
  let at = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > at) out.push({ type: "text", text: text.slice(at, m.index) });
    out.push(m[1] != null ? { type: "code", text: m[1] } : { type: "bold", text: m[2] });
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push({ type: "text", text: text.slice(at) });
  return out;
}

function dedent(lines: string[]): string[] {
  const pad = Math.min(...lines.filter((l) => l.trim()).map((l) => /^\s*/.exec(l)![0].length));
  return Number.isFinite(pad) && pad > 0 ? lines.map((l) => l.slice(pad)) : lines;
}
