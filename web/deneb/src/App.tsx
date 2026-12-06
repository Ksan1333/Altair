import { type CSSProperties, useCallback, useEffect, useRef, useState } from "react";
import { AppLogo } from "./components/AppLogo";
import { OllamaSetup } from "./components/OllamaSetup";
import { Icon } from "./components/Icon";
import { UiProvider, useUi } from "./components/Modal";
import type { ScreenId } from "./components/NavRail";
import { SideNav, useCollapsed } from "./components/SideNav";
import { Sidebar, type SidebarHandle } from "./components/Sidebar";
import { SidebarResizer, useSidebarWidth } from "./components/SidebarResizer";
import { StatusBar } from "./components/StatusBar";
import { api, DEFAULT_SETTINGS, inTauri, type AppStatus, type EngineInfo, type EngineStartResult, type ModelInfo, type Preset, type SearchHit, type Settings } from "./lib/api";
import { BenchScreen } from "./screens/BenchScreen";
import { applyLook, lookOf } from "./lib/look";
import { ChatScreen } from "./screens/ChatScreen";
import { CompareScreen } from "./screens/CompareScreen";
import { MemoryScreen } from "./screens/MemoryScreen";
import { ModelsScreen } from "./screens/ModelsScreen";
import { PresetsScreen } from "./screens/PresetsScreen";
import { SettingsScreen } from "./screens/SettingsScreen";

function LockScreen({ onUnlock }: { onUnlock: () => void }) {
  const [code, setCode] = useState("");
  const [error, setError] = useState(false);
  const [checking, setChecking] = useState(false);
  async function submit() {
    setChecking(true);
    const ok = await api.lockUnlock(code).catch(() => false);
    if (ok) {
      onUnlock();
      return;
    }
    // 総当たりを遅らせる
    await new Promise((r) => setTimeout(r, 1000));
    setChecking(false);
    setError(true);
    setCode("");
  }
  return (
    <div className="fullscreen">
      <form
        className="center-card"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <AppLogo className="center-logo" />
        <h1 className="center-title">Deneb</h1>
        <label className="field">
          <span className="label">パスコード</span>
          <input className="input" type="password" autoFocus autoComplete="off" value={code} onChange={(e) => setCode(e.target.value)} />
        </label>
        {error && (
          <div className="inline-status bad" role="alert">
            <Icon name="error" />
            パスコードが違います
          </div>
        )}
        <button className="btn primary wide" disabled={!code || checking}>
          開く
        </button>
      </form>
    </div>
  );
}

function Shell({ status, reloadStatus }: { status: AppStatus; reloadStatus: () => void }) {
  const { confirm, toast } = useUi();
  const [screen, setScreen] = useState<ScreenId>("chat");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  // 開いている一時チャット。ほかの会話へ移るときに消す
  const tempRef = useRef<string | null>(null);
  const [jump, setJump] = useState<{ messageId: string; nonce: number } | null>(null);
  const [newNonce, setNewNonce] = useState(0);
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [engine, setEngine] = useState<EngineInfo | null>(null);
  const [engineError, setEngineError] = useState<string | null>(null);
  const [sidebarWidth, setSidebarWidth] = useSidebarWidth();
  // 2026-12-07：左は Altair と同じ形のサイドバー（画面の行と会話の一覧を 1 列に。閉じると 56px）
  const [collapsed, setCollapsed] = useCollapsed();
  const [engineStarting, setEngineStarting] = useState(false);
  const [startResult, setStartResult] = useState<EngineStartResult | null>(null);
  // 自動起動を一度でも試したか。試す前に繋がらないのは「未起動」で、エラーとしては出さない
  const [startTried, setStartTried] = useState(false);
  const engineRef = useRef<EngineInfo | null>(null);
  engineRef.current = engine;
  const ensuring = useRef<Promise<void> | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [modelsLoaded, setModelsLoaded] = useState(false);
  const [presets, setPresets] = useState<Preset[]>([]);
  // 会話の一覧から変えた会話（開いていればチャットの画面で読み直す）
  const [touched, setTouched] = useState<{ id: string; nonce: number } | null>(null);
  const sidebar = useRef<SidebarHandle>(null);

  const refreshModels = useCallback(() => {
    api
      .modelList()
      .then((m) => {
        setModels(m);
        setModelsLoaded(true);
      })
      .catch(() => setModelsLoaded(false));
  }, []);

  const refreshPresets = useCallback(() => {
    api.presetList().then(setPresets).catch((e) => toast(String(e), "error"));
  }, [toast]);

  const checkEngine = useCallback(() => {
    return api
      .engineHealth()
      .then((info) => {
        setEngine((prev) => {
          // 繋がったときだけ一覧を取り直す
          if (!prev) refreshModels();
          return info;
        });
        setEngineError(null);
      })
      .catch((e) => {
        setEngine(null);
        setEngineError(String(e));
      });
  }, [refreshModels]);

  // 動いていなければ起動してから確かめる。すぐ終わる普段の起動ではバナーを出さない
  const startEngine = useCallback(async () => {
    setStartTried(true);
    const showing = setTimeout(() => setEngineStarting(true), 400);
    try {
      setStartResult(await api.engineStart());
    } catch {
      setStartResult(null);
    }
    clearTimeout(showing);
    setEngineStarting(false);
    await checkEngine();
  }, [checkEngine]);

  /** エンジンを使う直前に呼ぶ。繋がっていなければ（設定がオンなら）Ollama を起動して待つ。同時に呼ばれても 1 回だけ */
  const ensureEngine = useCallback(async () => {
    if (engineRef.current) return;
    if (!ensuring.current) {
      ensuring.current = startEngine().finally(() => {
        ensuring.current = null;
      });
    }
    await ensuring.current;
  }, [startEngine]);

  useEffect(() => {
    api
      .settingsGet()
      .then((s) => {
        setSettings(s);
        applyLook(lookOf(s));
      })
      .catch((e) => toast(String(e), "error"));
    refreshPresets();
  }, [refreshPresets, toast]);

  // 疎通確認（F-MODEL-08）。起動時は確かめるだけで、Ollama は最初に使うときに立てる（ensureEngine）。
  // 10 秒ごとの確認では起動しない（止めた Ollama を立ち上げ直さない）。ウィンドウが隠れている間は確認も止める
  useEffect(() => {
    checkEngine();
    let timer: ReturnType<typeof setInterval> | undefined;
    const arm = () => {
      clearInterval(timer);
      timer = document.hidden ? undefined : setInterval(checkEngine, 10_000);
    };
    const onVisibility = () => {
      if (!document.hidden) checkEngine();
      arm();
    };
    arm();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [checkEngine]);

  // モデルの一覧が要る画面を開いたら、エンジンを用意する
  useEffect(() => {
    if (screen === "models" || screen === "compare" || screen === "bench" || screen === "presets") ensureEngine();
  }, [screen, ensureEngine]);

  // 「Windows に合わせる」のときは Windows の切り替えにも追従する
  useEffect(() => {
    if (settings.theme !== "system") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => applyLook();
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, [settings.theme]);

  const setTemp = useCallback((id: string | null) => {
    tempRef.current = id;
  }, []);

  /** 一時チャットを離れてよいか確かめ、よければ消す。`next` が一時チャットそのものなら何もしない */
  const leaveTemp = useCallback(
    async (next: string | null) => {
      const temp = tempRef.current;
      if (!temp || temp === next) return true;
      const ok = await confirm({
        title: "一時チャットを閉じますか？",
        body: "ほかの会話へ移ると、一時チャットの内容は消えます。元に戻せません。",
        confirmLabel: "閉じて移る",
        danger: true,
      });
      if (!ok) return false;
      await api.convDelete(temp).catch(() => {});
      tempRef.current = null;
      return true;
    },
    [confirm],
  );

  const selectConversation = useCallback(
    async (id: string | null) => {
      if (await leaveTemp(id)) setSelectedId(id);
    },
    [leaveTemp],
  );

  const openConversation = useCallback(
    async (id: string) => {
      if (!(await leaveTemp(id))) return;
      setSelectedId(id);
      setScreen("chat");
    },
    [leaveTemp],
  );

  const newConversation = useCallback(async () => {
    if (!(await leaveTemp(null))) return;
    setSelectedId(null);
    setScreen("chat");
    setNewNonce((n) => n + 1);
  }, [leaveTemp]);

  // Ctrl+N と Ctrl+K（SPEC §5.3）。Ctrl+R は WebView の再読み込みにならないよう、どの画面でも止める
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey) return;
      const k = e.key.toLowerCase();
      if (k === "n") {
        e.preventDefault();
        newConversation();
      } else if (k === "k") {
        e.preventDefault();
        // 会話の一覧はチャットの画面にしかないので、移ってから検索欄へ
        setScreen("chat");
        requestAnimationFrame(() => sidebar.current?.focusSearch());
      } else if (k === "r") {
        e.preventDefault();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [newConversation]);

  const openHit = useCallback(
    async (hit: SearchHit) => {
      if (!(await leaveTemp(hit.conversationId))) return;
      try {
        // 別の分岐にある発言でも、その分岐を開いて見せる
        await api.convSwitchBranch(hit.messageId);
      } catch (e) {
        toast(String(e), "error");
        return;
      }
      setScreen("chat");
      setSelectedId(hit.conversationId);
      // 開いている会話でも読み直されるよう、ジャンプのたびに nonce を変える
      setJump({ messageId: hit.messageId, nonce: Date.now() });
    },
    [leaveTemp, toast],
  );

  const saveSettings = useCallback(async (next: Settings) => {
    await api.settingsSet(next);
    setSettings(next);
    applyLook(lookOf(next));
  }, []);

  const refreshList = useCallback(() => sidebar.current?.refresh(), []);
  const touchConversation = useCallback((id: string) => setTouched({ id, nonce: Date.now() }), []);
  const chat = screen === "chat";
  // 必要なときに Ollama を立てる設定で、まだ試していない間は「未起動」（エラーのバナーを出さない）
  const engineIdle = !engine && !startTried && settings.engineKind === "ollama" && settings.engineAutostart;

  return (
    <div className={`app${collapsed ? " side-collapsed" : ""}`} style={sidebarWidth === null ? undefined : ({ "--sidebar-width": `${sidebarWidth}px` } as CSSProperties)}>
      <SideNav
        screen={screen}
        onScreen={setScreen}
        onNew={newConversation}
        onSearch={() => {
          setCollapsed(false);
          requestAnimationFrame(() => sidebar.current?.focusSearch());
        }}
        collapsed={collapsed}
        setCollapsed={setCollapsed}
      >
        <Sidebar
          ref={sidebar}
          hidden={false}
          embedded
          selectedId={chat ? selectedId : null}
          onSelect={selectConversation}
          onNew={newConversation}
          onJump={openHit}
          onChanged={touchConversation}
        />
      </SideNav>
      <SidebarResizer width={sidebarWidth} hidden={collapsed} onChange={setSidebarWidth} />
      <main className="main with-sidebar">
        {engineStarting ? (
          <div className="banner" role="status">
            <Icon name="info" />
            <span className="grow">Ollama を起動しています…</span>
          </div>
        ) : startResult?.status === "modelsDirMissing" ? (
          <div className="banner" role="alert">
            <Icon name="warning" />
            <span className="grow">モデルの保存先（{startResult.path}）が見つかりません。外付けドライブを接続して再試行してください。</span>
            <button className="btn small" onClick={startEngine}>
              再試行
            </button>
            <button className="btn small" onClick={() => setScreen("settings")}>
              設定
            </button>
          </div>
        ) : engineError && !engineIdle && (
          <div className="banner" role="alert">
            <Icon name="warning" />
            <span className="grow">
              推論エンジンに接続できません。
              {settings.engineKind !== "ollama"
                ? "llama.cpp server が起動しているか確認してください。"
                : startResult?.status === "notFound"
                  ? "Ollama が見つかりません。下のボタンで公式の配布元から入れられます。"
                  : startResult?.status === "failed"
                    ? startResult.message
                    : "Ollama が起動しているか確認してください。"}
            </span>
            <button className="btn small" onClick={startEngine}>
              再試行
            </button>
            <button className="btn small" onClick={() => setScreen("settings")}>
              設定
            </button>
            {settings.engineKind === "ollama" && startResult?.status === "notFound" && (
              <div style={{ flexBasis: "100%" }}>
                <OllamaSetup buttonClass="btn small" hintClass="inline-status" onDone={startEngine} />
              </div>
            )}
          </div>
        )}
        {/* 生成中に画面を移っても止まらないよう、どの画面も消さずに隠す */}
        <div className="screen" hidden={screen !== "chat"}>
          <ChatScreen
            visible={screen === "chat"}
            selectedId={selectedId}
            onSelect={setSelectedId}
            onNavigate={openConversation}
            jump={jump}
            settings={settings}
            models={models}
            modelsLoaded={modelsLoaded}
            onNeedEngine={ensureEngine}
            presets={presets}
            onGoModels={() => setScreen("models")}
            onGoMemory={() => setScreen("memory")}
            onListChanged={refreshList}
            onTempChange={setTemp}
            newNonce={newNonce}
            touched={touched}
          />
        </div>
        <div className="screen" hidden={screen !== "compare"}>
          <CompareScreen models={models} presets={presets} />
        </div>
        <div className="screen" hidden={screen !== "memory"}>
          <MemoryScreen visible={screen === "memory"} settings={settings} onSettings={saveSettings} onOpenConversation={openConversation} />
        </div>
        <div className="screen" hidden={screen !== "models"}>
          <ModelsScreen visible={screen === "models"} models={models} engineOk={!!engine} onModelsChanged={refreshModels} onGoSettings={() => setScreen("settings")} />
        </div>
        <div className="screen" hidden={screen !== "presets"}>
          <PresetsScreen presets={presets} models={models} onChanged={refreshPresets} />
        </div>
        <div className="screen" hidden={screen !== "bench"}>
          <BenchScreen models={models} />
        </div>
        <div className="screen" hidden={screen !== "settings"}>
          <SettingsScreen
            visible={screen === "settings"}
            settings={settings}
            status={status}
            engine={engine}
            engineError={engineError}
            engineIdle={engineIdle}
            onStartEngine={startEngine}
            onSettings={saveSettings}
            onRecheck={checkEngine}
            onStatusChanged={reloadStatus}
          />
        </div>
      </main>
      <StatusBar engineKind={settings.engineKind} engine={engine} engineIdle={engineIdle} engineStarting={engineStarting} />
    </div>
  );
}

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [unlocked, setUnlocked] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const reloadStatus = useCallback(() => {
    if (!inTauri()) {
      setFailure("Deneb はデスクトップアプリとして起動してください（npm run tauri dev）");
      return;
    }
    api
      .appStatus()
      .then(setStatus)
      .catch((e) => setFailure(String(e)));
  }, []);

  useEffect(() => {
    reloadStatus();
  }, [reloadStatus]);

  let body;
  if (failure || status?.startupError) {
    body = (
      <div className="fullscreen">
        <div className="center-card wide">
          <AppLogo className="center-logo" />
          <h1 className="center-title">データベースを開けませんでした</h1>
          <div className="sub break">{failure ?? status?.startupError}</div>
        </div>
      </div>
    );
  } else if (!status) {
    body = null;
  } else if (status.locked && !unlocked) {
    body = <LockScreen onUnlock={() => setUnlocked(true)} />;
  } else {
    body = <Shell status={status} reloadStatus={reloadStatus} />;
  }
  return <UiProvider>{body}</UiProvider>;
}
