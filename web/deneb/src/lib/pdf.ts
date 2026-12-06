// PDF から文字を取り出す（pdf.js）。大きいので、PDF を添えたときにだけ読み込む（attach.ts から import()）。
import { getDocument, GlobalWorkerOptions, VerbosityLevel } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { joinPages, joinTextItems } from "./attach";

GlobalWorkerOptions.workerSrc = workerUrl;

// 日本語の古い PDF などは、文字の対応表（CMap）が要る。CSP で fetch を許していないので、
// 1 つずつ JS に埋め込み、要るものだけを読み込む
const CMAP_DIR = "/node_modules/pdfjs-dist/cmaps/";
const CMAPS = import.meta.glob("/node_modules/pdfjs-dist/cmaps/*.bcmap", { query: "?inline", import: "default" }) as Record<
  string,
  () => Promise<string>
>;

function dataUrlToBytes(url: string): Uint8Array {
  const bin = atob(url.slice(url.indexOf(",") + 1));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** pdf.js が CMap を求めたときに、埋め込んだものを返す。フォントなどほかのデータは使わない */
class InlineBinaryDataFactory {
  constructor(_options: unknown) {}

  async fetch({ kind, filename }: { kind: string; filename: string }): Promise<Uint8Array> {
    const load = kind === "cMapUrl" ? CMAPS[CMAP_DIR + filename] : undefined;
    if (!load) throw new Error(`${filename} は同梱していません`);
    return dataUrlToBytes(await load());
  }
}

export async function extractPdfText(data: Uint8Array): Promise<string> {
  const task = getDocument({
    // pdf.js は渡したバッファーを手放す（worker へ移す）ので写しを渡す
    data: data.slice(),
    BinaryDataFactory: InlineBinaryDataFactory,
    cMapPacked: true,
    useWorkerFetch: false,
    useWasm: false,
    disableFontFace: true,
    useSystemFonts: false,
    stopAtErrors: false,
    // 同梱しないフォントのデータを求めたときの警告は出さない（文字の取り出しには要らない）
    verbosity: VerbosityLevel.ERRORS,
  });
  try {
    let doc;
    try {
      doc = await task.promise;
    } catch (e) {
      const name = (e as { name?: string })?.name;
      if (name === "PasswordException") throw new Error("パスワードのかかった PDF は読み込めません");
      throw new Error(`PDF を読めませんでした（${String(e)}）`);
    }
    const pages: string[] = [];
    for (let i = 1; i <= doc.numPages; i++) {
      const page = await doc.getPage(i);
      const content = await page.getTextContent();
      pages.push(joinTextItems(content.items));
      page.cleanup();
    }
    return joinPages(pages);
  } finally {
    // 読み終えたら worker も片づける
    await task.destroy();
  }
}
