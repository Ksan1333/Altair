// サイドバーのいちばん下のブラックホール（design-system.md の「ブラックホール」）。押すと、ブラックホールの向こうの歪んだ宇宙を
// 画面いっぱいに開いて、その先の Deneb（完全ローカルの会話。2026-12-07 に統合）へ移る。PC の窓だけ（Vega には出さない）。
// 鍵の置き場は、2026-12-07 から設定の「鍵の置き場」の節（KeysSettings。ただの置き場）。
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { api } from "../lib/api";
import { startVoid } from "../lib/blackhole";
import { useLive } from "../lib/live";
import { useToast } from "./Toast";

/** 小さなブラックホール（押せる）。黒い円・光子の輪・回る円盤の線 */
function drawMini(c: HTMLCanvasElement, t: number) {
  const g = c.getContext("2d");
  if (!g) return;
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const size = c.clientWidth || 56;
  if (c.width !== Math.round(size * dpr)) {
    c.width = c.height = Math.round(size * dpr);
  }
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, size, size);
  const cs = getComputedStyle(c);
  const ring = cs.getPropertyValue("--void-ring").trim() || "#F2E4C6";
  const base = cs.getPropertyValue("--void-base").trim() || "#02030A";
  const r = size / 2;
  const s = size * 0.2;
  g.fillStyle = base;
  g.beginPath();
  g.arc(r, r, r - 1, 0, Math.PI * 2);
  g.fill();
  g.strokeStyle = ring;
  g.lineWidth = 1.5;
  g.globalAlpha = 0.95;
  g.beginPath();
  g.arc(r, r, s * 1.05, 0, Math.PI * 2);
  g.stroke();
  g.save();
  g.translate(r, r);
  g.rotate(-0.25);
  g.lineWidth = 1;
  for (let k = 0; k < 3; k++) {
    g.globalAlpha = 0.8 - k * 0.2;
    g.setLineDash([6 + k * 2, 4 + k]);
    g.lineDashOffset = -t * 12 * (1 + k * 0.3);
    g.beginPath();
    g.ellipse(0, 0, s * (1.7 + k * 0.35), s * (0.35 + k * 0.06), 0, 0, Math.PI * 2);
    g.stroke();
  }
  g.globalAlpha = 0.6;
  g.setLineDash([5, 4]);
  g.lineDashOffset = t * 10;
  g.beginPath();
  g.ellipse(0, 0, s * 1.3, s * 1.22, 0, Math.PI, Math.PI * 2);
  g.stroke();
  g.restore();
  // 黒い影を、円盤の上から重ねて手前の線だけ残す
  g.fillStyle = base;
  g.globalAlpha = 1;
  g.setLineDash([]);
  g.beginPath();
  g.arc(r, r, s, Math.PI * 1.02, Math.PI * 1.98);
  g.fill();
}

export function BlackHole() {
  const live = useLive();
  const [from, setFrom] = useState<{ x: number; y: number } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const mini = useRef<HTMLCanvasElement>(null);
  const motion = live.look.motion;

  // 小さなブラックホールの円盤をゆっくり回す
  useEffect(() => {
    const c = mini.current;
    if (!c) return;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (!motion || reduce) {
      drawMini(c, 0);
      return;
    }
    let raf = 0;
    let last = 0;
    const t0 = performance.now();
    const loop = (now: number) => {
      raf = requestAnimationFrame(loop);
      if (document.hidden || now - last < 50) return;
      last = now;
      drawMini(c, (now - t0) / 1000);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [motion]);

  // 押したら向こうの宇宙を開き、開き終わったら Deneb のページへ（動きを止めている設定ならすぐ）
  const enter = () => {
    const reduce = !motion || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (reduce) {
      window.location.assign("/deneb/");
      return;
    }
    // 宇宙はブラックホールの中心から広げる（行の真ん中からではなく）
    const r = (button.current?.querySelector(".blackhole") ?? button.current)?.getBoundingClientRect();
    setFrom(r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : { x: 0, y: window.innerHeight });
    window.setTimeout(() => window.location.assign("/deneb/"), 900);
  };

  // 2026-12-07：行のどこ（字・横の空き）を押しても開く（ユーザーの希望「文字や横どこタップしても反応するように」）
  return (
    <>
      <button ref={button} type="button" className="nav-deneb" onClick={enter} aria-label="Deneb を開く（完全ローカルの会話）" title="Deneb（完全ローカルの会話）">
        <span className="blackhole" aria-hidden="true">
          <canvas ref={mini} />
        </span>
        <span className="nav-label">Deneb</span>
      </button>
      {from && <VoidView from={from} moving={motion} />}
    </>
  );
}

/** 向こうの宇宙（Deneb へ移るまでの短い間だけ出す） */
function VoidView({ from, moving }: { from: { x: number; y: number }; moving: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!canvas.current) return;
    const h = startVoid(canvas.current, moving);
    return () => h.stop();
  }, [moving]);
  return (
    <div className="void" role="status" aria-label="Deneb へ移っています" style={{ "--from-x": `${from.x}px`, "--from-y": `${from.y}px` } as CSSProperties}>
      <canvas ref={canvas} className="void-canvas" aria-hidden="true" />
    </div>
  );
}

interface KeyInfo {
  name: string;
  label: string;
  hint: string;
  url: string;
  set: boolean;
}

/** 設定の「鍵の置き場」：入れた鍵は二度と出てこない（画面にも出さない）。入れる・消す・入っているかだけ。PC の窓だけ */
export function KeysSettings() {
  const owner = !useLive().vega;
  const [keys, setKeys] = useState<KeyInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const toast = useToast();

  useEffect(() => {
    if (!owner) return;
    api<{ keys: KeyInfo[] }>("/api/keys")
      .then((r) => setKeys(r.keys))
      .catch((e: Error) => setError(e.message));
  }, [owner]);

  if (!owner) {
    return <p className="sub">鍵を入れられるのは PC の窓からだけです。</p>;
  }

  const drop = async (k: KeyInfo, input: HTMLInputElement) => {
    const value = input.value;
    if (!value.trim()) return;
    try {
      await api(`/api/keys/${k.name}`, { method: "PUT", body: { value } });
      input.value = "";
      setKeys((ks) => ks?.map((x) => (x.name === k.name ? { ...x, set: true } : x)) ?? ks);
      toast({ text: `${k.label}を入れました` });
    } catch (e) {
      toast({ text: (e as Error).message });
    }
  };

  const [preparing, setPreparing] = useState(false);
  const prepareWorkUser = async () => {
    setPreparing(true);
    try {
      const r = await api<{ user: string; made: string }>("/api/work-user/setup", { method: "POST", body: {} });
      setKeys((ks) => ks?.map((x) => (x.name === "work-user" ? { ...x, set: true } : x)) ?? ks);
      toast({ text: `作業用ユーザー（${r.user}）を${r.made === "created" ? "作りました" : "用意し直しました"}。トレイから Altair を終了して起動し直すと使い始めます` });
    } catch (e) {
      toast({ text: (e as Error).message });
    } finally {
      setPreparing(false);
    }
  };

  const remove = async (k: KeyInfo) => {
    try {
      await api(`/api/keys/${k.name}`, { method: "DELETE" });
      setKeys((ks) => ks?.map((x) => (x.name === k.name ? { ...x, set: false } : x)) ?? ks);
      toast({ text: `${k.label}を消しました` });
    } catch (e) {
      toast({ text: (e as Error).message });
    }
  };

  return (
    <div className="vault">
      <p className="sub">API の鍵は Windows の資格情報マネージャーに入れます。入れた鍵は二度と出てきません（画面にも出しません）。Altair がモデルを呼ぶときだけ、中で使います。</p>
      {error && <p className="error">{error}</p>}
      <ul>
        {keys?.map((k) => (
          <li key={k.name}>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                const input = e.currentTarget.elements.namedItem("value") as HTMLInputElement;
                void drop(k, input);
              }}
            >
              <div className="vault-head">
                <label htmlFor={`key-${k.name}`}>{k.label}</label>
                <span className={k.set ? "vault-set" : "vault-unset"}>{k.set ? "入っています" : "まだ"}</span>
              </div>
              <p className="vault-hint">
                {k.hint}
                {k.url && (
                  <>
                    {" "}
                    <a href={k.url} target="_blank" rel="noreferrer">
                      {k.set ? "サイトで入れ替える" : "サイトで鍵を作る"}
                    </a>
                  </>
                )}
              </p>
              <div className="vault-row">
                <input id={`key-${k.name}`} name="value" type="password" autoComplete="off" spellCheck={false} placeholder={k.set ? "入れ直すときだけ貼る" : "ここに貼る"} />
                <button type="submit" className="btn primary">入れる</button>
                {k.set && (
                  <button type="button" className="btn" onClick={() => void remove(k)}>
                    消す
                  </button>
                )}
              </div>
            </form>
            {k.name === "work-user" && (
              <div className="vault-auto">
                <p className="vault-hint">合言葉を覚えなくても、Altair が用意できます。押すと Windows の「管理者として変更を許すか」が 1 回出るので「はい」を押してください。Altair が長い合言葉を作ってここに入れ、作業用ユーザーを作ります（あれば合言葉を入れ直します）。</p>
                <button type="button" className="btn" onClick={() => void prepareWorkUser()} disabled={preparing}>
                  {preparing ? "管理者の確認を待っています…" : "作業用ユーザーを用意する"}
                </button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
