// 設定の画面に現れるブラックホール（design-system.md の「ブラックホール」）。鍵の置き場：押すと、ブラックホールの向こうの歪んだ宇宙を
// 画面いっぱいに開き、API の鍵をそこへ落とす。入れた鍵は二度と出てこない。開いている間はセイレーンの歌を流す（設定の BGM が入っているときだけ。流す間は BGM を止める）。
// 閉じるのは「戻る」・Esc・もう一度ブラックホールの中心を押す。
import { useEffect, useRef, useState, type CSSProperties, type MouseEvent } from "react";
import { api } from "../lib/api";
import { startVoid, type VoidHandle } from "../lib/blackhole";
import { useLive } from "../lib/live";
import { Siren } from "../lib/siren";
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
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const mini = useRef<HTMLCanvasElement>(null);
  const from = useRef({ x: 0, y: 0 });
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

  const show = () => {
    const r = button.current?.getBoundingClientRect();
    if (r) from.current = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    setOpen(true);
  };
  const close = () => {
    setOpen(false);
    window.setTimeout(() => button.current?.focus(), 0);
  };

  return (
    <>
      <button ref={button} type="button" className="blackhole" onClick={show} aria-label="ブラックホールをのぞく" title="ブラックホールをのぞく">
        <canvas ref={mini} aria-hidden="true" />
      </button>
      {open && <VoidView onClose={close} from={from.current} moving={motion} sound={live.look.sound} volume={live.look.volume} owner={!live.vega} />}
    </>
  );
}

function VoidView({ onClose, from, moving, sound, volume, owner }: { onClose: () => void; from: { x: number; y: number }; moving: boolean; sound: boolean; volume: number; owner: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const handle = useRef<VoidHandle | null>(null);
  const back = useRef<HTMLButtonElement>(null);
  const vol = useRef(volume);
  vol.current = volume;

  useEffect(() => {
    if (!canvas.current) return;
    const h = startVoid(canvas.current, moving);
    handle.current = h;
    back.current?.focus();
    return () => {
      h.stop();
      handle.current = null;
    };
  }, [moving]);

  // 歌：流す間は BGM を止める（useAmbience が altair:siren を聞く）
  useEffect(() => {
    if (!sound || vol.current <= 0) return;
    const s = new Siren();
    s.play(vol.current);
    window.dispatchEvent(new CustomEvent("altair:siren", { detail: true }));
    return () => {
      s.stop();
      window.dispatchEvent(new CustomEvent("altair:siren", { detail: false }));
    };
  }, [sound]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  // 中心（影）を押しても閉じる
  const onCanvas = (e: MouseEvent<HTMLCanvasElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const d = Math.hypot(e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2);
    if (d < Math.min(r.width, r.height) * 0.16) onClose();
  };

  // 鍵を落とした所（画面の座標）から、光の粒を影へ
  const swallow = (el: Element) => {
    const c = canvas.current;
    if (!c) return;
    const a = el.getBoundingClientRect();
    const b = c.getBoundingClientRect();
    handle.current?.swallow(a.left + a.width / 2 - b.left, a.top + a.height / 2 - b.top);
  };

  return (
    <div
      className="void"
      role="dialog"
      aria-modal="true"
      aria-label="ブラックホールの向こう（鍵の置き場）"
      style={{ "--from-x": `${from.x}px`, "--from-y": `${from.y}px` } as CSSProperties}
    >
      <canvas ref={canvas} className="void-canvas" onClick={onCanvas} aria-hidden="true" />
      <KeyVault owner={owner} onSwallow={swallow} />
      <button ref={back} type="button" className="void-back" onClick={onClose}>
        戻る
      </button>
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

/** 鍵の置き場：入れた鍵は二度と出てこない（画面にも出さない）。入れる・消す・入っているかだけ */
function KeyVault({ owner, onSwallow }: { owner: boolean; onSwallow: (el: Element) => void }) {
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
    return (
      <section className="vault">
        <h2>鍵の置き場</h2>
        <p>Altair が使う API の鍵は、このブラックホールに落とします。入れた鍵は二度と出てきません。鍵を入れられるのは PC の窓からだけです。</p>
      </section>
    );
  }

  const drop = async (k: KeyInfo, input: HTMLInputElement) => {
    const value = input.value;
    if (!value.trim()) return;
    try {
      await api(`/api/keys/${k.name}`, { method: "PUT", body: { value } });
      onSwallow(input);
      input.value = "";
      setKeys((ks) => ks?.map((x) => (x.name === k.name ? { ...x, set: true } : x)) ?? ks);
      toast({ text: `${k.label}をブラックホールに落としました` });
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
    <section className="vault" aria-labelledby="vault-title">
      <h2 id="vault-title">鍵の置き場</h2>
      <p>API の鍵は、このブラックホールに落とします。入れた鍵は二度と出てきません（画面にも出しません）。Altair がモデルを呼ぶときだけ、Windows の資格情報マネージャーから中で使います。</p>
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
                <button type="submit">落とす</button>
                {k.set && (
                  <button type="button" onClick={() => void remove(k)}>
                    消す
                  </button>
                )}
              </div>
            </form>
            {k.name === "work-user" && (
              <div className="vault-auto">
                <p className="vault-hint">合言葉を覚えなくても、Altair が用意できます。押すと Windows の「管理者として変更を許すか」が 1 回出るので「はい」を押してください。Altair が長い合言葉を作ってここに入れ、作業用ユーザーを作ります（あれば合言葉を入れ直します）。</p>
                <button type="button" onClick={() => void prepareWorkUser()} disabled={preparing}>
                  {preparing ? "管理者の確認を待っています…" : "作業用ユーザーを用意する"}
                </button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
