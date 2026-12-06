// S-06 設定。
import { open, save } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useState } from "react";
import { useUi } from "../components/Modal";
import { PageHead, Section, SettingRow, SwitchRow } from "../components/Page";
import { api, onMoveCloseBlocked, type AppIcon, type AppStatus, type EngineInfo, type GpuStatus, type Layout, type ModelsDirInfo, type MoveProgress, type Settings, type Theme } from "../lib/api";
import { logoSrc, systemDark, useLook } from "../lib/look";
import { formatBytes } from "../lib/text";

interface Props {
  visible: boolean;
  settings: Settings;
  status: AppStatus | null;
  engine: EngineInfo | null;
  engineError: string | null;
  /** 必要なときに起動する設定で、まだ起動していない */
  engineIdle: boolean;
  onStartEngine: () => void;
  onSettings: (s: Settings) => Promise<void>;
  onRecheck: () => void;
  onStatusChanged: () => void;
}

function LockSection({ enabled, onChanged }: { enabled: boolean; onChanged: () => void }) {
  const { toast } = useUi();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const reset = () => {
    setCurrent("");
    setNext("");
    onChanged();
  };
  return (
    <Section title="起動ロック" actions={<span className={enabled ? "chip accent" : "chip"}>{enabled ? "オン" : "オフ"}</span>}>
      <div className="group">
        <SettingRow
          icon="lock"
          title={enabled ? "パスコードを変更・解除" : "パスコードを設定"}
          desc="起動時にパスコードを求めます。画面の鍵であり、データベースは暗号化されません（ファイルを直接開けば読めます）。パスコードを忘れても、データは残ります。"
          stack
        >
          <div className="row bottom">
            {enabled && (
              <label className="field">
                <span className="label">現在のパスコード</span>
                <input className="input" type="password" autoComplete="off" value={current} onChange={(e) => setCurrent(e.target.value)} />
              </label>
            )}
            <label className="field">
              <span className="label">新しいパスコード（4 文字以上）</span>
              <input className="input" type="password" autoComplete="off" value={next} onChange={(e) => setNext(e.target.value)} />
            </label>
            <button
              className="btn"
              disabled={next.length < 4}
              onClick={() =>
                api
                  .lockSet(enabled ? current : null, next)
                  .then(() => {
                    toast("パスコードを設定しました");
                    reset();
                  })
                  .catch((e) => toast(String(e), "error"))
              }
            >
              {enabled ? "変更" : "設定"}
            </button>
            {enabled && (
              <button
                className="btn danger"
                disabled={!current}
                onClick={() =>
                  api
                    .lockClear(current)
                    .then(() => {
                      toast("起動ロックを解除しました");
                      reset();
                    })
                    .catch((e) => toast(String(e), "error"))
                }
              >
                解除
              </button>
            )}
          </div>
        </SettingRow>
      </div>
    </Section>
  );
}

function moveLabel(p: MoveProgress): string {
  switch (p.phase) {
    case "stopping":
      return "Ollama を止めています…";
    case "copying":
      return `コピーしています… ${formatBytes(p.done)} / ${formatBytes(p.total)}`;
    case "starting":
      return "新しい保存先で Ollama を起動して確認しています…";
    case "cleaning":
      return "元のファイルを消しています…";
  }
}

function ModelsDirSection({ visible, onChanged }: { visible: boolean; onChanged: () => void }) {
  const { confirm, toast } = useUi();
  const [info, setInfo] = useState<ModelsDirInfo | null>(null);
  const [moveExisting, setMoveExisting] = useState(true);
  const [progress, setProgress] = useState<MoveProgress | null>(null);
  const refresh = useCallback(() => {
    api.modelsDirGet().then(setInfo).catch(() => setInfo(null));
  }, []);

  useEffect(() => {
    if (visible) refresh();
  }, [visible, refresh]);

  useEffect(
    () =>
      onMoveCloseBlocked(async () => {
        const quit = await confirm({
          title: "モデルを移動しています",
          body: "今閉じると移動は中断し、Ollama は止まったままになります（元のモデルは残ります。もう一度変更すると続きからコピーします）。終わるまで待つことをおすすめします。",
          confirmLabel: "それでも閉じる",
          cancelLabel: "待つ",
          danger: true,
        });
        if (quit) api.appForceQuit();
      }),
    [confirm],
  );

  async function change(path: string | null) {
    const size = info ? formatBytes(info.usedBytes) : "";
    const ok = await confirm({
      title: "モデルの保存先を変更しますか？",
      body: `${path ?? "既定の場所"} へ変更します。${moveExisting ? `今あるモデル（${size}）を移動します。` : "今あるモデルは移動せず、一覧に出なくなります（ファイルは残ります）。"}Ollama を一度止めるので、Basho など Ollama を使う他のアプリの処理も止まります。`,
      confirmLabel: "変更",
    });
    if (!ok) return;
    setProgress({ phase: "stopping" });
    try {
      const outcome = await api.modelsDirChange(path, moveExisting, setProgress);
      if (outcome.kind === "done") {
        toast("モデルの保存先を変更しました");
      } else {
        setProgress(null);
        await confirm({
          title: "Ollama アプリの設定も変えてください",
          body: [
            "Ollama アプリが自分の設定で、別の場所のモデルを読んでいます。Deneb からはこの設定を変えられません。",
            "",
            "1. タスクバーの Ollama のアイコンを右クリック →「Settings」",
            `2.「Model location」を次の場所にして保存：${outcome.path}`,
            "3. アイコンを右クリック →「Quit Ollama」で終了し、スタートメニューから起動し直す",
            "",
            outcome.kept
              ? `モデルは新しい場所へコピー済みです。元の場所（${outcome.kept}）のモデルは消さずに残しています。新しい場所で使えることを確かめてから、手で消してください。`
              : "設定を変えるまでは、これまでの場所のモデルが使われます。",
          ].join("\n"),
          confirmLabel: "閉じる",
          cancelLabel: null,
        });
      }
    } catch (e) {
      toast(String(e), "error");
    }
    setProgress(null);
    refresh();
    onChanged();
  }

  async function pick() {
    const dir = await open({ directory: true, title: "モデルの保存先" });
    if (typeof dir === "string") change(dir);
  }

  return (
    <Section title="モデルの保存先">
      <div className="group">
        <SettingRow
          icon="folder"
          title={<span className="mono break">{info?.path ?? "—"}</span>}
          desc={
            info && (
              <>
                {info.exists ? `モデル ${formatBytes(info.usedBytes)}` : <span className="bad">フォルダが見つかりません</span>}
                {info.freeBytes !== null && ` ・ ドライブの空き ${formatBytes(info.freeBytes)}`}
                {info.isDefault && " ・ 既定の場所"}
              </>
            )
          }
        >
          {!progress && (
            <>
              {info && !info.isDefault && (
                <button className="btn" onClick={() => change(null)}>
                  既定の場所に戻す
                </button>
              )}
              <button className="btn" onClick={pick}>
                フォルダを選ぶ
              </button>
            </>
          )}
        </SettingRow>
        <SwitchRow
          title="今あるモデルも移動する"
          desc="オフにすると、今あるモデルは移動せず、一覧に出なくなります（ファイルは残ります）。"
          checked={moveExisting}
          disabled={!!progress}
          onChange={setMoveExisting}
        />
        {progress && (
          <div className="setting">
            <div className="setting-main">
              <div className="setting-title">{moveLabel(progress)}</div>
              {progress.phase === "copying" && (
                <div className="bar">
                  <span style={{ width: `${progress.total ? (progress.done / progress.total) * 100 : 100}%` }} />
                </div>
              )}
            </div>
          </div>
        )}
      </div>
      <p className="note">
        Basho など Ollama を使う他のアプリも同じ保存先を使います。Ollama アプリの設定（Model location）で場所を決めている場合は、そちらも合わせる必要があります（変更のときに確かめて案内します）。外付けドライブにすると、外している間はモデルを使えず、初回の読み込みも遅くなります。
      </p>
    </Section>
  );
}

const LAYOUTS: { value: Layout; title: string; desc: string }[] = [
  { value: "sky", title: "星図", desc: "会話の分岐を、左の星図で見ながら読む" },
  { value: "simple", title: "シンプル", desc: "会話の一覧と本文だけ。分岐は答えと質問の下で切り替える" },
];

const ICONS: { value: AppIcon; title: string; desc: string }[] = [
  { value: "b", title: "B　頭文字の D", desc: "白い線の D に琥珀の星" },
  { value: "a", title: "A　天の川の星", desc: "天の川の中に淡い紫の星" },
  { value: "c", title: "C　北十字", desc: "明るい地に北十字と朱の星" },
];

/** 会話の見た目の小さな絵（今の明るさの色で描く） */
function LayoutThumb({ sky }: { sky: boolean }) {
  const x0 = sky ? 79 : 51;
  const w = 160 - x0 - 12;
  return (
    <svg className={sky ? "layout-thumb sky" : "layout-thumb simple"} viewBox="0 0 160 84" width="160" height="84" aria-hidden="true">
      <rect className="t-main" x="0.5" y="0.5" width="159" height="83" rx="4" />
      <rect className="t-frame" x="1" y="1" width="50" height="82" />
      {[0, 1, 2, 3, 4].map((i) => (
        <rect key={i} className="t-line" x="18" y={10 + i * 12} width={i % 2 ? 26 : 20} height="4" rx="2" />
      ))}
      {sky && (
        <>
          <rect className="t-sky" x="51" y="1" width="28" height="82" />
          <path className="t-trunk" d="M60 12V70M60 26L68 34" />
          {[12, 26, 42, 56, 70].map((y) => (
            <circle key={y} className={y === 70 ? "t-star on" : "t-star"} cx="60" cy={y} r="2.5" />
          ))}
          <circle className="t-alt" cx="68" cy="34" r="2" />
        </>
      )}
      {[0.5, 1, 0.9, 1, 0.7].map((f, i) => (
        <rect key={i} className="t-line" x={x0 + 8 + (i === 0 ? w * (1 - f) : 0)} y={12 + i * 12} width={Math.round(w * f) - 8} height="4" rx="2" />
      ))}
    </svg>
  );
}

/** 設定の「見た目」: 会話の見た目・明るさ・アイコン・見本 */
function LookSection({ settings, commit }: { settings: Settings; commit: (patch: Partial<Settings>) => void }) {
  // Windows の明るさが変わったら「今は暗い／明るい」も描き直す
  useLook();
  const brightness: { value: Theme; label: string }[] = [
    { value: "system", label: `Windows に合わせる（今は${systemDark() ? "暗い" : "明るい"}）` },
    { value: "dark", label: "暗い" },
    { value: "light", label: "明るい" },
  ];
  return (
    <Section title="見た目">
      <div className="look-grid">
        <div className="look-block">
          <h3 className="look-title">会話の見た目</h3>
          <p className="note">どちらでも、会話の中身と操作は同じです。</p>
          <div className="choice-grid two" role="radiogroup" aria-label="会話の見た目">
            {LAYOUTS.map((o) => (
              <label key={o.value} className="choice-card">
                <span className="choice-head">
                  <input type="radio" name="deneb-layout" checked={settings.layout === o.value} onChange={() => commit({ layout: o.value })} />
                  {o.title}
                  {o.value === "sky" && <span className="choice-tag">既定</span>}
                </span>
                <LayoutThumb sky={o.value === "sky"} />
                <span className="choice-desc">{o.desc}</span>
              </label>
            ))}
          </div>
        </div>
        <div className="look-block" role="radiogroup" aria-label="明るさ">
          <h3 className="look-title">明るさ</h3>
          {brightness.map((o) => (
            <label key={o.value} className="radio-row">
              <input type="radio" name="deneb-theme" checked={settings.theme === o.value} onChange={() => commit({ theme: o.value })} />
              {o.label}
            </label>
          ))}
        </div>
      </div>
      <div className="look-block">
        <h3 className="look-title">アイコン</h3>
        <p className="note">起動中の窓とタスクバーのボタン、画面の中のロゴが変わります。差し色もアイコンに合わせて変わります。</p>
        <div className="choice-grid three" role="radiogroup" aria-label="アイコン">
          {ICONS.map((o) => (
            <label key={o.value} className="choice-card row-card">
              <input type="radio" name="deneb-icon" checked={settings.icon === o.value} onChange={() => commit({ icon: o.value })} />
              <img className="choice-icon" src={logoSrc(o.value)} alt="" />
              <span className="choice-text">
                <span className="choice-head">
                  {o.title}
                  {o.value === "b" && <span className="choice-tag">既定</span>}
                </span>
                <span className="choice-desc">{o.desc}</span>
              </span>
            </label>
          ))}
        </div>
        <p className="note">スタートメニュー・デスクトップのショートカットとタスクバーのピン留めは、exe に入っている B のままです。</p>
      </div>
      <div className="look-block">
        <h3 className="look-title">見本</h3>
        <div className="look-sample" aria-hidden="true" inert>
          <span className="look-sample-label">許可待ち</span>
          <span>
            <code>src/main.rs</code> を書き換えてよいですか？
          </span>
          <span className="look-sample-actions">
            <button type="button" className="btn primary" tabIndex={-1}>
              許可する
            </button>
            <button type="button" className="btn danger" tabIndex={-1}>
              断る
            </button>
          </span>
        </div>
        <p className="note">エージェントモードの許可待ちの見え方です（押せません）。</p>
      </div>
    </Section>
  );
}

export function SettingsScreen({ visible, settings, status, engine, engineError, engineIdle, onStartEngine, onSettings, onRecheck, onStatusChanged }: Props) {
  const { toast } = useUi();
  const [url, setUrl] = useState(settings.engineUrl);
  const [keepAlive, setKeepAlive] = useState(settings.keepAlive);
  const [outbox, setOutbox] = useState(settings.kilnOutbox);
  const [defaultOutbox, setDefaultOutbox] = useState("");
  const [vram, setVram] = useState(settings.vramGbManual ? String(settings.vramGbManual) : "");
  const [gpu, setGpu] = useState<GpuStatus | null>(null);

  useEffect(() => {
    setUrl(settings.engineUrl);
    setKeepAlive(settings.keepAlive);
    setOutbox(settings.kilnOutbox);
    setVram(settings.vramGbManual ? String(settings.vramGbManual) : "");
  }, [settings]);

  useEffect(() => {
    if (!visible) return;
    api.gpuInfo().then(setGpu).catch(() => setGpu(null));
    api.kilnOutbox().then(setDefaultOutbox).catch(() => {});
  }, [visible, settings]);

  async function commit(patch: Partial<Settings>) {
    try {
      await onSettings({ ...settings, ...patch });
    } catch (e) {
      toast(String(e), "error");
      setUrl(settings.engineUrl);
    }
  }

  async function backup() {
    // KsanHub のバックアップの保存先（iori\app-backups）に作る
    const stamp = new Date().toISOString().slice(0, 19).replace(/[-:T]/g, "");
    await api
      .dataBackupToHub(stamp)
      .then((path) => toast(`バックアップを作りました（${path}）`))
      .catch((e) => toast(String(e), "error"));
  }

  async function moveDb() {
    const path = await save({ defaultPath: "iori.db", filters: [{ name: "SQLite", extensions: ["db"] }] });
    if (!path) return;
    try {
      await api.dataMove(path);
      onStatusChanged();
      toast("保存先を変更しました。元のファイルは残してあります");
    } catch (e) {
      toast(String(e), "error");
    }
  }

  return (
    <div className="page narrow">
      <PageHead title="設定" />

      <Section title="推論エンジン">
        <div className="group">
          {engineIdle ? (
            <SettingRow icon="info" title="Ollama は未起動です" desc="会話を送るときや、モデルの一覧が要る画面を開いたときに自動で起動します。">
              <button className="btn" onClick={onStartEngine}>
                今すぐ起動
              </button>
            </SettingRow>
          ) : (
            <SettingRow
              icon={engine ? "checkCircle" : engineError ? "error" : "info"}
              tone={engine ? "good" : engineError ? "bad" : undefined}
              title={engine ? "接続できています" : engineError ? "接続できません" : "確認しています…"}
              desc={engine ? (engine.kind === "ollama" ? `Ollama ${engine.version ?? ""}` : "llama.cpp server") : engineError}
            >
              <button className="btn" onClick={onRecheck}>
                接続を確認
              </button>
            </SettingRow>
          )}
          <SettingRow title="種類">
            <select
              className="input"
              aria-label="推論エンジンの種類"
              value={settings.engineKind}
              onChange={(e) => {
                const kind = e.target.value as Settings["engineKind"];
                const usual = kind === "ollama" ? "http://127.0.0.1:11434" : "http://127.0.0.1:8080";
                commit({ engineKind: kind, engineUrl: usual }).then(onRecheck);
              }}
            >
              <option value="ollama">Ollama</option>
              <option value="llamacpp">llama.cpp server</option>
            </select>
          </SettingRow>
          <SettingRow title="エンドポイント URL" desc="localhost のみ使えます。">
            <input
              className="input mono wide-input"
              aria-label="エンドポイント URL"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onBlur={() => {
                if (url !== settings.engineUrl) commit({ engineUrl: url }).then(onRecheck);
              }}
            />
          </SettingRow>
          {settings.engineKind === "llamacpp" && (
            <SettingRow icon="info" title="llama.cpp server では、モデルの取得・削除・ロード状況の表示は使えません。" />
          )}
          {settings.engineKind === "ollama" && (
            <SwitchRow
              title="必要なときに Ollama を自動で起動する"
              desc="Deneb の起動時ではなく、会話を送るときやモデルの一覧が要る画面を開いたときに起動します。Deneb が起動した分は、閉じるときに止めます。"
              checked={settings.engineAutostart}
              onChange={(v) => commit({ engineAutostart: v })}
            />
          )}
          {settings.engineKind === "ollama" && (
            <SettingRow title="モデルを VRAM に残す時間（keep_alive）" desc="Kiln と GPU を分け合うときは短く（例: 1m、0 ですぐ解放）。">
              <input
                className="input mono short-input"
                aria-label="モデルを VRAM に残す時間"
                value={keepAlive}
                placeholder="5m"
                onChange={(e) => setKeepAlive(e.target.value)}
                onBlur={() => {
                  if (keepAlive !== settings.keepAlive) commit({ keepAlive });
                }}
              />
            </SettingRow>
          )}
        </div>
      </Section>

      {settings.engineKind === "ollama" && <ModelsDirSection visible={visible} onChanged={onRecheck} />}

      <Section title="GPU">
        <div className="group">
          <SettingRow
            icon="monitor"
            title={gpu?.detected ? gpu.detected.name : "GPU を自動で検出できませんでした"}
            desc={
              <>
                {gpu?.detected
                  ? `VRAM ${formatBytes(gpu.detected.vramTotal)}（空き ${formatBytes(gpu.detected.vramFree)}）`
                  : "NVIDIA 以外の GPU では、下に VRAM の容量を入力してください。"}
                {gpu && ` ・ 空きメモリ（RAM） ${formatBytes(gpu.ramFreeBytes)}`}
              </>
            }
          />
          {!gpu?.detected && (
            <SettingRow title="VRAM 容量（GB）" desc="モデルが VRAM に載るかの見積もりに使います。">
              <input
                className="input short-input"
                type="number"
                min="0"
                step="1"
                aria-label="VRAM 容量（GB）"
                value={vram}
                onChange={(e) => setVram(e.target.value)}
                onBlur={() => commit({ vramGbManual: Number(vram) || 0 })}
              />
            </SettingRow>
          )}
        </div>
      </Section>

      <LookSection settings={settings} commit={commit} />

      <Section title="データ">
        <div className="group">
          <SettingRow icon="folder" title="データベース" desc={<span className="mono break">{status?.dbPath}</span>} />
          <SettingRow title="バックアップを作成" desc="KsanHub のバックアップの保存先（iori\app-backups）に、データベースの複製を作ります。">
            <button className="btn" onClick={backup}>
              作成
            </button>
          </SettingRow>
          <SettingRow title="保存先を変更" desc="新しい場所へ移して使います。元のファイルは残します。">
            <button className="btn" onClick={moveDb}>
              変更
            </button>
          </SettingRow>
        </div>
      </Section>

      <Section title="Kiln 連携">
        <div className="group">
          <SettingRow
            icon="share"
            title="プロンプトの受け渡しフォルダ"
            desc="空なら既定の場所を使います。「Kilnへ送る」を押すと、ここに JSON を書き出します。Kiln 側が読み取りに対応するまでは、ファイルが溜まるだけです。"
            stack
          >
            <input
              className="input mono"
              aria-label="プロンプトの受け渡しフォルダ"
              value={outbox}
              placeholder={defaultOutbox}
              onChange={(e) => setOutbox(e.target.value)}
              onBlur={() => {
                if (outbox !== settings.kilnOutbox) commit({ kilnOutbox: outbox });
              }}
            />
          </SettingRow>
        </div>
      </Section>

      <LockSection enabled={status?.locked ?? false} onChanged={onStatusChanged} />

      <Section title="このアプリについて">
        <div className="group">
          <SettingRow
            icon="globe"
            title="通信について"
            desc="推論の通信は localhost のみです。外へ通信するのは、モデル画面で Hugging Face を検索したときと、Ollama を入れるとき（公式の GitHub Releases）だけで、会話の内容やテレメトリは送信しません。モデルの取得は Ollama が行います。通信している間は、下の帯に出ます。"
          />
          <SettingRow icon="info" title="バージョン">
            <span className="sub">Deneb {status?.version}</span>
          </SettingRow>
        </div>
      </Section>
    </div>
  );
}
