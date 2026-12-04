// 承認待ち（画面で唯一目立たせるもの）。PC はコマンドを文の中に、Vega は別の行の囲みに置く。
// 押すとすぐ画面から消し、6 秒の「元に戻す」が過ぎてから OpenCode に答えを返す。
import { useState } from "react";
import { api } from "../lib/api";
import { ago, approvalDetail, approvalQuestion, clock } from "../lib/format";
import { routeHash } from "../lib/route";
import type { Approval } from "../lib/types";
import { useToast } from "./Toast";

export function ApprovalCard({
  approval,
  taskTitle,
  repoName,
  vega,
  hidden,
  onHide,
  onDone,
  openLink = true,
}: {
  approval: Approval;
  taskTitle?: string;
  repoName?: string | null;
  vega: boolean;
  hidden: boolean;
  onHide: (id: number, hide: boolean) => void;
  onDone: () => void;
  openLink?: boolean;
}) {
  const toast = useToast();
  const [rejecting, setRejecting] = useState(false);
  const [reason, setReason] = useState("");
  if (hidden) return null;

  const detail = approvalDetail(approval.body);
  const answer = (reply: "once" | "always" | "reject") => {
    const message = reply === "reject" ? reason.trim() || undefined : undefined;
    onHide(approval.id, true);
    setRejecting(false);
    toast({
      text: reply === "once" ? "1 回だけ許しました" : reply === "always" ? "許しました。このリポジトリでは次から聞きません" : "断りました",
      undo: () => onHide(approval.id, false),
      done: () => {
        api(`/api/approvals/${approval.id}`, { method: "POST", body: { reply, message } })
          .catch((e: unknown) => {
            onHide(approval.id, false);
            toast({ text: e instanceof Error ? e.message : String(e) });
          })
          .finally(onDone);
      },
    });
  };

  const where = repoName ? `${repoName} で` : "";
  return (
    <section className="approval" aria-label="承認待ち">
      <div className="approval-head">
        <span className="approval-tag">承認待ち</span>
        <span className="sub">
          {clock(approval.createdMs)}（{ago(approval.createdMs)}）
        </span>
      </div>
      {vega || !detail ? (
        <>
          <p className="approval-q">
            {where}
            {approvalQuestion(approval.kind)}
          </p>
          {detail && <code className="approval-cmd block">{detail}</code>}
        </>
      ) : (
        <p className="approval-q">
          {where} <code className="approval-cmd">{detail}</code> を{approval.kind === "bash" ? "実行して" : "使って"}よいですか？
        </p>
      )}
      {typeof approval.body.danger === "string" && <p className="approval-danger">{approval.body.danger}</p>}
      {taskTitle && <p className="sub approval-why">作業「{taskTitle}」が求めています。</p>}
      {rejecting && (
        <label className="approval-reason">
          <span className="sub">断る理由（書かなくてもかまいません。書くとエージェントに伝わります）</span>
          <input value={reason} maxLength={500} onChange={(e) => setReason(e.target.value)} onKeyDown={(e) => e.key === "Enter" && answer("reject")} autoFocus />
        </label>
      )}
      <div className="approval-actions">
        {rejecting ? (
          <>
            <button type="button" className="btn danger" onClick={() => answer("reject")}>
              断る
            </button>
            <button type="button" className="btn" onClick={() => setRejecting(false)}>
              やめる
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn primary" onClick={() => answer("once")}>
              1 回だけ許す
            </button>
            {approval.kind === "bash" && approval.rememberable && (
              <button type="button" className="btn" title="このリポジトリでは、同じコマンドを次の作業から聞かずに許します（設定の「リポジトリ」で外せます）" onClick={() => answer("always")}>
                今後も許す
              </button>
            )}
            <button type="button" className="btn danger" onClick={() => setRejecting(true)}>
              断る
            </button>
          </>
        )}
        {openLink && approval.taskId && (
          <a className="approval-open" href={routeHash({ name: "work-detail", id: approval.taskId })}>
            作業を開く
          </a>
        )}
      </div>
    </section>
  );
}
