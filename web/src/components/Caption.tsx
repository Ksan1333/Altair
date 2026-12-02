// 字幕：声のやりとりを吹き出しで出す（2026-12-01 ユーザーの希望「何を言っているか分かりにくい。文章を画面のどこかに出して」、
// 2026-12-03「キャラから吹き出しで出てる感じに。私も簡単なアイコン（〇）を左に置いて、会話してるみたいに。
// 発話が終わる前に字幕が消える→発話が終わったらに。お知らせや設定とかぶらないように。会話が 2 つくらい出るように」）。
// - Altair の吹き出しは右（右下のキャラクターの方へしっぽ）、自分の吹き出しは左の〇から
// - 直近の 2 往復（会話の記録から読む）と、いま作っている返事（アーティファクトの中身は出さない）
// - 出しておくのは、やりとりの間と、声が流れ終わるまで（口の動きの知らせから流し終わる時刻が分かる）
// - 開いている会話の画面では、会話の中に出るので出さない。押すとその会話を開く
import { useEffect, useRef, useState } from "react";
import { captionText } from "../lib/artifact";
import type { ChatMessage } from "../lib/chat";
import { useLive } from "../lib/live";
import { go } from "../lib/route";
import { useData } from "../lib/useData";
import { useVoice } from "../lib/voice";

/** 出す吹き出しの数（2 往復） */
const BUBBLES = 4;
/** 声が流れ終わってから消すまで */
const AFTER_MS = 400;

interface Bubble {
  who: "me" | "altair";
  text: string;
  key: string;
}

/** 会話の記録といま作っている返事から、出す吹き出しを決める（新しいものが下） */
export function bubblesOf(messages: ChatMessage[], partial: string, listening: boolean): Bubble[] {
  // 作業の報告（notice）は、最後に声で話した会話に足される。報告のときは報告とそれへの答えだけ、ふだんのやりとりのときは
  // 報告のあとのやりとりだけを出す（2026-12-02「報告するときに、前の関係ない会話の吹き出しが出る」。前は報告を除いていたので、
  // 報告の間にその会話の前のやりとりが出ていた）
  const kept = messages.filter((m) => m.status !== "error");
  const notice = kept.length > 0 && kept[kept.length - 1].status === "notice";
  let start = kept.length;
  while (start > 0 && (kept[start - 1].status === "notice") === notice) start--;
  const out: Bubble[] = kept
    .slice(start)
    .map((m) => ({ who: m.role === "user" ? ("me" as const) : ("altair" as const), text: captionText(m.text), key: String(m.id) }));
  const live = captionText(partial);
  if (live) {
    // 記録にもう入っている返事なら重ねない
    const last = out[out.length - 1];
    if (!(last && last.who === "altair" && last.text === live)) out.push({ who: "altair", text: live, key: "live" });
  }
  if (listening) out.push({ who: "me", text: "…", key: "listening" });
  return out.filter((b) => b.text).slice(-BUBBLES);
}

export function Caption({ openConversationId }: { openConversationId: string | null }) {
  const live = useLive();
  const v = useVoice();
  const [speakingUntil, setSpeakingUntil] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const conv = useRef<string | null>(null);
  if (v.conversationId) conv.current = v.conversationId;

  // 声が流れ終わる時刻（口の動きの知らせ：流し始める時刻・間隔・数）
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent).detail as { type: string; atMs?: number; stepMs?: number; levels?: number[]; state?: string } | null;
      if (d?.type === "mouth" && d.atMs != null && d.stepMs && d.levels) {
        const end = d.atMs + d.stepMs * d.levels.length;
        setSpeakingUntil((u) => Math.max(u, end));
      }
      // 割り込んで聞き始めたら、残りの声は流れない
      if (d?.type === "state" && (d.state === "listening" || d.state === "hearing")) setSpeakingUntil(0);
    };
    window.addEventListener("altair:voice", on);
    return () => window.removeEventListener("altair:voice", on);
  }, []);

  const active = v.state !== "idle";
  const speaking = now < speakingUntil + AFTER_MS;
  const shown = active || speaking || !!v.partial;
  // 流れ終わるまで時計を進める（流れ終わったら消す）
  useEffect(() => {
    if (!speaking && !active) return;
    const t = window.setInterval(() => setNow(Date.now()), 200);
    return () => window.clearInterval(t);
  }, [speaking, active]);
  useEffect(() => setNow(Date.now()), [speakingUntil]);

  const id = conv.current;
  const detail = useData<{ messages: ChatMessage[] }>(shown && id ? `/api/conversations/${id}` : null);
  const reload = detail.reload;
  useEffect(() => {
    if (shown && id) reload();
  }, [v.version, v.state, shown, id, reload]);

  if (!shown || (id != null && id === openConversationId)) return null;
  const list = bubblesOf(detail.data?.messages ?? [], v.partial, v.state === "listening" || v.state === "hearing");
  if (list.length === 0) return null;
  const open = () => id && go({ name: "chat", id });
  return (
    <div className={`vtalk${live.vega ? " vtalk-vega" : ""}`} role="status" aria-live="polite" aria-label="声のやりとり">
      <ol className="vtalk-list">
        {list.map((b) => (
          <li key={b.key} className={`vtalk-row vtalk-${b.who}`}>
            {b.who === "me" && <span className="vtalk-me-icon" aria-label="あなた" />}
            <button type="button" className="vtalk-bubble" onClick={open} disabled={!id} title={id ? "この会話を開く" : undefined}>
              {b.who === "altair" && <span className="vtalk-who">Altair</span>}
              <span className="vtalk-text">{b.text}</span>
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}
