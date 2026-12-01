import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { applyLook, savedLook, watchSystemTheme } from "./lib/look";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/app.css";

// 設定を読む前も、前に選んだ見た目で描く
applyLook(savedLook());
watchSystemTheme();

// Vega（tailscale serve の HTTPS）でだけ service worker を入れる。PC の窓（http://127.0.0.1）では入れない
if ("serviceWorker" in navigator && location.protocol === "https:") {
  navigator.serviceWorker.register("/sw.js").catch(() => {});
}

// 何もない所の右クリックでは、WebView の標準のメニュー（戻る・更新・印刷など）を出さない（2026-12-01 ユーザー希望）。
// 自前のメニューがある所はそちらが先に止める。文字を入れる欄と、文字を選んでいるときは、コピー・貼り付けのために残す
document.addEventListener("contextmenu", (e) => {
  if (e.defaultPrevented) return;
  const t = e.target as HTMLElement | null;
  const editable = t?.closest("input, textarea, [contenteditable='true']");
  const selected = (window.getSelection()?.toString() ?? "") !== "";
  if (!editable && !selected) e.preventDefault();
});

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
