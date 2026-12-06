// Tauri の @tauri-apps/api/window の代わり。窓の操作は Altair の内蔵サーバーの /api/window から Altair の窓に頼む（Altair のタイトルバーと同じ）。

type Action = "state" | "minimize" | "toggle-maximize" | "close" | "drag";

async function act(action: Action): Promise<{ maximized: boolean }> {
  const res = await fetch("/api/window", { method: "POST", headers: { "content-type": "application/json", "x-altair": "1" }, credentials: "same-origin", body: JSON.stringify({ action }) });
  if (!res.ok) throw `${res.status}`;
  return (await res.json()) as { maximized: boolean };
}

export interface Window {
  isMaximized(): Promise<boolean>;
  onResized(handler: () => void): Promise<() => void>;
  toggleMaximize(): Promise<void>;
  startDragging(): Promise<void>;
  minimize(): Promise<void>;
  close(): Promise<void>;
}

export function getCurrentWindow(): Window {
  return {
    isMaximized: async () => (await act("state")).maximized,
    onResized: async (handler) => {
      window.addEventListener("resize", handler);
      return () => window.removeEventListener("resize", handler);
    },
    toggleMaximize: async () => {
      await act("toggle-maximize");
    },
    startDragging: async () => {
      await act("drag");
    },
    minimize: async () => {
      await act("minimize");
    },
    close: async () => {
      await act("close");
    },
  };
}
