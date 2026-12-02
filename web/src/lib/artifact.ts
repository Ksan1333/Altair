// アーティファクト（仕様書 5 章「アーティファクト」）。サーバーの crates/altair-core/src/artifact.rs と対。
// 残した返事の文には印 ⟦artifact:ID:版⟧ が入り、画面はそこをカードにする。
// 書いている途中の返事には <artifact title="…" kind="…"> … </artifact> がそのまま流れてくるので、中身の代わりに「書いています（N 行）」を出す。

export interface ArtifactVersion {
  version: number;
  messageId: number | null;
  complete: boolean;
  createdMs: number;
  bytes: number;
}

export interface Artifact {
  id: string;
  conversationId: string;
  title: string;
  kind: "html" | "svg";
  createdMs: number;
  updatedMs: number;
  versions: ArtifactVersion[];
}

export type Segment =
  | { type: "text"; text: string }
  /** 残したもの */
  | { type: "artifact"; id: string; version: number }
  /** 書いている途中（閉じたものも、残すまではこれ） */
  | { type: "draft"; title: string; kind: "html" | "svg"; lines: number; closed: boolean };

const MARK = /⟦artifact:([^⟧:]+):(\d+)⟧/g;
const OPEN = "<artifact";
const CLOSE = "</artifact>";

function attr(tag: string, name: string): string {
  const m = new RegExp(`(?:^|\\s)${name}\\s*=\\s*("([^"]*)"|'([^']*)')`).exec(tag);
  return m ? (m[2] ?? m[3] ?? "") : "";
}

function pushText(out: Segment[], text: string) {
  if (!text) return;
  const last = out[out.length - 1];
  if (last?.type === "text") last.text += text;
  else out.push({ type: "text", text });
}

/** 印 ⟦artifact:ID:版⟧ で分ける（残した返事） */
function splitMarks(text: string, out: Segment[]) {
  let last = 0;
  for (const m of text.matchAll(MARK)) {
    pushText(out, text.slice(last, m.index));
    out.push({ type: "artifact", id: m[1], version: Number(m[2]) });
    last = (m.index ?? 0) + m[0].length;
  }
  pushText(out, text.slice(last));
}

/** `<artifact` のあとが空白か `>` か終わりなら開きの印 */
function findOpen(s: string, from: number): number {
  for (let i = s.indexOf(OPEN, from); i >= 0; i = s.indexOf(OPEN, i + OPEN.length)) {
    const c = s.charAt(i + OPEN.length);
    if (c === "" || c === ">" || /\s/.test(c)) return i;
  }
  return -1;
}

/** 返事の文を、文・残したアーティファクト・書いている途中のものに分ける */
export function segments(text: string): Segment[] {
  const out: Segment[] = [];
  let rest = text;
  for (;;) {
    const at = findOpen(rest, 0);
    if (at < 0) break;
    splitMarks(rest.slice(0, at), out);
    const after = rest.slice(at);
    const gt = after.indexOf(">");
    if (gt < 0) {
      // 開きの印を書いている途中
      out.push({ type: "draft", title: "", kind: "html", lines: 0, closed: false });
      return out;
    }
    const tag = after.slice(OPEN.length, gt);
    const inner = after.slice(gt + 1);
    const end = inner.indexOf(CLOSE);
    const body = end < 0 ? inner : inner.slice(0, end);
    const kindAttr = attr(tag, "kind").toLowerCase();
    const kind = kindAttr === "svg" || (!kindAttr && body.trimStart().startsWith("<svg")) ? "svg" : "html";
    const lines = body.replace(/^\n+|\n+$/g, "").split("\n").filter((l) => l.trim()).length;
    out.push({ type: "draft", title: attr(tag, "title").trim(), kind, lines, closed: end >= 0 });
    if (end < 0) return out;
    rest = inner.slice(end + CLOSE.length);
  }
  splitMarks(rest, out);
  return out;
}

/** 文の中の最後の印（返事が届いたら、その版を開く） */
export function lastMark(text: string): { id: string; version: number } | null {
  let found: { id: string; version: number } | null = null;
  for (const m of text.matchAll(MARK)) found = { id: m[1], version: Number(m[2]) };
  return found;
}

/** 種類の名前 */
export function kindLabel(kind: string): string {
  return kind === "svg" ? "SVG" : "HTML";
}

/** 保存するファイルの名前（使えない字を除く） */
export function fileName(title: string, kind: string, version: number): string {
  const base = title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "").trim().slice(0, 60) || "artifact";
  return `${base}-v${version}.${kind === "svg" ? "svg" : "html"}`;
}
