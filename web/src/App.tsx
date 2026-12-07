import { useCallback, useEffect, useState } from "react";
import { Cosmos, useAmbience } from "./components/Cosmos";
import { SideNav, useSideCollapsed } from "./components/Nav";
import { StatusBar } from "./components/StatusBar";
import { Caption } from "./components/Caption";
import { Character } from "./components/Character";
import { TitleBar } from "./components/TitleBar";
import { ToastHost } from "./components/Toast";
import { api, type Look, type Me } from "./lib/api";
import { LiveProvider, RUNNING, useLive, waitingCount } from "./lib/live";
import { applyLook, savedLook } from "./lib/look";
import { go, navKey, useRoute, type Route } from "./lib/route";
import { Apps } from "./screens/Apps";
import { Approvals as ApprovalsScreen } from "./screens/Approvals";
import { Chat } from "./screens/Chat";
import { Home } from "./screens/Home";
import { MemoryScreen } from "./screens/Memory";
import { KurashiScreen } from "./screens/Kurashi";
import { CalendarScreen } from "./screens/Calendar";
import { ToolsScreen } from "./screens/Tools";
import { KnowledgeScreen } from "./screens/Knowledge";
import { AiScreen } from "./screens/Ai";
import { NoticesScreen } from "./screens/Notices";
import { Settings } from "./screens/Settings";
import { Work } from "./screens/Work";

type Boot = { kind: "loading" } | { kind: "ready"; me: Me; look: Look } | { kind: "error"; message: string };

export function App() {
  const [boot, setBoot] = useState<Boot>({ kind: "loading" });

  const start = useCallback(async () => {
    try {
      const me = await api<Me>("/api/me");
      const look = await api<Look>("/api/settings/look");
      applyLook(look);
      setBoot({ kind: "ready", me, look });
    } catch (e) {
      setBoot({ kind: "error", message: e instanceof Error ? e.message : String(e) });
    }
  }, []);

  useEffect(() => {
    void start();
  }, [start]);

  const setLook = useCallback((look: Look) => {
    applyLook(look);
    setBoot((b) => (b.kind === "ready" ? { ...b, look } : b));
  }, []);

  if (boot.kind !== "ready") {
    return (
      <main className="boot">
        <h1>Altair</h1>
        {boot.kind === "loading" ? (
          <p className="sub">読み込んでいます</p>
        ) : (
          <>
            <p className="error" role="alert">
              {boot.message}
            </p>
            <button type="button" className="btn" onClick={() => void start()}>
              もう一度つなぐ
            </button>
          </>
        )}
      </main>
    );
  }
  return (
    <ToastHost>
      <LiveProvider me={boot.me} look={boot.look ?? savedLook()} setLook={setLook}>
        <Shell />
      </LiveProvider>
    </ToastHost>
  );
}

const SCREEN_NAMES: Record<Route["name"], string> = {
  home: "",
  chat: "会話",
  work: "作業",
  "work-detail": "作業",
  apps: "アプリ",

  memory: "記憶",
  kurashi: "Kurashi",
  calendar: "カレンダー",
  tools: "ツール",
  notices: "お知らせ",
  knowledge: "知識",
  ai: "モデルとエージェント",
  settings: "設定",
  approvals: "承認",
};

function Shell() {
  const live = useLive();
  const route = useRoute();
  // 宇宙の BGM は PC の窓だけ
  useAmbience(live.look.sound, live.look.volume);
  const homeName = live.look.home === "sky" ? "今日の空" : "ホーム";
  const name = route.name === "home" ? homeName : SCREEN_NAMES[route.name];
  const waiting = waitingCount(live);
  const running = live.tasks.filter((t) => t.assignee === "altair" && RUNNING.includes(t.status)).length;
  const key = navKey(route);
  const [sideCollapsed, setSideCollapsed] = useSideCollapsed();

  useEffect(() => {
    document.title = `${name} - Altair`;
  }, [name]);

  // PC のキーボード：Ctrl+N 新しい会話（2026-12-07 から。作業は会話の流れで頼む）、F5 読み直す
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        go({ name: "chat" });
      } else if (e.key === "F5") {
        e.preventDefault();
        window.dispatchEvent(new CustomEvent("altair:reload"));
      }
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, []);

  const screen = (() => {
    switch (route.name) {
      case "home":
        return <Home />;
      case "work":
        return <Work />;
      case "work-detail":
        return <Work id={route.id} />;
      case "apps":
        return <Apps />;
      case "settings":
        return <Settings section={route.section} />;
      case "notices":
        return <NoticesScreen />;
      case "ai":
        return <AiScreen />;
      case "knowledge":
        return <KnowledgeScreen tab={route.tab} />;
      case "approvals":
        return <ApprovalsScreen />;
      case "chat":
        return <Chat id={route.id} />;
      case "memory":
        return <MemoryScreen />;
      case "kurashi":
        return <KurashiScreen at={route.at} />;
      case "calendar":
        return <CalendarScreen />;
      case "tools":
        return <ToolsScreen />;
    }
  })();

  return (
    <div className={`app pc${sideCollapsed ? " side-collapsed" : ""}`}>
      <Cosmos motion={live.look.motion} />
      <TitleBar icon={live.look.icon} approvals={waiting} running={running} onOpenWork={() => go({ name: "approvals" })} />
      <SideNav current={key} home={live.look.home} waiting={waiting} route={route} collapsed={sideCollapsed} setCollapsed={setSideCollapsed} />
      <main className="main">{screen}</main>
      <Caption openConversationId={route.name === "chat" ? (route.id ?? null) : null} />
      <Character />
      <StatusBar />
    </div>
  );
}
