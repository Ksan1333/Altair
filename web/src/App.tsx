import { useCallback, useEffect, useState } from "react";
import { Cosmos, useAmbience } from "./components/Cosmos";
import { BottomTabs, SideNav, useSideCollapsed } from "./components/Nav";
import { StatusBar } from "./components/StatusBar";
import { Caption } from "./components/Caption";
import { Character } from "./components/Character";
import { TitleBar } from "./components/TitleBar";
import { ToastHost } from "./components/Toast";
import { api, ApiError, type Look, type Me } from "./lib/api";
import { LiveProvider, RUNNING, useLive, waitingCount } from "./lib/live";
import { applyLook, savedLook, surfaceFromCookie } from "./lib/look";
import { go, navKey, useRoute, type Route } from "./lib/route";
import { Apps } from "./screens/Apps";
import { Approvals as ApprovalsScreen } from "./screens/Approvals";
import { Chat } from "./screens/Chat";
import { Home } from "./screens/Home";
import { MemoryScreen } from "./screens/Memory";
import { More } from "./screens/More";
import { NoticesScreen } from "./screens/Notices";
import { TechScreen } from "./screens/Tech";
import { Pair } from "./screens/Pair";
import { Settings } from "./screens/Settings";
import { Spend } from "./screens/Spend";
import { Work } from "./screens/Work";

type Boot = { kind: "loading" } | { kind: "ready"; me: Me; look: Look } | { kind: "pair" } | { kind: "error"; message: string };

export function App() {
  const [boot, setBoot] = useState<Boot>({ kind: "loading" });
  const vega = surfaceFromCookie(document.cookie) === "vega";

  const start = useCallback(async () => {
    try {
      const me = await api<Me>("/api/me");
      const look = await api<Look>("/api/settings/look");
      applyLook(look);
      setBoot({ kind: "ready", me, look });
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setBoot({ kind: "pair" });
      else setBoot({ kind: "error", message: e instanceof Error ? e.message : String(e) });
    }
  }, []);

  useEffect(() => {
    void start();
  }, [start]);

  const setLook = useCallback((look: Look) => {
    applyLook(look);
    setBoot((b) => (b.kind === "ready" ? { ...b, look } : b));
  }, []);

  if (boot.kind === "pair") return <Pair onPaired={() => void start()} />;
  if (boot.kind !== "ready") {
    return (
      <main className="boot">
        <h1>{vega ? "Vega" : "Altair"}</h1>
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
      <LiveProvider me={boot.me} vega={!boot.me.owner} look={boot.look ?? savedLook()} setLook={setLook}>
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
  spend: "支出",
  memory: "記憶",
  notices: "お知らせ",
  tech: "技術",
  settings: "設定",
  more: "その他",
  approvals: "承認",
};

function Shell() {
  const live = useLive();
  const route = useRoute();
  // 宇宙の BGM は PC の窓だけ
  useAmbience(!live.vega && live.look.sound, live.look.volume);
  const homeName = live.look.home === "sky" ? "今日の空" : "ホーム";
  const name = route.name === "home" ? homeName : SCREEN_NAMES[route.name];
  const waiting = waitingCount(live);
  const running = live.tasks.filter((t) => t.assignee === "altair" && RUNNING.includes(t.status)).length;
  const key = navKey(route, live.vega);
  const [sideCollapsed, setSideCollapsed] = useSideCollapsed();

  useEffect(() => {
    document.title = live.vega ? `${name} - Vega` : `${name} - Altair`;
  }, [name, live.vega]);

  // PC のキーボード：Ctrl+N 新しい会話（2026-12-07 から。作業は会話の流れで頼む）、F5 読み直す
  useEffect(() => {
    if (live.vega) return;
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
  }, [live.vega]);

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
      case "spend":
        return <Spend />;
      case "settings":
        return <Settings section={route.section} />;
      case "more":
        return <More />;
      case "notices":
        return <NoticesScreen />;
      case "tech":
        return <TechScreen />;
      case "approvals":
        return <ApprovalsScreen />;
      case "chat":
        return <Chat id={route.id} />;
      case "memory":
        return <MemoryScreen />;
    }
  })();

  if (live.vega) {
    return (
      <div className="app vega">
        <Cosmos motion={live.look.motion} />
        <main className="main">{screen}</main>
        <Caption openConversationId={route.name === "chat" ? (route.id ?? null) : null} />
        <BottomTabs current={key} home={live.look.home} waiting={waiting} />
      </div>
    );
  }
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
