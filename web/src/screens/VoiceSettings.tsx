// 設定の「声」（VOICE-05）：入れる・キャラクターと速さ・試しに聞く・ホットキー・GPU・クレジット・測った時間。
// 入れる・ホットキー・GPU は PC の窓だけ。Vega ではキャラクターと速さだけを変えられる。
import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { useToast } from "../components/Toast";
import { useVoiceStatus } from "../components/TalkButton";
import { api } from "../lib/api";
import { clock } from "../lib/format";
import { useLive } from "../lib/live";
import { creditOf, previewVoice, saveVoiceSettings, seconds } from "../lib/voice";

const VOICES = [
  { id: 14, label: "冥鳴ひまり（低めの女性）" },
  { id: 53, label: "麒ヶ島宗麟（渋い男性）" },
];

interface Speaker {
  name: string;
  styles: { id: number; name: string }[];
}

export function VoiceSettingsView() {
  const live = useLive();
  const toast = useToast();
  const status = useVoiceStatus(10000);
  const s = status.data;
  const [speakers, setSpeakers] = useState<Speaker[] | null>(null);
  const [loadError, setLoadError] = useState("");
  // null は「まだ読んでいない」（空の文字は「ホットキーを使わない」）
  const [hotkey, setHotkey] = useState<string | null>(null);
  const [words, setWords] = useState<string | null>(null);
  const [wakeName, setWakeName] = useState<string | null>(null);
  // 呼び方を声で覚えている間は、聞こえ方を 1 秒ごとに見に行く
  const learning = status.data?.wakeLearn != null;
  const reloadStatus = status.reload;
  useEffect(() => {
    if (!learning) return;
    const t = window.setInterval(reloadStatus, 1000);
    return () => window.clearInterval(t);
  }, [learning, reloadStatus]);
  const learn = (on: boolean) =>
    api("/api/voice/wake-learn", { method: "POST", body: { on } })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reloadStatus);
  const [speed, setSpeed] = useState<number | null>(null);
  const [volume, setVolume] = useState<number | null>(null);
  const [endMs, setEndMs] = useState<number | null>(null);
  const [trying, setTrying] = useState(false);

  useEffect(() => {
    if (s && hotkey === null) setHotkey(s.settings.hotkey);
  }, [s, hotkey]);

  // キャラクターの一覧は VOICEVOX から読む（入れていて部品があるときだけ。起こすのに数秒かかる）
  const canLoad = !!s?.ready && !!s.settings.enabled;
  useEffect(() => {
    if (!canLoad || speakers) return;
    api<{ speakers: Speaker[] }>("/api/voice/speakers")
      .then((r) => {
        setSpeakers(r.speakers);
        status.reload();
      })
      .catch((e: unknown) => setLoadError(e instanceof Error ? e.message : String(e)));
    // status.reload は毎回変わらないので、依存に入れない
  }, [canLoad, speakers]);

  if (!s) return <p className="sub">{status.error?.message ?? "読み込んでいます…"}</p>;
  const owner = !live.vega;
  const save = (p: Parameters<typeof saveVoiceSettings>[0], done?: string) =>
    saveVoiceSettings(p)
      .then(() => {
        status.reload();
        if (done) toast({ text: done });
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }));
  const shownSpeed = speed ?? s.settings.speed;
  const shownVolume = volume ?? s.settings.volume ?? 100;

  return (
    <>
      <section className="section" aria-labelledby="h-voice">
        <h3 id="h-voice">声で話す</h3>
        {!s.ready && (
          <p className="sub">
            声の部品（whisper.cpp・VOICEVOX、約 2.8GB）がまだ置かれていません。
            {owner ? (
              <>
                PC で <code>node tools/m3/setup-voice.mjs</code> を動かすと、決めた版を確かめて置きます。
              </>
            ) : (
              "PC で置いてから入れてください。"
            )}
          </p>
        )}
        {owner ? (
          <label className="radio">
            <input type="checkbox" checked={s.settings.enabled} disabled={!s.ready} onChange={(e) => void save({ enabled: e.target.checked })} />
            声を使う
          </label>
        ) : (
          <p>{s.settings.enabled ? "声を使っています。ホームのまん中のボタンを押している間に話してください。" : "声は切ってあります。PC の Altair で入れられます。"}</p>
        )}
        <p className="sub">聞き取りと読み上げはこの PC の中で行います。外の AI に送るのは文字だけで、録った声は残しません。</p>
      </section>

      <section className="section" aria-labelledby="h-voice-who">
        <h3 id="h-voice-who">キャラクターと速さ</h3>
        <label className="field">
          <span>キャラクター</span>
          {/* 選べる声は 2 つだけ（2026-12-01 ユーザー決定。altair-core の settings::SPEAKERS と同じ） */}
          <select value={s.settings.speaker} onChange={(e) => void save({ speaker: Number(e.target.value) })}>
            {VOICES.map((v) => (
              <option key={v.id} value={v.id}>
                {v.label}
              </option>
            ))}
          </select>
          {!speakers && loadError && <span className="sub">{loadError}</span>}
        </label>
        <label className="volume">
          <span>速さ</span>
          <input
            type="range"
            min={0.5}
            max={2}
            step={0.1}
            value={shownSpeed}
            onChange={(e) => setSpeed(Number(e.target.value))}
            onPointerUp={() => speed != null && void save({ speed })}
            onKeyUp={() => speed != null && void save({ speed })}
          />
          <span className="sub">{shownSpeed.toFixed(1)} 倍</span>
        </label>
        <label className="volume">
          <span>大きさ</span>
          <input
            type="range"
            min={10}
            max={150}
            step={10}
            value={shownVolume}
            onChange={(e) => setVolume(Number(e.target.value))}
            onPointerUp={() => volume != null && void save({ volume })}
            onKeyUp={() => volume != null && void save({ volume })}
          />
          <span className="sub">{shownVolume} %</span>
        </label>
        <div className="row-actions">
          <button
            type="button"
            className="btn"
            disabled={!canLoad || trying}
            onClick={() => {
              setTrying(true);
              previewVoice(s.settings.speaker, shownSpeed, shownVolume)
                .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
                .finally(() => setTrying(false));
            }}
          >
            {trying ? "読んでいます…" : "試しに聞く"}
          </button>
        </div>
        <p className="credit">声：{creditOf(s)}</p>
      </section>

      {owner && (
        <section className="section" aria-labelledby="h-voice-pc">
          <h3 id="h-voice-pc">聞き方（この PC）</h3>
          <form
            className="inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              const h = (hotkey ?? "").trim();
              void save({ hotkey: h }, h ? `ホットキーを ${h} にしました` : "ホットキーを使わないようにしました");
            }}
          >
            <label className="field">
              <span>話しかけるホットキー</span>
              <input value={hotkey ?? ""} maxLength={40} onChange={(e) => setHotkey(e.target.value)} placeholder="なし（使わない）" />
            </label>
            <button type="submit" className="btn" disabled={hotkey === null || hotkey.trim() === s.settings.hotkey}>
              変える
            </button>
          </form>
          {s.hotkeyError && s.settings.enabled && (
            <p className="error" role="alert">
              {s.hotkeyError}
            </p>
          )}
          <label className="volume">
            <span>話し終わりの待ち</span>
            <input
              type="range"
              min={600}
              max={2000}
              step={100}
              value={endMs ?? s.settings.endSilenceMs}
              onChange={(e) => setEndMs(Number(e.target.value))}
              onPointerUp={() => endMs != null && void save({ endSilenceMs: endMs })}
              onKeyUp={() => endMs != null && void save({ endSilenceMs: endMs })}
            />
            <span className="sub">{((endMs ?? s.settings.endSilenceMs) / 1000).toFixed(1)} 秒</span>
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.wakeWord} disabled={!s.settings.enabled} onChange={(e) => void save({ wakeWord: e.target.checked })} />
            「{s.settings.wakeName}」と呼びかけて話しかける
          </label>
          {/* 呼び方（2026-12-03 ユーザーの希望「アルテアという呼び方に。設定から変えられるように」） */}
          <form
            className="inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              const n = (wakeName ?? "").trim();
              void save({ wakeName: n }, `呼び方を「${n}」にしました`).then(() => setWakeName(null));
            }}
          >
            <label className="field">
              <span>呼び方（3〜12 文字）</span>
              <input value={wakeName ?? s.settings.wakeName} maxLength={12} onChange={(e) => setWakeName(e.target.value)} disabled={!s.settings.enabled} />
            </label>
            <button type="submit" className="btn" disabled={wakeName === null || wakeName.trim().length < 3 || wakeName.trim() === s.settings.wakeName}>
              変える
            </button>
            <button type="button" className="btn" disabled={!s.settings.enabled || !s.settings.wakeWord || learning} onClick={() => void learn(true)} title="呼び方を声に出して、どう聞こえたかを覚えます">
              <Icon name="mic" />
              声で覚える
            </button>
          </form>
          {learning && (
            <div className="wake-learn" role="status">
              <p>
                マイクに向かって「{s.settings.wakeName}」と、1 回ずつ間をあけて 3 回ほど言ってください。聞こえ方（文字）だけを覚え、声は残しません。
              </p>
              {s.wakeLearn && s.wakeLearn.length > 0 ? (
                <ul className="chips" aria-label="聞こえ方">
                  {s.wakeLearn.map((w) => (
                    <li key={w} className="chip">
                      {w}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="sub">まだ聞こえていません…</p>
              )}
              <div className="head-actions">
                <button
                  type="button"
                  className="btn primary"
                  disabled={!s.wakeLearn?.length}
                  onClick={() => {
                    const all = [...new Set([...s.settings.wakeWords, ...(s.wakeLearn ?? [])])].slice(0, 8);
                    void save({ wakeWords: all }, "聞こえ方を覚えました").then(() => learn(false));
                  }}
                >
                  この聞こえ方を覚える
                </button>
                <button type="button" className="btn" onClick={() => void learn(false)}>
                  やめる
                </button>
              </div>
            </div>
          )}
          {/* ほかの呼びかけの言葉（2026-12-03 ユーザーの希望「反応しやすい言葉で呼びかけたい」） */}
          <form
            className="inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              const list = (words ?? "").split(/[、,\s]+/).map((w) => w.trim()).filter(Boolean);
              void save({ wakeWords: list }, list.length ? `呼びかけの言葉に「${list.join("」「")}」を足しました` : "足した呼びかけの言葉を消しました").then(() => setWords(null));
            }}
          >
            <label className="field">
              <span>覚えた聞こえ方・ほかの呼びかけの言葉（読点で区切る。3〜12 文字・8 つまで）</span>
              <input value={words ?? s.settings.wakeWords.join("、")} maxLength={80} onChange={(e) => setWords(e.target.value)} placeholder="例：ポラリス、シリウス" disabled={!s.settings.enabled} />
            </label>
            <button type="submit" className="btn" disabled={words === null || !s.settings.enabled}>
              変える
            </button>
          </form>
          <label className="radio">
            <input type="checkbox" checked={s.settings.followUp} onChange={(e) => void save({ followUp: e.target.checked })} />
            問いかけで答えたら、続けて 6 秒聞く
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.bargeIn} onChange={(e) => void save({ bargeIn: e.target.checked })} />
            話している途中でも、話しかけたら止めて聞く
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.noiseSuppress} onChange={(e) => void save({ noiseSuppress: e.target.checked })} />
            マイクの物音（キーボードの音など）を引く
          </label>
          <details className="more">
            <summary>詳しく</summary>
            <ul className="sub">
              <li>ホットキー：押すと聞き始め、黙ると区切ります。聞いている間にもう一度押すとそこで区切ります。空にすると使いません。</li>
              <li>話し終わりの待ち：途中で答え始めるなら長く、答えが遅いなら短くします（呼びかけを待つときは 1.5 秒以上）。</li>
              <li>呼びかけの言葉：whisper が聞き取りやすいのは、ふだんの会話に出ない 4〜5 音のカタカナの言葉です（星の名前のポラリス・シリウスなど）。「アルタイル」はそのまま使えます。</li>
              <li>呼びかけ：マイクを開いたまま PC の中で名前を探し、名前で始まらない声はその場で捨てます。答えている途中でも呼ぶと止めて聞きます。トレイからも切れます。</li>
              <li>続けて聞く：会話が終わる返事のあとは聞きません。</li>
              <li>物音を引く：RNNoise（PC の中で動くノイズ除去）でキーボードやファンの音を小さくしてから聞き取ります。声らしくない音では読み上げを止めません。聞き取りが悪くなったら切ります。</li>
              <li>止めて聞く：やりとりの間だけマイクを開きます。スピーカーの音で止まるなら切るか、ヘッドホンを使います。</li>
            </ul>
          </details>
        </section>
      )}

      {owner && (
        <section className="section" aria-labelledby="h-voice-parts">
          <h3 id="h-voice-parts">声の部品</h3>
          <label className="radio">
            <input type="checkbox" checked={s.settings.gpu} onChange={(e) => void save({ gpu: e.target.checked })} />
            聞き取りを GPU で動かす（切ると 1 回 10 秒以上）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.warmOnOpen} onChange={(e) => void save({ warmOnOpen: e.target.checked })} />
            画面を開いたら先に起こす（数秒速く答えます）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.keepWarm} onChange={(e) => void save({ keepWarm: e.target.checked })} />
            起こしたままにする（GPU 約 0.85GB・メモリ約 1GB を使い続けます）
          </label>
          <dl className="facts">
            <dt>聞き取り</dt>
            <dd>{s.engines.whisper ? (s.engines.whisperGpu === false ? "動いています（CPU）" : "動いています（GPU）") : "止めています（話しかけると起動します）"}</dd>
            <dt>読み上げ</dt>
            <dd>{s.engines.voicevox ? "動いています" : "止めています（話しかけると起動します）"}</dd>
          </dl>
          <p className="sub">{s.settings.keepWarm ? "起こしたままにしています。" : "5 分使わなければ止めます。"}</p>
        </section>
      )}

      <section className="section" aria-labelledby="h-voice-time">
        <h3 id="h-voice-time">答えの速さ</h3>
        {s.median.count === 0 ? (
          <p className="sub">声で話すと、話し終えてから最初の声までの時間がここに出ます。</p>
        ) : (
          <details className="more">
            <summary>
              中央値 PC {seconds(s.median.pc)}・Vega {seconds(s.median.vega)}（{s.median.count} 回）
            </summary>
            <p>
              目標は PC 3 秒・Vega 5 秒です。
            </p>
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">時刻</th>
                  <th scope="col">どこから</th>
                  <th scope="col">聞き取り</th>
                  <th scope="col">最初の声まで</th>
                </tr>
              </thead>
              <tbody>
                {s.timings.slice(0, 10).map((t) => (
                  <tr key={t.atMs}>
                    <td>{clock(t.atMs)}</td>
                    <td>{t.origin === "pc" ? "PC" : "Vega"}</td>
                    <td>
                      {seconds(t.sttMs)}（{t.gpu ? "GPU" : "CPU"}）
                    </td>
                    <td>{seconds(t.firstAudioMs)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="sub">PC は無音の 0.8 秒を含みます。Vega は声が PC に届いてからの時間です。</p>
          </details>
        )}
      </section>
    </>
  );
}
