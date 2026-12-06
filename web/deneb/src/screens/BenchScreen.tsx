// S-05 ベンチマーク。問題セットを実行し、モデルごとの点数と速度を比べる。
import { useCallback, useEffect, useMemo, useState } from "react";
import { Icon } from "../components/Icon";
import { useUi } from "../components/Modal";
import { PageHead, Section } from "../components/Page";
import { modelOptionLabel } from "../lib/modelSpec";
import { api, type BenchRun, type BenchRunDetail, type ModelInfo, type Suite } from "../lib/api";
import { formatDate } from "../lib/text";

const fmt = (v: number | null, digits = 1) => (v === null ? "—" : v.toFixed(digits));

export function BenchScreen({ models }: { models: ModelInfo[] }) {
  const { confirm, toast } = useUi();
  const [suites, setSuites] = useState<Suite[]>([]);
  const [suiteId, setSuiteId] = useState("");
  const [model, setModel] = useState("");
  const [runs, setRuns] = useState<BenchRun[]>([]);
  const [detail, setDetail] = useState<BenchRunDetail | null>(null);
  const [progress, setProgress] = useState<{ index: number; total: number; question: string } | null>(null);
  const [running, setRunning] = useState(false);

  const refresh = useCallback(() => {
    api.benchList().then(setRuns).catch(() => setRuns([]));
  }, []);

  useEffect(() => {
    api
      .benchSuites()
      .then((s) => {
        setSuites(s);
        setSuiteId((v) => v || s[0]?.id || "");
      })
      .catch((e) => toast(String(e), "error"));
    refresh();
  }, [refresh, toast]);

  useEffect(() => {
    const names = models.map((m) => m.name);
    setModel((v) => (names.includes(v) ? v : names[0] ?? ""));
  }, [models]);

  const suite = suites.find((s) => s.id === suiteId);
  const questions = useMemo(() => new Map(suites.flatMap((s) => s.questions.map((q) => [q.id, q] as const))), [suites]);

  const totalOf = (r: BenchRun) => suites.find((s) => s.id === r.suite)?.questions.length ?? r.answered;

  // モデルごとの最新の結果（F-BENCH-04）。途中で止めた実行は問題数が違うので比べない
  const byModel = useMemo(() => {
    const seen = new Map<string, { latest: BenchRun; count: number; best: number | null }>();
    for (const r of runs) {
      if (r.suite !== suiteId || r.answered < (suite?.questions.length ?? 0)) continue;
      const cur = seen.get(r.model);
      if (!cur) seen.set(r.model, { latest: r, count: 1, best: r.score });
      else {
        cur.count += 1;
        if (r.score !== null && (cur.best === null || r.score > cur.best)) cur.best = r.score;
      }
    }
    return [...seen.entries()].sort((a, b) => (b[1].latest.score ?? -1) - (a[1].latest.score ?? -1));
  }, [runs, suiteId, suite]);

  async function openRun(id: string) {
    try {
      setDetail(await api.benchDetail(id));
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function start() {
    if (!suiteId || !model || running) return;
    setRunning(true);
    setDetail(null);
    setProgress({ index: 0, total: suite?.questions.length ?? 0, question: "" });
    try {
      await api.benchStart(suiteId, model, (e) => {
        if (e.type === "progress") setProgress({ index: e.index, total: e.total, question: e.question_id });
        else if (e.type === "done") {
          setRunning(false);
          setProgress(null);
          refresh();
          openRun(e.run_id);
          toast(e.cancelled ? "ベンチマークを止めました" : "ベンチマークが終わりました");
        } else if (e.type === "error") {
          setRunning(false);
          setProgress(null);
          refresh();
          toast(e.message, "error");
        }
      });
    } catch (e) {
      setRunning(false);
      setProgress(null);
      toast(String(e), "error");
    }
  }

  async function score(resultId: string, value: number | null) {
    try {
      await api.benchScore(resultId, value);
      if (detail) await openRun(detail.run.id);
      refresh();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function remove(r: BenchRun) {
    const ok = await confirm({ title: "この実行結果を削除しますか？", body: `${r.model}（${formatDate(r.createdAt)}）`, confirmLabel: "削除", danger: true });
    if (!ok) return;
    await api.benchDelete(r.id).catch((e) => toast(String(e), "error"));
    if (detail?.run.id === r.id) setDetail(null);
    refresh();
  }

  return (
    <div className="page">
      <PageHead
        title="ベンチマーク"
        desc="問題セットを実行して、モデルごとの点数と速度を比べます。同じ条件で比べるため、温度 0・シード固定で実行します。問題は 1 問ずつ順に送ります。"
      />

      <div className="card bench-run">
        <label className="field">
          <span className="label">問題セット</span>
          <select className="input" value={suiteId} onChange={(e) => setSuiteId(e.target.value)}>
            {suites.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}（{s.questions.length} 問）
              </option>
            ))}
          </select>
        </label>
        <label className="field grow">
          <span className="label">モデル</span>
          <select className="input" value={model} onChange={(e) => setModel(e.target.value)}>
            {models.map((m) => (
              <option key={m.name} value={m.name} title={m.name}>
                {modelOptionLabel(m)}
              </option>
            ))}
          </select>
        </label>
        {running ? (
          <button className="btn" onClick={() => api.benchStop()}>
            <Icon name="stop" />
            止める
          </button>
        ) : (
          <button className="btn primary" disabled={!model || !suiteId} onClick={start}>
            <Icon name="play" />
            実行
          </button>
        )}
        {progress && (
          <div className="bench-progress">
            <div className="sub">
              {progress.index + 1} / {progress.total} 問目{progress.question && `（${progress.question}）`}
            </div>
            <div className="bar">
              <span style={{ width: `${progress.total ? (progress.index / progress.total) * 100 : 0}%` }} />
            </div>
          </div>
        )}
      </div>

      <Section title="モデル別の比較">
        {byModel.length === 0 ? (
          <div className="empty-note">最後まで実行した結果がまだありません</div>
        ) : (
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>モデル</th>
                  <th className="num">点数（最新）</th>
                  <th className="num">最高点</th>
                  <th className="num">tok/s（最新）</th>
                  <th className="num">実行回数</th>
                </tr>
              </thead>
              <tbody>
                {byModel.map(([name, v]) => (
                  <tr key={name}>
                    <td className="break strong">{name}</td>
                    <td className="num">{fmt(v.latest.score)}</td>
                    <td className="num">{fmt(v.best)}</td>
                    <td className="num">{fmt(v.latest.avgTps)}</td>
                    <td className="num">{v.count}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Section>

      <Section title="履歴">
        {runs.length === 0 ? (
          <div className="empty-note">まだ実行していません</div>
        ) : (
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>日時</th>
                  <th>モデル</th>
                  <th>問題セット</th>
                  <th className="num">点数</th>
                  <th className="num">tok/s</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {runs.map((r) => (
                  <tr key={r.id} aria-current={detail?.run.id === r.id || undefined}>
                    <td className="sub nowrap">{formatDate(r.createdAt)}</td>
                    <td className="break">{r.model}</td>
                    <td>
                      {r.suite}
                      {r.answered < totalOf(r) && (
                        <span className="warn sub">
                          {" "}
                          途中まで（{r.answered}/{totalOf(r)} 問）
                        </span>
                      )}
                    </td>
                    <td className="num">{fmt(r.score)}</td>
                    <td className="num">{fmt(r.avgTps)}</td>
                    <td className="num nowrap">
                      <button className="btn small" onClick={() => openRun(r.id)}>
                        開く
                      </button>
                      <button className="icon-btn small danger" aria-label="この実行結果を削除" title="削除" onClick={() => remove(r)}>
                        <Icon name="trash" />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Section>

      {detail && (
        <Section
          title={
            <span className="break">
              採点: {detail.run.model}（{fmt(detail.run.score)} 点）
            </span>
          }
          actions={
            <button className="icon-btn" aria-label="採点を閉じる" title="閉じる" onClick={() => setDetail(null)}>
              <Icon name="close" />
            </button>
          }
        >
          {detail.results.map((r) => {
            const q = questions.get(r.questionId);
            return (
              <div key={r.id} className="card stack">
                <div className="row">
                  <span className="chip">{q?.category ?? r.questionId}</span>
                  <span className="grow sub">{r.tokensPerSec ? `${r.tokensPerSec.toFixed(1)} tok/s` : ""}</span>
                  {r.autoScore !== null && (
                    <span className={r.autoScore > 0 ? "good" : "bad"}>
                      <Icon name={r.autoScore > 0 ? "checkCircle" : "error"} /> 自動採点: {r.autoScore > 0 ? "正解" : "不正解"}
                    </span>
                  )}
                </div>
                {q && <div className="quote pre-wrap">{q.prompt}</div>}
                <div className="pre-wrap break">{r.answer || "（応答なし）"}</div>
                {q?.rubric && <div className="sub">採点の目安: {q.rubric}</div>}
                <div className="row" role="group" aria-label="手動採点">
                  <span className="label">手動採点</span>
                  <div className="toggle-group">
                    {[1, 2, 3, 4, 5].map((v) => (
                      <button key={v} className="btn small" aria-pressed={r.manualScore === v} onClick={() => score(r.id, r.manualScore === v ? null : v)}>
                        {v}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            );
          })}
        </Section>
      )}
    </div>
  );
}
