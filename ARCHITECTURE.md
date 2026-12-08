# Altair の作り

> エージェントと未来の自分のための地図。検索しても分からないこと（意図・入口・流れ・禁止・落とし穴）だけを書く。
> ファイルと関数の一覧は `docs/REPO_MAP.md`（AgentRules の `kit/repo-map.mjs` が自動で作る。手で直さない）を見る。
> 何を作るかの正本は `docs/APP_SPECIFICATION.md`、AI のモデル選びは `docs/AI_SYSTEM.md`。ここと食い違ったら仕様書が正しい。

## 1. ひとことで

持ち主専用のジャービス風 AI。PC（Windows）の Tauri アプリ（Altair）だけで使う（スマホの画面 Vega は 2026-12-07 にやめた）。会話・声・コード編集の作業（OpenCode に任せる）・支出の管理・記憶・先回りの知らせをする。Deneb（完全ローカルの会話）も中に入っているが、データも機能も Altair とは混ぜない。

## 2. 入口

| 何をしたいとき | まず開く所 |
|---|---|
| 起動の流れを追う | `src-tauri/src/lib.rs`（窓・トレイ・内蔵サーバーと中継の起動） |
| API を足す・探す | `crates/altair-core/src/server/mod.rs` の `router`（約 100 の道）→ 同じフォルダーの話題ごとのファイル |
| 作業（計画→実行→確認→取り込み） | `crates/altair-core/src/work.rs`（頼む・`system_text`）→ `work/flow.rs`（段階）→ `work/merge.rs`（rebase と push） |
| 会話から作業を頼む | 会話のモデルが道具 `work_start`（`crates/altair-core/src/work/assist.rs`）を呼ぶ。始める前の確認の文は `assist::start_summary`（有料か・上限）、確認は `tools.rs` の `confirm`。頼んだ作業は会話の `tasks` に入り、画面は `web/src/screens/Chat.tsx` が広い窓で右の列に出す。「作業にする」は `lib/workDraft.ts` で送る欄に文を入れるだけ。PC に作業の一覧の画面はない（サイドバーの一覧から開く） |
| 作業に渡す指示・状況 | `work.rs` の `system_text` と `codemap.rs`（日付・最近のコミット・ARCHITECTURE.md・地図） |
| OpenCode の起こし方・権限 | `crates/altair-core/src/opencode/`（`config.rs` が規則、`env.rs` が環境変数、`check.rs` が確認のコマンド） |
| モデルへの中継・お金 | `crates/altair-core/src/relay/mod.rs`（鍵を付けて送り、数えて止める）、`pricing.rs`、`wallet.rs` |
| どのモデルを使うか | `crates/altair-core/src/ai/router.rs`（決定論で選ぶ）と `ai/capability.rs`（能力の表） |
| 文字の会話と道具 | `chat.rs`（中継に直接頼む。渡す道具は `toolkit.rs` が直近の言葉から選んだキットに絞る）→ `tools.rs`（道具の一覧と確認）→ `pctools.rs`・`links/`（ほかのアプリ：Kurashi・ReviewInsight・Basho・MediaShelf・InstaVault・Kiln・Notoha、Web のページ・クリップボード・KsanHub で入れる）・`work/assist.rs` など |
| 声 | `crates/altair-core/src/voice/`（`flow.rs` が流れ）、録音と再生は `src-tauri/src/voice.rs` |
| 記憶 | `memory.rs`（候補作り・FTS で探す）、表は `db/memories.rs` |
| 先回りの知らせ | `notify.rs`（決める）・`notify/ahead.rs`（見張り）・`notify/daily.rs`（昼・夜・バックアップの声かけ） |
| 定期タスク | `routine.rs`（登録は routines.json。見張りが時刻の来たものを 1 つずつ会話のモデルで動かし、お知らせに出す） |
| Altair 専用のブラウザ | `browser.rs`（Edge を専用のプロファイルで画面なしに起こし、DevTools の口（127.0.0.1）で読む・操作する。操作は設定 tools.browserWrite でさせない・確認・許す） |
| 自分で作る小さなアプリ | `miniapp.rs`（アーティファクトを miniapps.json に登録。データは miniapps/<id>.json。画面の `components/MiniApps.tsx` が window.altair を取り次ぐ） |
| DB の表・版上げ | `crates/altair-core/src/db/mod.rs`（`PRAGMA user_version` で順に上げる） |
| 画面 | `web/src/App.tsx` → `web/src/screens/`・`web/src/components/`、API の呼び方は `web/src/lib/api.ts` |
| Kurashi | 本体 `crates/altair-core/src/kurashi`（`data.json` の読み書き・AI・リマインド）、道は `server/kurashi.rs`（API だけ）。画面は Altair が描く：記録はカレンダー（`web/src/screens/Calendar.tsx`・書く枠は `KurashiForm.tsx`）、ガイドは知識（`KurashiGuide.tsx`）。2026-12-07 に AWS から統合し、2026-12-08 に Kurashi の画面（app.html）をやめた |
| Deneb | 本体 `crates/deneb-core`、コマンドの写し `crates/deneb-host`、画面 `web/deneb`、道は `server/deneb.rs` |

## 3. データの流れ

```
PC の窓（WebView2）→ 内蔵サーバー 127.0.0.1:8790（axum。画面と /api）→ altair-core の処理 → SQLite（.ksanhub\Altair\altair.db）
                     外からの入口はない（tailscale serve を通った要求も断る）

作業： Altair → OpenCode（空いているポート）→ git worktree（%USERPROFILE%\.altair-work）
       OpenCode のモデル呼び出し → 中継（別のポート）→ 鍵を付けて DeepSeek などへ。使った量と金額を usage に書く
       確認のコマンドは Altair が回す → 通れば Altair が rebase して push

会話： 画面 → chat.rs → 中継 → モデル。道具の呼び出しは tools.rs が確認してから動かす
```

- 正本は SQLite と `settings.json`。画面は状態を持たず、API から読む。
- お金の数え方の正本は中継（呼び出しごと）。OpenCode が出す金額は使わない（混む時間帯の 2 倍が入らないため）。

## 4. なぜこう作ったか

- 作業は OpenCode に任せ、Altair は「どこで・何を・いくらまで」を決めて確かめるだけ — モデルの「通った」を信じず、確認を仕組みのほうで回すため（7 章）
- 中継を挟んで鍵を Altair だけが持つ — エージェントが動かすコマンドから鍵を読ませない（M0 で環境変数は読めると分かった）
- 内蔵サーバーは 127.0.0.1 だけで待ち、PC の窓の持ち主の鍵がある要求だけを受ける — 外からの入口を持たない（2026-12-07 に Vega と `tailscale serve` をやめた）
- モデルは決定論で選び、勝手に上げない（3+2） — 費用の上振れを防ぐ。上のモデルは持ち主の承認つきだけ
- `altair-core` は Tauri に依存しない — テストを core に置き、Windows でテストの exe が起動しない `src-tauri` を避けるため
- 作業の地図は頼むたびに worktree から作る — `docs/REPO_MAP.md` が古くても、作業には新しい地図が届く

## 5. 触ってはいけない・気をつける所

- Deneb のデータ（`.ksanhub/Deneb`・`iori.db`）は開かない・読まない。試験では一時フォルダーか `use_deneb_dir`
- API の鍵は資格情報マネージャー（`altair.<名前>`）だけ。DB・設定・git・記録に入れない。記録は `log.rs` が鍵らしい語を伏せる
- Claude の契約のログイン（OAuth）は使わない。Claude は `claude remote-control` を起動するだけ
- OpenCode に `git push`・`git tag`・`gh release`・`gh workflow` をさせない。`.git` の中も書かせない。エージェントの git ではフックを動かさない
- 送り先が「ローカルだけ」のリポジトリ（仕事のコード）の中身は、外のモデルに送らない。ルーターと中継の両方で止めている
- `src-tauri` にテストを置かない
- 生成物（`docs/REPO_MAP.md`・`web/dist`・`src-tauri/icons`）は手で直さない

## 6. よくある落とし穴

- Windows の OpenCode は `SHELL` に Git Bash を渡さないと PowerShell で動き、`@scope/pkg` の規則が合わなくなる（仕様書 6 章）
- OpenCode の規則は、コマンドの出力の向け先（`>`）を見ない。許したコマンドだけで worktree の外に書けることがある
- 中継の断りの文に数字の並びや `rate limit` などの英語を入れると、OpenCode が 402 でもやり直す
- 止めた作業の `session.idle`・`session.error` は 15 秒見過ごす（モデルを替えたときに終わったと取り違えないため）
- テストで環境変数（`KSANHUB_HOME`）を見ない。日付は日本時間で数える（`clock.rs`）
- Linux で `cargo test` すると、Windows のパスを前提にしたテストが 8 件ほど落ちる。確かめは Windows の `npm run check` で行う

## 7. 確かめ方

- push の前：`npm run check`（`cargo test`・`cargo clippy --all-targets -- -D warnings`・vitest・tsc・vite build）
- 画面の変更：`.claude/skills/build-ui/SKILL.md` の手順。`node tools/ui-shots.mjs` で描いた結果を見てから報告する
- 地図の作り直し：`node %USERPROFILE%\Documents\Claude\AgentRules\kit\repo-map.mjs`（pre-commit フックを入れていれば、コミットのたびに自動）
