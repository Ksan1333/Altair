// 文字の入力の決まり（2026-12-08 から全部の画面で同じ）：Enter で送る、Shift+Enter で改行。
// 日本語の変換中の Enter（確定）では送らない
import type { KeyboardEvent } from "react";

export const SEND_HINT = "Enter で送る・Shift+Enter で改行";

/** 送る Enter か（Shift なし・変換中でない） */
export function isSendKey(e: KeyboardEvent): boolean {
  return e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing;
}
