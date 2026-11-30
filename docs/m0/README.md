# M0（下調べ）の記録

対象：OpenCode 1.19.6（npm の `opencode-ai`。`tools/m0/package.json` で固定）。記録の日：2026-11-29（OpenCode の Web 画面と、見直しで出た疑問の確かめは 11-30）。

## いまの状態

- **次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で確認に通る）は、まだ満たしていない。** 本物のモデルではまだ 1 件も動かしていない（鍵の登録とお金のかかる実行は利用者が行う。下の「利用者の手順」）。M1 には進んでいない。
- 済んだこと：OpenCode の API を偽のモデルで試した（`probe-opencode.mjs` 31 項目・`check-relay.mjs` 13 項目）。命中率の測り方（`measure.mjs`・`report.mjs`・中継）。5 件の比べ方（`bench.mjs`。`check-bench.mjs` 10 項目）。単体テスト 15 件（`npm test`）。見直しで出た疑問の確かめ（`probe-followup.mjs`：OpenCode の差分の出し方と、サーバーのパスワードがコマンドから読めること。`probe-proxy.mjs`：プロキシーの環境変数に従うか）。OpenCode の Web 画面で足りないものの書き出し（[opencode-web.md](opencode-web.md)。承認と会話は OpenCode の Web にもあるが、予算・閉じていても届く知らせ・タスク・記憶・声・端末ごとの守りはない）。
- 仕様書（3 章の構成の図と 4・6・7・10・11・12・13・14・16 章）は、ここで分かった形に直した。
- 残り：本物での測定と比べ（下の「利用者の手順」）と、そのあとの結果（`docs/m0/results.md`）。

## 1. OpenCode の API で分かったこと（偽のモデルで確かめた）

- **V1 を使う。** 1.19.6 には V1（`/session` など）と V2（`/api/…`）がある。V2 の実行部は設定のプロバイダーと `baseURL` を無視して黙って失敗し、`/api/session/{id}/wait` は 503 を返す。
- 認証は Basic の `opencode:<OPENCODE_SERVER_PASSWORD>`（説明書の `OPENCODE_PASSWORD` は 1.19.6 にない）。
- 使う道（どれも `?directory=` に作業のフォルダーを付ける）：`POST /session`・`POST /session/{id}/prompt_async`・`GET /event`（SSE）・`POST /permission/{id}/reply`（`once`・`always`・`reject`、`reject` には `message` を付けられる）・`POST /session/{id}/abort`。
- 承認：規則にないものは `permission.asked` で聞く。`deny` は聞かずに断る（`git push`・`gh api`、`git status && git push` のようなつなぎも）。worktree の外は `external_directory` で断る。作業ごとの規則（`POST /session` の `permission`）も効く。
  - `always` は型（例：`node *`）で覚え、**同じサーバーの別の作業にも効く**。Altair は `always` を使わず、`once` か作業ごとの規則にする。
  - `reject`（理由なし）はその番を終わらせる。理由を付けると、モデルがその文を受け取って続ける。
- 使った量：`message.updated` の `tokens` は `input`＝命中しなかった入力、`cache.read`＝命中、`output`＝出力。`cost` は空き時間帯の値で、混む時間帯の 2 倍は入らない。**金額は Altair が自分の料金表で出す。**
- キャッシュ：同じ作業の中では、前の頼みがまるごと次の頼みの先頭に残る（足していくだけ）。先頭の指示は約 9,000 字で、作業の場所と日付を含む。
- 429 は OpenCode が自分でやり直し、`session.status` の `retry` で知らせる（Altair は重ねてやり直さない）。402 はやり直さずに `session.error` で止まる。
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

- 中継（`tools/m0/lib/usage-relay.mjs`）：OpenCode → 127.0.0.1 の中継 → `api.deepseek.com`。鍵は資格情報マネージャーの `altair.deepseek` から中継が読む。記録は `%USERPROFILE%\.ksanhub\Altair\m0\usage-deepseek.jsonl` で、使った量・時刻・会話のハッシュだけ（頼みの中身と鍵は書かない）。上限（既定 500 円）に達したら、それからの呼び出しを 402 で止める（達する 1 回の分は越える）。上限は中継を起こすたび（`measure.mjs` を起動するたび）に 0 から数える。料金表にないモデルは、数えられないので 400 で断る。
- `report.mjs`：全体・空き／混む時間帯・日ごと・前の呼び出しからの間・モデルごとの命中率と金額。仕様書 4 章の基準（空き時間帯 76%・混む時間帯 91%）と比べる。呼び出しが 30 回未満の区分は参考にとどめる。円は 1 ドル 159 円。

## 3. 5 件の比べ方

- 課題は「過去の本物の commit のやり直し」。出発点は base の中身だけ（履歴も remote もないので、答えを覗けず push もできない）。確認は Altair（`bench.mjs`）が、答えの commit のテスト（`hiddenTests`）を足してから課題の確認のコマンドで行う。落ちたら出力を渡して 1 回だけ直させる（2 回まで）。
- エージェントは聞かずに使えるコマンドだけを使い、ほかは理由を付けて断る（人がいないため）。1 件の上限は 300 円・30 分。
- Claude は `prepare` で作業の場所と頼みの文を作り、利用者が Claude Code を手で開く。`check` で確かめる（2 回まで）。`table` で表と条件を出す。
- 課題の候補（テストが別のファイルで、確かめが速いもの。読むだけで探した）

| リポジトリ | commit | 変えた行 | 中身 |
| --- | --- | --- | --- |
| Basho | a08e5f4 | 33 | タイムラインの「今」の線を旅行先の時刻で引く（見本：`tools/m0/tasks/basho-now-line.json`） |
| Basho | c49f21d | 108 | 「同じ名前の予定があります」の案内をなくす |
| Basho | cfb7d6b | 185 | 旅行に入るとき、端末に残した中身ですぐ出す |
| Basho | b647754 | 217 | 招待リンクを使い回せるようにする |
| Basho | 5153824 | 330 | 地図の線・ピンを日ごとに色分けする |
| KsanHub | a5f1684 | 81 | ログイン名が catalog の owner と違うときの出し分け（C#） |
| MediaRelay | 7e4c7be | 41 | 保存するフォルダーに MediaRelay- を付ける（Kotlin） |
| CableCheck | a8c90d8 | 73 | 変換アダプタの種類を足す（Kotlin） |

Iori・Kiln・Notoha は Rust のテストが本体と同じファイルにあるので、この形では使えない。Exit Interview は開いていない。

## 4. 利用者の手順（ここから先は鍵とお金が要る）

本体の clone を pull してから、PowerShell の窓で `%USERPROFILE%\Documents\Claude\Altair\tools\m0` に移って行う。

1. `npm ci`（OpenCode 1.19.6 を入れる）
2. `node setup.mjs`（ripgrep 15.1.0 を GitHub から取り、SHA-256 を確かめて置く。エージェントが動かすと自動の判定で止められたので、手で行う）
3. 鍵を登録する（聞かれたら鍵を貼る。鍵をコマンドの中に書くと PowerShell の履歴に残る）：`cmdkey /generic:altair.deepseek /user:altair /pass` と `cmdkey /generic:altair.moonshot /user:altair /pass`。鍵は、残高を入れてから DeepSeek は https://platform.deepseek.com 、Kimi は https://platform.kimi.ai で作る（中国本土向けの platform.kimi.com の鍵は、`api.moonshot.ai` では 401 になる）。Kimi は DeepSeek が通らなかった課題でだけ使うので、登録はあとでもよい
4. 命中率：`node measure.mjs --dir <送ってよいリポジトリ> --cap 500` を 3 日、ふだんの作業に使い、`node report.mjs` で見る（`--cap` は起動ごとの上限。3 日の合計は、DeepSeek に入れた残高を超えない。残高が尽きると DeepSeek が 402 で断り、OpenCode は止まる）
5. 比べ：送ってよいリポジトリから 5 件を選び、`tasks\` に課題のファイルを書く（見本は `basho-now-line.json`）。`node bench.mjs verify --task <課題>` → `node bench.mjs run --task <課題> --model deepseek`（通らなければ `--model kimi`）→ `node bench.mjs prepare --task <課題> --model claude` → Claude Code で作業 → `node bench.mjs check --run <作業の場所>` → `node bench.mjs table`

送ってよいかは利用者が決める。仕事（SES）のコード・Exit Interview・AgentRules は送らない。

注意：許した確認のコマンドは、エージェントが書き換えたテストも動かす。なので比べの作業は、この PC の利用者の権限で、ほかのフォルダーも読め、外へも出られる（OpenCode の規則も、プロキシーで外へ出さない形も、そのコードには効かない）。外へ出たら困るもの（仕事のコードなど）がこの PC にあるなら、比べの前に、別の Windows ユーザーで動かすなどを考える。

## 5. 起きたこと：試しの頼みが 1 回、本物の DeepSeek に届いた

下調べの途中で、V2 の実行部が `baseURL` の上書きを無視したため、仮の鍵の頼みが 1 回 `api.deepseek.com` に届いた（401 で断られ、お金はかかっていない）。中身は試しのリポジトリの内容と、Windows のユーザー名を含む一時フォルダーのパス。それからは、偽のモデルで試すときは OpenCode を外へ出さない形（`OFFLINE_ENV`）と、独自のプロバイダー名・V1 にした。外へ出ないことは `check-relay.mjs` で確かめた。

## 6. 確かめたこと・確かめていないこと

- 確かめた（この PC・偽のモデル）：1〜3 の各項目（31＋13＋10 項目と単体テスト 15 件。中継と道具を直したあとの 11-30 にも、31＋13＋10 項目と単体テストを流し直して通った）、`probe-followup.mjs`（差分とパスワード）、`probe-proxy.mjs`（Node の fetch・curl・git）、資格情報マネージャーの読み出し（架空の値を作って読み、すぐ消した）、見本の課題の `verify`（本物の Basho で、出発点＋隠したテストは落ち、答えの commit は通った）。
- 確かめていない：本物の DeepSeek・Kimi の応答（usage の形・キャッシュの命中・Kimi のキャッシュの書き込みの項目名）、OpenCode が置いた ripgrep を使うか（この PC に rg がなく、取る操作が止められた）、TUI（`measure.mjs` は `opencode run` でだけ試した）、OpenCode の Web 画面を実機のスマホで開くこと（[opencode-web.md](opencode-web.md)）。

## 7. 残り

- 本物の測定と比べのあとの結果（`docs/m0/results.md`）
