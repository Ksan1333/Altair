// 添付の一覧（縮小画像とファイルの札）と、中身を大きく見る画面。
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatSize } from "../lib/attach";
import { formatCount } from "../lib/text";
import { Icon, type IconName } from "./Icon";

function kindIcon(a: { kind: "image" | "file"; name: string; mime?: string }): IconName {
  if (a.kind === "image") return "image";
  return a.mime === "application/pdf" || /\.pdf$/i.test(a.name) ? "pdf" : "file";
}

export interface AttachmentItem {
  key: string;
  kind: "image" | "file";
  name: string;
  size: number;
  thumb: string | null;
  /** ファイルの文字数 */
  chars?: number | null;
  /** 送る前の添付は中身を持っている */
  data?: string;
  mime?: string;
  /** 保存済みの添付の ID（中身はこれで取りに行く） */
  id?: string;
}

interface ListProps {
  items: AttachmentItem[];
  onOpen: (item: AttachmentItem) => void;
  onRemove?: (item: AttachmentItem) => void;
  /** 発言の吹き出しの中に出すとき（右寄せ） */
  align?: "start" | "end";
}

export function AttachmentList({ items, onOpen, onRemove, align = "start" }: ListProps) {
  if (items.length === 0) return null;
  return (
    <div className={`attach-list${align === "end" ? " end" : ""}`}>
      {items.map((a) => (
        <div key={a.key} className={`attach-item ${a.kind}`}>
          <button
            type="button"
            className={a.kind === "image" && a.thumb ? "attach-open thumb" : "attach-open"}
            title={a.kind === "image" ? `${a.name}（クリックで拡大）` : `${a.name}（クリックで中身を表示）`}
            onClick={() => onOpen(a)}
          >
            {a.kind === "image" && a.thumb ? (
              <img src={a.thumb} alt={a.name} />
            ) : (
              <>
                <Icon name={kindIcon(a)} className="attach-icon" />
                <span className="attach-text">
                  <span className="attach-name">{a.name}</span>
                  <span className="attach-meta">
                    {formatSize(a.size)}
                    {a.chars != null && ` · ${formatCount(a.chars)}字`}
                  </span>
                </span>
              </>
            )}
          </button>
          {onRemove && (
            <button type="button" className="attach-remove" aria-label={`${a.name} を外す`} title="外す" onClick={() => onRemove(a)}>
              <Icon name="close" />
            </button>
          )}
        </div>
      ))}
    </div>
  );
}

/** 画像を大きく、ファイルなら取り出した文字を見せる */
export function AttachmentViewer({ item, onClose }: { item: AttachmentItem; onClose: () => void }) {
  const [data, setData] = useState<{ data: string; mime: string } | null>(item.data != null ? { data: item.data, mime: item.mime ?? "" } : null);
  const [error, setError] = useState<string | null>(null);
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    closeRef.current?.focus();
    if (data || !item.id) return;
    let alive = true;
    api
      .attachmentGet(item.id)
      .then((d) => alive && setData({ data: d.data, mime: d.mime }))
      .catch((e) => alive && setError(String(e)));
    return () => {
      alive = false;
    };
    // 開いたときに 1 回だけ読む
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div
      className="modal-back"
      role="dialog"
      aria-modal="true"
      aria-label={item.name}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className={`modal viewer ${item.kind}`}>
        <div className="viewer-head">
          <Icon name={kindIcon(item)} className="viewer-kind" />
          <h2 className="viewer-title break">{item.name}</h2>
          <span className="sub">
            {formatSize(item.size)}
            {item.kind === "file" && data && ` · ${formatCount(data.data.length)}字`}
          </span>
          <button ref={closeRef} type="button" className="icon-btn" aria-label="閉じる" title="閉じる（Esc）" onClick={onClose}>
            <Icon name="close" />
          </button>
        </div>
        {error ? (
          <div className="bad">{error}</div>
        ) : !data ? (
          <div className="sub">読み込んでいます…</div>
        ) : item.kind === "image" ? (
          <img className="viewer-image" src={`data:${data.mime || "image/png"};base64,${data.data}`} alt={item.name} />
        ) : (
          <>
            <div className="sub">モデルにはこの文字を渡します。</div>
            <pre className="viewer-text">{data.data}</pre>
          </>
        )}
      </div>
    </div>
  );
}
