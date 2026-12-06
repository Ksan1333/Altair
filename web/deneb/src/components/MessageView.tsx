// 1 件のメッセージの表示（Markdown、思考、統計、操作、添付、覚えたこと）。
// 応答の操作（コピー・再生成・Kilnへ送る）はアイコンにし、最後の応答のほかは、カーソルを乗せたときとフォーカスしたときだけ出す。
import { memo, useMemo, useState } from "react";
import type { AgentStep, Attachment, MemoryNote, PathMessage } from "../lib/api";
import { formatCount, formatDuration, splitThink } from "../lib/text";
import { AgentSteps } from "./AgentSteps";
import { AttachmentList, type AttachmentItem } from "./Attachments";
import { Icon } from "./Icon";
import { Markdown } from "./Markdown";

interface Props {
  message: PathMessage;
  /** 生成中の内容（あれば保存済みの内容の代わりに出す） */
  live?: { content: string; thinking: string; steps: AgentStep[] } | null;
  isLast: boolean;
  busy: boolean;
  flash: boolean;
  /** この応答の元の発言から覚えたこと */
  memories?: MemoryNote[];
  onRegenerate: (id: string) => void;
  onSwitch: (id: string) => void;
  onEdit: (m: PathMessage, text: string) => void;
  onSendToKiln: (text: string, m: PathMessage) => void;
  onOpenAttachment: (item: AttachmentItem) => void;
  onGoMemory: () => void;
  /** エージェントモードの許可待ちに答える */
  onApprove?: (stepId: string, allow: boolean) => void;
}

export function attachmentItems(list: Attachment[]): AttachmentItem[] {
  return list.map((a) => ({ key: a.id, id: a.id, kind: a.kind, name: a.name, size: a.size, thumb: a.thumb, chars: a.chars, mime: a.mime }));
}

export const MessageView = memo(function MessageView({
  message: m,
  live,
  isLast,
  busy,
  flash,
  memories,
  onRegenerate,
  onSwitch,
  onEdit,
  onSendToKiln,
  onOpenAttachment,
  onGoMemory,
  onApprove,
}: Props) {
  const [editing, setEditing] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const files = useMemo(() => attachmentItems(m.attachments ?? []), [m.attachments]);

  const branch = m.siblingCount > 1 && (
    <span className="branch" aria-label={`分岐 ${m.siblingIndex + 1} / ${m.siblingCount}`}>
      <button
        type="button"
        className="icon-btn small"
        disabled={busy || !m.prevSiblingId}
        aria-label="前の分岐"
        title="前の分岐"
        onClick={() => m.prevSiblingId && onSwitch(m.prevSiblingId)}
      >
        <Icon name="chevronLeft" />
      </button>
      <span className="branch-num">
        {m.siblingIndex + 1}/{m.siblingCount}
      </span>
      <button
        type="button"
        className="icon-btn small"
        disabled={busy || !m.nextSiblingId}
        aria-label="次の分岐"
        title="次の分岐"
        onClick={() => m.nextSiblingId && onSwitch(m.nextSiblingId)}
      >
        <Icon name="chevronRight" />
      </button>
    </span>
  );

  const flashClass = flash ? " flash" : "";
  const lastClass = isLast ? " last" : "";

  if (m.role === "user") {
    if (editing !== null) {
      return (
        <div className={`msg user editing${flashClass}`} data-mid={m.id}>
          <AttachmentList items={files} onOpen={onOpenAttachment} align="end" />
          <div className="edit-box">
            <textarea
              className="input"
              rows={Math.min(10, editing.split("\n").length + 1)}
              value={editing}
              autoFocus
              onChange={(e) => setEditing(e.target.value)}
              aria-label="発言を編集"
            />
            <div className="edit-actions">
              <span className="sub grow">
                編集すると、ここから新しい分岐になります（元の会話も残ります）
                {files.length > 0 && "。添付はそのまま引き継ぎます"}
              </span>
              <button type="button" className="btn small" onClick={() => setEditing(null)}>
                キャンセル
              </button>
              <button
                type="button"
                className="btn small primary"
                disabled={(!editing.trim() && files.length === 0) || busy}
                onClick={() => {
                  onEdit(m, editing);
                  setEditing(null);
                }}
              >
                送信
              </button>
            </div>
          </div>
        </div>
      );
    }
    return (
      <div className={`msg user${lastClass}${flashClass}`} data-mid={m.id}>
        <AttachmentList items={files} onOpen={onOpenAttachment} align="end" />
        {m.content && <div className="bubble">{m.content}</div>}
        <div className="msg-foot">
          <div className="msg-actions">
            {branch}
            <button
              type="button"
              className="icon-btn small"
              disabled={busy}
              aria-label="編集"
              title="編集（ここから新しい分岐になります）"
              onClick={() => setEditing(m.content)}
            >
              <Icon name="edit" />
            </button>
          </div>
        </div>
      </div>
    );
  }

  const raw = live ? live.content : m.content;
  const inline = splitThink(raw);
  const thinking = [live ? live.thinking : m.thinking ?? "", inline.thinking].filter(Boolean).join("\n");
  const answer = inline.answer;
  const streaming = !!live;
  const steps = live ? live.steps : m.steps ?? [];
  const lastStep = steps[steps.length - 1];
  // 道具を使っている間は、思考を開いたままにしない
  const thinkingNow = streaming && !answer && (!lastStep || lastStep.status === "done" || lastStep.status === "error" || lastStep.status === "denied");

  return (
    <div className={`msg assistant${lastClass}${flashClass}`} data-mid={m.id}>
      <div className="msg-head">
        <span className="msg-model">{m.model ?? "モデル不明"}</span>
      </div>
      {memories && memories.length > 0 && (
        <details className="memory-note">
          <summary>
            <Icon name="memory" />
            メモリを更新しました（{memories.length} 件）
            <Icon name="chevronRight" className="disclosure" />
          </summary>
          <ul>
            {memories.map((n) => (
              <li key={n.id}>{n.content}</li>
            ))}
          </ul>
          <button type="button" className="btn ghost small" onClick={onGoMemory}>
            メモリを管理
          </button>
        </details>
      )}
      {thinking && (
        <details className="thinking" open={thinkingNow || undefined}>
          <summary>
            <Icon name="chevronRight" className="disclosure" />
            <span className={thinkingNow ? "cursor" : undefined}>{thinkingNow ? "思考中" : "思考の過程"}</span>
          </summary>
          <pre>{thinking}</pre>
        </details>
      )}
      <AgentSteps steps={steps} onApprove={streaming ? onApprove : undefined} />
      {answer ? (
        <Markdown text={answer} streaming={streaming} onSendToKiln={streaming ? undefined : (t) => onSendToKiln(t, m)} />
      ) : (
        streaming &&
        !thinking &&
        (steps.length === 0 ? (
          <div className="sub cursor">モデルを読み込んで、入力を処理しています</div>
        ) : (
          thinkingNow && <div className="sub cursor">結果を読んで、次を考えています</div>
        ))
      )}
      {!streaming && (
        <div className="msg-foot">
          <div className="msg-actions">
            {branch}
            <button
              type="button"
              className="icon-btn small"
              aria-label={copied ? "コピーしました" : "コピー"}
              title={copied ? "コピーしました" : "コピー"}
              onClick={async () => {
                await navigator.clipboard.writeText(answer);
                setCopied(true);
                setTimeout(() => setCopied(false), 1500);
              }}
            >
              <Icon name={copied ? "check" : "copy"} />
            </button>
            {isLast && (
              <button type="button" className="icon-btn small" disabled={busy} aria-label="再生成" title="再生成（Ctrl+R）" onClick={() => onRegenerate(m.id)}>
                <Icon name="regenerate" />
              </button>
            )}
            <button
              type="button"
              className="icon-btn small"
              aria-label="Kilnへ送る"
              title="Kilnへ送る（応答の一部を選択してから押すと、その部分だけを送ります）"
              // 押したときに選択が外れないようにする
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onSendToKiln(window.getSelection()?.toString().trim() || answer, m)}
            >
              <Icon name="share" />
            </button>
          </div>
          <span className="msg-stats">
            {m.stopped && <span className="warn">途中で停止</span>}
            {m.tokensPerSec != null && m.tokensPerSec > 0 && <span>{m.tokensPerSec.toFixed(1)} tok/s</span>}
            {m.completionTokens != null && m.completionTokens > 0 && <span>{formatCount(m.completionTokens)} tok</span>}
            {m.durationMs != null && m.durationMs > 0 && <span>{formatDuration(m.durationMs)}</span>}
          </span>
        </div>
      )}
    </div>
  );
});
