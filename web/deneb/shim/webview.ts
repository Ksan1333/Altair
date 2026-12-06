// Tauri の @tauri-apps/api/webview の代わり（ファイルのドラッグ）。
// ブラウザーのドロップで受けたファイルを Altair の内蔵サーバーの一時フォルダーに置き、そのパスを Tauri と同じ形で渡す。

type DragDrop =
  | { type: "enter"; paths: string[]; position: { x: number; y: number } }
  | { type: "over"; position: { x: number; y: number } }
  | { type: "drop"; paths: string[]; position: { x: number; y: number } }
  | { type: "leave" };

async function upload(files: File[]): Promise<string[]> {
  const out: string[] = [];
  for (const f of files) {
    const res = await fetch(`/api/deneb/drop?name=${encodeURIComponent(f.name)}`, { method: "POST", headers: { "content-type": "application/octet-stream", "x-altair": "1" }, credentials: "same-origin", body: f });
    const j = (await res.json()) as { paths?: string[]; error?: string };
    if (!res.ok) throw j.error ?? `${res.status}`;
    out.push(...(j.paths ?? []));
  }
  return out;
}

export function getCurrentWebview() {
  return {
    async onDragDropEvent(handler: (e: { payload: DragDrop }) => void): Promise<() => void> {
      const pos = (e: DragEvent) => ({ x: e.clientX, y: e.clientY });
      const enter = (e: DragEvent) => {
        if (!e.dataTransfer?.types.includes("Files")) return;
        e.preventDefault();
        handler({ payload: { type: "enter", paths: [], position: pos(e) } });
      };
      const over = (e: DragEvent) => {
        if (!e.dataTransfer?.types.includes("Files")) return;
        e.preventDefault();
        handler({ payload: { type: "over", position: pos(e) } });
      };
      const leave = (e: DragEvent) => {
        // 子の要素へ移っただけのときは知らせない
        if (e.relatedTarget) return;
        handler({ payload: { type: "leave" } });
      };
      const drop = (e: DragEvent) => {
        const files = Array.from(e.dataTransfer?.files ?? []);
        if (files.length === 0) return;
        e.preventDefault();
        const at = pos(e);
        void upload(files)
          .then((paths) => handler({ payload: { type: "drop", paths, position: at } }))
          .catch(() => handler({ payload: { type: "leave" } }));
      };
      window.addEventListener("dragenter", enter);
      window.addEventListener("dragover", over);
      window.addEventListener("dragleave", leave);
      window.addEventListener("drop", drop);
      return () => {
        window.removeEventListener("dragenter", enter);
        window.removeEventListener("dragover", over);
        window.removeEventListener("dragleave", leave);
        window.removeEventListener("drop", drop);
      };
    },
  };
}
