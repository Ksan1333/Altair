# Altair

自宅の Windows PC に常駐する、自分専用の AI アシスタント。スマホ（Galaxy の Chrome）からはブラウザーの画面 **Vega** で使い、Tailscale を通して外からもつなぐ。

**M2（任せる）ができた（0.3.0）。** 計画→実行→確認、金額と時間の上限・中断と再開、確認が通ったら Altair が push する取り込み（「見てから」もできる）、Windows の通知と Vega への Web Push・予算と残高の知らせ、空き時間帯の予約、承認の画面、鍵の置き場（設定のブラックホール）、作業用ユーザーで動かす準備（[docs/work-user.md](docs/work-user.md)）ができた。M2 の条件は偽のモデルで通しで確かめた（`tools/m0/probe-m2.mjs`）。本物のモデルで動かすのは、作業用ユーザーを作ってから。インストーラーは `Altair_0.3.0_x64-setup.exe`。以下は 0.2.0 までの説明：**M1（土台）ができた（0.2.0）。** 土台（DB・内蔵サーバー・窓とトレイ・画面の骨組み）と、モデルへの中継・支出の記録、OpenCode の起動とつなぎ・承認、リポジトリの登録と短い編集の依頼（worktree）・タスクの一覧、ペアリングと Vega の入り口（manifest・service worker・`tailscale serve`）、画面（ホーム・会話・作業・タスク・支出・設定・自前の窓の帯）、背景の宇宙と PC の窓の BGM ができた。M1 の条件（Vega から頼んだ編集が worktree で行われ、金額が円で出る）は、偽のモデルで通しで確かめた（`tools/m0/probe-m1.mjs`）。記憶の画面はまだ（M4）。インストーラーは `Altair_0.2.0_x64-setup.exe` で、分かっている問題は [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md) にある。進み具合は仕様書 15 章の「M1 の進み具合」。M0（下調べ）は 2026-11-30 に次へ進む条件を満たした：Basho の課題 5 件とも DeepSeek か Kimi で確認に通った（[docs/m0/results.md](docs/m0/results.md)）。

- 声で会話する・開発を手伝う（コード編集・タスク・AI の支出）・先回りして知らせる・覚えている・長い作業を任されて自分でやる、の 5 つを作る
- コードの編集は OpenCode に任せ、普段のモデルは DeepSeek。使った金額を円で見せ、上限で止める
- 通信は自宅の PC と Tailscale の中だけ。インターネットには公開しない

仕様は [docs/APP_SPECIFICATION.md](docs/APP_SPECIFICATION.md)。画面の設計は [docs/design/](docs/design/README.md)：基準（design-system.md・avoid-list.md）・色の CSS 変数（tokens.css）・アイコンの SVG・スクリーンショット・Edge で開ける試作品（ホームの見た目は星座早見盤が既定でシンプルも選べる。アプリのアイコンは B が既定で、A・C も選べる）。

## 構成

| 場所 | 中身 |
|---|---|
| `crates/altair-core` | Tauri に依存しない本体。今あるのは DB（`altair.db`）・設定（`settings.json`）・記録（`logs`）・内蔵サーバー（`127.0.0.1` だけで待つ。画面と API）・モデルへの中継（`relay`。鍵を付けて DeepSeek・Moonshot へ送り、使った量と金額を記録して、上限で止める）・料金表・資格情報マネージャーの読み出し・OpenCode（1.19.6 を使うときに起こし、出来事を読み、承認を記録して答える）・リポジトリと作業（worktree を作って頼む・変えたファイルと差分）。これから作業の進め方（計画・確認・取り込み）・記憶・知らせを足す |
| `src-tauri` | 窓とトレイ（内蔵サーバーの画面を開く。閉じてもトレイに残る）。内蔵サーバーと中継を動かし、終わるときは OpenCode から止める。声（ホットキー・マイク・再生）も本体で扱う |
| `web` | 画面（React・Vite・TypeScript。PC の窓と Vega で共通。`web/dist` を exe に埋め込む） |
| `tools` | `make-icons.mjs`（アイコンの PNG と .ico を作る）。`tools/m0` は M0 の下調べの道具（M1 で本物の OpenCode と確かめる道具も置く） |

データは `%USERPROFILE%\.ksanhub\Altair`（環境変数 `KSANHUB_HOME` があればそちら）。

## 作るとき

```sh
npm install
npm run check        # push の前に回す
```

画面だけを作るときは、窓なしで内蔵サーバーを動かし、Vite の開発サーバーから API をそこへ回す（データは渡したフォルダーに置く）。

```sh
cargo run -p altair-core --example dev_server -- <データのフォルダー> 8790
npm run dev          # http://localhost:1430/
```

アイコン（`docs/design/icons` の SVG）を変えたら `npm run icons` で `src-tauri/icons` を作り直す（この PC の Edge をヘッドレスで使う）。

モデルへの中継を本物の OpenCode 1.19.6 と確かめるときは、偽の上流で通しで流す（鍵もお金も使わない。`tools/m0` で先に `npm ci` が要る）。

```sh
cargo build -p altair-core --example relay_probe
node tools/m0/probe-relay-rs.mjs
# OpenCode の起こし方・出来事・承認の API も確かめる
cargo build -p altair-core --example agent_probe
node tools/m0/probe-agent-rs.mjs
# API から編集を頼む流れ（登録・worktree・金額・捨てる）も確かめる
cargo build -p altair-core --example edit_probe
node tools/m0/probe-edit-rs.mjs
```

API の鍵は資格情報マネージャーに置く（PowerShell で `cmdkey /generic:altair.deepseek /user:altair /pass` と打ち、聞かれてから鍵を貼る。Moonshot は `altair.moonshot`）。

## 手で入れ替える

ふだんは設定の「エージェント」の「Altair を最新にする」で入れ替える。Altair が起動しないときなどは、Altair を閉じてから PowerShell の窓で次を打つ（版を上げたらインストーラーの名前の版も替える）。

```powershell
cd $env:USERPROFILE\Documents\Claude\Altair
git pull
npm ci
npx --yes @tauri-apps/cli@2 build --bundles nsis
.\target\release\bundle\nsis\Altair_0.4.0_x64-setup.exe /S /UPDATE
```

## push の前に回すコマンド

`npm run check`（`cargo test`・`cargo clippy --all-targets -- -D warnings`・vitest・tsc・vite build）。
