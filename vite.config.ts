import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// 画面は web/（PC の窓と Vega で共通）。出力の web/dist は altair-core が exe に埋め込む。
// テスト（vitest）も同じ設定で web/ の中の *.test.ts を探す。
export default defineConfig({
  root: "web",
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  server: {
    port: 1430,
    strictPort: true,
    // 開発中は、動いている内蔵サーバー（dev_server か Altair）の API に回す
    proxy: { "/api": "http://127.0.0.1:8790" },
  },
});
