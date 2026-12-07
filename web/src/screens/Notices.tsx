// 知らせ（仕様書 8 章。M2-4・M4-2）：履歴（開いたら既読。1 つずつ「もう知らせない」）・種類ごとに「もう知らせない」・夜と 1 日の数・朝のまとめの時刻・残高の額・Vega の Web Push の登録
import { useEffect, useState } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { ago } from "../lib/format";
import { useLive } from "../lib/live";
import { useData } from "../lib/useData";
import { requestNewWork } from "./Work";

export interface NoticeItem {
  id: number;
  atMs: number;
  kind: string;
  title: string;
  body: string;
  urgent: boolean;
  link: string;
  state: string;
  readMs: number | null;
  /** 問いの知らせの選択肢（今やる・明日・無視。T1） */
  choices?: string[];
}

export interface NotifySettings {
  muted: string[];
  dailyMax: number;
  nightFrom: number;
  nightTo: number;
  balanceFloorUsd: number;
  /** 朝のまとめを出す時（日本時間） */
  morningHour: number;
  /** 昼のリマインドを出す時・夜の日課を聞く時・バックアップを聞くまでの日数（2026-12-07） */
  noonHour: number;
  eveningHour: number;
  backupDays: number;
}

interface NoticeList {
  items: NoticeItem[];
  unread: number;
  settings: NotifySettings;
  kinds: { kind: string; label: string }[];
  subscribed: boolean;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

const STATE_NOTE: Record<string, string> = { night: "夜なので朝にまとめました", summarized: "朝にまとめました", over: "1 日の数を超えたので、ここだけに残しました" };

/** ホームに出す、読んでいない知らせ（なければ何も出さない） */
export function RecentNotices({ max }: { max: number }) {
  const { data, reload } = useData<NoticeList>("/api/notices", 60_000);
  const unread = (data?.items ?? []).filter((n) => n.readMs == null).slice(0, max);
  if (!data || unread.length === 0) return null;
  return (
    <section className="section" aria-labelledby="h-notices">
      <div className="section-head">
        <h2 id="h-notices">お知らせ</h2>
        <a href="#/notices">すべて見る（{data.unread} 件）</a>
      </div>
      <NoticeRows items={unread} list={data} onChanged={reload} />
    </section>
  );
}

/** 知らせの種類を止める（知らせ 1 つの「もう知らせない」） */
function useMuteKind(list: NoticeList, onChanged: () => void) {
  const toast = useToast();
  return (kind: string) => {
    const label = list.kinds.find((k) => k.kind === kind)?.label ?? kind;
    api("/api/notices/settings", { method: "PUT", body: { ...list.settings, muted: [...list.settings.muted, kind] } })
      .then(() => toast({ text: `「${label}」はもう知らせません（設定の「知らせる種類」で戻せます）` }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(onChanged);
  };
}

/** 問いの知らせに答える（今やる＝作業の提案か画面を開く・明日・無視） */
function useAnswerNotice(onChanged: () => void) {
  const toast = useToast();
  return (n: NoticeItem, choice: string) => {
    api<{ propose?: { repoId: string; title: string; goal: string }; open?: string; snoozedUntil?: number }>(`/api/notices/${n.id}/answer`, { method: "POST", body: { choice } })
      .then((r) => {
        if (r.propose) requestNewWork(r.propose);
        else if (r.open) location.hash = r.open;
        else if (choice === "明日") toast({ text: "あすの朝にまた聞きます" });
        else toast({ text: "30 日のあいだ、この知らせは出しません" });
      })
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(onChanged);
  };
}

function NoticeRows({ items, list, onChanged }: { items: NoticeItem[]; list: NoticeList; onChanged: () => void }) {
  const mute = useMuteKind(list, onChanged);
  const answer = useAnswerNotice(onChanged);
  const can = (kind: string) => list.kinds.some((k) => k.kind === kind) && !list.settings.muted.includes(kind);
  return (
    <ul className="rows notices">
      {items.map((n) => (
        <li key={n.id} className={n.readMs == null ? "unread" : undefined}>
          <a className="row-link" href={n.link || "#/notices"}>
            <span className="row-main">
              <span className="strong">
                {n.urgent && <span className="tag urgent">急ぎ</span>}
                {n.title}
              </span>
              <span className="sub">
                {n.body}
                {STATE_NOTE[n.state] ? `（${STATE_NOTE[n.state]}）` : ""}
              </span>
            </span>
            <span className="sub">{ago(n.atMs)}</span>
          </a>
          {n.choices && (
            <div className="notice-choices" role="group" aria-label="答える">
              {n.choices.map((c, i) => (
                <button key={c} type="button" className={i === 0 ? "btn primary" : "btn"} onClick={() => answer(n, c)}>
                  {c}
                </button>
              ))}
            </div>
          )}
          {can(n.kind) && (
            <button type="button" className="link mute" onClick={() => mute(n.kind)}>
              もう知らせない
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}

/** 文字の base64url を、applicationServerKey に渡すバイトにする */
function keyBytes(b64: string): Uint8Array {
  const s = atob(b64.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((b64.length + 3) % 4));
  return Uint8Array.from(s, (c) => c.charCodeAt(0));
}

function PushSetting({ subscribed, onDone }: { subscribed: boolean; onDone: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const can = "serviceWorker" in navigator && "PushManager" in window && location.protocol === "https:";
  const on = async () => {
    setBusy(true);
    try {
      if ((await Notification.requestPermission()) !== "granted") throw new Error("通知が許可されていません。ブラウザーの設定で Altair の通知を許可してください");
      const { publicKey } = await api<{ publicKey: string }>("/api/push/key");
      const reg = await navigator.serviceWorker.ready;
      const old = await reg.pushManager.getSubscription();
      if (old) await old.unsubscribe();
      const sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(publicKey) as BufferSource });
      await api("/api/push/subscription", { method: "POST", body: sub.toJSON() });
      toast({ text: "この端末にお知らせが届くようにしました" });
    } catch (e) {
      toast({ text: message(e) });
    } finally {
      setBusy(false);
      onDone();
    }
  };
  const off = async () => {
    setBusy(true);
    try {
      const reg = await navigator.serviceWorker.ready;
      await (await reg.pushManager.getSubscription())?.unsubscribe();
      await api("/api/push/subscription", { method: "DELETE" });
      toast({ text: "この端末へのお知らせを止めました" });
    } catch (e) {
      toast({ text: message(e) });
    } finally {
      setBusy(false);
      onDone();
    }
  };
  return (
    <section className="section" aria-labelledby="h-push">
      <h3 id="h-push">この端末に届ける</h3>
      {!can ? (
        <p className="sub">この画面では通知を受け取れません。Tailscale の入り口（https）から開き、ホーム画面に足してから登録してください。</p>
      ) : (
        <>
          <p className="sub">
            {subscribed ? "この端末に届きます。" : "まだ届きません。"}PC を操作しているあいだ（最後の操作から 2 分）は、PC だけに出します。中身は題名と 1 行だけで、コードや差分は送りません。
          </p>
          <div className="row-actions">
            {subscribed ? (
              <button type="button" className="btn" disabled={busy} onClick={off}>
                届けるのをやめる
              </button>
            ) : (
              <button type="button" className="btn primary" disabled={busy} onClick={on}>
                この端末に届ける
              </button>
            )}
          </div>
        </>
      )}
    </section>
  );
}

/** 知らせの画面（ナビの設定の上。2026-12-02 に設定から分けた） */
export function NoticesScreen() {
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>お知らせ</h1>
          <p className="sub">これまでのお知らせと、知らせる種類・時間帯です。</p>
        </div>
      </header>
      <NoticeSettings />
    </div>
  );
}

/** 知らせの中身：履歴・この端末に届ける・種類・うるさくしない */
export function NoticeSettings() {
  const live = useLive();
  const toast = useToast();
  const { data, reload } = useData<NoticeList>("/api/notices");
  const [s, setS] = useState<NotifySettings>();
  useEffect(() => {
    if (data) setS(data.settings);
  }, [data]);
  // 開いたら既読にする
  useEffect(() => {
    api("/api/notices/read", { method: "POST", body: {} }).catch(() => {});
  }, []);
  if (!data || !s) return <p className="sub">読んでいます…</p>;
  const save = (next: NotifySettings) => {
    setS(next);
    api<NotifySettings>("/api/notices/settings", { method: "PUT", body: next })
      .then(setS)
      .catch((e: unknown) => {
        toast({ text: message(e) });
        reload();
      });
  };
  const test = () =>
    api<{ pc: boolean; pushed: number }>("/api/notices/test", { method: "POST", body: {} })
      .then((r) => toast({ text: `試しに送りました（PC：${r.pc ? "出しました" : "窓がないので出していません"}・スマホ：${r.pushed} 台）` }))
      .catch((e: unknown) => toast({ text: message(e) }));
  const num = (v: string, lo: number, hi: number) => Math.min(hi, Math.max(lo, Math.round(Number(v) || 0)));
  return (
    <>
      <section className="section" aria-labelledby="h-history">
        <div className="section-head">
          <h3 id="h-history">これまでのお知らせ</h3>
          <button type="button" className="btn" onClick={test}>
            試しに送る
          </button>
        </div>
        {data.items.length === 0 ? <p className="sub">まだお知らせはありません。</p> : <NoticeRows items={data.items} list={data} onChanged={reload} />}
      </section>
      {live.vega && <PushSetting subscribed={data.subscribed} onDone={reload} />}
      <section className="section" aria-labelledby="h-kinds">
        <h3 id="h-kinds">知らせる種類</h3>
        {data.kinds.map((k) => (
          <label key={k.kind} className="radio">
            <input
              type="checkbox"
              checked={!s.muted.includes(k.kind)}
              onChange={(e) => save({ ...s, muted: e.target.checked ? s.muted.filter((m) => m !== k.kind) : [...s.muted, k.kind] })}
            />
            {k.label}
          </label>
        ))}
        <p className="sub">外したものは、もう知らせません（履歴にも残しません）。</p>
      </section>
      <section className="section" aria-labelledby="h-quiet">
        <h3 id="h-quiet">うるさくしない</h3>
        <label className="field-inline">
          <span>1 日に知らせる数（急ぎは数えない）</span>
          <input type="number" min={0} max={100} value={s.dailyMax} onChange={(e) => save({ ...s, dailyMax: num(e.target.value, 0, 100) })} />
        </label>
        <label className="field-inline">
          <span>夜（急ぎ以外を朝にまとめる）</span>
          <input type="number" min={0} max={23} value={s.nightFrom} aria-label="夜の始まり（時）" onChange={(e) => save({ ...s, nightFrom: num(e.target.value, 0, 23) })} />
          <span>時から</span>
          <input type="number" min={0} max={23} value={s.nightTo} aria-label="夜の終わり（時）" onChange={(e) => save({ ...s, nightTo: num(e.target.value, 0, 23) })} />
          <span>時まで</span>
        </label>
        <label className="field-inline">
          <span>朝のまとめを出す時刻（期限の知らせもこの時刻から）</span>
          <input type="number" min={0} max={23} value={s.morningHour} aria-label="朝のまとめの時（時）" onChange={(e) => save({ ...s, morningHour: num(e.target.value, 0, 23) })} />
          <span>時</span>
        </label>
        <label className="field-inline">
          <span>昼のリマインド（今日までのタスク・承認待ち）を出す時刻</span>
          <input type="number" min={0} max={17} value={s.noonHour} aria-label="昼のリマインドの時（時）" onChange={(e) => save({ ...s, noonHour: num(e.target.value, 0, 17) })} />
          <span>時</span>
        </label>
        <label className="field-inline">
          <span>夜の日課（MediaShelf のダウンロード）を聞く時刻</span>
          <input type="number" min={0} max={23} value={s.eveningHour} aria-label="夜の日課の時（時）" onChange={(e) => save({ ...s, eveningHour: num(e.target.value, 0, 23) })} />
          <span>時</span>
        </label>
        <label className="field-inline">
          <span>前回のバックアップからこの日数たったら、取るかを聞く</span>
          <input type="number" min={1} max={365} value={s.backupDays} aria-label="バックアップを聞くまでの日数" onChange={(e) => save({ ...s, backupDays: num(e.target.value, 1, 365) })} />
          <span>日</span>
        </label>
        <label className="field-inline">
          <span>DeepSeek の残高がこれを下回ったら知らせる（ドル）</span>
          <input
            type="number"
            min={0}
            step={1}
            value={s.balanceFloorUsd}
            onChange={(e) => save({ ...s, balanceFloorUsd: Math.max(0, Number(e.target.value) || 0) })}
          />
        </label>
        <p className="sub">同じお知らせは 24 時間に 1 回まで、予算のお知らせはその月に 1 回だけです。</p>
      </section>
    </>
  );
}
