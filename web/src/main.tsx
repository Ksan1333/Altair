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

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
