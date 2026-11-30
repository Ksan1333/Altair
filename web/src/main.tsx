import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { applyLook, savedLook, watchSystemTheme } from "./lib/look";
import "./styles/tokens.css";
import "./styles/base.css";

// 設定を読む前も、前に選んだ見た目で描く
applyLook(savedLook());
watchSystemTheme();

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
