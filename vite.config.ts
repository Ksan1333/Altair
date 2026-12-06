import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

// 画面は web/（PC の窓と Vega で共通）。出力の web/dist は altair-core が exe に埋め込む。
// テスト（vitest）も同じ設定で web/ の中の *.test.ts を探す。
// Deneb（2026-12-07 に統合。完全ローカルの会話）の画面は web/deneb/ の 2 つ目のページ（/deneb/）。
// Deneb の画面が使う Tauri の部品は、Altair の内蔵サーバーを呼ぶ代わり（web/deneb/shim）に向ける。
export default defineConfig({
  root: "web",
  plugins: [react()],
  resolve: {
    alias: {
      "@tauri-apps/api/core": here("./web/deneb/shim/core.ts"),
      "@tauri-apps/api/event": here("./web/deneb/shim/event.ts"),
      "@tauri-apps/api/webview": here("./web/deneb/shim/webview.ts"),
      "@tauri-apps/api/window": here("./web/deneb/shim/window.ts"),
      "@tauri-apps/plugin-dialog": here("./web/deneb/shim/dialog.ts"),
    },
  },
  // pdf.js の文字の対応表（CMap）を ?inline で JS に埋め込めるようにする（Deneb の src/lib/pdf.ts）
  assetsInclude: ["**/*.bcmap"],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      input: {
        main: here("./web/index.html"),
        deneb: here("./web/deneb/index.html"),
      },
    },
  },
  server: {
    port: 1430,
    strictPort: true,
    // 開発中は、動いている内蔵サーバー（dev_server か Altair）の API に回す
    proxy: { "/api": "http://127.0.0.1:8790" },
  },
});
