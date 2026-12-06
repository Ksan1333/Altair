// フォルダーを選んで頼んだ作業の、終わったあとのこと（2026-12-06。crates/altair-core/src/work/folder.rs）。
// 写しの作業を反映したら「元に戻す」。終わったら、仮の登録を残すか消すかを聞く。PC の窓だけ操作できる。
import { useState } from "react";
import { api } from "../lib/api";
import { useLive } from "../lib/live";
import type { TaskDetail } from "../lib/types";
import { useToast } from "./Toast";

const FINISHED = ["done", "failed", "canceled"];

export function FolderCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const live = useLive();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [settled, setSettled] = useState(false);
  const f = task.folder;
  if (!f) return null;
  const rec = f.record;
  const finished = FINISHED.includes(task.status);
  const post = (path: string, body: unknown, ok: string, after?: () => void) => {
    setBusy(true);
    api(path, { method: "POST", body })
      .then(() => {
        toast({ text: ok });
        after?.();
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  const count = rec ? rec.modified.length + rec.added.length + rec.deleted.length : 0;
  return (
    <section className="approval folder-card" aria-label="フォルダーの作業">
      <div className="approval-head">
        <span className="approval-tag">{f.kind === "copy" ? "フォルダーの写しで作業" : "仮に登録したリポジトリ"}</span>
      </div>
      <p className="sub">
        元のフォルダー：<code>{f.source}</code>
      </p>
      {rec && (
        <p className="approval-q">
          {rec.undoneMs
            ? `反映した ${count} 件を、控えから元に戻しました。`
            : `元のフォルダーに ${count} 件を反映しました（書き換え ${rec.modified.length}・追加 ${rec.added.length}・削除 ${rec.deleted.length}）。`}
        </p>
      )}
      {live.vega ? (
        (rec && !rec.undoneMs) || (finished && !settled) ? <p className="sub">元に戻す・登録を片づけるのは、PC の窓からだけです。</p> : null
      ) : (
        <div className="approval-actions">
          {rec && !rec.undoneMs && (
            <button type="button" className="btn" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/folder/undo`, {}, "元に戻しました")}>
              元に戻す
            </button>
          )}
          {finished && !settled && task.repoId && f.kind === "git" && (
            <>
              <span className="sub">終わりました。このフォルダーの登録を残しますか？</span>
              <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/folders/${task.repoId}`, { keep: true }, "登録を残しました", () => setSettled(true))}>
                登録を残す
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => post(`/api/folders/${task.repoId}`, { keep: false }, "登録を消しました", () => setSettled(true))}>
                消す
              </button>
            </>
          )}
          {finished && !settled && task.repoId && f.kind === "copy" && (
            <button type="button" className="btn" disabled={busy} onClick={() => post(`/api/folders/${task.repoId}`, { keep: false }, "写しの登録を片づけました", () => setSettled(true))}>
              写しの登録を片づける
            </button>
          )}
        </div>
      )}
    </section>
  );
}
