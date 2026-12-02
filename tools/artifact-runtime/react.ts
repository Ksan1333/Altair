// アーティファクトの React の部品を動かす（2026-12-02）。tools/artifact-libs.mjs が 1 つの JavaScript にまとめ、
// web/public/artifact-libs/react.js として Altair が配る。アーティファクトの iframe（sandbox・通信なし）の中だけで動く。
// React は互換の Preact（preact/compat）で、JSX と TypeScript は sucrase でその場で JavaScript に変える。
import * as React from "preact/compat";
import { createRoot } from "preact/compat/client";
import { transform } from "sucrase";

type Mod = Record<string, unknown>;

function chartModule(): Mod {
  const Chart = (window as unknown as { Chart?: unknown }).Chart;
  if (!Chart) throw new Error("chart.js を読めませんでした");
  return { default: Chart, Chart, __esModule: true };
}

const MODULES: Record<string, () => Mod> = {
  react: () => ({ ...React, default: React, __esModule: true }),
  "react-dom": () => ({ ...React, default: React, __esModule: true }),
  "react-dom/client": () => ({ createRoot, default: { createRoot }, __esModule: true }),
  "chart.js": chartModule,
  "chart.js/auto": chartModule,
};

function showError(e: unknown) {
  const root = document.getElementById("root") ?? document.body;
  const pre = document.createElement("pre");
  pre.className = "altair-error";
  pre.textContent = `部品を動かせませんでした：\n${e instanceof Error ? e.message : String(e)}`;
  root.replaceChildren(pre);
}

function run(src: string) {
  try {
    const { code } = transform(src, { transforms: ["jsx", "typescript", "imports"], jsxRuntime: "classic", production: true });
    const module = { exports: {} as Mod };
    const require = (name: string): Mod => {
      const m = MODULES[name];
      if (!m) throw new Error(`「${name}」は使えません（使えるのは react・react-dom・chart.js だけです）`);
      return m();
    };
    new Function("require", "module", "exports", "React", code)(require, module, module.exports, React);
    const exp = module.exports;
    const App = (exp.default ?? Object.values(exp).find((v) => typeof v === "function")) as React.ComponentType | undefined;
    if (typeof App !== "function") throw new Error("export default の部品がありません");
    createRoot(document.getElementById("root")!).render(React.createElement(App, null));
  } catch (e) {
    showError(e);
  }
}

window.addEventListener("error", (e) => showError(e.error ?? e.message));
(window as unknown as { AltairArtifact: { run: typeof run } }).AltairArtifact = { run };
