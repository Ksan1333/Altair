// S-03 モデル。導入済みの一覧と、Hugging Face の検索・VRAM 判定・取得。
import { useCallback, useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { useUi } from "../components/Modal";
import { PageHead, Section, Segmented } from "../components/Page";
import { api, type HfFile, type HfModel, type LoadedModel, type ModelInfo, type PullProgress, type VramEstimate } from "../lib/api";
import { activeParams, capabilityLabels, formatParams, quantBits } from "../lib/modelSpec";
import { FIT_VIEW, formatBytes, formatCount } from "../lib/text";

function FitBadge({ est, approx }: { est: VramEstimate | undefined; approx?: boolean }) {
  if (!est) return <span className="sub">…</span>;
  const v = FIT_VIEW[est.fit];
  return (
    <span className={`fit ${v.tone}`} title={est.message}>
      <span className="dot" aria-hidden="true" />
      <span className="fit-label">{v.label}</span>
      <span className="sub">
        {approx || !est.fromMetadata ? "約" : ""}
        {formatBytes(est.requiredBytes)}
      </span>
    </span>
  );
}

function PullBar({ p, onCancel }: { p: PullProgress; onCancel: () => void }) {
  const ratio = p.total && p.completed ? p.completed / p.total : null;
  return (
    <div className="row nowrap">
      <div className="grow">
        <div className="sub">
          {p.status}
          {ratio !== null && ` ${Math.round(ratio * 100)}%（${formatBytes(p.completed!)} / ${formatBytes(p.total!)}）`}
        </div>
        {ratio !== null && (
          <div className="bar">
            <span style={{ width: `${ratio * 100}%` }} />
          </div>
        )}
      </div>
      <button className="btn small" onClick={onCancel}>
        中止
      </button>
    </div>
  );
}

interface Props {
  visible: boolean;
  models: ModelInfo[];
  engineOk: boolean;
  onModelsChanged: () => void;
  onGoSettings: () => void;
}

export function ModelsScreen({ visible, models, engineOk, onModelsChanged, onGoSettings }: Props) {
  const { confirm, toast } = useUi();
  const [tab, setTab] = useState<"local" | "hf">("local");
  const [nCtx, setNCtx] = useState(16384);
  const [loaded, setLoaded] = useState<LoadedModel[]>([]);
  const [estimates, setEstimates] = useState<Record<string, VramEstimate>>({});
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<HfModel[] | null>(null);
  const [repo, setRepo] = useState<string | null>(null);
  const [files, setFiles] = useState<HfFile[] | null>(null);
  const [pulls, setPulls] = useState<Record<string, PullProgress>>({});
  const [vramText, setVramText] = useState("");

  const refreshLoaded = useCallback(() => {
    api.modelPs().then(setLoaded).catch(() => setLoaded([]));
  }, []);

  useEffect(() => {
    if (!visible) return;
    refreshLoaded();
    api
      .gpuInfo()
      .then((g) => setVramText(g.vramBytes ? `VRAM ${formatBytes(g.vramBytes)}${g.detected ? `（${g.detected.name}）` : "（手入力）"}` : "VRAM の容量が不明です"))
      .catch(() => setVramText(""));
    const t = setInterval(refreshLoaded, 5000);
    return () => clearInterval(t);
  }, [visible, refreshLoaded]);

  // 導入済みモデルの判定
  useEffect(() => {
    if (!visible || tab !== "local") return;
    let alive = true;
    for (const m of models) {
      api
        .vramEstimate({ kind: "local", name: m.name }, nCtx)
        .then((e) => alive && setEstimates((s) => ({ ...s, [m.name]: e })))
        .catch(() => {});
    }
    return () => {
      alive = false;
    };
  }, [visible, tab, models, nCtx]);

  // 未取得ファイルの判定（ファイルサイズからの概算）
  useEffect(() => {
    if (!files) return;
    let alive = true;
    for (const f of files) {
      api
        .vramEstimate({ kind: "file", sizeBytes: f.sizeBytes }, nCtx)
        .then((e) => alive && setEstimates((s) => ({ ...s, [f.pullRef]: e })))
        .catch(() => {});
    }
    return () => {
      alive = false;
    };
  }, [files, nCtx]);

  async function search() {
    const q = query.trim();
    if (!q) return;
    setSearching(true);
    setRepo(null);
    setFiles(null);
    try {
      setResults(await api.hfSearch(q));
    } catch (e) {
      // ローカルの機能には影響させない（SPEC §11）
      toast(String(e), "error");
    } finally {
      setSearching(false);
    }
  }

  async function openRepo(id: string) {
    setRepo(id);
    setFiles(null);
    try {
      setFiles(await api.hfFiles(id));
    } catch (e) {
      toast(String(e), "error");
      setRepo(null);
    }
  }

  async function pull(name: string) {
    setPulls((p) => ({ ...p, [name]: { status: "開始しています", total: null, completed: null } }));
    try {
      await api.modelPull(name, (progress) => setPulls((p) => ({ ...p, [name]: progress })));
      toast(`「${name}」の取得が終わりました`);
    } catch (e) {
      toast(String(e), "error");
    } finally {
      setPulls(({ [name]: _gone, ...rest }) => rest);
      onModelsChanged();
    }
  }

  async function remove(name: string) {
    const ok = await confirm({
      title: "モデルを削除しますか？",
      body: `「${name}」をこの PC から削除します。Kiln など同じ Ollama を使うアプリからも使えなくなります。`,
      confirmLabel: "削除",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.modelDelete(name);
      onModelsChanged();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  return (
    <div className="page">
      <PageHead title="モデル" desc="導入済みのモデルと、GPU のメモリ（VRAM）に載るかの見積もり。Hugging Face から探して取得することもできます。">
        <span className="sub">{vramText}</span>
        {!vramText.includes("GB") && (
          <button className="btn small" onClick={onGoSettings}>
            設定で入力
          </button>
        )}
      </PageHead>

      <div className="toolbar">
        <Segmented
          label="表示"
          value={tab}
          onChange={setTab}
          options={[
            { value: "local", label: "導入済み", icon: "models" },
            { value: "hf", label: "Hugging Face で探す", icon: "globe" },
          ]}
        />
        <span className="grow" />
        <label className="inline-field">
          <span className="label">判定に使うコンテキスト長</span>
          <select className="input" value={nCtx} onChange={(e) => setNCtx(Number(e.target.value))}>
            {[4096, 8192, 16384, 32768, 65536].map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
      </div>

      {tab === "local" && (
        <>
          {loaded.length > 0 && (
            <Section title="いま VRAM に載っているモデル">
              <div className="group">
                {loaded.map((m) => (
                  <div key={m.name} className="setting">
                    <Icon name="play" className="setting-icon good" />
                    <div className="setting-main">
                      <div className="setting-title break">{m.name}</div>
                    </div>
                    <div className="setting-control sub">
                      VRAM {formatBytes(m.sizeVram)}
                      {m.size > m.sizeVram && ` ＋ RAM ${formatBytes(m.size - m.sizeVram)}`}
                      {m.contextLength && ` · ctx ${formatCount(m.contextLength)}`}
                    </div>
                  </div>
                ))}
              </div>
            </Section>
          )}
          <Section title={`導入済み（${models.length}）`}>
            {!engineOk ? (
              <div className="empty-note">推論エンジンに接続できないため、一覧を取得できません。</div>
            ) : models.length === 0 ? (
              <div className="empty-note">モデルが導入されていません。「Hugging Face で探す」から取得できます。</div>
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>名前</th>
                      <th className="num">サイズ</th>
                      <th>量子化</th>
                      <th>パラメータ数</th>
                      <th>種類</th>
                      <th>機能</th>
                      <th>VRAM 判定</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {models.map((m) => (
                      <tr key={m.name}>
                        <td className="break strong">{m.name}</td>
                        <td className="num nowrap">{m.size ? formatBytes(m.size) : "—"}</td>
                        <td className="nowrap">
                          {m.quantization ?? "—"}
                          {quantBits(m.quantization) && <div className="sub">{quantBits(m.quantization)}ビット</div>}
                        </td>
                        <td className="nowrap">{formatParams(m.parameterSize) ?? "—"}</td>
                        <td className="nowrap" title={m.experts ? `専門家 ${m.experts.count} 個のうち ${m.experts.used} 個を使う` : undefined}>
                          {m.experts ? "MoE" : "標準"}
                          {m.experts && activeParams(m.name) && <div className="sub">使うのは{activeParams(m.name)}</div>}
                        </td>
                        <td className="nowrap">{capabilityLabels(m.capabilities).join("・") || "—"}</td>
                        <td className="nowrap">{m.size ? <FitBadge est={estimates[m.name]} /> : "—"}</td>
                        <td className="num">
                          <button className="icon-btn small danger" aria-label={`「${m.name}」を削除`} title="削除" onClick={() => remove(m.name)}>
                            <Icon name="trash" />
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <p className="note">VRAM 判定は仕様書の式による見積もりです。KV キャッシュを一部の層で使わないモデルなどでは、実際より多めに出ることがあります。</p>
          </Section>
        </>
      )}

      {tab === "hf" && (
        <>
          <form
            className="row nowrap"
            onSubmit={(e) => {
              e.preventDefault();
              search();
            }}
          >
            <div className="search-field grow">
              <Icon name="search" className="search-icon" />
              <input className="input" placeholder="キーワード（例: qwen abliterated）" aria-label="キーワード" value={query} onChange={(e) => setQuery(e.target.value)} />
            </div>
            <button className="btn primary" disabled={!query.trim() || searching}>
              {searching ? "検索中…" : "検索"}
            </button>
          </form>
          <p className="note">
            <Icon name="globe" />
            検索と取得のときだけ huggingface.co と通信します。入力したキーワード以外は送信しません。
          </p>

          {Object.entries(pulls).map(([name, p]) => (
            <div key={name} className="card stack">
              <div className="row nowrap">
                <Icon name="download" />
                <span className="break strong">{name}</span>
              </div>
              <PullBar p={p} onCancel={() => api.modelPullCancel(name)} />
            </div>
          ))}

          {repo && (
            <div className="card stack">
              <div className="row nowrap">
                <h2 className="card-title grow break">{repo}</h2>
                <button className="icon-btn" aria-label="閉じる" title="閉じる" onClick={() => setRepo(null)}>
                  <Icon name="close" />
                </button>
              </div>
              {files === null ? (
                <div className="sub">ファイルの一覧を取得しています…</div>
              ) : files.length === 0 ? (
                <div className="sub">GGUF ファイルがありません。</div>
              ) : (
                <table className="table">
                  <thead>
                    <tr>
                      <th>量子化</th>
                      <th className="num">サイズ</th>
                      <th>VRAM 判定（概算）</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {files.map((f) => {
                      const installed = models.some((m) => m.name === f.pullRef || m.name === `${f.pullRef}:latest`);
                      return (
                        <tr key={f.pullRef + f.label}>
                          <td className="break">
                            {f.label}
                            {f.parts > 1 && <span className="sub"> （{f.parts} 分割）</span>}
                          </td>
                          <td className="num">{formatBytes(f.sizeBytes)}</td>
                          <td>
                            <FitBadge est={estimates[f.pullRef]} approx />
                          </td>
                          <td className="num">
                            {installed ? (
                              <span className="good">導入済み</span>
                            ) : pulls[f.pullRef] ? (
                              <span className="sub">取得中</span>
                            ) : (
                              <button className="btn small primary" onClick={() => pull(f.pullRef)}>
                                <Icon name="download" />
                                取得
                              </button>
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              )}
            </div>
          )}

          {results !== null &&
            (results.length === 0 ? (
              <div className="empty-note">見つかりませんでした。</div>
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>リポジトリ</th>
                      <th className="num">ダウンロード</th>
                      <th className="num">いいね</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {results.map((r) => (
                      <tr key={r.id}>
                        <td className="break">
                          {r.id} {r.abliterated && <span className="chip">abliterated</span>}
                        </td>
                        <td className="num">{formatCount(r.downloads)}</td>
                        <td className="num">{formatCount(r.likes)}</td>
                        <td className="num">
                          <button className="btn small" onClick={() => openRepo(r.id)}>
                            ファイルを見る
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ))}
        </>
      )}
    </div>
  );
}
