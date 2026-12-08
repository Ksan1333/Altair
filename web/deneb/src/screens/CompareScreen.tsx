// S-02 比較。同じ入力を 2 つのモデルへ送り、並べて見て、どちらが良かったかを記録する。
import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { useUi } from "../components/Modal";
import { ModelSpecLine } from "../components/ModelSpec";
import { PageHead, Section } from "../components/Page";
import { modelOptionLabel } from "../lib/modelSpec";
import { api, type ChatEvent, type ChatStats, type CompareRun, type ModelInfo, type Preset } from "../lib/api";
import { createBatcher, formatDate, formatDuration, splitThink } from "../lib/text";

interface Side {
  content: string;
  stats: ChatStats | null;
  error: string | null;
  running: boolean;
  stopped: boolean;
}

const EMPTY: Side = { content: "", stats: null, error: null, running: false, stopped: false };

function nextFrame(cb: () => void) {
  if (document.hidden) setTimeout(cb, 100);
  else requestAnimationFrame(cb);
}

function SideView({ label, title, side, waiting }: { label: string; title: string; side: Side; waiting: boolean }) {
  const answer = splitThink(side.content).answer;
  return (
    <div className="compare-col">
      <div className="compare-head">
        <span className="chip">{label}</span>
        <span className="msg-model break">{title || "モデル未選択"}</span>
      </div>
      <div className="compare-body">
        {answer ? (
          <Markdown text={answer} streaming={side.running} />
        ) : side.running ? (
          <span className="sub cursor">{waiting ? "順番を待っています" : "生成しています"}</span>
        ) : (
          !side.error && <span className="sub">ここに応答が出ます</span>
        )}
        {side.error && <div className="bad pre-wrap">{side.error}</div>}
      </div>
      {(side.stopped || (side.stats && side.stats.tps > 0)) && (
        <div className="msg-stats">
          {side.stopped && <span className="warn">途中で停止</span>}
          {side.stats && side.stats.tps > 0 && (
            <span>
              {side.stats.tps.toFixed(1)} tok/s · {side.stats.completionTokens} tok · {formatDuration(side.stats.durationMs)}
            </span>
          )}
        </div>
      )}
    </div>
  );
}

export function CompareScreen({ models, presets }: { models: ModelInfo[]; presets: Preset[] }) {
  const { confirm, toast } = useUi();
  const [leftModel, setLeftModel] = useState("");
  const [rightModel, setRightModel] = useState("");
  const [presetId, setPresetId] = useState<string | null>("default");
  const [prompt, setPrompt] = useState("");
  const [left, setLeft] = useState<Side>(EMPTY);
  const [right, setRight] = useState<Side>(EMPTY);
  const [run, setRun] = useState<{ id: string; left: string; right: string; mode: string } | null>(null);
  const [history, setHistory] = useState<CompareRun[]>([]);
  const [shown, setShown] = useState<{ left: string; right: string }>({ left: "", right: "" });
  const [verdict, setVerdict] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const pending = useRef(0);

  const running = left.running || right.running;

  const refresh = useCallback(() => {
    api.compareList().then(setHistory).catch(() => setHistory([]));
  }, []);
  useEffect(refresh, [refresh]);

  useEffect(() => {
    const names = models.map((m) => m.name);
    setLeftModel((v) => (names.includes(v) ? v : names[0] ?? ""));
    setRightModel((v) => (names.includes(v) ? v : names[1] ?? names[0] ?? ""));
  }, [models]);

  function handler(set: React.Dispatch<React.SetStateAction<Side>>) {
    const tokens = createBatcher((t) => set((s) => ({ ...s, content: s.content + t })), nextFrame);
    return (e: ChatEvent) => {
      if (e.type === "token") tokens.push(e.text);
      else if (e.type === "done" || e.type === "error") {
        tokens.drain();
        if (e.type === "done") set((s) => ({ ...s, running: false, stats: e.stats, stopped: e.stopped }));
        else set((s) => ({ ...s, running: false, error: e.message }));
        pending.current -= 1;
        if (pending.current === 0) refresh();
      }
    };
  }

  async function start() {
    if (!prompt.trim() || !leftModel || !rightModel || running) return;
    setLeft({ ...EMPTY, running: true });
    setRight({ ...EMPTY, running: true });
    setShown({ left: leftModel, right: rightModel });
    setVerdict(null);
    setNote("");
    setRun(null);
    pending.current = 2;
    try {
      const info = await api.compareStart(prompt, leftModel, rightModel, presetId, handler(setLeft), handler(setRight));
      setRun({ id: info.runId, left: info.leftMessageId, right: info.rightMessageId, mode: info.mode });
    } catch (e) {
      setLeft(EMPTY);
      setRight(EMPTY);
      toast(String(e), "error");
    }
  }

  function stop() {
    if (!run) return;
    api.chatStop(run.left);
    api.chatStop(run.right);
  }

  async function saveVerdict(v: string | null, n: string) {
    if (!run) return;
    setVerdict(v);
    await api.compareVerdict(run.id, v, n || null).catch((e) => toast(String(e), "error"));
    refresh();
  }

  function open(r: CompareRun) {
    const toSide = (m: CompareRun["left"]): Side => ({
      content: m?.content ?? "",
      running: false,
      error: null,
      stopped: m?.stopped ?? false,
      stats: m?.tokensPerSec
        ? { promptTokens: m.promptTokens ?? 0, completionTokens: m.completionTokens ?? 0, tps: m.tokensPerSec, durationMs: m.durationMs ?? 0 }
        : null,
    });
    setLeft(toSide(r.left));
    setRight(toSide(r.right));
    setShown({ left: r.left?.model ?? "", right: r.right?.model ?? "" });
    setPrompt(r.prompt);
    setVerdict(r.verdict);
    setNote(r.note ?? "");
    setRun({ id: r.id, left: r.left?.id ?? "", right: r.right?.id ?? "", mode: "" });
  }

  async function remove(r: CompareRun) {
    const ok = await confirm({ title: "この比較の記録を削除しますか？", confirmLabel: "削除", danger: true });
    if (!ok) return;
    await api.compareDelete(r.id).catch((e) => toast(String(e), "error"));
    if (run?.id === r.id) setRun(null);
    refresh();
  }

  const modelOptions = models.map((m) => (
    <option key={m.name} value={m.name} title={m.name}>
      {modelOptionLabel(m)}
    </option>
  ));

  return (
    <div className="page">
      <PageHead title="比較" desc="同じメッセージを 2 つのモデルに送って、応答を並べて見比べます。どちらが良かったかを記録できます。" />

      <div className="compare-setup">
        <label className="field">
          <span className="label">左のモデル</span>
          <select className="input" value={leftModel} onChange={(e) => setLeftModel(e.target.value)}>
            {modelOptions}
          </select>
          <ModelSpecLine model={models.find((m) => m.name === leftModel)} compact />
        </label>
        <label className="field">
          <span className="label">右のモデル</span>
          <select className="input" value={rightModel} onChange={(e) => setRightModel(e.target.value)}>
            {modelOptions}
          </select>
          <ModelSpecLine model={models.find((m) => m.name === rightModel)} compact />
        </label>
        <label className="field">
          <span className="label">プリセット</span>
          <select className="input" value={presetId ?? ""} onChange={(e) => setPresetId(e.target.value || null)}>
            <option value="">なし</option>
            {presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="composer-box">
        <textarea
          className="composer-input"
          rows={3}
          placeholder="両方のモデルへ送るメッセージ（Enter で送る・Shift+Enter で改行）"
          aria-label="両方のモデルへ送るメッセージ"
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              start();
            }
          }}
        />
        <div className="composer-tools">
          {run?.mode === "sequential" && <span className="sub">VRAM に両方は載らないため、左 → 右の順に実行します</span>}
          {run?.mode === "parallel" && <span className="sub">同時に実行します</span>}
          {leftModel === rightModel && models.length > 1 && (
            <span className="warn sub">
              <Icon name="warning" /> 左右が同じモデルです
            </span>
          )}
          <span className="grow" />
          {running ? (
            <button className="btn" onClick={stop} disabled={!run}>
              <Icon name="stop" />
              停止
            </button>
          ) : (
            <button className="btn primary" onClick={start} disabled={!prompt.trim() || !leftModel || !rightModel}>
              <Icon name="send" />
              両方へ送信
            </button>
          )}
        </div>
      </div>

      <div className="compare-cols">
        <SideView label="左" title={shown.left || leftModel} side={left} waiting={false} />
        <SideView label="右" title={shown.right || rightModel} side={right} waiting={run?.mode === "sequential" && left.running} />
      </div>

      {run && !running && (
        <div className="card verdict">
          <span className="label">どちらが良かったか</span>
          <div className="toggle-group" role="group" aria-label="どちらが良かったか">
            {(
              [
                ["left", "左"],
                ["tie", "引き分け"],
                ["right", "右"],
              ] as [string, string][]
            ).map(([v, label]) => (
              <button key={v} className="btn small" aria-pressed={verdict === v} onClick={() => saveVerdict(verdict === v ? null : v, note)}>
                {label}
              </button>
            ))}
          </div>
          <input
            className="input grow"
            placeholder="メモ"
            aria-label="メモ"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            onBlur={() => saveVerdict(verdict, note)}
          />
        </div>
      )}

      <Section title="これまでの比較">
        {history.length === 0 ? (
          <div className="empty-note">まだ記録がありません</div>
        ) : (
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>日時</th>
                  <th>入力</th>
                  <th>左</th>
                  <th>右</th>
                  <th>評価</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {history.map((r) => (
                  <tr key={r.id}>
                    <td className="sub nowrap">{formatDate(r.createdAt)}</td>
                    <td className="break">{r.prompt.length > 40 ? `${r.prompt.slice(0, 40)}…` : r.prompt}</td>
                    <td className="nowrap">{r.left?.model ?? "—"}</td>
                    <td className="nowrap">{r.right?.model ?? "—"}</td>
                    <td className="nowrap">
                      {r.verdict === "left" ? "左" : r.verdict === "right" ? "右" : r.verdict === "tie" ? "引き分け" : "—"}
                    </td>
                    <td className="num nowrap">
                      <button className="btn small" disabled={running} onClick={() => open(r)}>
                        開く
                      </button>
                      <button className="icon-btn small danger" disabled={running} aria-label="この比較の記録を削除" title="削除" onClick={() => remove(r)}>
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
    </div>
  );
}
