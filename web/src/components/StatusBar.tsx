// PC の窓のいちばん下の状態の帯：Vega とのつながり、OpenCode の様子、DeepSeek の時間帯。
import { useEffect, useState } from "react";
import { deepseekBand, whenLabel } from "../lib/format";
import { useLive } from "../lib/live";

/** この時間より前に使った端末は「つながっていない」とみなす */

export function StatusBar() {
  const { agent } = useLive();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 30000);
    return () => window.clearInterval(id);
  }, []);

  const band = deepseekBand(now);
  const state = agent?.status.state ?? "stopped";
  const agentText = { stopped: "OpenCode 止めています（頼むと起動します）", starting: "OpenCode 起動しています", running: "OpenCode 動いています", failed: "OpenCode 起動できません" }[state];

  return (
    <footer className="statusbar">
      <span className="sb-item" title={agent?.status.message}>
        <span className={`sb-dot ${state === "running" ? "good" : state === "failed" ? "bad" : "off"}`} aria-hidden="true" />
        {agentText}
      </span>
      <span className="sb-item right">
        DeepSeek は{band.peak ? "混む時間帯" : "空き時間帯"}（{whenLabel(band.untilMs, now)} まで）
      </span>
    </footer>
  );
}
