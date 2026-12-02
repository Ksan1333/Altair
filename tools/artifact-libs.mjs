// アーティファクトの中で使えるライブラリを web/public/artifact-libs/ に用意する（2026-12-02）。
// vite build の前に動かす（npm run build・npm run check）。web/dist に入って exe に埋め込まれ、/artifact-libs/ で配られる。
// - react.js：React の部品を動かす（preact/compat と sucrase を tools/artifact-runtime/react.ts で 1 つにまとめる）
// - tailwind.js・chart.js・marked.js・mermaid.js：各パッケージのブラウザー用の版をそのまま写す
// どれも MIT ライセンス。出力は .gitignore（node_modules から毎回作る）
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const out = path.join(root, "web", "public", "artifact-libs");
fs.mkdirSync(out, { recursive: true });

const copies = {
  "tailwind.js": "node_modules/@tailwindcss/browser/dist/index.global.js",
  "chart.js": "node_modules/chart.js/dist/chart.umd.min.js",
  "marked.js": "node_modules/marked/lib/marked.umd.js",
  "mermaid.js": "node_modules/mermaid/dist/mermaid.min.js",
};
for (const [name, from] of Object.entries(copies)) {
  fs.copyFileSync(path.join(root, from), path.join(out, name));
}

await build({
  configFile: false,
  logLevel: "warn",
  root,
  build: {
    outDir: out,
    emptyOutDir: false,
    minify: true,
    lib: { entry: path.join(root, "tools", "artifact-runtime", "react.ts"), formats: ["iife"], name: "AltairArtifactRuntime", fileName: () => "react.js" },
  },
});

const sizes = fs.readdirSync(out).map((f) => `${f} ${Math.round(fs.statSync(path.join(out, f)).size / 1024)}KB`);
console.log(`アーティファクトのライブラリ：${sizes.join("・")}`);
