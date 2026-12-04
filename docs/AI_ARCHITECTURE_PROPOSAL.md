# Altair AI アーキテクチャ提案

- 対象: Altair（`altair/9a476055`、HEAD `61ce3aa`）
- 作成日: 2026-12-03
- 状態: 提案（コードは変更していない。承認後に実装へ進む）
- 目的: Altair を「自己分析・設計・実装・テスト・改善まで行える高性能 AI」へ発展させるための、現状把握・課題・推奨構成・実装順序・テスト方法・リスク・未確認事項を 1 つにまとめる。

> この文書は仕様書ではない。実装の正は `docs/APP_SPECIFICATION.md` とコード。ここでは「いま何ができていて、どこがずれていて、次にどうするか」を提案する。

---

## 1. 要約（推奨案）

**推奨は「Rust 側に決定論的な Model Router と評価ループを置き、OpenCode は作業者として使い続ける」案（B）。**

- モデル選択を、プロンプト任せではなく Rust のルールで決める。入力は「タスク種別・複雑さ・プライバシー・予算・締切・必要能力（道具呼び出し・画像・長文）・稼働状況」。
- 候補は既存の DeepSeek Flash / DeepSeek V4 Pro / Kimi / OpenRouter 無料 / ローカル Qwen。ただし「使える」と「使ってよい」を分けて判定する。
- 既存の安全装置（worktree・承認・資格情報マネージャー・予算/時間上限・監査ログ）は維持し、ルーターはその内側でだけ動く。
- 「自己改善」は、**計測 → オフライン評価 → 改善案の生成 → 人間の承認 → worktree で実装 → 確認 → 取り込み**のループにする。モデルの自律的な本番マージ・自己書き換え・無承認の高額モデル切替はしない。
- まずは既存実装と仕様のずれ（第 3 章）を直し、そのうえでルーターと評価基盤を段階的に足す。

---

## 2. 現状の事実（コードで確認したこと）

### 2.1 モデルの階層

| 役割 | 値 | 根拠 |
| --- | --- | --- |
| 普段のモデル | `deepseek/deepseek-flash` | `crates/altair-core/src/opencode/config.rs:124` |
| 上のモデル（設計・格上げ） | `deepseek/deepseek-v4-pro` | `crates/altair-core/src/work/flow.rs:44` |
| 画像を読むモデル | `moonshotai/kimi-k3.1-pro` | `crates/altair-core/src/upload.rs:10` |
| 予備（0 円） | OpenRouter 無料 → ローカル | `crates/altair-core/src/relay/mod.rs:114-129`、`settings.rs:113-124` |

- OpenCode に見せるプロバイダーは `deepseek` と `moonshotai` だけ（`relay::default_routes()`。`crates/altair-core/src/opencode/mod.rs:123-130`）。OpenRouter とローカルは中継の内側だけで使う。
- OpenCode に渡すモデル一覧は、既定の料金表のキーから作る（`opencode/config.rs:302-315`）。いまは `deepseek-flash`・`deepseek-v4-pro`・`kimi-k3.1-pro` の 3 つ。
- 作業で頼めるモデルは `check_model` が制限する。外部プロバイダー（既定の道）だけ許可し、料金表にないモデルは拒否する（`work.rs:738-765`、`work.rs:87-91`）。**ローカルは作業には使えない**（`local` は既定の道に含まれない）。

### 2.2 作業の流れ（計画 → 実行 → 確認 → 取り込み）

```mermaid
flowchart LR
  req["依頼"] --> pick["モデル選択<br/>work.rs"]
  pick --> plan["計画<br/>altair-plan"]
  plan --> approve["計画の承認"]
  approve --> exec["実行<br/>altair"]
  exec --> check["確認<br/>Rust が実行"]
  check -->|通った| merge["取り込み"]
  check -->|落ちた| fix["直させる<br/>最大 MAX_FIX_ATTEMPTS"]
  fix --> check
  check -->|続けて落ちた| escalate["上のモデルへ格上げ<br/>1 回だけ"]
  escalate --> check
  check -->|それでも落ちた| stuck["止めて聞く"]
```

- 計画は上のモデルに書かせ、承認後は普段のモデルに戻して実行する（`work.rs:250-259`、`flow.rs:435-445`）。
- 確認に落ちたときの再試行回数は `MAX_FIX_ATTEMPTS = 5`（`flow.rs:22`）。5 回目で `Next::Stuck` になり（`flow.rs:191-204`、`flow.rs:530-543`）、そこで初めて上のモデルへ自動格上げする（`flow.rs:537-542`、`flow.rs:573-630`）。格上げ後もさらに同じ回数だけ直させる。
- 計画の 1 行目に「解釈：」を出させる（`flow.rs:24-41`）。
- 大きな頼みは上のモデルで最大 8 件に分割する（`batch.rs:22`、`batch.rs:98`）。
- 確認はモデルの報告ではなく Rust が実行する（`flow.rs:520`、仕様書 7 章）。
- 同時実行は既定 2 本、`maxRunning` で 1〜4（`settings.rs:329`、`sched.rs:75-96`）。

### 2.3 費用・予算・記録

- 既定予算は月 5,000 円、1 作業 30 円・30 分（`settings.rs:88-95`）。レート既定 159 円/ドル（`settings.rs:318`）。
- 料金表は「プロバイダー/モデル」単位。DeepSeek は混む時間帯 2 倍、Kimi はキャッシュ書き込みあり（`pricing.rs:32-66`）。
- 呼び出しごとに `usage` を 1 行記録する。状態は `ok`・`uncounted`・`refused`・`unpriced`・`error`（`db/usage.rs:9-24`、仕様書 6 章）。
- 月の上限・作業の上限は中継が見る（`relay/mod.rs:624-648`）。上限到達時は 402 で断り、OpenCode がやり直さないよう本文に数字と英字を入れない（`relay/mod.rs:60-74`）。
- 承認回数が多すぎる作業は止める（`MAX_APPROVALS = 5`、`limits.rs:48`）。
- 残高は 1 日 1 回取得して記録し、設定額を下回れば知らせる（`notify.rs:464-495`）。**使った額との 10% 突き合わせは未実装**。

### 2.4 0 円フォールバック（Issue #3）

- `settings.fallback` は `enabled`・`chain`・`maxAttempts`。既定は OpenRouter の無料モデル → ローカル（`settings.rs:98-133`）。
- 中継は、いつものモデルが使えないとき（鍵なし・上限・429/5xx・残高切れ・鍵切れ・1 日上限）に、`chain` の 0 円モデルを順に試す（`relay/mod.rs:342-435`）。
- フォールバック候補の料金は **常に 0 円として扱う**（`relay/mod.rs:424-431`）。予算には足さない。
- 送り先が「ローカルだけ」のリポジトリでは、外部のフォールバックを使わない（`relay/mod.rs:594-622`）。
- フォールバックは中継の内側で完結し、**作業のイベントにも画面の知らせにも残らない**（`relay/mod.rs:466-491` は usage だけ記録）。

### 2.5 会話・分割・記憶

- 会話の既定モデルは `DEFAULT_MODEL`。画像がある回は Kimi（`upload.rs:10`、`artifact_tests.rs:660-679`）。
- 会話から作業を扱う道具（`work_list`・`work_say`・`work_act`・`work_start`・`repo_*`）がある（`work/assist.rs:1-80`）。
- 先回りの文脈集め（git の最近の commit・status・関係ファイル）がある（`work/ahead.rs`、CHANGELOG `[Unreleased]`）。
- 記憶は会話・作業の指示に添える。送り先が「ローカルだけ」の会話は覚えない（仕様書 5 章・9 章）。

---

## 3. 仕様と実装のずれ（先に直す候補）

| ID | 事実 | 仕様・意図 | 影響 | 提案 |
| --- | --- | --- | --- | --- |
| G-1 | 確認の再試行は 5 回（`flow.rs:22`）。5 回目で自動格上げ（`flow.rs:538-542`）。 | 仕様書 7 章は「続けて 2 回落ちたら、勝手にモデルを上げずに止めて聞く」（`APP_SPECIFICATION.md:336`、AUTO-05 は `:378`）。一方 CHANGELOG は 2026-12-03 に「2 回から 5 回へ」「上のモデルに格上げ」と記録する。 | 仕様書と実装が食い違う。費用と時間が増える。承認前に高額モデルへ進む。 | 設定化する（`fixAttempts` と `escalateOnStuck`）。既定は 2026-12-03 の希望（5 回・格上げ）に合わせるが、**高額モデルへの格上げだけは承認を挟む**。仕様書・CHANGELOG・`flow.rs:6-8`・`limits.rs:106` を一致させる。 |
| G-2 | 難しい作業の上のモデルは `deepseek/deepseek-v4-pro`（`flow.rs:44`）。 | 仕様書 4 章の表は Kimi `kimi-k3.1-pro` を「大きな設計、DeepSeek が 2 回続けて確認に落ちたとき」に使う（`APP_SPECIFICATION.md:94`、13 章 `:650`）。 | どちらが「上」かが曖昧。Kimi は画像専用になっている。 | 役割を決める。推奨は「設計は V4 Pro、行き詰まりの最後の切札は Kimi（承認付き）」。仕様書と料金表の位置づけを更新する。 |
| G-3 | `auto_upgrade` 既定 true で、計画を上のモデルにし、詰まると自動で格上げする（`settings.rs:300-301`、`work.rs:252-259`、`flow.rs:573-630`）。 | 仕様書 11 章は「高いモデル（Kimi など）への切り替え」を承認が要る操作にしている（`APP_SPECIFICATION.md:580`）。 | 承認なしに高額モデルへ切り替わる。 | ルーター導入時に「高額モデルへの切替は承認」を強制する。自動格上げは「同じ料金帯の範囲」に限定する。 |
| G-4 | フォールバックのローカルは `http://127.0.0.1:11434/v1` の `qwen2.5-coder:7b`（`relay/mod.rs:123-127`、`settings.rs:119`）。 | 仕様書 4 章はローカルの Qwen3.6-35B-A3B（llama.cpp）を想定（`APP_SPECIFICATION.md:95`）。13 章は llama.cpp を `127.0.0.1:8080` と書く（`:652`）。 | 実際には Ollama 前提の値で、仕様の llama.cpp 構成と合わない。ローカル作業もできない（`work.rs:754-757`）。 | ローカルの待ち受けとモデル名を 1 か所に集約。llama.cpp に寄せるのか Ollama を正式採用するのかを決める。 |
| G-5 | フォールバック候補の料金を無条件で 0 円にする（`relay/mod.rs:424-431`）。 | 仕様は「0 円のモデルへ切り替える」（`APP_SPECIFICATION.md:96, 110, 365`）。 | `chain` に有料モデルを書くと、支出に数えず上限も無視して使ってしまう。 | `chain` は「0 円と確認できたモデル」だけ許可する。設定読込時に料金表と照合し、0 円以外は拒否または警告。 |
| G-6 | フォールバックに能力（道具呼び出し・画像・長文）の判定がない。 | 仕様は「続けられる」ことだけを言う（`:365`）。 | 道具を呼べない無料モデルに切り替わると、作業が静かに壊れる。 | 能力レジストリを足し、作業には `tool_calling` 必須とする。満たさない候補は飛ばす。 |
| G-7 | フォールバックが作業イベントに残らない。 | 監査ログの方針（仕様書 11 章）。 | 利用者が「弱いモデルで進んだ」ことに気づけない。 | `model.fallback` イベントと画面の知らせを足す。 |
| G-8 | 残高は取得・低残高通知だけ（`notify.rs:464-495`）。 | 仕様書 4 章は「残高 API と 1 日 1 回突き合わせ、差が 10% を超えたら知らせる」（`APP_SPECIFICATION.md:132`、6 章 `:304`）。 | `uncounted` の取りこぼしを検知できない。 | 取得残高と `usage` の累計を突き合わせ、差が閾値を超えたら知らせる。 |
| G-9 | `flow.rs` 冒頭は「勝手にモデルを上げない」（`:8`）、`limits.rs:106` は「2 回落ちました」。 | 実装は 5 回 + 自動格上げ。 | 読み手が誤解する。 | 実装を決めたあとにコメントと文言を直す。 |
| G-10 | 分割は上のモデル固定（`batch.rs:98`）。 | 仕様書 6 章の分割。 | 短い分割でも高額モデルを使う。 | 分割の複雑さでモデルを選ぶ（ルーター経由）。 |

---

## 4. 目標アーキテクチャ

### 4.1 層

```mermaid
flowchart TB
  UI["画面・声・会話"] --> INTENT["意図とタスク分類<br/>Rust・決定論"]
  INTENT --> ROUTER["Model Router<br/>Rust・決定論"]
  POLICY["Policy & Budget<br/>送り先・予算・承認"] --> ROUTER
  CAP["能力レジストリ<br/>道具・画像・文脈・料金"] --> ROUTER
  ROUTER --> PLAN["Planner"]
  ROUTER --> EXEC["Executor"]
  ROUTER --> CHECK["Verifier<br/>Rust の確認コマンド"]
  ROUTER --> REVIEW["Reviewer<br/>差分・リスク・仕様整合"]
  PLAN --> EXEC --> CHECK --> REVIEW
  CHECK -->|落ちた| EXEC
  REVIEW -->|危険・不一致| HUMAN["承認・停止"]
  EXEC --> MEM["記憶・文脈"]
  CHECK --> EVAL["評価・計測"]
  REVIEW --> EVAL
  EVAL --> REPORT["改善案<br/>worktree の作業として提案"]
  REPORT --> HUMAN
```

役割:

- **Intent / Task Classification**: 依頼を `chat`・`research`・`plan`・`execute`・`fix`・`review`・`split`・`summarize`・`memory`・`title`・`vision` に分ける。分類は文字数・行数・パス・キーワード・画像の有無・リポジトリの送り先で決める。LLM に分類させない（安く、再現できる）。
- **Policy & Budget**: 既存の `check_model`、`over_budget`、`limits`、`allow_external_fallback` を集約する。ルーターはここを通らない候補を出さない。
- **Capability Registry**: モデルごとの「できること」を持つ。静的表（設定・コード）と、実行時の観測（成功/失敗）を分ける。
- **Model Router**: 候補を絞り、優先順位を付け、決定理由を記録する。LLM を使わない。
- **Planner / Executor / Verifier / Reviewer**: 既存の OpenCode エージェントと Rust の確認を拡張する。Reviewer は新規（差分と仕様の整合を見る）。
- **Evaluation**: 作業結果・確認の通過・修正回数・格上げ・フォールバック・費用・時間をモデル別/タスク別に集計する。
- **Improvement**: 評価から改善案を作り、**人間が承認したものだけ**を worktree の作業として実装する。

### 4.2 Model Router の設計

#### 4.2.1 入力

| 入力 | 例 | 出どころ |
| --- | --- | --- |
| `task_kind` | `chat` / `plan` / `execute` / `fix` / `review` / `split` / `vision` | 分類器 |
| `complexity` | `small` / `normal` / `large` | 文字数・行数・パス数・確認コマンドの重さ |
| `repo_destination` | `open` / `norecord` / `local` | `repos.destination` |
| `needs_tools` | true / false | 作業・調査は true、題名付けは false |
| `needs_vision` | true / false | 画像の添付 |
| `context_tokens` | 見積り | 依頼・文脈・AGENTS.md |
| `budget_left_yen` | 残り | `over_budget` |
| `deadline` | 今すぐ / 空き時間帯 | `sched` |
| `health` | 稼働 / 429 / 402 / 鍵なし | 直近の `usage` と中継の観測 |

#### 4.2.2 候補と能力（案）

| モデル | 位置づけ | 道具 | 画像 | 長文 | 費用 | 備考 |
| --- | --- | --- | --- | --- | --- | --- |
| `deepseek/deepseek-flash` | 普段 | 要確認 | 不可 | 可 | 最安 | 既定 |
| `deepseek/deepseek-v4-pro` | 設計・難所 | 要確認 | 不可 | 可 | 中 | 既存の上のモデル |
| `moonshotai/kimi-k3.1-pro` | 画像・最終切札 | 要確認 | 可 | 可 | 高 | 承認付き |
| `openrouter/...:free` | 予備 | **要確認** | 要確認 | 要確認 | 0 円 | 能力はモデルごとに違う |
| `local/qwen...` | ローカル限定 | **要確認** | 不可 | 可 | 0 円 | 待ち受けの統一が前提 |

> 「要確認」は第 11 章の未確認事項。実装時に小さな probe で確認し、結果を能力レジストリに固定する。推測で true にしない。

#### 4.2.3 ゲート（この順で落とす）

1. **Privacy gate**: `repo_destination == local` なら `local` 以外を候補から外す。`norecord` なら記録を残さない経路だけ。
2. **Budget gate**: 月/作業の残りが 0 なら有料モデルを外す。0 円だけ残す。`bad_rate` なら全部止める。
3. **Capability gate**: `needs_tools` なら `tools == true`、`needs_vision` なら `vision == true`、`context_tokens` が `context_limit` 以下。
4. **Preference gate**: タスク種別の既定順（下の表）に並べる。
5. **Health gate**: 直近の失敗（429/5xx/402/鍵なし）が多いモデルを後ろへ。ただし 402（残高・鍵）は学習しない（設定ミスなので人に知らせる）。
6. **Fallback**: 残った候補の後ろに、設定の `fallback.chain` を能力と 0 円条件で濾して足す。

#### 4.2.4 タスク別の既定順（案）

| タスク | 第 1 | 第 2 | 第 3 | 備考 |
| --- | --- | --- | --- | --- |
| `chat`（短い） | Flash | V4 Pro | 0 円 | 画像があれば Kimi |
| `chat`（長い・調査） | Flash | V4 Pro | 0 円 | 調査は出典付き |
| `plan`（小） | Flash | V4 Pro | 0 円 | 短い依頼は計画を省く |
| `plan`（大） | V4 Pro | Kimi（承認） | Flash | Kimi は最後の切札 |
| `execute` | Flash | V4 Pro | 0 円 | 承認後は安いモデル |
| `fix` | Flash | V4 Pro | 0 円 | 2 回で止めて聞く |
| `review` | V4 Pro | Kimi（承認） | Flash | 新規 |
| `split` | V4 Pro | Flash | 0 円 | 8 件超は分けない |
| `summarize` / `title` | Flash | 0 円 | — | 失敗しても致命的でない |
| `memory` | Flash | 0 円 | — | 送り先の制限に従う |
| `vision` | Kimi | — | — | 画像は Kimi だけ |

#### 4.2.5 決定の記録

ルーターは選んだモデルだけでなく、**落とした理由**も残す。

```json
{
  "at": "2026-12-03T12:34:56+09:00",
  "taskId": "task-...",
  "kind": "execute",
  "complexity": "large",
  "chosen": "deepseek/deepseek-v4-pro",
  "candidates": [
    { "model": "deepseek/deepseek-flash", "ok": false, "why": "context_too_small" },
    { "model": "deepseek/deepseek-v4-pro", "ok": true, "why": "preference" }
  ],
  "budget": { "monthLeftYen": 3820, "taskLeftYen": 28 }
}
```

- 保存先は `usage` とは別の `routing_decisions`。本文は持たない。
- 画面の「支出」に「なぜこのモデルか」を出せるようにする。
- 評価はこの記録と `usage`・`tasks`・`task_events` を突き合わせる。

#### 4.2.6 実装の置き場所（案）

- `crates/altair-core/src/ai/mod.rs`
- `crates/altair-core/src/ai/classify.rs`: 決定論の分類
- `crates/altair-core/src/ai/capability.rs`: 能力表と probe
- `crates/altair-core/src/ai/router.rs`: ゲートと優先順位
- `crates/altair-core/src/ai/decision.rs`: 決定の記録
- `crates/altair-core/src/ai/eval.rs`: 集計と評価

既存の `work.rs::check_model` と `relay` の予算判定は残し、ルーターはその手前で候補を作る。**安全判定を 2 か所に複製しない**（ルーターは `check_model` を呼ぶ）。

### 4.3 品質ループ（自己改善）

「自己改善」は 4 段階に分ける。各段階は前段階の実績がないと始めない。

| 段階 | やること | 安全装置 |
| --- | --- | --- |
| 1. 測る | 作業ごとに「モデル・タスク種別・確認の通過・修正回数・格上げ・フォールバック・費用・時間」を記録する。 | 本文は保存しない。既存の `usage` と `task_events` を拡張。 |
| 2. 評価する | 固定の課題集（小さな修正・設計・テスト追加・レビュー・画像）を worktree で回し、モデルとプロンプトの成績を比べる。 | 評価は手動起動。本番の予算と混ぜない。fake upstream で費用を 0 にする。 |
| 3. 改善案を作る | 成績の悪い箇所（計画の粒度・確認コマンド・プロンプト・ルーティング）を、上のモデルに「差分の提案」として書かせる。 | 提案は worktree の作業として作る。自動マージしない。 |
| 4. 承認して入れる | 人間が計画と差分を読み、確認コマンドが通ったものだけ取り込む。 | 既存の承認・worktree・確認・取り込みをそのまま使う。 |

**やらないこと**:

- 本番のモデルやプロンプトを、評価なしで自動的に書き換えない。
- 学習・微調整のために会話やコードを外部へ送らない。
- 失敗したときに、承認なしで高額モデルへ切り替えない。
- 評価の結果だけでモデルを自動的に降格・昇格しない（提案まで）。

将来（段階 5）として、シャドー実行（同じ依頼を 2 モデルに通し、安い方の答えだけ使う）やカナリア（一部の作業だけ新ルール）を検討する。いずれも費用が増えるため、既定は off。

### 4.4 プライバシー・安全

- `destination` の 3 値（`open`・`norecord`・`local`）をルーターの最初のゲートにする。`local` はローカル以外を候補にしない。`norecord` は記録を残さない経路だけ。
- API キーは資格情報マネージャー（`altair.<名前>`）に置く。設定・DB・ログ・評価結果に鍵を書かない（仕様書 11 章）。
- 評価の課題集にも実在の名前・仕事のコード・秘密を入れない。
- フォールバックも同じゲートを通す。0 円でも外部なら `local` では使わない（既存の `allow_external_fallback` を維持）。
- ルーターの決定記録は本文を持たない。パスや題名も必要最小限にする。

---

## 5. 代替案

| 案 | 内容 | 長所 | 短所 | 費用 | リスク | 判定 |
| --- | --- | --- | --- | --- | --- | --- |
| A. 現状維持 + 文言修正 | いまの `DEFAULT_MODEL` / `UPPER_MODEL` / 自動格上げをそのまま使い、仕様書とコメントだけ合わせる。 | 変更が小さい。すぐ終わる。 | モデル選択が固定。仕様の「Kimi を難所に」「ローカルで限定」を満たせない。自己改善の計測がない。 | 小 | 小 | 最低限。G-1〜G-10 の一部しか直らない。 |
| B. Rust ルーター + OpenCode 作業者（推奨） | 分類・能力・予算・プライバシーを Rust で判定し、OpenCode にモデルを渡す。評価ループを足す。 | 決定論で再現できる。既存の安全装置を再利用。段階的に出せる。モデルを差し替えやすい。 | 実装量が中程度。能力表の維持が必要。OpenCode の制約（セッション中のモデル固定など）を受ける。 | 中 | 中 | **推奨**。 |
| C. 独自エージェント | OpenCode をやめ、Rust で計画・道具・確認・記憶をすべて持つ。 | 制御が最大。モデル非依存にできる。 | 実装量が大きい。編集・差分・権限・MCP・セッションの再実装になる。壊れたときの影響が大きい。 | 大 | 大 | 今は採らない。 |
| D. クラウドのエージェント API に寄せる | 外部のコーディングエージェントに任せる。 | 早い。高性能。 | 仕事のコードと鍵を外部へ出す。仕様の「ローカルだけ」「記録を残さない」と衝突。監査が難しい。 | 大 | 大 | 採らない。 |

**B を選ぶ理由**: 既存の資産（worktree・承認・確認・予算・中継・OpenCode）をそのまま使いながら、いちばん効く「モデル選択」と「計測」を Rust に寄せられる。A では仕様を満たせず、C/D は費用とリスクが大きすぎる。

---

## 6. 推奨案の設計詳細

### 6.1 設定（案）

```toml
[ai.router]
enabled = true
mode = "shadow"          # shadow: 記録だけ / enforce: 実際に切り替える
approvalAboveYenPerCall = 1.0
shadowSampleRate = 1.0

[[ai.models]]
id = "deepseek/deepseek-flash"
tier = "cheap"
tools = true
vision = false
free = false

[[ai.models]]
id = "deepseek/deepseek-v4-pro"
tier = "upper"
tools = true
vision = false
free = false

[[ai.models]]
id = "moonshotai/kimi-k3.1-pro"
tier = "premium"
tools = true
vision = true
free = false

[[ai.models]]
id = "openrouter/deepseek/deepseek-chat-v3.1:free"
tier = "free"
tools = false           # 実測で確認するまで false
vision = false
free = true

[[ai.models]]
id = "local/qwen2.5-coder:7b"
tier = "local"
tools = false           # 実測で確認するまで false
vision = false
free = true

[[ai.policy]]
kind = "plan.large"
chain = ["deepseek/deepseek-v4-pro", "moonshotai/kimi-k3.1-pro"]
requiresApproval = ["moonshotai/kimi-k3.1-pro"]
```

- 既存の設定は壊さない。`fallback` は `ai.router` の一部として読むか、互換のため残す。
- `tools` は「実測で確認するまで false」を既定にする。誤って true にすると作業が静かに壊れるため。
- `approvalAboveYenPerCall` は 1 回の呼び出しの概算。超えるモデルは、その作業で初めて使うときに承認を求める。

### 6.2 DB（案）

| テーブル | 列 | 用途 |
| --- | --- | --- |
| `routing_decisions` | `id`, `at_ms`, `task_id`, `conversation_id`, `kind`, `complexity`, `chosen`, `candidates_json`, `budget_json` | なぜそのモデルか。本文なし。 |
| `model_health` | `model`, `window_start_ms`, `ok`, `rate_limited`, `server_error`, `auth_error`, `latency_ms_avg` | 直近の稼働。402/鍵は別扱い。 |
| `eval_runs` | `id`, `at_ms`, `label`, `models_json`, `cases`, `status` | 評価の実行 |
| `eval_results` | `run_id`, `case_id`, `model`, `passed`, `secs`, `usd`, `note` | 評価の結果 |

- 既存の `usage` に `routing_id` を足す（任意）。`task_events` に `model.fallback` と `model.escalate` を足す。
- マイグレーションは既存の番号に続ける。データは消さない。

### 6.3 ルーターの擬似コード

```text
fn route(req):
    cands = capability.all()
    cands = cands.filter(|m| privacy_ok(req.destination, m))
    cands = cands.filter(|m| budget_ok(req, m))          # 有料は残額 > 0
    cands = cands.filter(|m| capability_ok(req, m))      # tools / vision / context
    cands = order_by_policy(req.kind, req.complexity, cands)
    cands = demote_unhealthy(cands, health)
    cands = append_free_fallback(cands, settings.fallback.chain)
    if cands.is_empty(): return Refuse("使えるモデルがありません")
    chosen = cands[0]
    if needs_approval(req, chosen):
        return AskApproval(chosen)
    record_decision(req, chosen, cands)
    return chosen
```

- `privacy_ok` は既存の `check_model` と同じ判定を使う。複製しない。
- `budget_ok` は既存の `over_budget` と同じ判定を使う。0 円だけ残す場合もここで決める。
- `order_by_policy` は上の表を設定から読む。コードに直書きしない。
- `demote_unhealthy` は 5 分窓の失敗率で並べ替える。402・401 は「設定の問題」として人に知らせ、並べ替えには使わない。
- 決定は必ず 1 行残す。`shadow` では選んだモデルを使わず、記録だけする（既存のモデルで実行）。

### 6.4 フォールバックの改修

1. 設定読込時に `chain` を検証する。`free == true` かつ料金表で 0 円のものだけ許可。それ以外は警告して落とす（無言で使わない）。
2. 能力ゲートを通す。`needs_tools` の作業では `tools == true` の候補だけ。
3. 試行は「1 リクエスト全体で `maxAttempts` 回」に固定し、OpenCode の再試行と掛け算にならないよう、全滅時は短いクールダウンを入れる。
4. フォールバックしたら `model.fallback` を記録し、画面に「予備のモデルで続けています」と出す。
5. 0 円でも外部なら `local` では使わない（既存維持）。`norecord` では記録を残さない経路だけ。
6. 予算超過で有料モデルを外したときは、理由を決定記録に残す。

### 6.5 評価ハーネス

- `fake upstream`: 中継の手前に差し込み、決まった応答を返す。費用 0。429/5xx/402/遅延/途切れを再現する。
- 課題集: `10〜30` 個の小さなリポジトリ。分類は「修正・設計・テスト追加・レビュー・画像・ローカル限定」。
- 合格条件: 確認コマンドが通る、危険な差分がない、仕様の禁止事項を踏まない、予算内、時間内。
- 比較: モデル別・プロンプト別・ルーターあり/なし。最低 2 回ずつ回し、ばらつきを見る。
- 記録: `eval_runs` / `eval_results`。結果は Markdown にも出す（`docs/eval/` は作らない。必要なら別途承認）。

---

## 7. 変更範囲（実装するとき）

| 区分 | ファイル | 変更 |
| --- | --- | --- |
| 修正 | `flow.rs` | 再試行回数と格上げを設定化。高額モデルへの格上げに承認を挟む。冒頭コメントを実装に合わせる。 |
| 修正 | `limits.rs` | `Why::Check` の文言を設定値から作る。 |
| 修正 | `work.rs` | `check_model` をルーター経由にする。計画・実行・修正・分割のモデル選択をルーターに渡す。 |
| 修正 | `settings.rs` | `ai.router` を追加。`fallback` の検証。`fixAttempts` / `escalateOnStuck`。 |
| 修正 | `relay/mod.rs` | 0 円検証、能力ゲート、`maxAttempts` の全体制限、`model.fallback` の記録。 |
| 修正 | `notify.rs` | 残高と `usage` の突き合わせ（10% 超で通知）。 |
| 修正 | `db/usage.rs` / `db/mod.rs` | 決定記録・健康・評価のテーブル。マイグレーション。 |
| 修正 | `opencode/config.rs` | モデル一覧を能力表から作る（料金表だけに依存しない）。 |
| 新規 | `ai/*.rs` | 分類・能力・ルーター・決定・評価。 |
| 新規 | `work/review.rs` | 差分と仕様の整合を見る Reviewer（任意。段階 3 以降）。 |
| 文書 | `docs/APP_SPECIFICATION.md` | G-1〜G-10 の決定を反映。 |
| 文書 | `CHANGELOG.md` | 変更を記録。 |

**触らないもの**: 認証、鍵の保存方式、worktree の作り方、承認の画面、取り込みの手順。これらは既存の安全装置としてそのまま使う。

---

## 8. 実装順序

| 段階 | 内容 | 完了条件 | 期間の目安 |
| --- | --- | --- | --- |
| P0. 齟齬の解消 | G-1〜G-10 の決定と文言修正。仕様書・CHANGELOG・コメントを一致させる。 | 仕様書とコードの記述が矛盾しない。テストが通る。 | 小 |
| P1. 計測 | `routing_decisions` と `model_health` を足し、既存の選択を記録する（動作は変えない）。 | 1 週間分の決定と結果が溜まる。本文は保存しない。 | 小〜中 |
| P2. ルーター（shadow） | 分類・能力・ゲートを実装。`mode = shadow` で記録だけ。 | 既存の動作が変わらない。決定の理由が読める。 | 中 |
| P3. ルーター（enforce） | 設定で有効化。`plan`・`execute`・`fix`・`split` から順に。 | 確認の通過率と費用が悪化しない。 | 中 |
| P4. フォールバック改修 | 0 円検証・能力ゲート・イベント・クールダウン。 | 有料の混入を拒否できる。道具なしモデルに落ちない。 | 中 |
| P5. 評価ハーネス | fake upstream と課題集。モデル比較。 | 同じ条件で 2 回以上回せる。費用 0。 | 中 |
| P6. Reviewer | 差分と仕様の整合を見る。危険なら止める。 | 危険な差分を 1 件以上検出できる。誤検知が許容範囲。 | 中〜大 |
| P7. 自己改善の提案 | 評価から改善案を worktree の作業として作る。 | 人間の承認なしに何も変わらない。 | 大 |

- 各段階の終わりに `npm run check`（`AGENTS.md:22`）を通す。
- P2 と P3 の間で、1 週間の shadow 結果を人間が読む。問題があれば P3 に進まない。
- P4 は P1 の計測と同時に始めてもよい（独立）。

---

## 9. テスト方法

| 種類 | 内容 | 道具 |
| --- | --- | --- |
| 単体 | 分類・ゲート・優先順位・0 円検証・承認判定。境界値（残額 0、context ちょうど、chain 空、chain に有料）。 | `cargo test` |
| 中継の契約 | fake upstream で 200/401/402/429/5xx/途切れ/遅延。フォールバックの順序と回数。`model.fallback` の記録。 | `relay/tests.rs` を拡張 |
| 作業の統合 | 計画→承認→実行→確認→修正→格上げ→停止。`auto_upgrade` の on/off。承認回数の上限。 | 既存の `work/tests.rs` |
| プライバシー | `local` で外部候補が出ない。`norecord` で記録が残らない。鍵がログに出ない。 | 専用のテスト |
| 費用 | 予算超過で有料が外れる。0 円だけ残る。`usage` の合計が期待値。 | `db/usage` のテスト |
| 評価 | 課題集を fake upstream で回す。同じ入力で同じ結果（決定論）。 | `ai/eval` |
| 回帰 | 既存の `cargo test` と `npm run check`。UI のビルド。 | `AGENTS.md` |

- ルーターは LLM を使わないので、単体テストで全分岐を決められる。
- 能力表の `tools` は、実測 probe の結果を固定値としてテストに使う。推測で true にしない。
- フォールバックの「掛け算」を防ぐテスト（OpenCode の再試行を模した連続呼び出し）を入れる。

---

## 10. 想定リスクと対策

| リスク | 起こり方 | 対策 |
| --- | --- | --- |
| 費用の増加 | 自動格上げ・分割・評価・シャドーで呼び出しが増える。 | 予算ゲートを最初に。評価は fake upstream で 0 円。シャドーは既定 off。格上げは承認。 |
| 有料モデルの混入 | `fallback.chain` に有料を書く。料金表を上書きする。 | 設定読込時に 0 円を検証。決定記録に費用を出す。テストで拒否を確認。 |
| 道具を呼べないモデルへ落下 | 無料モデルに切り替わる。 | 能力表で `tools` 必須。実測 probe。落ちたら作業を止めて知らせる。 |
| プライバシー漏れ | `local` のリポジトリで外部候補を選ぶ。評価に仕事のコードを入れる。 | ルーターの最初のゲート。評価は合成データのみ。監査テスト。 |
| 弱いモデルで静かに進む | フォールバックが記録されない。 | `model.fallback` イベントと画面表示。決定記録。 |
| 仕様の drift | 実装だけ進み、仕様書が古い。 | P0 で文言を一致。以後、変更時に仕様書と CHANGELOG を同じ作業で直す（既存の `batch.rs` の方針）。 |
| OpenCode の変更 | CLI の引数・イベント・権限が変わる。 | 契約テスト。バージョンを固定。起動時の健康診断（既存の preflight）。 |
| ルーターの過剰設計 | 設定が増え、誰も読めない。 | 設定は「能力・方針・承認」の 3 つだけ。分類はコード、方針は設定。 |
| 自己改善の暴走 | 評価の誤りで悪いプロンプトを入れる。 | 提案まで。人間の承認と確認コマンド。ロールバックできるよう 1 作業 1 変更。 |

---

## 11. 未確認事項（推測で埋めない）

外部情報はこの環境で確認していない。実装前に、公式の料金表・提供状況・能力を確認する。

1. DeepSeek Flash / V4 Pro の現在の料金、空き時間帯の倍率、コンテキスト上限、道具呼び出しの可否。
2. Kimi `kimi-k3.1-pro` の正式な料金（キャッシュ書き込みは 5 分値か）、道具呼び出し、画像入力の形式。
3. OpenRouter の無料モデルの一覧・料金・レート制限・道具呼び出し・画像入力。無料の条件が変わる可能性。
4. ローカルの Qwen 系（7B / 35B-A3B）の道具呼び出し能力、必要メモリ、llama.cpp の起動引数、`/v1` の互換性。
5. OpenCode がセッション中にモデルを切り替えられる範囲。1 つのプロンプトごとにモデルを変えられるか。イベントにモデル名が載るか。
6. 中継の `usage` がストリーム時に最後まで取れるか。取れない場合の `uncounted` の扱い。
7. 残高 API の返す単位・通貨・更新遅延。10% の突き合わせが日次で意味を持つか。
8. 仕様書 4 章の「Kimi を難所に」と、2026-12-03 の「V4 Pro を上に」のどちらを正とするか（ユーザーの決定が必要）。
9. 仕様書 7 章の「2 回」と CHANGELOG の「5 回」のどちらを既定にするか（ユーザーの決定が必要）。
10. ローカルを「作業にも使う」のか「フォールバックだけ」なのか。仕様は前者、実装は後者。

---

## 12. 決めてほしいこと

1. **上のモデルの役割**: 設計は V4 Pro、最後の切札は Kimi（承認付き）でよいか。それとも Kimi を設計の既定にするか。
2. **再試行と格上げ**: 既定を「5 回・自動格上げ」のままにするか、「2 回・止めて聞く」に戻すか。高額モデルへの格上げに承認を挟んでよいか。
3. **ローカル**: llama.cpp（`8080`、Qwen3.6-35B-A3B）に寄せるか、Ollama（`11434`、qwen2.5-coder:7b）を正式採用するか。作業にも使うか。
4. **ルーターの導入**: まず shadow（記録だけ）で 1 週間走らせてよいか。有効化は段階的でよいか。
5. **評価**: 評価用の課題集と fake upstream を作ってよいか。評価結果をどこに置くか（DB かファイルか）。
6. **自己改善の範囲**: プロンプト・ルーティング・確認コマンドの提案まででよいか。モデルの自動昇降格はしない、でよいか。

### 決定記録（2026-12-03）

持ち主の回答で、次のとおり決めた。過去の分析（G-1〜G-10）は消さずに残す。

1. **再試行と格上げ（G-1・G-3）**: ふだんのモデルで最大 3 回 → 承認 → 上のモデル（`deepseek/deepseek-v4-pro`）で最大 2 回（3+2）。初回の実行は数えない。自動格上げは廃止し、上のモデルへの切替は毎回承認を挟む。承認時はモデル名・料金・残りの上限・残り回数を出す。
2. **上のモデルの役割（G-2）**: Flash は通常の実装・修正、V4 Pro は設計・推論・難問分析。Kimi は当面は画像中心で、開発の最終フォールバックにはしない。
3. **0 円フォールバック（G-5）**: `fallback.chain` はローカル・`:free`・料金表で 0 円と確認できたモデルだけを使う。有料・不明なモデルは 0 円扱いせず、切り替えに使わない（設定の読み込み時ではなく中継で判定）。
4. **高額モデルへの切替（G-3）**: 常に持ち主の承認制。予算上限は承認なしに変えない。
5. **ローカル（G-4）**: Ollama か llama.cpp かは未決。P1 で決める（P0 では触らない）。

### 決定記録（2026-12-04）

Altair 1.0 に向けた作業（ブランチ `altair-1.0`）の始めに、持ち主が選択式で決めた。2026-12-03 の決定のうち、ここで変えたものは「置き換え」と書く。

1. **ローカルの実行環境（G-4）**: Ollama を正式に採用する（`http://127.0.0.1:11434/v1`）。仕様書の llama.cpp（`:8080`、Qwen3.6-35B-A3B）の記述は直す。この PC は Ollama 0.40.19・RTX 3060 12GB・メモリ 32GB で、`qwen2.5-coder:7b`・`qwen3:8b`・`qwen3.5:9b` が入っている。Ollama の既定の窓（4096）は Altair から指定する。
2. **ローカルの使い道（G-4・G-6）**: 会話と作業の両方に使う。ただし作業に使うのは、道具呼び出しと窓の長さを試験で確かめたモデルだけ。満たさないモデルは作業に使わず、理由を記録する。送り先「ローカルだけ」のリポジトリの作業もできるようにする。
3. **計画のモデル（G-3。2026-12-03 の「設計だけ上のモデル」を置き換え）**: 計画もふだんのモデル（`deepseek/deepseek-flash`）で書く。上のモデル（`deepseek/deepseek-v4-pro`）は、確認に落ちたあとの承認つきのやり直し（3+2）と、持ち主が自分で選んだときだけ使う。
4. **文書・テストだけの自動取り込み（autoMergeSafe）**: 今のまま（既定で入）。
5. **main の未コミットの変更（2026-12-03 の中継・残高ゼロの知らせ・0 円モデルで動いたときの失敗の文）**: `altair-1.0` に取り込む。「作業はローカルへ切り替えない」は、能力の判定（G-6）に置き換える。
6. **P0-4（push 後も worktree を残す）**: 直しも `altair-1.0` にまとめる。main への取り込みと push は、持ち主の許可のあと。
7. **作業のモデル（同日の追加）**: 作業では持ち主がモデルを選べないようにし、Altair（段階 5 の Model Router。それまではふだんのモデル）が決める。会話は今までどおり選べる。確認に 3 回落ちたあとの上のモデルでのやり直し（3+2）は、Altair が出す格上げの提案への承認として残す。
8. **push 済みの worktree（同日の追加。6 の一部を置き換え）**: push が済んだ作業の worktree とブランチは、push のあと裏ですぐ消す（HEAD が push したコミットのまま・追跡しているファイルに変更がない・セッションが動いていない、を確かめてから。通らなければ残して理由を記録する）。失敗・中止の作業は今までどおり「捨てる」まで残す。push 済みの差分は手元の git（リポジトリに残るコミット）から出し、GitHub の比較のページへのリンクも付ける。手元で見つからなければ GitHub の比較を読む。

---

## 付録: 根拠にした箇所

- 仕様: `docs/APP_SPECIFICATION.md` 4 章（モデル表 `:94-96`、予算 `:110-132`）、6 章（支出 `:304`）、7 章（計画・確認・AUTO-05 `:336-378`）、11 章（安全 `:580`）、13 章（外部接続 `:650-652`）。
- 変更履歴: `CHANGELOG.md` の `[Unreleased]`（フォールバック、先回り文脈、自分で直すループ 5 回、承認カード）。
- モデル: `opencode/config.rs:124`、`work/flow.rs:44`、`upload.rs:10`。
- 作業: `work.rs:250-259`、`work.rs:738-765`、`flow.rs:22`、`flow.rs:191-204`、`flow.rs:435-445`、`flow.rs:520-543`、`flow.rs:573-630`、`batch.rs:22`、`batch.rs:98`。
- 費用: `settings.rs:88-95`、`pricing.rs:32-66`、`db/usage.rs:9-24`、`relay/mod.rs:624-648`、`notify.rs:464-495`、`limits.rs:48`。
- フォールバック: `settings.rs:98-133`、`relay/mod.rs:114-129`、`relay/mod.rs:342-435`、`relay/mod.rs:424-431`、`relay/mod.rs:594-622`。
- 権限: `opencode/config.rs:120-124`、`opencode/config.rs:302-315`、`opencode/mod.rs:123-130`。
- ルール: `AGENTS.md`（`npm run check` は `:22`）。
