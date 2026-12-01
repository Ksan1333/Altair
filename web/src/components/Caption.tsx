// 字幕：Altair が声で言っていること（返事・作業の知らせ）を画面の下に出す（2026-12-01 ユーザーの希望
// 「何を言っているか分かりにくい。文章を画面のどこかに出してほしい」）。言い終わっても 8 秒は残し、押すとその会話を開く。
// 開いている会話の画面では、会話の中に出るので出さない。
import { useEffect, useState } from "react";
import { go } from "../lib/route";
import { useVoice } from "../lib/voice";

const LINGER_MS = 8_000;

export function Caption({ openConversationId }: { openConversationId: string | null }) {
  const v = useVoice();
  const [shown, setShown] = useState<{ text: string; conv: string | null } | null>(null);

  // 返事の文が来たら出す。聞き始めたら消す
  useEffect(() => {
    if (v.partial) setShown({ text: v.partial, conv: v.conversationId });
    else if (v.state === "listening" || v.state === "hearing") setShown(null);
  }, [v.partial, v.state, v.conversationId]);

  // 言い終わったら少し残して消す
  useEffect(() => {
    if (!shown || v.state !== "idle") return;
    const t = window.setTimeout(() => setShown(null), LINGER_MS);
    return () => window.clearTimeout(t);
  }, [shown, v.state]);

  if (!shown || (shown.conv != null && shown.conv === openConversationId)) return null;
  const open = () => shown.conv && go({ name: "chat", id: shown.conv });
  return (
    <div className="caption" role="status" aria-live="polite">
      <button type="button" className="caption-body" onClick={open} disabled={!shown.conv} title={shown.conv ? "この会話を開く" : undefined}>
        <span className="caption-who">Altair</span>
        <span className="caption-text">{shown.text}</span>
      </button>
    </div>
  );
}
