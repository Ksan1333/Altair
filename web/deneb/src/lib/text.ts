// 表示まわりの小さな関数（Vitest で確かめる）。

/** 本文に混ざって届いた `<think>…</think>` を分ける。閉じていなければ思考の途中とみなす */
export function splitThink(text: string): { thinking: string; answer: string; open: boolean } {
  const thinking: string[] = [];
  let answer = "";
  let rest = text;
  for (;;) {
    const start = rest.indexOf("<think>");
    if (start < 0) {
      answer += rest;
      return { thinking: thinking.join("\n"), answer: answer.trimStart(), open: false };
    }
    answer += rest.slice(0, start);
    const after = rest.slice(start + "<think>".length);
    const end = after.indexOf("</think>");
    if (end < 0) {
      thinking.push(after);
      return { thinking: thinking.join("\n"), answer: answer.trimStart(), open: true };
    }
    thinking.push(after.slice(0, end));
    rest = after.slice(end + "</think>".length);
  }
}

export const SIDEBAR_MIN = 180;
export const SIDEBAR_MAX = 520;

/** サイドバーの幅を範囲に収める。数でないもの（保存値の破損など）は null */
export function clampSidebar(width: number): number | null {
  if (!Number.isFinite(width)) return null;
  return Math.round(Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, width)));
}

export function formatBytes(bytes: number): string {
  const gb = bytes / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  return `${Math.round(bytes / 1024 ** 2)} MB`;
}

export function formatCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(1)}秒`;
  return `${Math.floor(s / 60)}分${Math.round(s % 60)}秒`;
}

export function formatDate(ms: number): string {
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}/${p(d.getMonth() + 1)}/${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** ゴミ箱から消えるまでの日数 */
export function trashDaysLeft(deletedAt: number, now: number): number {
  return Math.max(0, Math.ceil(30 - (now - deletedAt) / 86_400_000));
}

/** コンテキスト残量（F-CHAT-09）。使用量は最新の応答の prompt + completion */
export function contextUsage(
  messages: { promptTokens: number | null; completionTokens: number | null }[],
): number | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.promptTokens) return m.promptTokens + (m.completionTokens ?? 0);
  }
  return null;
}

/**
 * 文章のトークン数の目安。正確な数はモデルにしか分からないので、警告にだけ使う。
 * 実測で日本語は 1 文字およそ 0.5 トークン、英数字はおよそ 0.3 トークン
 */
export function estimateTokens(text: string): number {
  let wide = 0;
  let narrow = 0;
  for (const ch of text) {
    if (ch.codePointAt(0)! > 0x2e7f) wide++;
    else narrow++;
  }
  return Math.ceil(wide * 0.5 + narrow * 0.3);
}

/** 数値の入力欄の文字列を、空なら null として読む */
export function parseOptionalNumber(text: string): number | null {
  const t = text.trim();
  if (t === "") return null;
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

/** タグの入力（読点・カンマ区切り）を分ける */
export function parseTags(text: string): string[] {
  return [...new Set(text.split(/[,、，\s]+/).map((t) => t.trim()).filter(Boolean))];
}

/** GPU への載り方の表し方。色は tone のクラス（good・warn・bad・sub）の点で出す */
export const FIT_VIEW: Record<string, { label: string; tone: string }> = {
  comfortable: { label: "快適", tone: "good" },
  tight: { label: "ぎりぎり", tone: "warn" },
  cpu_mix: { label: "CPU併用", tone: "warn" },
  impossible: { label: "不可", tone: "bad" },
  unknown: { label: "判定不可", tone: "sub" },
};

/**
 * 届いたトークンをまとめて渡す（SPEC §10: 16ms ごとにまとめて描画）。
 * `schedule` は requestAnimationFrame に相当する。
 */
export function createBatcher(flush: (text: string) => void, schedule: (cb: () => void) => void) {
  let buf = "";
  let pending = false;
  const run = () => {
    pending = false;
    if (!buf) return;
    const out = buf;
    buf = "";
    flush(out);
  };
  return {
    push(text: string) {
      buf += text;
      if (!pending) {
        pending = true;
        schedule(run);
      }
    },
    /** 待たずに今ある分を渡す（完了時に取りこぼさないため） */
    drain: run,
  };
}
