<!-- 共通ルール（消さない） -->
> **共通ルール：** 作業の前に、Ksan1333 の全プロジェクト共通のルール（非公開リポジトリ `Ksan1333/AgentRules` の `AGENTS.md`）を読み、それに従うこと。この PC では `%USERPROFILE%\Documents\Claude\AgentRules\AGENTS.md`、ない環境では `gh api repos/Ksan1333/AgentRules/contents/AGENTS.md -H "Accept: application/vnd.github.raw"` で読める。特に、GitHub Actions は使わない（ワークフローを作らない・動かさない。テストとビルドはこの PC で行う）。Release（`gh release create`）はユーザーが実行し、エージェントは実行しない。このファイルには、このプロジェクトだけの決まりを書く。

# Altair の決まり

- 既定のブランチは `main`。
- 何を作るかは仕様書 `docs/APP_SPECIFICATION.md`（先頭に対象の版）に従う。元は Claude のドキュメント「Altair 設計書」だが、直すのはこのファイル。
- 作りの地図は `ARCHITECTURE.md`（入口・データの流れ・意図・触ってはいけない所。手で直す）、ファイルと関数の索引は `docs/REPO_MAP.md`（AgentRules の `kit/repo-map.mjs` が作る。手で直さない）。どこを触るか迷ったら先にこの 2 つを見る。入口や流れを変えたら ARCHITECTURE.md も直す。
- M0（下調べ）は 2026-11-30 に次へ進む条件を満たした（`docs/m0/results.md`）。M1・M2 は済み、M3（声）は作り終えて、本物の DeepSeek・マイク・スマホでの確かめが残っている（仕様書の 15 章の「M3 の進み具合」。測った結果は `docs/m3/results.md`）。M4（記憶・先回りの知らせ・Claude に回す）は 2026-12-02 に作り終えて、本物の DeepSeek での記憶の候補作り・本物の clone での知らせ・`claude` の起動の確かめと、2 週間使って直すこと（1.0 の条件）が残っている（15 章の「M4 の進み具合」）。OpenCode を起こすときは、M0 で分かった問題（Windows のシェル・`.git` のフック）を直した形で起こす（results.md の「M1 で直すこと」）。
- PC の本体が Altair。識別子は `com.ksan1333.altair`。スマホの画面（Vega）は 2026-12-07 にやめた（ペアリング・`tailscale serve`・Web Push も外した）。足し直すのは持ち主が頼んだときだけ。
- Deneb（完全ローカルの会話）は 2026-12-07 に Altair へ統合した：本体は `crates/deneb-core`、Tauri のコマンドの写しは `crates/deneb-host`、画面は `web/deneb`（`/deneb/`。PC の窓だけ）。Altair の機能と Deneb の機能は互いに干渉させない（Altair が Deneb のデータを読まない・その逆もしない）。Deneb のデータ（`.ksanhub/Deneb`・`iori.db`）はエージェントが開かない・読まない。試験と試し撮りでは本物の Deneb のデータを開かない（一時フォルダーか `use_deneb_dir`）。
- 構成は Iori に合わせる。`crates/altair-core` は Tauri に依存しない本体、`src-tauri` は窓・トレイ・内蔵サーバー、`web` は画面（React・Vite・TypeScript。PC の窓）。
- データは `%USERPROFILE%\.ksanhub\Altair`（環境変数 `KSANHUB_HOME` があればそちら）。テストでは環境変数を見ない。作業用の git worktree は `%USERPROFILE%\.altair-work` に置き、データの場所には置かない。
- 内蔵サーバーは `127.0.0.1` でだけ待ち、使えるのは PC の窓（起動ごとの持ち主の鍵の Cookie）だけ。LAN・Tailscale からは受けない。新しいログインの仕組みは足さない。
- API の鍵は Windows の資格情報マネージャー（`altair.<名前>`）に置く。DB・設定ファイル・git には入れない。
- Claude の契約のログイン（OAuth）を Altair から使わない。Claude は `claude remote-control` を起動するだけで、トークンには触れない。
- Altair が動かすエージェント（OpenCode）に `git push`・`git tag`・`gh release`・`gh workflow` をさせない。push は確認のコマンドが通ったあと Altair が行う。
- 作業の確認に落ちたときは、ふだんのモデルで 3 回まで直させ、それでも落ちたら止めて持ち主に聞く。上のモデルでやり直すのは持ち主が承認したときだけ（最大 2 回）。勝手にモデルを上げない。
- 仕事（SES の現場）のコードは外部の AI に送らない（送り先「ローカルだけ」）。
- 例やサンプルに実在の人や端末の名前を使わない（「[端末名]」のように書く）。
- 画面を作る・直すときは `.claude/skills/build-ui/SKILL.md` の手順に従う（先に `docs/design/design-system.md` と `docs/design/avoid-list.md` を読む）。ホームの見た目は星座早見盤が既定で、設定でシンプル（一覧）にも切り替えられる。アプリのアイコンは B が既定で、A・C にも変えられる。書体は BIZ UDPゴシック（コードだけ Cascadia Mono）。色は `docs/design/tokens.css` の CSS 変数だけで使う。見た目と操作の答え合わせは `docs/design/prototype/`（Edge で開ける試作品。コードは写さない）と `docs/design/screens/` で行う。例外：スマホ（Vega を戻すとき）の部屋（`docs/room/DESIGN.md`）の絵は、`docs/design/prototype/Room.html` の `roomSVG()`・`sprite()` を移植してよい（2026-12-09 持ち主の決定）。PC の窓には部屋を作らない。部屋は `[data-style="room"]` の中だけ、design-system.md の「部屋の値」を使う。

## push の前に回すコマンド

- `npm run check`（`cargo test`・`cargo clippy --all-targets -- -D warnings`・vitest・tsc・vite build）。clippy の警告でも止まる。
- `src-tauri` にはテストを置かない（Windows でテストの exe が起動しないことがある）。テストしたい窓の決まりは `altair-core` に置く。
