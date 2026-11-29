# Altair

自宅の Windows PC に常駐する、自分専用の AI アシスタント。スマホ（Galaxy の Chrome）からはブラウザーの画面 **Vega** で使い、Tailscale を通して外からもつなぐ。

**今は設計だけで、まだ何も作っていない（0.1.0）。**

- 声で会話する・開発を手伝う（コード編集・タスク・AI の支出）・先回りして知らせる・覚えている・長い作業を任されて自分でやる、の 5 つを作る
- コードの編集は OpenCode に任せ、普段のモデルは DeepSeek。使った金額を円で見せ、上限で止める
- 通信は自宅の PC と Tailscale の中だけ。インターネットには公開しない

仕様は [docs/APP_SPECIFICATION.md](docs/APP_SPECIFICATION.md)。画面の設計は [docs/design/](docs/design/README.md)：基準（design-system.md・avoid-list.md）・色の CSS 変数（tokens.css）・アイコンの SVG・スクリーンショット・Edge で開ける試作品（ホームの見た目は星座早見盤が既定でシンプルも選べる。アプリのアイコンは B が既定で、A・C も選べる）。

## 構成（予定）

| 場所 | 中身 |
|---|---|
| `crates/altair-core` | Tauri に依存しない本体（タスク・作業の進め方・支出・記憶・知らせ・DB・OpenCode と各 API との通信） |
| `src-tauri` | 窓とトレイ、内蔵サーバー（axum）、子プロセスの管理、資格情報マネージャー、音声の入出力 |
| `web` | 画面（PC の窓と Vega で共通。exe に埋め込む） |
| `tools` | 外の部品（whisper.cpp・モデル・VOICEVOX エンジン・llama.cpp）を取ってくるスクリプト |

## push の前に回すコマンド

まだない。M1 で `npm run check`（`cargo test`・`cargo clippy --all-targets`・vitest・tsc・vite build）を作る。
