// 自分で作る小さなアプリ（2026-12-08）：会話で作ったアーティファクトを「アプリとして保存」したものを並べ、枠で開く。
// アプリの中の window.altair.load()/save(obj) は、ここで postMessage を受けて /api/miniapps/{id}/data に取り次ぐ。
// 本体は crates/altair-core/src/miniapp.rs
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { go } from "../lib/route";
import { useData } from "../lib/useData";
import { Modal } from "./Modal";
import { useToast } from "./Toast";

export interface MiniApp {
  id: string;
  title: string;
  artifactId: string;
  conversationId: string;
  version: number;
}

/** アーティファクトを小さなアプリとして保存する */
export async function saveAsApp(artifactId: string, title: string): Promise<{ already?: boolean }> {
  return api<{ already?: boolean }>("/api/miniapps", { method: "POST", body: { artifactId, title } });
}

export function MiniAppList() {
  const toast = useToast();
  const d = useData<{ apps: MiniApp[] }>("/api/miniapps");
  const [open, setOpen] = useState<MiniApp | null>(null);
  const apps = d.data?.apps ?? [];
  const remove = (a: MiniApp) =>
    api(`/api/miniapps/${a.id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${a.title}」を消しました（元の会話のアーティファクトは残ります）` }))
      .catch((e) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(d.reload);
  return (
    <section className="app-group miniapps">
      <h2 className="miniapps-head">自分で作ったアプリ</h2>
      {apps.length === 0 ? (
        <p className="sub">会話で「〇〇のアプリを作って」と頼み、できたものの右上の「アプリとして保存」を押すと、ここに並びます。</p>
      ) : (
        <ul className="rows">
          {apps.map((a) => (
            <li key={a.id} className="miniapp-row">
              <button type="button" className="link strong" onClick={() => setOpen(a)}>
                {a.title}
              </button>
              <span className="sub">版 {a.version}</span>
              <span className="miniapp-acts">
                <button type="button" className="btn" onClick={() => setOpen(a)}>
                  開く
                </button>
                <button type="button" className="btn" onClick={() => go({ name: "chat", id: a.conversationId })}>
                  会話で直す
                </button>
                <button type="button" className="link danger" onClick={() => void remove(a)}>
                  消す
                </button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {open && <MiniAppView app={open} onClose={() => setOpen(null)} />}
    </section>
  );
}

function MiniAppView({ app, onClose }: { app: MiniApp; onClose: () => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const toast = useToast();
  useEffect(() => {
    const on = async (e: MessageEvent) => {
      // この枠の中からの頼みだけを受ける
      if (!frame.current || e.source !== frame.current.contentWindow) return;
      const m = e.data as { altair?: string; id?: number; data?: unknown };
      if (!m || typeof m.id !== "number" || (m.altair !== "load" && m.altair !== "save")) return;
      const reply = (body: Record<string, unknown>) => frame.current?.contentWindow?.postMessage({ altairReply: m.id, ...body }, "*");
      try {
        if (m.altair === "load") {
          const r = await api<{ data: unknown }>(`/api/miniapps/${app.id}/data`);
          reply({ data: r.data });
        } else {
          await api(`/api/miniapps/${app.id}/data`, { method: "PUT", body: { data: m.data ?? {} } });
          reply({ data: true });
        }
      } catch (err) {
        const text = err instanceof Error ? err.message : String(err);
        reply({ error: text });
        toast({ text });
      }
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, [app.id, toast]);
  return (
    <Modal title={app.title} onClose={onClose} wide>
      <iframe
        ref={frame}
        className="miniapp-frame"
        src={`/api/artifacts/${encodeURIComponent(app.artifactId)}/${app.version}/view?app=1`}
        sandbox="allow-scripts"
        title={app.title}
        referrerPolicy="no-referrer"
      />
    </Modal>
  );
}
