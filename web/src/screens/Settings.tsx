// 設定：見た目・声・端末と Vega・リポジトリ・エージェントを 1 ページに並べ、上の項目の名前で飛ぶ
// （2026-12-02 ユーザーの希望「設定が見にくい。1 ページにまとめるとか」）。項目ごとに枠で囲む（同じ日「どの設定か分かりにくい」）。
// 知らせは別の画面（#/notices。PC はサイドバーの左上のベルから）。Vega では声の項目を出さない（Vega の押して話すはやめた）。ペアリングの番号・tailscale serve・リポジトリの登録は PC の窓だけ。
import { useEffect, useRef, useState, type ComponentType, type FormEvent } from "react";
import { KeysSettings } from "../components/BlackHole";
import { useToast } from "../components/Toast";
import { api, type AppIcon, type HomeLook, type Look, type ThemeSetting } from "../lib/api";
import { ago } from "../lib/format";
import { useLive } from "../lib/live";
import { routeHash, type SettingsSection } from "../lib/route";
import type { Device, Fact, ModelInfo, Repo, TailscaleInfo } from "../lib/types";
import { useData } from "../lib/useData";
import { ReleaseSettings } from "./ReleaseSettings";
import { AskFirstSetting, StepsSettings } from "./StepsSettings";
import { UpdateSettings } from "./UpdateSettings";
import { VoiceSettingsView } from "./VoiceSettings";

const SECTIONS: { key: SettingsSection; label: string }[] = [
  { key: "look", label: "見た目" },
  { key: "voice", label: "声" },
  { key: "devices", label: "端末と Vega" },
  { key: "repos", label: "リポジトリ" },
  { key: "agent", label: "エージェント" },
  { key: "models", label: "モデル" },
  { key: "tools", label: "道具" },
  { key: "keys", label: "鍵の置き場" },
  { key: "tech", label: "技術" },
];

const BODIES: Record<SettingsSection, ComponentType> = {
  look: LookSettings,
  voice: VoiceSettingsView,
  devices: DeviceSettings,
  agent: AgentSettings,
  models: ModelSettings,
  tools: ToolsSettings,
  keys: KeysSettings,
  tech: TechSettings,
  repos: RepoSettings,
};

/** 項目の場所（ページの中の印） */
const anchor = (s: SettingsSection) => `set-${s}`;

export function Settings({ section }: { section?: SettingsSection }) {
  const live = useLive();
  // 鍵の置き場は PC の窓だけ（鍵を入れられるのは持ち主の窓から）
  const sections = live.vega ? SECTIONS.filter((s) => s.key !== "voice" && s.key !== "keys" && s.key !== "repos") : SECTIONS;
  const [current, setCurrent] = useState<SettingsSection>(section ?? "look");
  const jump = (s: SettingsSection) => document.getElementById(anchor(s))?.scrollIntoView({ block: "start", behavior: "smooth" });

  // #/settings/voice のように開いたら、その項目まで動かす（上の項目が読み込みで伸びるので、1 秒の間は合わせ直す）
  useEffect(() => {
    if (!section) return;
    setCurrent(section);
    const go = () => document.getElementById(anchor(section))?.scrollIntoView({ block: "start" });
    go();
    const timers = [150, 400, 900].map((ms) => window.setTimeout(go, ms));
    // 自分で動かし始めたら合わせ直さない
    const stop = () => timers.forEach((t) => window.clearTimeout(t));
    window.addEventListener("wheel", stop, { once: true });
    window.addEventListener("touchstart", stop, { once: true });
    window.addEventListener("keydown", stop, { once: true });
    return () => {
      stop();
      window.removeEventListener("wheel", stop);
      window.removeEventListener("touchstart", stop);
      window.removeEventListener("keydown", stop);
    };
  }, [section]);

  // 読んでいる項目を上の名前で示す
  useEffect(() => {
    const seen = new Map<string, boolean>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) seen.set(e.target.id, e.isIntersecting);
        const top = sections.find((s) => seen.get(anchor(s.key)));
        if (top) setCurrent(top.key);
      },
      { rootMargin: "0px 0px -70% 0px" },
    );
    for (const s of sections) {
      const el = document.getElementById(anchor(s.key));
      if (el) io.observe(el);
    }
    return () => io.disconnect();
  }, [live.vega]);

  return (
    <div className="page settings-page">
      <header className="page-head">
        <h1>設定</h1>
      </header>
      {/* PC は項目の名前を左に止めておく（動かしても見える。2026-12-02 ユーザーの希望「スクロールすると消える」） */}
      <aside className="settings-side">
      <nav className="tabs-inline settings-toc" aria-label="設定の項目">
        {sections.map((s) => (
          <a
            key={s.key}
            href={routeHash({ name: "settings", section: s.key })}
            className={s.key === current ? "on" : undefined}
            aria-current={s.key === current ? "location" : undefined}
            onClick={(e) => {
              e.preventDefault();
              history.replaceState(null, "", routeHash({ name: "settings", section: s.key }));
              setCurrent(s.key);
              jump(s.key);
            }}
          >
            {s.label}
          </a>
        ))}
      </nav>
      </aside>
      <div className="settings-body">
      {sections.map((s) => {
        const Body = BODIES[s.key];
        return (
          <section key={s.key} id={anchor(s.key)} className="settings-group" aria-labelledby={`h-${anchor(s.key)}`}>
            <h2 id={`h-${anchor(s.key)}`} className="group-title">
              {s.label}
            </h2>
            <Body />
          </section>
        );
      })}
      </div>
    </div>
  );
}

// リポジトリの登録と変更（PC の窓だけ）。2026-12-02 に作業の画面の下へ移したが、2026-12-07 に PC の作業の一覧の画面をやめたので設定に戻した
function RepoSettings() {
  return <RepoManager />;
}

// ---------- 技術 ----------
// 2026-12-07：サイドバーの持ち主のメニューをやめたので、技術の画面へはここから行く（ユーザーの希望「技術は設定のどこかに」）

function TechSettings() {
  return (
    <section className="section">
      <p className="sub">Altair がどんな仕組みで動いているか（この PC の中で動くもの・外へ出るもの・声・モデルの流れ）を図と文で見られます。</p>
      <a className="btn" href={routeHash({ name: "tech" })}>
        技術の画面を開く
      </a>
    </section>
  );
}

// ---------- 見た目 ----------

function LookSettings() {
  const live = useLive();
  const toast = useToast();
  const look = live.look;
  const [dark, setDark] = useState(() => window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true);
  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    const on = () => setDark(mq.matches);
    mq?.addEventListener("change", on);
    return () => mq?.removeEventListener("change", on);
  }, []);

  const save = (next: Look) => {
    const prev = look;
    live.setLook(next);
    api<Look>("/api/settings/look", { method: "PUT", body: next }).catch((e: unknown) => {
      live.setLook(prev);
      toast({ text: e instanceof Error ? e.message : String(e) });
    });
  };

  // 音量のつまみ：動かしている間は画面（音）にだけ当て、止まってから 400ms で保存する
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const saveSoon = (next: Look) => {
    live.setLook(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => save(next), 400);
  };

  const homes: { v: HomeLook; label: string; note: string }[] = [
    { v: "sky", label: "早見盤", note: "24 時間の円で、いつ何が動くかを見る" },
    { v: "simple", label: "シンプル", note: "作業と支出を一覧で見る。作業が多い日に向く" },
  ];
  const icons: { v: AppIcon; label: string; note: string }[] = [
    { v: "B", label: "B　A と V", note: "白い A と V に、星の色の点" },
    { v: "A", label: "A　七夕の二つ星", note: "天の川をはさんで、金の彦星と青の織姫" },
    { v: "C", label: "C　星図", note: "明るい地に朱の星と星座の線" },
  ];
  const themes: { v: ThemeSetting; label: string }[] = [
    { v: "system", label: `${live.vega ? "端末" : "Windows"}に合わせる（今は${dark ? "暗い" : "明るい"}）` },
    { v: "dark", label: "暗い" },
    { v: "light", label: "明るい" },
  ];
  return (
    <>
      <section className="section" aria-labelledby="h-home">
        <h3 id="h-home">ホームの見た目</h3>
        <p className="sub">どちらでも、承認・作業・支出の中身と操作は同じです。</p>
        <div className="choices two" role="radiogroup" aria-labelledby="h-home">
          {homes.map((h) => (
            <label key={h.v} className={`choice${look.home === h.v ? " on" : ""}`}>
              <input type="radio" name="home" checked={look.home === h.v} onChange={() => save({ ...look, home: h.v })} />
              <span className="choice-body">
                <span className="strong">
                  {h.label}
                  {h.v === "sky" && <span className="sub"> 既定</span>}
                </span>
                <span className="sub">{h.note}</span>
              </span>
            </label>
          ))}
        </div>
      </section>
      <section className="section" aria-labelledby="h-icon">
        <h3 id="h-icon">アイコン</h3>
        <p className="sub">窓・トレイと、Vega の画面とホーム画面のアイコンが変わります。差し色もアイコンの星の色に変わります。</p>
        <div className="choices three" role="radiogroup" aria-labelledby="h-icon">
          {icons.map((i) => (
            <label key={i.v} className={`choice col${look.icon === i.v ? " on" : ""}`}>
              <span className="choice-top">
                <input type="radio" name="icon" checked={look.icon === i.v} onChange={() => save({ ...look, icon: i.v })} />
                <span className="strong">
                  {i.label}
                  {i.v === "B" && <span className="sub"> 既定</span>}
                </span>
              </span>
              <span className="icon-pair" aria-hidden="true">
                <img src={`/icons/altair-${i.v.toLowerCase()}.svg`} width={48} height={48} alt="" />
                <img src={`/icons/vega-${i.v.toLowerCase()}-192.png`} width={48} height={48} alt="" />
              </span>
              <span className="sub">{i.note}</span>
            </label>
          ))}
        </div>
        <p className="sub">Vega のホーム画面のアイコンは、Chrome が確かめてから入れ替えます（すぐ変えたいときは、ホーム画面から消して足し直します）。</p>
      </section>
      <section className="section" aria-labelledby="h-theme">
        <h3 id="h-theme">明るさ</h3>
        <div className="radios" role="radiogroup" aria-labelledby="h-theme">
          {themes.map((t) => (
            <label key={t.v} className="radio">
              <input type="radio" name="theme" checked={look.theme === t.v} onChange={() => save({ ...look, theme: t.v })} />
              {t.label}
            </label>
          ))}
        </div>
      </section>
      <section className="section" aria-labelledby="h-cosmos">
        <h3 id="h-cosmos">背景と音</h3>
        <label className="radio">
          <input type="checkbox" checked={look.motion} onChange={(e) => save({ ...look, motion: e.target.checked })} />
          背景の宇宙をゆっくり動かす
        </label>
        <p className="sub">星のまたたきと星図の線です。切っても止まった絵は残ります。Windows・端末で「アニメーションを減らす」にしているときは動きません。</p>
        {!live.vega && (
          <>
            <label className="radio">
              <input type="checkbox" checked={look.sound} onChange={(e) => save({ ...look, sound: e.target.checked })} />
              窓が見えている間、宇宙の BGM を小さく流す
            </label>
            <label className="volume">
              <span>音量</span>
              <input
                type="range"
                min={0}
                max={100}
                step={5}
                value={look.volume}
                disabled={!look.sound}
                onChange={(e) => saveSoon({ ...look, volume: Number(e.target.value) })}
              />
              <span className="sub">{look.volume}</span>
            </label>
            <p className="sub">この場で作るオリジナルの音です。窓を最小化する・閉じると止まります。</p>
          </>
        )}
      </section>
    </>
  );
}

// ---------- 端末と Vega ----------

function DeviceSettings() {
  const live = useLive();
  const toast = useToast();
  const devices = useData<{ devices: Device[] }>("/api/devices", 10000);
  const [confirm, setConfirm] = useState<number | null>(null);
  const list = devices.data?.devices ?? [];

  const remove = (d: Device) =>
    api(`/api/devices/${d.id}`, { method: "DELETE" })
      .then(() => {
        toast({ text: `「${d.name}」を解除しました` });
        if (d.current) location.reload();
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => {
        setConfirm(null);
        devices.reload();
      });

  return (
    <>
      {!live.vega && <PairingCode onPaired={devices.reload} />}
      {!live.vega && <TailscaleBox />}
      <section className="section">
        <h3>つないでいる端末</h3>
        {list.length === 0 ? (
          <p className="sub">まだありません。</p>
        ) : (
          <ul className="rows">
            {list.map((d) => (
              <li key={d.id} className="device">
                <span className="row-main">
                  <span className="strong">
                    {d.name}
                    {d.current && <span className="sub">（この端末）</span>}
                  </span>
                  <span className="sub">{d.lastUsedMs ? `${ago(d.lastUsedMs)}に使いました` : "まだ使っていません"}</span>
                </span>
                {(!live.vega || d.current) &&
                  (confirm === d.id ? (
                    <span className="row-actions">
                      <button type="button" className="btn danger" onClick={() => void remove(d)}>
                        解除する
                      </button>
                      <button type="button" className="btn" onClick={() => setConfirm(null)}>
                        やめる
                      </button>
                    </span>
                  ) : (
                    <button type="button" className="btn" onClick={() => setConfirm(d.id)}>
                      解除
                    </button>
                  ))}
              </li>
            ))}
          </ul>
        )}
        <p className="sub">解除すると、その端末からはすぐ使えなくなります。もう一度使うときはペアリングし直します。</p>
      </section>
    </>
  );
}

function PairingCode({ onPaired }: { onPaired: () => void }) {
  const toast = useToast();
  const [code, setCode] = useState<{ code: string; expiresMs: number } | null>(null);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!code) return;
    const id = window.setInterval(() => {
      setNow(Date.now());
      onPaired();
    }, 1000);
    return () => window.clearInterval(id);
  }, [code, onPaired]);
  const left = code ? Math.max(0, Math.round((code.expiresMs - now) / 1000)) : 0;
  const start = () =>
    api<{ code: string; expiresMs: number }>("/api/pairing", { method: "POST" })
      .then((c) => {
        setCode(c);
        setNow(Date.now());
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }));
  const cancel = () => {
    setCode(null);
    void api("/api/pairing", { method: "DELETE" }).catch(() => {});
  };
  return (
    <section className="section">
      <h3>スマホとつなぐ（ペアリング）</h3>
      <p className="sub">スマホの Chrome で Vega を開き、ここに出る 6 桁の番号を入れます。番号は 5 分・1 回だけ使えます。</p>
      {code && left > 0 ? (
        <div className="pair-code">
          <span className="code" aria-label={`番号 ${code.code.split("").join(" ")}`}>
            {code.code.slice(0, 3)} {code.code.slice(3)}
          </span>
          <span className="sub">
            あと {Math.floor(left / 60)} 分 {left % 60} 秒
          </span>
          <button type="button" className="btn" onClick={cancel}>
            取り消す
          </button>
        </div>
      ) : (
        <button type="button" className="btn primary" onClick={() => void start()}>
          番号を出す
        </button>
      )}
    </section>
  );
}

function TailscaleBox() {
  const toast = useToast();
  const ts = useData<TailscaleInfo>("/api/tailscale");
  const [busy, setBusy] = useState(false);
  const t = ts.data;
  const serve = () => {
    setBusy(true);
    api("/api/tailscale/serve", { method: "POST" })
      .then(() => toast({ text: "8443 を Altair に向けました" }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => {
        setBusy(false);
        ts.reload();
      });
  };
  return (
    <section className="section">
      <h3>Vega の入り口（Tailscale）</h3>
      {!t ? (
        <p className="sub">{ts.error ? ts.error.message : "Tailscale の様子を読んでいます"}</p>
      ) : !t.installed ? (
        <p>Tailscale が入っていません。Vega は Tailscale を通してつなぎます（家の中でも）。</p>
      ) : !t.running ? (
        <p>Tailscale が止まっています。Tailscale にログインしてから、もう一度開いてください。</p>
      ) : (
        <>
          <dl className="facts">
            <dt>Vega の URL</dt>
            <dd>{t.url ? <code className="select">{t.url}</code> : "—"}</dd>
            <dt>8443 の転送</dt>
            <dd>{t.serve?.state === "ours" ? "Altair に向いています" : t.serve?.state === "other" ? `ほか（${t.serve.target}）に向いています` : "まだ設定していません"}</dd>
          </dl>
          {t.serve?.state !== "ours" && (
            <>
              <p className="sub">
                「設定する」は次のコマンドを動かします（管理者の権限は要りません）。
                {t.serve?.state === "other" && "8443 をほかのアプリが使っているので、Altair は変えません。"}
              </p>
              <code className="block">{t.command}</code>
              <button type="button" className="btn primary" disabled={busy || t.serve?.state === "other"} onClick={serve}>
                {busy ? "設定しています" : "設定する"}
              </button>
            </>
          )}
        </>
      )}
    </section>
  );
}

// ---------- リポジトリ ----------

const DESTINATIONS: { v: Repo["destination"]; label: string; note: string }[] = [
  { v: "local", label: "ローカルだけ", note: "外部の AI に送りません（仕事のコードはこれ）" },
  { v: "no_retention", label: "記録を残さない所だけ", note: "学習に使わず記録を残さない経路だけ（M2 から）" },
  { v: "open", label: "制限なし", note: "DeepSeek・Kimi にも送ります（自分の公開・個人のアプリ）" },
];

/** 登録したリポジトリと、登録・変更（2026-12-07 から設定の「リポジトリ」。その前は作業の画面の下の「登録・変更」） */
export function RepoManager({ onChanged }: { onChanged?: () => void }) {
  const live = useLive();
  const toast = useToast();
  const repos = useData<{ repos: Repo[] }>("/api/repos");
  const [confirm, setConfirm] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const list = repos.data?.repos ?? [];
  const editingRepo = list.find((r) => r.id === editing);
  const remove = (r: Repo) =>
    api(`/api/repos/${r.id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${r.name}」を外しました（フォルダーはそのままです）` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => {
        setConfirm(null);
        if (editing === r.id) setEditing(null);
        repos.reload();
        onChanged?.();
      });
  return (
    <>
      {live.vega && <p className="sub">リポジトリの登録と変更は、PC の Altair の窓から行います。</p>}
      <section className="section">
        <h3>登録したリポジトリ</h3>
        {list.length === 0 ? (
          <p className="sub">まだありません。</p>
        ) : (
          <ul className="rows">
            {list.map((r) => (
              <li key={r.id} className="device">
                <span className="row-main">
                  <span className="strong">{r.name}</span>
                  {!live.vega && <span className="sub path">{r.path}</span>}
                  <span className="sub">
                    送り先：{DESTINATIONS.find((d) => d.v === r.destination)?.label}　確認：{r.checkCommand ? <code>{r.checkCommand}</code> : "なし"}
                  </span>
                </span>
                {!live.vega && (
                  <span className="row-actions">
                    {confirm === r.id ? (
                      <>
                        <button type="button" className="btn danger" onClick={() => void remove(r)}>
                          外す
                        </button>
                        <button type="button" className="btn" onClick={() => setConfirm(null)}>
                          やめる
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="btn"
                          onClick={() => {
                            setConfirm(null);
                            setEditing(r.id);
                          }}
                        >
                          変更
                        </button>
                        <button type="button" className="btn" onClick={() => setConfirm(r.id)}>
                          外す
                        </button>
                      </>
                    )}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>
      {!live.vega && editingRepo && (
        <EditRepo
          key={editingRepo.id}
          repo={editingRepo}
          onCancel={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            repos.reload();
            onChanged?.();
          }}
        />
      )}
      {!live.vega && (
        <AddRepo
          onAdded={() => {
            repos.reload();
            onChanged?.();
          }}
        />
      )}
    </>
  );
}

/** 登録したリポジトリの名前・フォルダー・ブランチ・確認のコマンド・送り先を変える（持ち主の PC だけ） */
function EditRepo({ repo, onSaved, onCancel }: { repo: Repo; onSaved: () => void; onCancel: () => void }) {
  const toast = useToast();
  const [path, setPath] = useState(repo.path);
  const [name, setName] = useState(repo.name);
  const [branch, setBranch] = useState(repo.defaultBranch);
  const [check, setCheck] = useState(repo.checkCommand);
  const [dest, setDest] = useState<Repo["destination"]>(repo.destination);
  const [candidates, setCandidates] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const moved = path.trim() !== repo.path;

  // 別のフォルダーに移すとき：そのフォルダーを調べ、ブランチと確認のコマンドを入れ直す
  const look = async () => {
    setError("");
    try {
      const r = await api<Inspect>("/api/repos/inspect", { method: "POST", body: { path: path.trim() } });
      if (r.registered && r.registered !== repo.id) {
        setError("そのフォルダーはほかの登録で使っています");
        return;
      }
      setPath(r.path);
      setName(r.name);
      setBranch(r.defaultBranch);
      setCheck(r.checkCandidates[0] ?? "");
      setCandidates(r.checkCandidates);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      await api(`/api/repos/${repo.id}`, {
        method: "PUT",
        body: {
          path: path.trim(),
          name: name.trim(),
          defaultBranch: branch.trim(),
          checkCommand: check.trim(),
          allowCommands: repo.allowCommands,
          pushMode: repo.pushMode,
          destination: dest,
          showDiff: repo.showDiff,
          needsRelease: repo.needsRelease,
        },
      });
      toast({ text: `「${name.trim()}」に変更しました` });
      onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="section">
      <h3>「{repo.name}」を変更する</h3>
      <form className="form" onSubmit={save}>
        <div className="field">
          <span>フォルダー</span>
          <div className="inline-form">
            <input aria-label="リポジトリのフォルダー" className="grow mono" value={path} onChange={(e) => setPath(e.target.value)} />
            <button type="button" className="btn" disabled={!path.trim() || busy} onClick={() => void look()}>
              調べる
            </button>
          </div>
          {moved && <span className="sub">別のフォルダーに移すときは「調べる」でブランチと確認のコマンドを入れ直せます。</span>}
        </div>
        <label className="field">
          <span>名前</span>
          <input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
        </label>
        <label className="field">
          <span>既定のブランチ</span>
          <input value={branch} onChange={(e) => setBranch(e.target.value)} />
        </label>
        <label className="field">
          <span>確認のコマンド（作業の終わりに通るか確かめる）</span>
          <input value={check} list="edit-check-candidates" maxLength={200} onChange={(e) => setCheck(e.target.value)} className="mono" />
          <datalist id="edit-check-candidates">
            {candidates.map((c) => (
              <option key={c} value={c} />
            ))}
          </datalist>
        </label>
        <fieldset className="field">
          <legend>コードの送り先</legend>
          {DESTINATIONS.map((d) => (
            <label key={d.v} className="radio">
              <input type="radio" name="edit-dest" checked={dest === d.v} onChange={() => setDest(d.v)} />
              <span>
                {d.label}
                <span className="sub">　{d.note}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <div className="form-actions">
          <button type="submit" className="btn primary" disabled={busy || !path.trim() || !name.trim() || !branch.trim()}>
            {busy ? "変更しています…" : "変更する"}
          </button>
          <button type="button" className="btn" disabled={busy} onClick={onCancel}>
            やめる
          </button>
        </div>
      </form>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

interface Inspect {
  path: string;
  name: string;
  defaultBranch: string;
  checkCandidates: string[];
  registered: string | null;
}

interface GhRepo {
  name: string;
  fullName: string;
  private: boolean;
  description: string | null;
  path: string;
  local: boolean;
  registered: string | null;
}

function AddRepo({ onAdded }: { onAdded: () => void }) {
  const toast = useToast();
  const [path, setPath] = useState("");
  const [found, setFound] = useState<Inspect | null>(null);
  const [name, setName] = useState("");
  const [branch, setBranch] = useState("");
  const [check, setCheck] = useState("");
  const [dest, setDest] = useState<Repo["destination"]>("local");
  const [error, setError] = useState("");

  // GitHub の一覧（この PC の gh で読む）と、clone している名前
  const [gh, setGh] = useState<GhRepo[] | null>(null);
  const [ghLoading, setGhLoading] = useState(false);
  const [cloning, setCloning] = useState<string | null>(null);

  const loadGh = async () => {
    setError("");
    setGhLoading(true);
    try {
      setGh((await api<{ repos: GhRepo[] }>("/api/repos/github")).repos);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setGhLoading(false);
    }
  };

  // 1 回で登録する（2026-12-01 に「登録が面倒」と言われた）：手元になければ clone し、調べた候補をそのまま使う。
  // 自分の GitHub のリポジトリなので送り先は「制限なし」、push は「見てから」、確認のコマンドは見つかった最初のもの
  const quickAdd = async (r: GhRepo) => {
    setError("");
    setCloning(r.fullName);
    try {
      const p = r.local ? r.path : (await api<{ path: string }>("/api/repos/clone", { method: "POST", body: { fullName: r.fullName } })).path;
      const ins = await api<Inspect>("/api/repos/inspect", { method: "POST", body: { path: p } });
      if (!ins.registered) {
        const checkCommand = ins.checkCandidates[0] ?? "";
        await api("/api/repos", { method: "POST", body: { path: ins.path, name: ins.name, defaultBranch: ins.defaultBranch, checkCommand, allowCommands: [], pushMode: "review", destination: "open" } });
        toast({ text: checkCommand ? `「${ins.name}」を登録しました（確認：${checkCommand}）` : `「${ins.name}」を登録しました。確認のコマンドが見つからないので、取り込みはできません` });
      }
      setGh((list) => list?.map((x) => (x.fullName === r.fullName ? { ...x, local: true, registered: "yes" } : x)) ?? null);
      onAdded();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setCloning(null);
    }
  };

  const look = async (e: FormEvent) => {
    e.preventDefault();
    await inspectPath(path.trim());
  };

  const inspectPath = async (p: string) => {
    setError("");
    try {
      const r = await api<Inspect>("/api/repos/inspect", { method: "POST", body: { path: p } });
      if (r.registered) {
        setError("このリポジトリはもう登録してあります");
        return;
      }
      setFound(r);
      setName(r.name);
      setBranch(r.defaultBranch);
      setCheck(r.checkCandidates[0] ?? "");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (!found) return;
    setError("");
    try {
      await api("/api/repos", { method: "POST", body: { path: found.path, name: name.trim(), defaultBranch: branch.trim(), checkCommand: check.trim(), allowCommands: [], pushMode: "review", destination: dest } });
      toast({ text: `「${name.trim()}」を登録しました` });
      setFound(null);
      setPath("");
      onAdded();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <section className="section">
      <h3>リポジトリを登録する</h3>
      {!found ? (
        <form className="inline-form" onSubmit={look}>
          <input aria-label="リポジトリのフォルダー" className="grow" value={path} onChange={(e) => setPath(e.target.value)} placeholder="C:\Users\[名前]\Documents\[リポジトリ]" />
          <button type="submit" className="btn primary" disabled={!path.trim()}>
            調べる
          </button>
        </form>
      ) : null}
      {!found && (
        <div className="gh-pick">
          <h3>GitHub から選ぶ</h3>
          <p className="sub">
            この PC の GitHub CLI（gh）で自分のリポジトリの一覧を読み、押すだけで登録します（手元になければドキュメントの Claude フォルダーに clone してから）。送り先は「制限なし」、push は「見てから」、確認のコマンドは README などから見つけたものにします。違う形で登録したいときは、上にフォルダーを入れて「調べる」から。Altair は GitHub の鍵を持ちません。
          </p>
          {!gh ? (
            <button type="button" className="btn" disabled={ghLoading} onClick={() => void loadGh()}>
              {ghLoading ? "読んでいます…" : "GitHub の一覧を読む"}
            </button>
          ) : (
            <ul className="rows gh-rows">
              {gh.map((r) => (
                <li key={r.fullName} className="gh-row">
                  <div className="gh-name">
                    <span>
                      {r.name}
                      {r.private && <span className="sub">　非公開</span>}
                    </span>
                    {r.description && <span className="sub">{r.description}</span>}
                  </div>
                  {r.registered ? (
                    <span className="sub">登録してあります</span>
                  ) : (
                    <button type="button" className="btn" disabled={cloning !== null} onClick={() => void quickAdd(r)}>
                      {cloning === r.fullName ? (r.local ? "登録しています…" : "clone しています…") : r.local ? "登録する" : "clone して登録"}
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {found && (
        <form className="form" onSubmit={add}>
          <p className="sub path">{found.path}</p>
          <label className="field">
            <span>名前</span>
            <input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
          </label>
          <label className="field">
            <span>既定のブランチ</span>
            <input value={branch} onChange={(e) => setBranch(e.target.value)} />
          </label>
          <label className="field">
            <span>確認のコマンド（作業の終わりに通るか確かめる）</span>
            <input value={check} list="check-candidates" maxLength={200} onChange={(e) => setCheck(e.target.value)} className="mono" />
            <datalist id="check-candidates">
              {found.checkCandidates.map((c) => (
                <option key={c} value={c} />
              ))}
            </datalist>
          </label>
          <fieldset className="field">
            <legend>コードの送り先</legend>
            {DESTINATIONS.map((d) => (
              <label key={d.v} className="radio">
                <input type="radio" name="dest" checked={dest === d.v} onChange={() => setDest(d.v)} />
                <span>
                  {d.label}
                  <span className="sub">　{d.note}</span>
                </span>
              </label>
            ))}
          </fieldset>
          <div className="form-actions">
            <button type="submit" className="btn primary" disabled={!name.trim() || !branch.trim()}>
              登録する
            </button>
            <button type="button" className="btn" onClick={() => setFound(null)}>
              やめる
            </button>
          </div>
        </form>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

// ---------- エージェント ----------

function AgentSettings() {
  const live = useLive();
  const a = live.agent;
  const state = a?.status.state ?? "stopped";
  return (
    <>
      <section className="section">
        <h3>OpenCode</h3>
      <dl className="facts">
        <dt>版</dt>
        <dd>{a?.version ?? "—"}</dd>
        <dt>様子</dt>
        <dd>{{ stopped: "止めています（作業を頼むと起動します）", starting: "起動しています", running: "動いています", failed: "起動できません" }[state]}</dd>
        {a?.status.message && (
          <>
            <dt>理由</dt>
            <dd className="error">{a.status.message}</dd>
          </>
        )}
      </dl>
      <p className="sub">OpenCode には push・タグ・Release・Actions の操作をさせません。push は確認のコマンドが通ったあと Altair が行います（M2）。</p>
      </section>
      <AskFirstSetting />
      <StepsSettings />
      <UpdateSettings />
      {/* Release は PC の窓だけ（2026-12-06） */}
      {!live.vega && <ReleaseSettings />}
    </>
  );
}

// ---------- モデル（能力の表。docs/AI_SYSTEM.md 1・3 章） ----------

const SOURCE: Record<Fact<unknown>["source"], string> = {
  builtin: "既定の表",
  docs: "公式の文書",
  owner: "設定",
  provider: "Ollama が返した値",
  probe: "Altair が試した",
};

/** 道具の呼び出し：ある・ない・分からない（どこで確かめたか） */
function toolText(f: Fact<boolean>): string {
  if (f.value === null) return "道具の呼び出し：分かりません";
  return `道具の呼び出し：${f.value ? "できます" : "できません"}（${SOURCE[f.source]}）`;
}

function ModelSettings() {
  const live = useLive();
  const toast = useToast();
  const list = useData<{ models: ModelInfo[]; localContext: number; freeOnly: boolean }>("/api/models");
  const [busy, setBusy] = useState<string | null>(null);
  const models = list.data?.models ?? [];
  const cloud = models.filter((m) => m.caps.location === "cloud");
  const local = models.filter((m) => m.caps.location === "local");
  const run = async (key: string, path: string, body: unknown, done: (r: never) => string) => {
    setBusy(key);
    try {
      const r = await api<never>(path, { method: "POST", body });
      toast({ text: done(r) });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
      list.reload();
    }
  };
  const saveFreeOnly = async (v: boolean) => {
    setBusy("free-only");
    try {
      await api<{ freeOnly: boolean }>("/api/models/free-only", { method: "PUT", body: { freeOnly: v } });
      toast({ text: v ? "0 円のモデルだけで行うようにしました" : "0 円のモデルだけにするのをやめました" });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
      list.reload();
    }
  };
  const row = (m: ModelInfo) => (
    <li key={m.id} className="device">
      <span className="row-main">
        <span className="strong">{m.id}</span>
        <span className="sub">
          窓：{m.caps.contextTokens.value === null ? "分かりません" : `${m.caps.contextTokens.value.toLocaleString()} トークン`}
        </span>
        <span className="sub">{toolText(m.caps.toolCalling)}</span>
        <span className="sub">{m.task.ok ? "作業に使えます" : `作業には使いません（${m.task.reasons}）`}</span>
        {m.trainsOnInput && <span className="sub">入力が学習に使われ得るので、個人の話・外へ出さない会話には使いません</span>}
      </span>
      {!live.vega && m.probable && (
        <span className="row-actions">
          <button
            type="button"
            className="btn"
            disabled={busy !== null}
            onClick={() =>
              void run(m.id, "/api/models/probe", { model: m.id }, (r: { model: ModelInfo }) =>
                r.model.caps.toolCalling.value ? `${r.model.id} は道具を呼べました${r.model.task.ok ? "（作業の予備に使えます）" : ""}` : `${r.model.id} は道具を呼べませんでした（作業には使いません）`,
              )
            }
          >
            {busy === m.id ? "試しています" : "道具を試す"}
          </button>
        </span>
      )}
      {!live.vega && m.preparable && (
        <span className="row-actions">
          <button
            type="button"
            className="btn"
            disabled={busy !== null}
            onClick={() =>
              void run(m.id, "/api/models/local", { model: m.id.replace(/^local\//, "") }, (r: { model: ModelInfo; openCodeRestarted: boolean }) =>
                !r.model.task.ok
                  ? `${r.model.id} を作りましたが、作業には使えません（${r.model.task.reasons}）`
                  : r.openCodeRestarted
                    ? `${r.model.id} を作業に使えるようにしました`
                    : `${r.model.id} を作業に使えるようにしました（動いている作業が終わってから使えます）`,
              )
            }
          >
            {busy === m.id ? "準備しています" : "作業用に準備"}
          </button>
        </span>
      )}
    </li>
  );
  return (
    <>
      <section className="section">
        <h3>外のモデル</h3>
        <p className="sub">作業のモデルは Altair が決めます。分からない能力は使える扱いにしません。</p>
        {!live.vega && (
          <label className="radio">
            <input
              type="checkbox"
              checked={list.data?.freeOnly ?? false}
              disabled={busy !== null}
              onChange={(e) => void saveFreeOnly(e.target.checked)}
            />
            作業は 0 円のモデルだけで行う（ローカルのモデルを準備してください）
          </label>
        )}
        <p className="sub">入れると、送り先が「制限なし」のリポジトリでも、準備したローカルのモデルで作業します。使えるローカルのモデルがなければ作業は頼めません。</p>
        {cloud.length > 0 && <ul className="rows">{cloud.map(row)}</ul>}
      </section>
      <section className="section">
        <h3>この PC のモデル（Ollama）</h3>
        <p className="sub">
          送り先が「ローカルだけ」のリポジトリの作業と、ローカルのモデルを選んだ会話に使います。外へは送りません。Ollama の既定の窓では作業の指示が入りきらないので、作業に使うには「作業用に準備」で窓 {(list.data?.localContext ?? 32768).toLocaleString()} の Altair 用のモデルを作り、道具を呼べるか試します（初めは 1〜2 分かかります）。
        </p>
        {local.length === 0 ? <p className="sub">まだ読んでいません。Ollama が動いていれば「読み直す」で一覧を読みます。</p> : <ul className="rows">{local.map(row)}</ul>}
        {!live.vega && (
          <div className="form-actions">
            <button type="button" className="btn" disabled={busy !== null} onClick={() => void run("refresh", "/api/models/refresh", undefined, (r: { count: number }) => `Ollama のモデルを ${r.count} 個読みました`)}>
              {busy === "refresh" ? "読んでいます" : "読み直す"}
            </button>
          </div>
        )}
      </section>
    </>
  );
}

interface ToolInfo {
  name: string;
  summary: string;
  outbound: boolean;
  confirm: boolean;
  enabled: boolean;
}

function ToolsSettings() {
  const live = useLive();
  const toast = useToast();
  const list = useData<{ tools: ToolInfo[]; config?: ToolConfig }>("/api/tools");
  const [busy, setBusy] = useState<string | null>(null);
  const tools = list.data?.tools ?? [];
  const toggle = async (t: ToolInfo) => {
    setBusy(t.name);
    try {
      await api<{ tools: ToolInfo[] }>(`/api/tools/${encodeURIComponent(t.name)}`, {
        method: "PUT",
        body: { enabled: !t.enabled },
      });
      toast({ text: t.enabled ? `「${t.summary}」を外しました` : `「${t.summary}」を入れました` });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
      list.reload();
    }
  };
  return (
    <section className="section">
      <h3>会話で使う道具</h3>
      <p className="sub">
        会話のモデルに渡す道具です。外すと、その道具は会話で使えなくなります。外へ出る道具は、外へ出さない会話（ローカルだけ・Deneb）では渡しません。確認が要る道具は、実行の前に画面と声で確かめます。
      </p>
      {list.error && (
        <p className="error" role="alert">
          {list.error.message}
        </p>
      )}
      {!list.data ? (
        <p className="sub">読み込んでいます…</p>
      ) : tools.length === 0 ? (
        <p className="sub">道具はありません。</p>
      ) : (
        <ul className="rows">
          {tools.map((t) => (
            <li key={t.name} className="device">
              <span className="row-main">
                <span className="strong">{t.name}</span>
                <span className="sub">{t.summary}</span>
                <span className="sub">
                  {t.outbound ? "外へ出る" : "この PC の中で動く"}
                  {t.confirm ? "・確認が要る" : ""}
                </span>
              </span>
              <span className="row-actions">
                <button
                  type="button"
                  className={t.enabled ? "btn" : "btn primary"}
                  disabled={busy !== null || live.vega}
                  title={live.vega ? "道具の入切は PC の Altair の窓から行います" : undefined}
                  onClick={() => void toggle(t)}
                >
                  {busy === t.name ? "変えています" : t.enabled ? "外す" : "入れる"}
                </button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {live.vega && <p className="sub">道具の入切は PC の Altair の窓から行います。</p>}
      {list.data?.config && !live.vega && <ToolConfigForm key={JSON.stringify(list.data.config)} config={list.data.config} onSaved={list.reload} />}
    </section>
  );
}

interface ToolConfig {
  folders: string[];
  weatherPlace: string;
  weatherLat: number | null;
  weatherLon: number | null;
}

/** 道具の設定（T5）：file_find・file_read で探すフォルダーと、天気の場所。PC の窓だけ */
function ToolConfigForm({ config, onSaved }: { config: ToolConfig; onSaved: () => void }) {
  const toast = useToast();
  const [folders, setFolders] = useState(config.folders.join("\n"));
  const [place, setPlace] = useState(config.weatherPlace);
  const [lat, setLat] = useState(config.weatherLat?.toString() ?? "");
  const [lon, setLon] = useState(config.weatherLon?.toString() ?? "");
  const [busy, setBusy] = useState(false);
  const num = (v: string) => (v.trim() === "" ? null : Number(v));
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await api("/api/tools-config", {
        method: "PUT",
        body: { folders: folders.split("\n").map((x) => x.trim()).filter(Boolean), weatherPlace: place, weatherLat: num(lat), weatherLon: num(lon) },
      });
      toast({ text: "道具の設定を変えました" });
      onSaved();
    } catch (err) {
      toast({ text: err instanceof Error ? err.message : String(err) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="form" onSubmit={save}>
      <h3>道具の設定</h3>
      <label className="field">
        <span>ファイルを探すフォルダー（1 行に 1 つ。10 個まで）</span>
        <textarea className="mono" rows={3} value={folders} onChange={(e) => setFolders(e.target.value)} placeholder="C:\Users\[ユーザー名]\Documents\メモ" />
        <span className="sub">会話の file_find・file_read は、ここに入れたフォルダーの中だけを探して読みます。鍵らしいファイルは読みません。フォルダーを選ぶ作業で選べない場所（Windows・ユーザーのフォルダーの直下など）は入れられません。</span>
      </label>
      <label className="field">
        <span>天気の場所の名前</span>
        <input value={place} maxLength={40} onChange={(e) => setPlace(e.target.value)} placeholder="[地名]" />
      </label>
      <div className="field">
        <span>緯度と経度（天気の予報を取るのに Open-Meteo へ送るのはこの 2 つだけ）</span>
        <div className="inline-form">
          <input aria-label="緯度" inputMode="decimal" value={lat} onChange={(e) => setLat(e.target.value)} placeholder="緯度（例 35.68）" />
          <input aria-label="経度" inputMode="decimal" value={lon} onChange={(e) => setLon(e.target.value)} placeholder="経度（例 139.77）" />
        </div>
      </div>
      <p className="sub">予定（calendar）は、鍵の置き場に Google カレンダーの「iCal 形式の非公開アドレス」を入れると使えます。スクリプト（pc_script）は、毎回画面で中身を見て「実行する」を押したときだけ動きます（声だけでは動きません）。</p>
      <div className="form-actions">
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? "変えています…" : "道具の設定を変える"}
        </button>
      </div>
    </form>
  );
}
