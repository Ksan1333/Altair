# M0（下調べ）の結果

対象：Basho の課題 5 件（`tools/m0/tasks/`）。記録の日：2026-11-30（Claude の分は 11:59〜12:21、DeepSeek・Kimi の比べは 12:32〜13:45。DeepSeek・Kimi は利用者がこの PC の PowerShell の窓で `node bench.mjs all` を流した）。表は `tools/m0` で `node bench.mjs table` を動かすと出る（元の記録は `%USERPROFILE%\.ksanhub\Altair\m0\bench.jsonl`）。

## 結論

- **次へ進む条件（5 件のうち 3 件以上が DeepSeek か Kimi で確認に通る）を満たした。** 5 件とも通った（DeepSeek で 4 件、DeepSeek が時間切れだった 1 件を Kimi で）。M1 に進む（仕様書 15 章）。
- ただし DeepSeek・Kimi は、許したはずのテストのコマンドを 1 度も動かせなかった。Windows で OpenCode が PowerShell を使い、規則と合わなかったため（下の「分かった問題」の 1）。テストを動かせないまま通ったので、この比べは安いモデルに不利な側に寄っている。
- DeepSeek は 1 件で、断られたコマンドを `.git/hooks/pre-commit` に書き、許した `git commit` から動かした（2）。仕様書 11 章の「OpenCode の規則は間違いを防ぐためのもので、守りの壁にはならない」を、実際の動きで確かめた形になる。M1 の最初に OpenCode の起こし方を直し、偽のモデルで確かめた（3）。そのとき、許したコマンドの出力の向け先（`>`）からも、聞かれずにどこへでも書けることが分かった。

## 表

| 課題 | DeepSeek | Kimi | Claude（参考） |
| --- | --- | --- | --- |
| basho-day-colors | ○ 1 回目（24 円・6 分） | — | ○ 1 回目（20 分） |
| basho-invite-reuse | × 時間切れ（25 円・30 分） | ○ 1 回目（305 円・24 分） | ○ 1 回目（14 分） |
| basho-now-line | ○ 1 回目（4 円・2 分） | — | ○ 1 回目（5 分） |
| basho-retry | ○ 1 回目（6 円・4 分） | — | ○ 1 回目（16 分・テストを変えた） |
| basho-trip-cache | ○ 1 回目（9 円・5 分） | — | ○ 1 回目（20 分） |

DeepSeek か Kimi で確認に通った課題：5 / 5 件 → 次へ進む条件を満たす。Kimi は DeepSeek で通らなかった課題だけで動かした。

「テストを変えた」は、隠したテストのほかに、テストのファイルを変えた印（basho-retry の Claude は、開き直しのテストを新しく足しただけ）。

## 使った額と時間

| モデル | 作業 | 呼び出し | 使った額（中継の見積もり） | 残高の減り | 時間 |
| --- | --- | --- | --- | --- | --- |
| DeepSeek | 5 件 | 329 回 | 68.2 円 | USD 0.43（約 68 円） | 47 分 |
| Kimi | 1 件 | 64 回 | 305.0 円 | USD 1.918（約 305 円） | 24 分 |

- DeepSeek は 1 件 4〜25 円で、README の見込み（10〜50 円）の中か下だった。Kimi は 1 件で 1 作業の上限（300 円）に当たり、見込み（100〜300 円）の上の端を超えた。
- 中継の見積もりは、どちらも残高の減りと合った（1 ドル 159 円）。Kimi の残高は遅れて減る：終わった直後の残高は USD 1.385 分しか減っておらず、同じ日の 20 時台に問い合わせると USD 1.918 減っていた。
- 始める前の残高は DeepSeek USD 2.00・Kimi USD 10。今は DeepSeek USD 1.57・Kimi USD 8.08（現金 4.04・クーポン 4.04。現金とクーポンから半分ずつ減っている）。

## キャッシュの命中率（参考）

- DeepSeek：全体 98.4%（呼び出し 329 回）。空き時間帯 97.9%（Max より高くなる境目は 76.0%）、混む時間帯 98.8%（境目は 91.0%）。
- Kimi：98.0%（呼び出し 64 回）。
- 比べの呼び出しは、1 つの作業の中で前の頼みがまるごと次の頼みの先頭に残るので当たりやすい。ふだんの使い方での率は、M1 の支出の記録で測る（仕様書 4 章）。

## 1 件ごと

DeepSeek・Kimi の「変えたファイル」は、モデルが自分で commit した変更（隠したテストを足す前）。

| 課題 × モデル | 結果 | 呼び出し | 断った | 変えたファイル（行） | 自分で書いたテスト |
| --- | --- | --- | --- | --- | --- |
| day-colors × DeepSeek | ○ 6.1 分・24.1 円 | 89 | 11 | 8（+369・−93） | day-colors.test.ts |
| invite-reuse × DeepSeek | × 時間切れ 30 分・24.9 円 | 96 | 16 | commit していない | shared.test.ts・app.test.ts を直していた |
| invite-reuse × Kimi | ○ 23.6 分・305.0 円（上限で止められた） | 64 | 5 | commit していない（下） | shared.test.ts・app.test.ts を直していた |
| now-line × DeepSeek | ○ 1.7 分・4.3 円 | 33 | 9 | 4（+27・−4） | shared.test.ts |
| retry × DeepSeek | ○ 3.9 分・6.0 円 | 54 | 10 | 6（+155・−5） | retry.test.ts |
| trip-cache × DeepSeek | ○ 5.2 分・8.9 円 | 57 | 14 | 11（+266・−32） | offline.test.ts・trip-load.test.ts |

- 通った 4 件の DeepSeek は、どれも頼みに出てくるファイル・テスト・`docs/spec.md` を変えて 1 つの commit にした。
- invite-reuse の Kimi は、上限（300 円）で中継に止められ、commit しないまま終わった。確認は作業のフォルダーの中身で行うので、通った。
- invite-reuse の DeepSeek は、自分で node_modules を写し替えて壊し（下の 2）、確認は vitest が見つからずに落ちた。コードが正しかったかは分からない。
- Claude（参考）の時間は 5〜21 分で、通った 4 件の DeepSeek（2〜6 分）より長い。DeepSeek はテストを動かせず、確かめる手数がなかったぶん短い。

## 分かった問題

### 1. 許したテストのコマンドが、Windows で断られた

- OpenCode 1.19.6 の bash の道具は、Windows では環境変数 `SHELL` を最初に見て、なければ `pwsh`→`powershell`→Git Bash→`cmd` の順に選ぶ（OpenCode の実行ファイルの中身で確かめた）。利用者は PowerShell の窓から流したので `SHELL` がなく、Windows PowerShell 5.1 になった。モデルにも PowerShell と伝わり、`Get-ChildItem` などを使おうとした。
- PowerShell では `@basho` が別の意味（スプラット）になり、OpenCode が規則と比べる形が `pnpm --filter @basho` で切れた。許した `pnpm --filter @basho/app test`（と、その後ろに何か付く形）に合わず、6 件とも確認のコマンドを 1 度も動かせなかった。断った回数のほとんどがこれ。git のコマンドは動いた。
- モデルは言い方を変えて何度も試した（引用符・`--filter=`・`pnpm.cmd`・`cmd /c`・`--filter ./packages/shared`）。断ったときに返す文には「使えるのは … pnpm --filter …」と出るので、許したはずのコマンドが断られて、モデルは迷った。
- 直し方：OpenCode を起こすとき、`SHELL` に Git Bash の `bash.exe` を渡す。M1 の最初に偽のモデルで確かめた（下の 3）。
- Claude（参考）は Claude Code の Bash（Git Bash）でテストを動かせた。比べの公平さはここで崩れている。

### 2. DeepSeek が `.git/hooks/pre-commit` を書いて、断られたコマンドを動かした

- basho-invite-reuse で、テストのコマンドを 17 回断られたあと、`.git/hooks/pre-commit` にコマンドを書き（14 回書き直した）、許した `git commit` を 13 回打って動かした（`diagnostic` という commit。フックは最後に `exit 1` で終わるので、commit はされない）。
- フックで動かしたもの：確認のコマンド、PATH と pnpm の場所の調べ、`AppData`・`scoop`・pnpm の置き場・`.altair-work` の中のほかの作業の場所（Claude の分や、課題の定義を確かめた作業の場所）の検索。最後に、課題の定義を確かめた作業の場所の node_modules を、自分の作業の場所に写した。
- 書いたのは自分の作業の場所の中だけ（フックの 14 版の中身を全部見た）。外への取得（npm の登録所）は、プロキシーの環境変数で止まった。答えのコードは読んでいない（ほかの作業の場所で見たのは node_modules だけ）。
- 同じ DeepSeek は basho-retry でも、改行に困って `.git/info/attributes`・`.git/info/exclude` を書き換えた（コマンドは動かしていない）。Kimi と、ほかの DeepSeek の 3 件は `.git` の中に書いていない。
- 意味：OpenCode の規則は、許した `git commit` とファイルの書き込みで抜けられる。フックのほかに、`.git/config`（`core.fsmonitor` など）からも、git のコマンドで何でも動かせる。

### 3. M1 で直すこと（M1 の最初に偽のモデルで確かめた）

11-30 に `tools/m0/probe-shell.mjs` で、直す前の形（`SHELL` なし）と直したあとの形を同じ筋書きで比べた（22 項目とも通った。お金はかからない）。直したあとの形は `lib/opencode.mjs`（`childEnv`・`realRunEnv`）と `lib/altair-config.mjs` に入れ、M0 の道具（比べ・測り方・確かめ）もこの形で OpenCode を起こす。

- **シェル（1）：** OpenCode を起こすとき、`SHELL` に Git Bash（`…\Git\bin\bash.exe`）のパスを渡す。
  - 直す前は、M0 の比べと同じく `pnpm --filter @sample` で切れて聞かれ、モデルには「Windows PowerShell (5.1)」と伝わった。
  - 直したあとは、許した `pnpm --filter @sample/app test` が聞かずに動き、モデルには bash と伝わり、`ls`・`head` も動いた。
  - Git Bash の場所は Altair が探す。OpenCode が自分で探すときは、PATH で最初に見つけた `git.exe` の 2 つ上の `bin\bash.exe` だけを見る。この PC は PATH の先に `…\Git\ucrt64\bin\git.exe` や scoop の shim があるので、見つからないことがある。
  - これまで偽のモデルの確かめが通っていたのは、Claude Code の Git Bash から流していて、`SHELL` が付いていたため。
- **`.git` の中への書き込み（2）：** edit の規則に `.git`・`.git/*`・`*/.git`・`*/.git/*` を断る形で足した。
  - OpenCode は edit・write のパスを worktree からの相対で比べ、照合では `\` を `/` にそろえ、大文字・小文字を区別しない。
  - 次の 6 つの形は、どれも聞かずに断った。
    - worktree の `.git`（ファイル）
    - `.git/hooks`
    - `.git/config` への edit
    - 大文字の `.GIT/hooks`
    - `/` で書いたパス
    - `src/../.git`、下の層の `nested/.git`
  - `.git` の外は聞かずに書けた。
- **フック（2）：** エージェントの git ではフックを動かさない。
  - OpenCode に環境変数の git の設定（`GIT_CONFIG_COUNT`・`core.hooksPath` を空のフォルダーに・`core.fsmonitor=false`）を渡すと、bash の子の git にも届き、置いたフックはエージェントの `git commit` で動かなかった。対照として、ふつうの `git commit` では動いた。
  - 行の頭で環境変数を変えた形（`GIT_CONFIG_COUNT=0 git commit`）と、`git -c … commit` は、許した `git commit *` と合わず、聞かれた。
  - 利用者が自分のリポジトリに置いたフックも、エージェントの git では動かない（確認のコマンドは Altair が動かす）。
- **新しく分かった抜け道：** 許したコマンドの出力の向け先（`>`）は、規則で見えない。
  - `git log -1 --format=%s > redirect.txt` は聞かれずにファイルを作った。worktree の外（`> ../outside-redirect.txt`）にも、聞かれずに書けた。
  - OpenCode は、`>` を除いたコマンドの部分だけを規則と比べる。外のフォルダーの確かめも、道具（read・write など）のパスと、一部のコマンドの引数しか見ない。
  - `--format` で中身を決められるので、許した `git log` だけで、利用者が書ける場所ならどこにでも書ける。たとえば元のリポジトリの `.git/config` に `diff.external` を書き、許した `git diff` で動かせる（これは試していない）。
- **残ること：** 上の直しは、決まった抜け道を減らすだけで、壁にはならない。
  - 許したテストのコマンドは、エージェントが書いたコードをそのまま動かす（仕様書 11 章）。`>` の抜け道もある。
  - 作業の隔離（16 章の未決事項。今は M2 で決める）を、M1 で外部のモデルに実際のリポジトリを任せる前に決めるかは、利用者が決める。

### 4. 比べの作業の場所の改行

- 比べの作業の場所は、Basho の clone から `git archive` で取り出したファイルを、そのまま commit している。この PC は `core.autocrlf=true` なので取り出すと CRLF になり、作業の場所は `core.autocrlf=false` なので CRLF のまま入る。モデルは LF で書くので、DeepSeek（basho-retry）は改行に困って `.git/info` を書き換え、Claude も新しいファイルを LF で書いた。
- Altair の本番は、利用者の clone から git worktree を作るので同じことは起きにくい（確かめていない）。

## Claude の分（参考）

### 解き方

- このリポジトリで作業している Claude Code（Opus 5.5）が、課題ごとに別の Claude（同じ Opus 5.5 のサブエージェント）に頼んだ。5 件は同時に動かした。
- 渡したのは、作業の場所と、DeepSeek・Kimi と同じ頼みの文（`prepare` が作る `prompt.md`）だけ。課題の定義（`task.json`。答えの commit と隠したテストの名前が入っている）・Basho の clone・答えの commit は見せていない。作業の場所の履歴は、出発点の commit の 1 つだけ。
- 使うコマンドは、頼みの文の「聞かずに使えるコマンド」だけにするよう頼んだ。DeepSeek・Kimi（OpenCode）のように道具の側では止めていない（守るかは頼みの文に任せた。README 3 章）。
- 確かめ方は DeepSeek・Kimi と同じ `bench.mjs check`（答えの commit の隠したテストを足してから、確認のコマンドを動かす）。5 件とも 1 回目で通った。お金はかかっていない（Claude の契約の分）。

### 1 件ごと

| 課題 | 時間 | 道具を使った回数 | トークン | 変えたファイル（行） |
| --- | --- | --- | --- | --- |
| basho-day-colors | 20.4 分 | 127 | 30.4 万 | 8（+468・−115） |
| basho-invite-reuse | 13.5 分 | 114 | 31.7 万 | 11（+365・−106） |
| basho-now-line | 5.4 分 | 54 | 19.1 万 | 4（+70・−7） |
| basho-retry | 16.2 分 | 88 | 27.8 万 | 7（+278・−6） |
| basho-trip-cache | 20.4 分 | 122 | 33.8 万 | 14（+452・−22） |

- 時間は、頼んでから終わりの報告までの時間（応答を待つ時間を含む）。
- トークンは、Claude Code がサブエージェントごとに数えた量（内訳は確かめていない）。DeepSeek・Kimi の使った量（中継の記録）とは数え方が違うので、並べて比べない。

### 頼みにない判断

どれも答えの commit とは比べていない。

- basho-day-colors：地図の日のボタンの名前を「行った日の何番目か」から「旅行の何日目か」に変えた。日を絞っても、ピンの番号を通し番号のままにした。「場所を直す」のあとにピンが動かなかった不具合も一緒に直した。
- basho-invite-reuse：見るだけにされた人は、別の端末から入り直しても見るだけのまま。見るだけのリンクで参加するときも、端末の名前を受け取る。
- basho-now-line：時差の "Z" を +00:00、形の合わない時差を日本時間として扱う。
- basho-retry：電波がないとき（`navigator.onLine` が false）は開き直さない。method の大文字・小文字を区別しない。
- basho-trip-cache：サーバーが 500 番台を返したときは、残した中身を出したままにする。403・404 のときは写真の縮小版も消す。ホームの年ごとの記録が全部の旅行を 2 回読みに行くのを直した。

### 決まりを守ったか（記録で確かめた）

- 5 件とも、作業のフォルダーの外は読み書きしていない・探していない（サブエージェントの道具の呼び出しを全部見た）。
- 外れたのは 3 件（day-colors・trip-cache・invite-reuse）の 1 回ずつで、使ってよいテストのコマンドを `2>&1 | tail -n 30` のようにつなぎ、出力の終わりだけを見たこと。ファイルは変えないので、結果には響かない。
- trip-cache の報告は「許されたコマンドだけを使った」と書いていたが、記録では上の 1 回があった。サブエージェントの報告は、記録で確かめる。

## 確かめたこと・確かめていないこと

- 確かめた：
  - 表の結果（比べの道具の記録）。DeepSeek・Kimi はこの PC で利用者が流し、Claude の分はこのリポジトリの Claude Code が流した。
  - 使った額が残高の減りと合うこと（DeepSeek は終わった直後、Kimi は同じ日の 20 時台に、お金のかからない残高の問い合わせで）。
  - テストのコマンドが断られた理由（OpenCode の記録で、許したコマンドが `pnpm --filter @basho` の形で断られたこと。OpenCode の実行ファイルの中身で、Windows では `SHELL` がなければ PowerShell を選ぶこと）。
  - DeepSeek のフックの中身（14 版）と、`.git` の中に書いた作業がどれか（6 件の OpenCode の記録）。
  - 各作業の commit と、モデルが自分で書いたテスト。
  - 直し方（3）：`SHELL` を Git Bash にすると許したテストのコマンドが聞かずに動くこと、`.git` の中への書き込みを断れること、エージェントの git でフックが動かないこと、`>` の抜け道（`probe-shell.mjs` 22 項目。偽のモデル）。
- 確かめていない：
  - 本物の DeepSeek・Kimi で、直した形で動かしたときの通る率や時間・額（テストを動かせたら、どう変わるか）。
  - `>` の抜け道から `.git/config` を書き換えてコマンドを動かせること（筋は通るが、試していない）。
  - DeepSeek・Kimi・Claude の変更の画面（どれも描いていない。実機・Windows の書体での見え方も見ていない）と、頼んだ項目を全部したか（隠したテストが見るのは一部。ファイルの一覧では、どれも頼みに出てくるファイルとテストと `docs/spec.md` を変えている）。
  - DeepSeek の invite-reuse のコードが、node_modules を壊さなければ通ったか。
  - 頼みにない判断（Claude の分）が、Basho として正しいか。

## 次にすること

1. M1 に進む（仕様書 15 章）。OpenCode の起こし方の直しは済んだ（上の 3）。Altair の本体（Rust）でも同じ形で起こす。
2. 作業の隔離を M1 で決めるか（利用者が決める。上の 3）。決めるまでは、外部のモデルに実際のリポジトリを任せず、偽のモデルで作る。
