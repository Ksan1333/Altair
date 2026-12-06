// 添付の下ごしらえ。画像は縮めて base64 に、文字のファイルは文字コードを見分けて文字に、PDF は文字を取り出す。
// どれも画面（WebView）の中で行い、Rust には出来上がったものだけを渡す。
import type { NewAttachment } from "./api";

/** 画像の長い辺。これより大きければ縮める（多くの画像対応モデルは、これより細かくは読まない） */
export const IMAGE_MAX_SIDE = 1600;
/** 一覧に出す縮小画像の長い辺 */
export const THUMB_MAX_SIDE = 240;
/** 縮めずにそのまま送る画像の大きさ */
const KEEP_IMAGE_BYTES = 1.5 * 1024 * 1024;
/** 1 回に添えられる数と、ファイルから取り出す文字の上限（Rust の db::attach と揃える） */
export const MAX_ATTACHMENTS = 10;
export const MAX_FILE_CHARS = 1_000_000;

export type AttachKind = "image" | "pdf" | "text";

const IMAGE_MIME: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  bmp: "image/bmp",
};

const TEXT_EXT = new Set(
  (
    "txt md markdown csv tsv json jsonl log xml html htm css scss js jsx mjs cjs ts tsx py rb rs go java kt c h cpp hpp cc cs php swift " +
    "sh bash zsh ps1 psm1 bat cmd sql yaml yml toml ini cfg conf env tex srt vtt rst org adoc r lua pl scala dart vue svelte gradle properties"
  ).split(" "),
);

export function extOf(name: string): string {
  const base = baseName(name);
  const i = base.lastIndexOf(".");
  return i <= 0 ? "" : base.slice(i + 1).toLowerCase();
}

/** パスの最後の部分（Windows と Unix の区切りの両方） */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** 拡張子と MIME から種類を決める。分からなければ null（中身を見て文字なら文字として扱う） */
export function classify(name: string, mime = ""): AttachKind | null {
  const ext = extOf(name);
  if (IMAGE_MIME[ext] || /^image\/(png|jpeg|gif|webp|bmp)$/.test(mime)) return "image";
  if (ext === "pdf" || mime === "application/pdf") return "pdf";
  if (TEXT_EXT.has(ext) || mime.startsWith("text/")) return "text";
  return null;
}

export function imageMime(name: string, fallback = ""): string {
  return IMAGE_MIME[extOf(name)] ?? fallback;
}

/**
 * 文字のファイルを読む。BOM があればそれに従い、なければ UTF-8 → Shift_JIS の順に試す。
 * NUL を含むもの（画像や実行ファイルなど）と、どちらとしても読めないものは null
 */
export function decodeText(bytes: Uint8Array): string | null {
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) return new TextDecoder("utf-8").decode(bytes.subarray(3));
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le").decode(bytes.subarray(2));
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be").decode(bytes.subarray(2));
  if (bytes.subarray(0, 8192).includes(0)) return null;
  for (const label of ["utf-8", "shift_jis"]) {
    try {
      return new TextDecoder(label, { fatal: true }).decode(bytes);
    } catch {
      // 次の文字コードを試す
    }
  }
  return null;
}

/** 改行を揃え、前後の空行を除く */
export function tidyText(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(/^\s*\n/, "").trimEnd();
}

/** 長い辺を `max` に収めた大きさ（大きくはしない） */
export function fitSize(width: number, height: number, max: number): { width: number; height: number } {
  const scale = Math.min(1, max / Math.max(width, height, 1));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

/** pdf.js の文字の並びを、行の終わりに改行を入れてつなぐ */
export function joinTextItems(items: readonly unknown[]): string {
  let out = "";
  for (const it of items) {
    if (!it || typeof it !== "object" || !("str" in it)) continue;
    const item = it as { str: string; hasEOL?: boolean };
    out += item.str;
    if (item.hasEOL) out += "\n";
  }
  return out.replace(/[ \t]+\n/g, "\n").trim();
}

/** ページごとの文字をつなぐ。2 ページ以上なら、どのページかが分かるように区切りを入れる */
export function joinPages(pages: string[]): string {
  if (pages.length <= 1) return (pages[0] ?? "").trim();
  return pages
    .map((t, i) => ({ t: t.trim(), n: i + 1 }))
    .filter((p) => p.t)
    .map((p) => `--- ${p.n} ページ ---\n${p.t}`)
    .join("\n\n");
}

/** バイト数を読みやすく */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = "";
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) bin += String.fromCharCode(...bytes.subarray(i, i + step));
  return btoa(bin);
}

function drawScaled(bitmap: ImageBitmap, max: number, quality: number): string {
  const { width, height } = fitSize(bitmap.width, bitmap.height, max);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("画像を処理できませんでした");
  // JPEG は透明を持てないので白で埋める
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(bitmap, 0, 0, width, height);
  return canvas.toDataURL("image/jpeg", quality);
}

/** 画像を添付の形にする。PNG・JPEG で小さければそのまま、それ以外は縮めて JPEG にする */
export async function prepareImage(bytes: Uint8Array, name: string, mime: string): Promise<NewAttachment> {
  const blob = new Blob([bytes as BlobPart], { type: mime });
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(blob);
  } catch {
    throw new Error(`「${name}」を画像として読めませんでした`);
  }
  try {
    const keep = (mime === "image/png" || mime === "image/jpeg") && Math.max(bitmap.width, bitmap.height) <= IMAGE_MAX_SIDE && bytes.length <= KEEP_IMAGE_BYTES;
    const data = keep ? bytesToBase64(bytes) : drawScaled(bitmap, IMAGE_MAX_SIDE, 0.9).split(",", 2)[1];
    return {
      kind: "image",
      name,
      mime: keep ? mime : "image/jpeg",
      data,
      thumb: drawScaled(bitmap, THUMB_MAX_SIDE, 0.8),
      size: bytes.length,
    };
  } finally {
    bitmap.close();
  }
}

/** ファイルの中身から添付を作る。画像・PDF・文字のどれでもなければ理由を投げる */
export async function prepareAttachment(bytes: Uint8Array, name: string, mime = ""): Promise<NewAttachment> {
  const kind = classify(name, mime);
  if (kind === "image") return prepareImage(bytes, name, imageMime(name, mime) || mime);
  let text: string | null;
  let fileMime = mime;
  if (kind === "pdf") {
    const { extractPdfText } = await import("./pdf");
    text = await extractPdfText(bytes);
    fileMime = "application/pdf";
    if (!text.trim()) throw new Error(`「${name}」から文字を取り出せませんでした（画像だけの PDF かもしれません）`);
  } else {
    text = decodeText(bytes);
    if (text === null) throw new Error(`「${name}」は読み込めない形式です（文字・PDF・画像のファイルに対応しています）`);
    fileMime = fileMime || "text/plain";
  }
  text = tidyText(text);
  if (!text) throw new Error(`「${name}」は空です`);
  if (text.length > MAX_FILE_CHARS) throw new Error(`「${name}」は長すぎます（${MAX_FILE_CHARS.toLocaleString()} 文字まで）`);
  return { kind: "file", name, mime: fileMime, data: text, thumb: null, size: bytes.length };
}
