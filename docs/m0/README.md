# M0（下調べ）の記録

対象：OpenCode 1.19.6（npm の `opencode-ai`。`tools/m0/package.json` で固定）。記録の日：2026-11-29（OpenCode の Web 画面と、見直しで出た疑問の確かめ、「比べだけ」への変更と Claude の分は 11-30）。

## いまの状態

- **次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で確認に通る）を、11-30 に満たした。** 5 件とも通った（DeepSeek 4 件・DeepSeek が時間切れだった 1 件を Kimi で。使った額は DeepSeek 68 円・Kimi 305 円）。Claude の分（参考）も 5 件とも通った。結果と、比べで分かった問題（Windows で許したテストのコマンドが断られた・DeepSeek が git のフックで規則を抜けた）は [results.md](results.md)。M1 に進む。
- **11-30 に M0 を「比べだけ」にした（利用者の決定）。** 命中率を 3 日測るのはやめ、比べの呼び出しの記録で参考に測る。ふだんの使い方での命中率は M1 の支出の記録で測り、Max をやめるかはそこで決める（仕様書 4・13・15・16 章も直した）。比べは `node bench.mjs all` の 1 つで全部流す。Claude の分は、このリポジトリで作業している Claude Code が解く（作業の場所だけを渡した別の Claude に頼み、答えの commit は見せない）。
- 済んだこと：OpenCode の API を偽のモデルで試した（`probe-opencode.mjs` 31 項目・`check-relay.mjs` 13 項目）。命中率の測り方（中継・`report.mjs`）。5 件の比べ方（`bench.mjs`。`check-bench.mjs` 14 項目）。単体テスト 23 件（`npm test`）。比べの課題 5 件（Basho）を書いて、課題の定義を確かめた（`verify`）。見直しで出た疑問の確かめ（`probe-followup.mjs`：OpenCode の差分の出し方と、サーバーのパスワードがコマンドから読めること。`probe-proxy.mjs`：プロキシーの環境変数に従うか）。OpenCode の Web 画面で足りないものの書き出し（[opencode-web.md](opencode-web.md)。承認と会話は OpenCode の Web にもあるが、予算・閉じていても届く知らせ・タスク・記憶・声・端末ごとの守りはない）。
- 仕様書（3 章の構成の図と 4・6・7・10・11・12・13・14・16 章）は、ここで分かった形に直した。
- 残り：なし（M0 は終わり）。M1 の最初に、OpenCode の起こし方を直して偽のモデルで確かめた（`probe-shell.mjs` 22 項目。[results.md](results.md) の「M1 で直すこと」）。M0 の道具も直した形で OpenCode を起こす（`SHELL` に Git Bash・エージェントの git ではフックを動かさない・`.git` の中への書き込みを断る）。M1-2 では、Rust に移した中継を本物の OpenCode と偽の上流で確かめた（`probe-relay-rs.mjs` 11 項目。OpenCode が付ける `x-opencode-session-id` で呼び出しを作業に結びつけられること、上限の 402 でやり直さずに止まること）。M1-3 では、OpenCode の起こし方・出来事・承認の API を Rust に移し、本物の OpenCode で確かめた（`probe-agent-rs.mjs` 13 項目。承認を待って「許す」「断る」で答える・`git push` は聞かずに断る・フックは空のフォルダー・Altair を強く終わらせても OpenCode が残らない）。M1-4 では、API から編集を頼む流れを確かめた（`probe-edit-rs.mjs` 13 項目。登録・worktree で書いてコミット・元の clone は変わらない・変えたファイルと差分・金額が円で出る・捨てる）。
- 仕様書は、比べで分かったこと（6 章の権限の表と Windows のシェル・11 章・15 章・16 章）も直した。

## 1. OpenCode の API で分かったこと（偽のモデルで確かめた）

- **V1 を使う。** 1.19.6 には V1（`/session` など）と V2（`/api/…`）がある。V2 の実行部は設定のプロバイダーと `baseURL` を無視して黙って失敗し、`/api/session/{id}/wait` は 503 を返す。
- 認証は Basic の `opencode:<OPENCODE_SERVER_PASSWORD>`（説明書の `OPENCODE_PASSWORD` は 1.19.6 にない）。
- 使う道（どれも `?directory=` に作業のフォルダーを付ける）：`POST /session`・`POST /session/{id}/prompt_async`・`GET /event`（SSE）・`POST /permission/{id}/reply`（`once`・`always`・`reject`、`reject` には `message` を付けられる）・`POST /session/{id}/abort`。
- 承認：規則にないものは `permission.asked` で聞く。`deny` は聞かずに断る（`git push`・`gh api`、`git status && git push` のようなつなぎも）。worktree の外は `external_directory` で断る。作業ごとの規則（`POST /session` の `permission`）も効く。
  - `always` は型（例：`node *`）で覚え、**同じサーバーの別の作業にも効く**。Altair は `always` を使わず、`once` か作業ごとの規則にする。
  - `reject`（理由なし）はその番を終わらせる。理由を付けると、モデルがその文を受け取って続ける。
- 使った量：`message.updated` の `tokens` は `input`＝命中しなかった入力、`cache.read`＝命中、`output`＝出力。`cost` は空き時間帯の値で、混む時間帯の 2 倍は入らない。**金額は Altair が自分の料金表で出す。**
- キャッシュ：同じ作業の中では、前の頼みがまるごと次の頼みの先頭に残る（足していくだけ）。先頭の指示は約 9,000 字で、作業の場所と日付を含む。
- 429 は OpenCode が自分でやり直し（間は 2 秒から倍にして最大 30 秒）、`session.status` の `retry` で知らせる（Altair は重ねてやり直さない）。402 はふつうやり直さずに `session.error` で止まる。**ただし 1.19.6 は、状態が何であっても、本文に `429|500|502|503|504|524` の数字の並びや `rate limit`・`overloaded`・`try again later` などの語があるとやり直す**（11-30 に、中継の上限の文に入れていた額 `0.32172314500000004` が「500」を含み、上限の 402 がやり直されて分かった。exe の中の判定の一覧を `usage-relay.mjs` の `OPENCODE_RETRY_PATTERNS` に写した）。中継が返す断りの文には、数字と英語の語を入れない（額・上流の状態・上流の文は記録にだけ残す）。
- `abort` で 2.5 秒ほどで止まり、`MessageAbortedError` が来る。起こし直しても作業とメッセージは残る。
- OpenCode の差分（`/session/{id}/diff`）は、設定の `snapshot` を入れ、利用者の発言の ID（`messageID`）を付けたときだけ出る（`probe-followup.mjs`）。前に「Windows では空」と書いたのは誤りで、snapshot を切ったまま messageID なしで呼んでいたため。**差分は Altair が git で出す**（設定は `snapshot: false`。入れると OpenCode がデータの場所に作業のフォルダーの写しを持つ）。
- **設定の渡し方（危ない点）**
  - `OPENCODE_CONFIG`（ファイル）だと、リポジトリの `opencode.json` の `agent` が Altair のエージェントの規則を上書きし（bash を聞かなくなる）、リポジトリの MCP も起動する。
  - `OPENCODE_CONFIG_CONTENT`（文字）なら Altair の規則が勝つが、MCP は起動する。
  - `OPENCODE_DISABLE_PROJECT_CONFIG=1` ならどちらも止まるが、リポジトリの `AGENTS.md` も読まれない（`instructions` に相対の `AGENTS.md` を書いても効かない）。
  - → Altair は「`OPENCODE_CONFIG_CONTENT`＋`OPENCODE_DISABLE_PROJECT_CONFIG=1`」で渡し、`AGENTS.md` は `instructions` の絶対パスか `prompt_async` の `system` で渡す（1 つの OpenCode でいくつものリポジトリを回すなら `system`。M0 の道具は作業ごとに OpenCode を起こすので `instructions`）。`~/.claude` の CLAUDE.md は `OPENCODE_DISABLE_CLAUDE_CODE=1` で入らない。
- 鍵：OpenCode に環境変数で渡した鍵は、bash の子から読める。**鍵は Altair の中継が付け、OpenCode には渡さない。** サーバーのパスワード（`OPENCODE_SERVER_PASSWORD`）も同じく、許したコマンドから読めた（`probe-followup.mjs`）。そもそも許したコマンドは、エージェントが書き換えたテストなども動かすので、OpenCode の規則は守りの壁にならない（仕様書 11 章の「エージェントが動かすコード」）。
- 組み込みの `deepseek`・`moonshotai` は、`baseURL` の上書きが V1 でも `opencode run` でも効く。`deepseek-flash` は `reasoning_content` を返し戻す。OpenCode は `stream_options.include_usage` を付ける。
- 外への通信：モデルの呼び出しは `HTTPS_PROXY` に従う。自分で `registry.npmjs.org`（`@opencode-ai/plugin`）と `github.com`（ripgrep 15.1.0）へ出ようとする。M0 では OpenCode を中継（127.0.0.1）のほかへ出さず、ripgrep は `setup.mjs` で先に置く。ただし、プロキシーの環境変数で止まるのは従うもの（OpenCode・git・curl）だけで、Node 24 の `fetch` は従わずに外へ出られる（`probe-proxy.mjs`）。エージェントのコマンドは外へ出られると考える。

## 2. 命中率の測り方

- 中継（`tools/m0/lib/usage-relay.mjs`）：OpenCode → 127.0.0.1 の中継 → `api.deepseek.com`・`api.moonshot.ai`。鍵は資格情報マネージャーの `altair.deepseek`・`altair.moonshot` から中継が読む。記録は `%USERPROFILE%\.ksanhub\Altair\m0\usage-deepseek.jsonl`・`usage-moonshotai.jsonl` で、使った量・時刻・会話のハッシュだけ（頼みの中身と鍵は書かない）。上限に達したら、それからの呼び出しを 402 で止める（達する 1 回の分は越える）。上限は中継を起こすたびに 0 から数える（比べでは課題 1 件ごと）。料金表にないモデルは、数えられないので 400 で断る。
- 上流の断り（11-30 に足した）：残高切れ（DeepSeek は 402、Moonshot は 429 などで type が `exceeded_current_quota_error`）・鍵の誤り（401）・1 日の上限（Moonshot の TPD）は、待っても直らないので中継が覚え、OpenCode には数字と英語の語のない文を付けて 402 で返す（429 のままだと OpenCode はやり直しを重ねてから失敗で止まり、比べではモデルの失敗に見えるため）。見分け方は説明書の形に合わせたもので、本物の断りの本文ではまだ確かめていない。見分けられなかった 429 が続いて止まったときと、上流につながらなくなって止まったときは、`bench.mjs` が中継の最後の上流の状態（429・つながらない）を見て「数えない」にする。
- 比べの命中率：`node bench.mjs all` が最後に、名前が `bench-` で始まる呼び出しの命中率を出す。比べは作業の形が本番と違う（1 件ずつ新しい会話で、指示も違う）ので、仕様書 4 章の基準（空き時間帯 76%・混む時間帯 91%）とは参考に比べるだけにする。
- `report.mjs`：全体・空き／混む時間帯・日ごと・前の呼び出しからの間・モデルごと・名前ごとの命中率と金額。呼び出しが 30 回未満の区分は参考にとどめる。円は 1 ドル 159 円。
- `measure.mjs`（ふだんの作業を OpenCode で行って測る道具）は残したが、11-30 から M0 では使わない。

## 3. 5 件の比べ方

- 課題は「過去の本物の commit のやり直し」。出発点は base の中身だけ（履歴も remote もないので、答えを覗けず push もできない）。確認は Altair（`bench.mjs`）が、答えの commit のテスト（`hiddenTests`）を足してから課題の確認のコマンドで行う。落ちたら出力を渡して 1 回だけ直させる（2 回まで）。
- エージェントは聞かずに使えるコマンドだけを使い、ほかは理由を付けて断る（人がいないため）。1 件の上限は 300 円・30 分（課題のファイルの `capYen`・`minutes`）。
- `node bench.mjs all`：`tools/m0/tasks/` の課題を全部、まず DeepSeek で解かせ、DeepSeek で通らなかった課題だけ Kimi で解かせる。結果は `%USERPROFILE%\.ksanhub\Altair\m0\bench.jsonl` に足していき、済んだ組み合わせは次から飛ばすので、途中で止まっても同じコマンドで続きから流せる。最初と最後に両社の残高、最後に表・次へ進む条件・命中率を出す。
  - モデルの出来とは関係のない止まり方（残高切れ・鍵の誤り・1 日の上限・混んで 429 が続いて止まった・上流につながらなくなって止まった・`pnpm install` などの準備の失敗）は、表に「（数えない）」と出し、通らなかったとは数えない。残高切れ・鍵の誤り・1 日の上限・混んで止まったときは、そのモデルだけをその回は止めて、ほかを続ける。準備の失敗とつながらないときは、全体を止める。
  - 1 件の上限（300 円）・時間（30 分）に達して止まったのは、その額と時間で解けなかったとして数える。
  - 次へ進む条件は、5 件のうち 3 件が通れば「満たす」、残りが全部通っても 3 件に届かなければ「満たさない」、それ以外は「まだ決まらない」と出す。
- Claude の分：`prepare` で作業の場所と頼みの文（DeepSeek・Kimi と同じ文）を作り、このリポジトリで作業している Claude Code が、作業の場所だけを渡した別の Claude に解かせる（Basho の clone・履歴・答えの commit は見せない。使うコマンドは DeepSeek・Kimi と同じものだけにするよう頼む。守るかは頼みの文に任せる）。`check` で確かめる（2 回まで。1 回目に落ちたら、確認の出力の終わりを渡して直させる）。お金はかからず、Claude の契約の分を使う。
- `table` で表と条件を出す（`all` の最後と同じ）。
- 課題（Basho の 5 件。利用者が 11-30 に選んだ。どれも `verify` で、出発点＋隠したテストは落ち、答えの commit は通ると確かめた）

| 課題（`tools/m0/tasks/`） | Basho の commit | 変えた行 | 中身 | 確認のコマンド |
| --- | --- | --- | --- | --- |
| `basho-now-line` | a08e5f4 | 33 | タイムラインの「今」の線を旅行先の時刻で引く | shared の test・typecheck、app の check |
| `basho-retry` | 56bec64 | 96 | 混んでいたら読むだけの通信をやり直す・新しい版の部品を読めなければ開き直す | app の test・check |
| `basho-trip-cache` | cfb7d6b | 185 | 旅行に入るとき、端末に残した中身ですぐ出す | app の test・check |
| `basho-invite-reuse` | b647754 | 217 | 招待リンクを使い回せるようにし、端末の名前を変えて外せるようにする | shared・api の test・typecheck、app の check |
| `basho-day-colors` | 5153824 | 330 | 地図の線・ピン・地点を日ごとに色分けし、タイムラインのメニューを 2 段にする | app の test・check |

- 前の候補の c49f21d（「同じ名前の予定があります」の案内をなくす）は、消すだけの変更で、答えのテストが出発点でも通り、出来を見分けられないので 56bec64 に替えた。56bec64 の頼みには、配置のワークフロー（`.github/workflows/`）の変更を入れていない（共通ルールで GitHub Actions は使わないため。変えた行の 96 はその 5 行を除いた数）。
- 頼みの文は、答えの commit の中身を言い直したもので、隠したテストが使う名前と形（関数の名前と引数など）は書いた。答えのコードそのものは書いていない。
- ほかの候補（KsanHub a5f1684・MediaRelay 7e4c7be・CableCheck a8c90d8）は、準備が 1 つで済むよう Basho にそろえたので使わない。Iori・Kiln・Notoha は Rust のテストが本体と同じファイルにあるので、この形では使えない。Exit Interview は開いていない。

## 4. 利用者の手順（ここから先はお金が要る）

PowerShell の窓で行う（Claude Code の `!` ではなく、外の窓で。1 件は 30 分までで、全部で 1〜3 時間ほどかかる見込み）。

済んだこと（11-30）：`npm ci`（OpenCode 1.19.6 を入れる）・`node setup.mjs`（ripgrep 15.1.0 を GitHub から取り、SHA-256 を確かめて置く）・鍵の登録（`cmdkey /generic:altair.deepseek /user:altair /pass` と `cmdkey /generic:altair.moonshot /user:altair /pass`。聞かれたら鍵を貼る。鍵をコマンドの中に書くと PowerShell の履歴に残る。鍵は DeepSeek は https://platform.deepseek.com 、Kimi は https://platform.kimi.ai で作る。中国本土向けの platform.kimi.com の鍵は、`api.moonshot.ai` では 401 になる）。

これからすること：

1. 本体の clone を pull する：`%USERPROFILE%\Documents\Claude\Altair` で `git pull`
2. `tools\m0` に移って `node bench.mjs all`

- 待つだけでよい。PC を眠らせない（眠ると止まる）。途中で止まったら、出た文のとおりにして（残高を足す・翌日まで待つなど）、同じコマンドをもう一度打つ。済んだものは飛ばして続きから流す。Ctrl+C で止めてもよい（流していた 1 件は次にやり直す）。
- お金：1 件の上限は 300 円。見込みは DeepSeek が 1 件 10〜50 円、Kimi が 1 件 100〜300 円ほど（料金表と、作業 1 件の入力を 100〜300 万トークン・命中 90% とした推測。実際の額は最後の表に出る）。全体の上限は、前払いした残高（11-30 に DeepSeek は USD 2、Kimi は USD 10）で、尽きると上流が断って止まる。
- 送るもの：Basho の出発点の中身（課題ごとの commit の中身。履歴は送らない）を、DeepSeek と（DeepSeek で通らなかった課題だけ）Moonshot に送る。Basho を使うのは利用者が 11-30 に決めた。仕事（SES）のコード・Exit Interview・AgentRules は送らない。

注意：許した確認のコマンドは、エージェントが書き換えたテストも動かす。なので比べの作業は、この PC の利用者の権限で、ほかのフォルダーも読め、外へも出られる（OpenCode の規則も、プロキシーで外へ出さない形も、そのコードには効かない）。外へ出たら困るもの（仕事のコードなど）がこの PC にあるなら、比べの前に、別の Windows ユーザーで動かすなどを考える。

## 5. 起きたこと：試しの頼みが 1 回、本物の DeepSeek に届いた

下調べの途中で、V2 の実行部が `baseURL` の上書きを無視したため、仮の鍵の頼みが 1 回 `api.deepseek.com` に届いた（401 で断られ、お金はかかっていない）。中身は試しのリポジトリの内容と、Windows のユーザー名を含む一時フォルダーのパス。それからは、偽のモデルで試すときは OpenCode を外へ出さない形（`OFFLINE_ENV`）と、独自のプロバイダー名・V1 にした。外へ出ないことは `check-relay.mjs` で確かめた。

## 6. 確かめたこと・確かめていないこと

- 確かめた（この PC・偽のモデル）：1〜3 の各項目（`probe-opencode.mjs` 31 項目・`check-relay.mjs` 13 項目・`check-bench.mjs` 14 項目・単体テスト 23 件。11-30 に中継と `bench.mjs` を直したあと、全部を流し直して通った）。`check-bench.mjs` では `all` の流れ（DeepSeek で通った課題は Kimi に回さない・通らなかった課題だけ Kimi に回して Moonshot の記録に残る・上流の残高切れでは数えずに止める・もう一度打つと続きの 1 件だけを流す）も確かめた。`probe-followup.mjs`（差分とパスワード）、`probe-proxy.mjs`（Node の fetch・curl・git）、資格情報マネージャーの読み出し（架空の値を作って読み、すぐ消した）。`probe-shell.mjs`（M1 の最初。Windows のシェル・`.git` の中への書き込み・フック・`>` の抜け道。22 項目）。なお、11-30 より前の偽のモデルの確かめは Claude Code の Git Bash から流していて、OpenCode に `SHELL` が渡り、bash で動いていた（利用者の PowerShell の窓から流した比べとは違った）。`lib/opencode.mjs` を直したあとは、どこから流しても Git Bash になる。
- 確かめた（本物の比べ。11-30 に利用者が `node bench.mjs all` を流した。[results.md](results.md)）：DeepSeek・Kimi の応答の usage を中継が読めること（命中・命中なし・Kimi のキャッシュの書き込み。中継の見積もりは残高の減りと合った。Kimi の残高は遅れて減る）、上限で 402 を返すと OpenCode がやり直さずに止まること（Kimi が 300 円の上限に当たった）、OpenCode の grep・glob の道具が外へ出られない形で動くこと（置いた ripgrep を使ったと見られる）。比べで分かった問題（Windows で許したテストのコマンドが断られた・DeepSeek が git のフックで規則を抜けた）も results.md に書いた。
- 確かめた（本物）：課題 5 件の `verify`（この PC の Basho の clone で。出発点＋隠したテストは隠したテストのせいで落ち（足していない部品が見つからない・新しい動きの確かめに落ちる）、答えの commit は通った）。Claude の分 5 件の `check`（5 件とも 1 回目で通った。[results.md](results.md)）。利用者が登録した 2 つの鍵が、お金のかからない残高の問い合わせで通ること（HTTP 200）。OpenCode 1.19.6 の同梱のモデルの一覧に `deepseek/deepseek-flash` と `moonshotai/kimi-k3.1-pro`（送り先 `https://api.moonshot.ai/v1`）があること。
- 確かめていない：本物の残高切れ・1 日の上限の断りの本文（比べでは起きなかった。見分け方は説明書の形に合わせた推測。外れると「時間切れ」「混んで時間切れ」になり得る）、Kimi の呼び出しの上限の段階（比べでは 429 に当たらなかった）、`SHELL` を Git Bash にすれば許したコマンドが通ること（M1 で確かめる）、OpenCode の Web 画面を実機のスマホで開くこと（[opencode-web.md](opencode-web.md)）。TUI は、3 日の測定をやめたので確かめない。

## 7. 残り

- なし。M0 は 11-30 に次へ進む条件を満たして終わった（[results.md](results.md)）。OpenCode の起こし方の直しも、M1 の最初に確かめた（results.md の「M1 で直すこと」）
