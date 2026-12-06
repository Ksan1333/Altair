// 確認ダイアログ、1 行を入れてもらうダイアログ、短い知らせ（トースト）。
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "./Icon";

interface ConfirmOptions {
  title: string;
  body?: string;
  confirmLabel?: string;
  /** null ならキャンセルを出さない（お知らせ） */
  cancelLabel?: string | null;
  danger?: boolean;
}

interface PromptOptions {
  title: string;
  body?: string;
  /** 入力欄の名前 */
  label: string;
  initial?: string;
  placeholder?: string;
  confirmLabel?: string;
  /** 空では決められないようにする */
  required?: boolean;
  maxLength?: number;
}

interface Ui {
  confirm: (o: ConfirmOptions) => Promise<boolean>;
  /** 決めたら入力した文字、やめたら null */
  prompt: (o: PromptOptions) => Promise<string | null>;
  toast: (message: string, kind?: "info" | "error") => void;
}

const UiContext = createContext<Ui>({ confirm: async () => false, prompt: async () => null, toast: () => {} });

export const useUi = () => useContext(UiContext);

type Dialog =
  | (ConfirmOptions & { kind: "confirm"; resolve: (v: boolean) => void })
  | (PromptOptions & { kind: "prompt"; resolve: (v: string | null) => void });

export function UiProvider({ children }: { children: ReactNode }) {
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [value, setValue] = useState("");
  const [toast, setToast] = useState<{ message: string; kind: "info" | "error" } | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const okRef = useRef<HTMLButtonElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  // 閉じたら、開く前にフォーカスしていたところへ戻す
  const returnTo = useRef<HTMLElement | null>(null);

  const open = (d: Dialog) => {
    returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setDialog(d);
  };
  const confirm = useCallback((o: ConfirmOptions) => new Promise<boolean>((resolve) => open({ ...o, kind: "confirm", resolve })), []);
  const prompt = useCallback(
    (o: PromptOptions) =>
      new Promise<string | null>((resolve) => {
        setValue(o.initial ?? "");
        open({ ...o, kind: "prompt", resolve });
      }),
    [],
  );
  const showToast = useCallback((message: string, kind: "info" | "error" = "info") => {
    setToast({ message, kind });
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setToast(null), kind === "error" ? 8000 : 3500);
  }, []);

  const close = (ok: boolean) => {
    if (!dialog) return;
    if (dialog.kind === "confirm") dialog.resolve(ok);
    else dialog.resolve(ok ? value : null);
    setDialog(null);
    const back = returnTo.current;
    returnTo.current = null;
    // 閉じた後の描画を待ってから戻す（消えた要素なら何もしない）
    requestAnimationFrame(() => {
      if (back?.isConnected) back.focus();
    });
  };

  useEffect(() => {
    if (!dialog) return;
    if (dialog.kind === "prompt") {
      inputRef.current?.focus();
      inputRef.current?.select();
    } else okRef.current?.focus();
  }, [dialog]);

  const blocked = dialog?.kind === "prompt" && !!dialog.required && !value.trim();

  return (
    <UiContext.Provider value={{ confirm, prompt, toast: showToast }}>
      {children}
      {dialog && (
        <div
          className="modal-back"
          role="dialog"
          aria-modal="true"
          aria-label={dialog.title}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              close(false);
            }
          }}
        >
          <form
            className="modal"
            onSubmit={(e) => {
              e.preventDefault();
              if (!blocked) close(true);
            }}
          >
            <h2 className="modal-title">{dialog.title}</h2>
            {dialog.body && <div className="modal-body">{dialog.body}</div>}
            {dialog.kind === "prompt" && (
              <label className="field">
                <span className="label">{dialog.label}</span>
                <input
                  ref={inputRef}
                  className="input"
                  value={value}
                  placeholder={dialog.placeholder}
                  maxLength={dialog.maxLength}
                  autoComplete="off"
                  onChange={(e) => setValue(e.target.value)}
                />
              </label>
            )}
            <div className="modal-actions">
              {(dialog.kind === "prompt" || dialog.cancelLabel !== null) && (
                <button type="button" className="btn" onClick={() => close(false)}>
                  {(dialog.kind === "confirm" && dialog.cancelLabel) || "キャンセル"}
                </button>
              )}
              <button ref={okRef} type="submit" className={dialog.kind === "confirm" && dialog.danger ? "btn destructive" : "btn primary"} disabled={blocked}>
                {dialog.confirmLabel ?? "OK"}
              </button>
            </div>
          </form>
        </div>
      )}
      {toast && (
        <div className={`toast ${toast.kind}`} role="status" title="クリックで閉じる" onClick={() => setToast(null)}>
          <Icon name={toast.kind === "error" ? "error" : "checkCircle"} />
          <span>{toast.message}</span>
        </div>
      )}
    </UiContext.Provider>
  );
}
