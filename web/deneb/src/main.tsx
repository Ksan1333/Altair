import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { AppLogo } from "./components/AppLogo";
import { TitleBar } from "./components/TitleBar";
import { applyLook } from "./lib/look";
import "./styles/theme.css";

// 設定を読む前（ロック画面など）も、前に選んだ見た目で描く
applyLook();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <TitleBar name="Deneb" logo={<AppLogo className="titlebar-logo" />} />
    <App />
  </React.StrictMode>,
);
