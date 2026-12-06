// Tauri の @tauri-apps/api/event の代わり。Altair の内蔵サーバーの /api/deneb/events（SSE）を 1 本だけ開き、名前で配る。

type Handler = (e: { event: string; payload: unknown }) => void;
const handlers = new Map<string, Set<Handler>>();
let source: EventSource | null = null;

function ensure() {
  if (source) return;
  source = new EventSource("/api/deneb/events", { withCredentials: true });
  source.onmessage = (m) => {
    let e: { event: string; payload: unknown };
    try {
      e = JSON.parse(m.data);
    } catch {
      return;
    }
    handlers.get(e.event)?.forEach((h) => h(e));
  };
}

export type UnlistenFn = () => void;

export async function listen<T>(event: string, handler: (e: { event: string; payload: T }) => void): Promise<UnlistenFn> {
  ensure();
  const h = handler as Handler;
  if (!handlers.has(event)) handlers.set(event, new Set());
  handlers.get(event)!.add(h);
  return () => {
    handlers.get(event)?.delete(h);
  };
}
