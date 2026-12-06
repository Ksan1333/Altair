// 計画の承認と「止めて聞く」（仕様書 7 章。M2-1）。どちらも承認待ちなので、承認のカードと同じ見た目で目立たせる。
import { useState } from "react";
import { api } from "../lib/api";
import { useLive } from "../lib/live";
import { questionFromResult, questionOptions } from "../lib/question";
import type { TaskDetail, TaskEvent } from "../lib/types";
import { AGY_OK, CLAUDE_OK, MODELS } from "../screens/Work";
import { Markdown } from "./Markdown";
import { QuestionCard } from "./QuestionCard";
import { useToast } from "./Toast";
import { WorkShots } from "./WorkShots";

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** 計画の承認待ち：計画を読み、この計画で進めるか、直してほしい点を書いて作り直してもらう */
export function PlanCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const toast = useToast();
  const [revising, setRevising] = useState(false);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const answer = (approve: boolean) => {
    setBusy(true);
    api(`/api/tasks/${task.id}/plan`, { method: "POST", body: { approve, note: note.trim() || null } })
      .then(() => toast({ text: approve ? "計画で進めます" : "計画を直してもらいます" }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(() => {
        setBusy(false);
        setRevising(false);
        setNote("");
        onDone();
      });
  };
  return (
    <section className="approval" aria-label="計画の承認待ち">
      <div className="approval-head">
        <span className="approval-tag">計画の承認待ち</span>
      </div>
      <p className="approval-q">この計画で進めてよいですか？</p>
      {/* 依頼をどう受け取ったか（計画の 1 行目。2026-12-03）。ずれていたら「直してもらう」で伝える */}
      {task.interpretation && (
        <p className="plan-interpret">
          <span className="sub">こう受け取りました</span>
          <span className="strong">{task.interpretation}</span>
        </p>
      )}
      <div className="plan-text" tabIndex={0} role="region" aria-label="計画">
        <Markdown text={task.plan} />
      </div>
      {revising && (
        <label className="approval-reason">
          <span className="sub">直してほしい点（モデルに伝わります）</span>
          <textarea value={note} rows={3} maxLength={5000} onChange={(e) => setNote(e.target.value)} autoFocus />
        </label>
      )}
      <div className="approval-actions">
        {revising ? (
          <>
            <button type="button" className="btn primary" disabled={busy || !note.trim()} onClick={() => answer(false)}>
              直してもらう
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => setRevising(false)}>
              やめる
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn primary" disabled={busy} onClick={() => answer(true)}>
              この計画で進める
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => setRevising(true)}>
              直してもらう
            </button>
          </>
        )}
      </div>
    </section>
  );
}

/** 止めて聞いている作業。わけ（確認に落ちた・お金・月・時間・承認が多すぎる）で選べることを変える */
export function StuckCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  if (task.stuckWhy === "question") return <StuckQuestion task={task} onDone={onDone} />;
  if (task.stuckWhy === "conflict" || task.stuckWhy === "workflow" || task.stuckWhy === "push" || task.stuckWhy === "folder_changed") return <MergeCard task={task} onDone={onDone} />;
  if (task.stuckWhy && task.stuckWhy !== "check") return <LimitCard task={task} onDone={onDone} />;
  return <CheckStuckCard task={task} onDone={onDone} />;
}

/** 取り込みの承認待ち（見てから）と、取り込みで止めて聞いている作業（衝突・ワークフロー・push できない） */
export function MergeCard({ task, onDone, onFiles }: { task: TaskDetail; onDone: () => void; onFiles?: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const post = (path: string, ok: string) => {
    setBusy(true);
    api(path, { method: "POST", body: {} })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  const review = task.status === "review";
  const why = task.stuckWhy;
  // フォルダーの写しの作業は、push の代わりに元のフォルダーへ書き戻す（2026-12-06）
  const copy = task.folder?.kind === "copy";
  const tag = review ? (copy ? "反映を待っています" : "取り込みの承認待ち") : "止めて聞いています";
  const q = copy
    ? review
      ? `確認が通りました。元のフォルダー（${task.folder?.source}）に書き戻してよいですか？書き戻す前に元を控えに取り、「元に戻す」で戻せます。`
      : "写しを作ってから、元のフォルダーが変わっていました。書き戻していません"
    : review
      ? "確認が通りました。取り込んで（push して）よいですか？"
      : why === "conflict"
        ? "最新に rebase すると衝突します"
        : why === "workflow"
          ? "GitHub Actions のワークフローが変わっています"
          : "取り込めませんでした";
  const go = copy ? (review ? "反映する" : "それでも反映する（上書き）") : review ? "取り込む" : why === "workflow" ? "ワークフローも含めて取り込む" : "もう一度取り込む";
  return (
    <section className="approval" aria-label={tag}>
      <div className="approval-head">
        <span className="approval-tag">{tag}</span>
      </div>
      <p className="approval-q">{q}</p>
      <WorkShots task={task} />
      <p className="sub approval-why">{review ? `${task.files?.length ? `${task.files.length} 個のファイルを変えています。` : ""}差分を見てから決めてください。` : task.result}</p>
      <div className="approval-actions">
        <button type="button" className={why === "workflow" || why === "folder_changed" ? "btn danger" : "btn primary"} disabled={busy} onClick={() => post(`/api/tasks/${task.id}/merge`, copy ? "元のフォルダーに反映しました" : review ? "取り込みます" : "もう一度取り込みます")}>
          {go}
        </button>
        {onFiles && (
          <button type="button" className="btn" onClick={onFiles}>
            差分を見る
          </button>
        )}
        <button type="button" className="btn danger" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/discard`, "捨てました")}>
          やめる（捨てる）
        </button>
      </div>
    </section>
  );
}

/** 予約した作業（順番待ち）：始める時刻と、今すぐ始める・予約をやめる */
export function QueuedCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const post = (path: string, ok: string) => {
    setBusy(true);
    api(path, { method: "POST", body: {} })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  return (
    <section className="approval" aria-label="予約">
      <div className="approval-head">
        <span className="approval-tag">予約</span>
      </div>
      <p className="approval-q">{task.result || "順番を待っています"}</p>
      <p className="sub approval-why">時刻になったら Altair が始めます。途中で混む時間帯に入っても止めません。</p>
      <div className="approval-actions">
        <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/start`, "今すぐ始めます")}>
          今すぐ始める
        </button>
        <button type="button" className="btn danger" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/stop`, "予約をやめました")}>
          予約をやめる
        </button>
      </div>
    </section>
  );
}

/** 上限で止めた：上限を上げて（延ばして）続けるか、やめる。月の上限は設定の予算を上げるまで続けられない */
function LimitCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const post = (path: string, body: unknown, ok: string) => {
    setBusy(true);
    api(path, { method: "POST", body })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  const why = task.stuckWhy;
  const nextYen = Math.min(100000, Math.max((task.limitYen ?? 0) * 2, Math.ceil(task.yen) + 100));
  const nextMin = Math.min(1440, task.limitMin + 60);
  const q =
    why === "money"
      ? "1 つの作業の上限に達しました。続けますか？"
      : why === "time"
        ? "時間の上限に達しました。続けますか？"
        : why === "approvals"
          ? "コマンドの承認が多すぎるので止めました。続けますか？"
          : "月の上限に達しました";
  return (
    <section className="approval" aria-label="止めて聞いています">
      <div className="approval-head">
        <span className="approval-tag">止めて聞いています</span>
      </div>
      <p className="approval-q">{q}</p>
      <p className="sub approval-why">{task.result}</p>
      <div className="approval-actions">
        {why === "money" && (
          <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/resume`, { limitYen: nextYen }, `上限を ${nextYen} 円にして続けます`)}>
            上限を {nextYen.toLocaleString("ja-JP")} 円にして続ける
          </button>
        )}
        {why === "time" && (
          <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/resume`, { limitMin: nextMin }, `上限を ${nextMin} 分にして続けます`)}>
            上限を {nextMin} 分にして続ける
          </button>
        )}
        {why === "approvals" && (
          <button type="button" className="btn" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/resume`, {}, "続けます")}>
            続ける（もう 5 回まで聞きます）
          </button>
        )}
        {why === "month" && (
          <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/resume`, {}, "続けます")}>
            予算を上げたので続ける
          </button>
        )}
        <button type="button" className="btn" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/claude`, {}, CLAUDE_OK)}>
          Claude に回す
        </button>
        <button type="button" className="btn" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/agy`, {}, AGY_OK)} title="作業の worktree で Antigravity CLI（agy）を新しい窓に開きます">
          Antigravity に回す
        </button>
        <button type="button" className="btn danger" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/discard`, undefined, "捨てました")}>
          やめる（捨てる）
        </button>
      </div>
    </section>
  );
}

/** 確認に続けて落ちた（3+2）：ふだんのモデルで 3 回落ちたら、上のモデルで最大 2 回やり直すか、やめるかを選ぶ。勝手にモデルを上げない */
function CheckStuckCard({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const last = [...task.events].reverse().find((e: TaskEvent) => e.kind === "check" || e.kind === "shots");
  const body = last?.body as { tail?: unknown; issues?: unknown } | null;
  const tail = typeof body?.tail === "string" ? body.tail : "";
  const issues = Array.isArray(body?.issues) ? body.issues.filter((x): x is string => typeof x === "string") : [];
  const post = (path: string, body: unknown, ok: string) => {
    setBusy(true);
    api(path, { method: "POST", body })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: message(e) }))
      .finally(() => {
        setBusy(false);
        onDone();
      });
  };
  // 上のモデル（MODELS[1] は DeepSeek Pro）。括弧はボタンでは省く
  const upper = MODELS[1];
  const upperName = upper.label.replace(/（.*）/, "");
  const onUpper = task.model === upper.id;
  // 上のモデルを勧めるかは本体が決める（外へ出さないリポジトリ・作業の場所のせいの失敗では勧めない。2026-12-04）
  const noUpgrade = !task.upgradeOffered && !onUpper;
  // 作業の場所のせいで落ちたときは、モデルを変えても直らない（2026-12-01 に上のモデルでやり直して 0.5 ドル使った）。
  // 画面の確かめの道具が動かないとき（shots.env）も同じ扱いにする
  const env = last != null && task.events.some((e: TaskEvent) => (e.kind === "check.env" || e.kind === "shots.env") && e.atMs >= last.atMs);
  return (
    <section className="approval" aria-label="止めて聞いています">
      <div className="approval-head">
        <span className="approval-tag">止めて聞いています</span>
      </div>
      <p className="approval-q">
        {onUpper
          ? "上のモデルでも直りませんでした。どうしますか？"
          : issues.length > 0
            ? "画面の確かめで直す所が見つかりました。どうしますか？"
            : "確認のコマンドが続けて落ちました。どうしますか？"}
      </p>
      <p className="sub approval-why">
        {env
          ? "コードではなく作業の場所（道具・ネット・権限）のせいで落ちました。やり直しても直らないので、捨ててから Altair の作業の場所を直してください。"
          : task.result}
      </p>
      {issues.length > 0 && (
        <details className="check-tail" open>
          <summary>画面の確かめで見つかった不具合</summary>
          <pre>{issues.map((i) => `- ${i}`).join("\n")}</pre>
        </details>
      )}
      {tail && (
        <details className="check-tail">
          <summary>最後の確認の出力</summary>
          <pre>{tail}</pre>
        </details>
      )}
      <div className="approval-actions">
        {!env && !onUpper && !noUpgrade && (
          <button type="button" className="btn primary" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/retry`, { model: upper.id }, `${upperName}でやり直します`)}>
            {upperName}でやり直す（残り 2 回）
          </button>
        )}
        {(onUpper || (noUpgrade && !env)) && (
          <button type="button" className="btn" disabled={busy} onClick={() => post(`/api/tasks/${task.id}/retry`, {}, "同じモデルでやり直します")}>
            同じモデルでもう一度
          </button>
        )}
        <button type="button" className="btn" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/claude`, {}, CLAUDE_OK)}>
          Claude に回す
        </button>
        <button type="button" className="btn" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/agy`, {}, AGY_OK)} title="作業の worktree で Antigravity CLI（agy）を新しい窓に開きます">
          Antigravity に回す
        </button>
        <button type="button" className="btn danger" disabled={busy || !task.worktree} onClick={() => post(`/api/tasks/${task.id}/discard`, undefined, "捨てました")}>
          やめる（捨てる）
        </button>
      </div>
    </section>
  );
}

/** エージェントの聞き返しで止まっている作業（2026-12-06）。待っている問いがあればその問いと選択肢を、
 *  OpenCode が起動し直して問いが消えていれば作業の文から問いを出して答えられるようにする（答えは一言として続ける） */
function StuckQuestion({ task, onDone }: { task: TaskDetail; onDone: () => void }) {
  const live = useLive();
  const a = live.approvals.find((x) => x.taskId === task.id && x.kind === "question");
  const done = () => {
    live.reload();
    onDone();
  };
  if (a) return <QuestionCard taskId={task.id} question={String(a.body.text ?? questionFromResult(task.result))} options={questionOptions(a.body)} createdMs={a.createdMs} onDone={done} openLink={false} />;
  return <QuestionCard taskId={task.id} question={questionFromResult(task.result)} onDone={done} openLink={false} />;
}
