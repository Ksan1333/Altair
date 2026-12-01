// 設定の「声」（VOICE-05）：入れる・キャラクターと速さ・試しに聞く・ホットキー・GPU・クレジット・測った時間。
// 入れる・ホットキー・GPU は PC の窓だけ。Vega ではキャラクターと速さだけを変えられる。
import { useEffect, useState } from "react";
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
        <h2 id="h-voice">声で話す</h2>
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
            声を使う（ホットキーと話すボタン。聞き取りと読み上げはこの PC の中で行い、外の AI に送るのは文字だけです）
          </label>
        ) : (
          <p>{s.settings.enabled ? "声を使っています。ホームのまん中のボタンを押している間に話してください。" : "声は切ってあります。PC の Altair の設定の「声」で入れられます。"}</p>
        )}
        <p className="sub">録った声は聞き取ったら捨て、会話には文字だけを残します。</p>
      </section>

      <section className="section" aria-labelledby="h-voice-who">
        <h2 id="h-voice-who">キャラクターと速さ</h2>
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
        <p className="sub">VOICEVOX のキャラクターの声を、それぞれの規約に従って使います。実在の人の声は真似しません。</p>
      </section>

      {owner && (
        <section className="section" aria-labelledby="h-voice-pc">
          <h2 id="h-voice-pc">この PC</h2>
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
          <p className="sub">押すと聞き始め、下の「話し終わりの待ち」だけ黙ると区切ります。聞いている間にもう一度押すと、そこで区切ります。窓を閉じていても使えます。空にするとホットキーを使いません（話すボタンで話しかけます）。</p>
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
          <p className="sub">これだけ黙ると話し終わりとみなします。話している途中で答え始めてしまうなら長くし、答えが遅いと感じたら短くします（呼びかけを待つときは 1.5 秒より短くしません）。</p>
          <label className="radio">
            <input type="checkbox" checked={s.settings.followUp} onChange={(e) => void save({ followUp: e.target.checked })} />
            Altair が問いかけで答え終わったら、続けて 6 秒聞く（名前を呼ばずに答えられます。会話が終わる返事のあとは聞きません。話さなければ黙って待つのをやめます）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.bargeIn} onChange={(e) => void save({ bargeIn: e.target.checked })} />
            Altair が考えている・話している途中に話しかけたら、名前を呼ばなくても止めて聞く（やりとりの間だけマイクを開き、Altair 自身の声は捨てます。スピーカーの音を拾って止まるなら切るか、ヘッドホンを使います）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.wakeWord} disabled={!s.settings.enabled} onChange={(e) => void save({ wakeWord: e.target.checked })} />
            「アルタイル」と呼びかけて話しかける（「アルタイル、明日の天気は？」のように続けて言うか、「アルタイル」と呼んで「はい」のあとに話します）
          </label>
          <p className="sub">
            入れている間はマイクを開いたままにし、話し声を PC の中で聞き取って名前を探します。名前で始まらない声は、その場で捨てます（残さず、外にも送りません）。Altair が答えている途中でも、「アルタイル」と呼ぶと読み上げを止めて聞きます（上の「止めて聞く」を入れていれば、名前がなくても）。聞き取りの部品は起こしたままになります。トレイのメニューからも切れます。
          </p>
          <label className="radio">
            <input type="checkbox" checked={s.settings.warmOnOpen} onChange={(e) => void save({ warmOnOpen: e.target.checked })} />
            画面を開いたら声の部品を先に起こす（ホームや会話を開いたとき・Vega でボタンに触れたとき。話し始めてから起こすより数秒速く答えます）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.keepWarm} onChange={(e) => void save({ keepWarm: e.target.checked })} />
            声の部品を起こしたままにする（いつでもすぐ答えます。GPU を約 0.85GB、メモリを約 1GB 使い続けます）
          </label>
          <label className="radio">
            <input type="checkbox" checked={s.settings.gpu} onChange={(e) => void save({ gpu: e.target.checked })} />
            聞き取りを GPU で動かす（切ると CPU で、1 回に 10 秒以上かかります。GPU の空きが 1GB を切っているときも CPU で動かします）
          </label>
          <dl className="facts">
            <dt>聞き取り</dt>
            <dd>{s.engines.whisper ? (s.engines.whisperGpu === false ? "動いています（CPU）" : "動いています（GPU）") : "止めています（話しかけると起動します）"}</dd>
            <dt>読み上げ</dt>
            <dd>{s.engines.voicevox ? "動いています" : "止めています（話しかけると起動します）"}</dd>
          </dl>
          <p className="sub">{s.settings.keepWarm ? "起こしたままにしています（止めません）。" : "5 分使わなければ止めて、GPU とメモリを空けます。"}</p>
        </section>
      )}

      <section className="section" aria-labelledby="h-voice-time">
        <h2 id="h-voice-time">話し終えてから最初の声まで</h2>
        {s.median.count === 0 ? (
          <p className="sub">まだ測っていません。声で話すと、ここに出ます（Altair を起動し直すと消えます）。</p>
        ) : (
          <>
            <p>
              中央値は PC で <strong>{seconds(s.median.pc)}</strong>、Vega で <strong>{seconds(s.median.vega)}</strong> です（目標は PC 3 秒・Vega 5 秒。{s.median.count} 回）。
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
            <p className="sub">PC は無音の 0.8 秒を含みます。Vega は声が PC に届いてからの時間で、スマホから送る時間は入りません。</p>
          </>
        )}
      </section>
    </>
  );
}
