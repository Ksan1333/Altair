// PC の窓のいちばん下の状態の帯：Vega とのつながり、OpenCode の様子、DeepSeek の時間帯。
import { useEffect, useState } from "react";
import { deepseekBand, whenLabel } from "../lib/format";
import { useLive } from "../lib/live";
import { routeHash } from "../lib/route";
import type { Device } from "../lib/types";
import { useData } from "../lib/useData";

/** この時間より前に使った端末は「つながっていない」とみなす */
const RECENT_MS = 10 * 60_000;

export function StatusBar() {
  const { agent } = useLive();
  const devices = useData<{ devices: Device[] }>("/api/devices", 30000);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 30000);
    return () => window.clearInterval(id);
  }, []);

  const list = devices.data?.devices ?? [];
  const recent = list.filter((d) => d.lastUsedMs !== null && now - d.lastUsedMs < RECENT_MS).length;
  const band = deepseekBand(now);
  const state = agent?.status.state ?? "stopped";
  const agentText = { stopped: "OpenCode 止めています（頼むと起動します）", starting: "OpenCode 起動しています", running: "OpenCode 動いています", failed: "OpenCode 起動できません" }[state];

  return (
    <footer className="statusbar">
      <a className={`sb-item link${recent ? "" : " off"}`} href={routeHash({ name: "settings", section: "devices" })} title="端末と Vega の設定を開く">
        <span className="link-mark" aria-hidden="true">
          <i className="a" />
          <i className="line" />
          <i className="v" />
        </span>
        {list.length === 0 ? "Vega とはまだペアリングしていません" : recent ? `Vega（スマホ ${recent} 台）とつながっています` : `Vega（${list.length} 台）は今つながっていません`}
      </a>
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
