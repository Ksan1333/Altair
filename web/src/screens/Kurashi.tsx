// Kurashi（食事・運動の習慣の記録）。2026-12-07 に AWS の Web アプリから Altair に統合した。
// 画面は前の Kurashi のものをそのまま、内蔵サーバーの /kurashi/ を iframe で開く（あとで Vega からも同じページを開けるように）。
// まだ記録がなく、鍵の置き場に AWS の Kurashi の URL と合言葉があれば、上に「AWS の Kurashi から写す」を出す。
import { useRef, useState } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useData } from "../lib/useData";

interface Status {
  days: number;
  imported: { at: string; days: number; photos: number; lost: number } | null;
  remote: boolean;
}

/** at：日付（YYYY-MM-DD）ならその日の記録、guide・stats などならそのタブを開く（カレンダーから） */
export function KurashiScreen({ at }: { at?: string }) {
  const status = useData<Status>("/api/kurashi/status");
  const frame = useRef<HTMLIFrameElement>(null);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const s = status.data;
  const offer = s && s.remote && !s.imported;

  const importFromAws = () => {
    setBusy(true);
    api<{ days: number; photos: number; lost: number }>("/api/kurashi/import", { method: "POST" })
      .then((r) => {
        toast({ text: `AWS の Kurashi から ${r.days} 日分の記録と写真 ${r.photos} 枚を写しました${r.lost ? `（写せなかった写真 ${r.lost} 枚）` : ""}` });
        status.reload();
        frame.current?.contentWindow?.location.reload();
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => setBusy(false));
  };

  return (
    <div className="kurashi-page">
      {offer && (
        <div className="kurashi-import" role="status">
          <span>
            {s.days > 0
              ? `AWS の Kurashi の記録を写せます（この PC にはもう ${s.days} 日分あります。同じ日は AWS の記録で上書きします）。`
              : "AWS の Kurashi の記録と食事の写真を、この PC に写せます（一度だけ。AWS のほうは消しません）。"}
          </span>
          <button type="button" className="btn primary" disabled={busy} onClick={importFromAws}>
            {busy ? "写しています…" : "AWS の Kurashi から写す"}
          </button>
        </div>
      )}
      <iframe ref={frame} className="kurashi-frame" src={`/kurashi/${frameHash(at)}`} title="Kurashi" />
    </div>
  );
}

/** Kurashi の画面のハッシュ（日付は #today/日付、タブ名はそのまま） */
export function frameHash(at?: string): string {
  if (!at) return "";
  if (/^\d{4}-\d{2}-\d{2}$/.test(at)) return `#today/${at}`;
  return ["today", "stats", "chat", "guide", "settings"].includes(at) ? `#${at}` : "";
}
