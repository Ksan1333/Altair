# Altair 仕様書

対象の版：**0.1.0**（M1 の土台を作っている途中。できたところは 15 章の「M1 の進み具合」。M0 の下調べで確かめたことは [m0/README.md](m0/README.md) にある）

この文書は、何を作るか（設計）を書く。元は Claude のドキュメント「Altair 設計書」（2026-11-29）で、以後はこのファイルを直す。作り始めたら、今の版が実際にどう動くかを書く文書に変えていく。

## 1. 概要

Altair は自宅の Windows PC に常駐する、自分専用の AI アシスタント。スマホ（Galaxy の Chrome）からはブラウザーの画面 **Vega** で使い、Tailscale を通して外からもつなぐ。

- 識別子：`com.ksan1333.altair`。ホームの見た目は星座早見盤、アイコンは B が既定で、どちらも設定で変えられる（10 章の「見た目」）。色・書体などの基準は [design/design-system.md](design/design-system.md)
- ねらい：Claude の Max（月約 2 万円）に頼りきらず、安いモデル（既定は DeepSeek）とローカルのモデルで足りる作業はそちらに回す。使った金額を円で見せ、上限で止める
- Iori との関係：Iori は外部と通信しない方針なので、今のまま残す。外部の API を使う Altair は別のアプリにする

| 柱 | 最初にできるようにすること | 主な部品 |
| --- | --- | --- |
| 声で会話する | PC はホットキー（のちに起動語）、スマホは押して話す。返事は声で返す | Whisper（聞き取り）・VOICEVOX（読み上げ） |
| 開発を手伝う | コード編集を頼む・タスクを管理する・AI の支出を管理する | OpenCode（エージェント）・SQLite |
| 先回りして知らせる | 作業の完了・承認待ち・予算・Release 忘れを知らせる | Web Push・Windows の通知 |
| 覚えている | 好み・決めたこと・プロジェクトの事情を覚え、次の依頼に使う | SQLite の全文検索 |
| 長い作業を任されて自分でやる | 計画→実行→確認を、金額と時間の上限つきで最後まで回す | OpenCode・git worktree |

## 2. やること・やらないこと

5 本の柱（1 章）だけを作り、次の 7 つは入れない。

| 入れないもの | 理由と代わり |
| --- | --- |
| 家電や家の機器の操作 | 今回は選ばなかった。要るときに別の版で考える |
| Claude の契約（Pro・Max）のログインを使って、Altair から Claude を動かすこと | Anthropic は、契約の資格情報で他のアプリからリクエストを送ることも、ログインの情報を集めて持つことも認めていない（[規約](https://code.claude.com/docs/en/legal-and-compliance)）。手を加えていない `claude` に自分の契約で入ることは認められているので、Altair は `claude remote-control` を起動するだけにし、やりとりは Claude のアプリで行う。トークンには触れない |
| 自前のエージェント（ツール呼び出し・ファイル編集の仕組み） | OpenCode に既にある。Altair はその上で「頼む・見張る・止める・覚える・知らせる」を作る |
| 実在の人の声を真似ること | 権利の問題がある。VOICEVOX のキャラクターの声だけを使い、各キャラクターの規約どおりにクレジットを出す |
| 仕事（SES の現場）のコードを外部の AI に送ること | 秘密保持の契約に反する。そのフォルダーは「外部 AI 禁止」にして、ローカルのモデルしか使えないようにする（11 章） |
| 新しいログインの仕組み | 共通ルールで、KsanHub アカウントができるまで足さない。スマホの紐づけは MediaRelay と同じペアリング（6 桁の番号と端末ごとの鍵）を使う |
| GitHub Actions と Release の実行 | 共通ルール。Altair が動かすエージェントにも `gh workflow`・`gh release`・タグの push をさせない（11 章） |

## 3. 全体の構成

Altair 本体（Tauri）が真ん中に立ち、コードの編集は OpenCode、声は whisper.cpp と VOICEVOX、ローカルのモデルは llama.cpp に任せる。どれも自宅の PC の `127.0.0.1` で動き、スマホからの入り口は `tailscale serve` の 1 か所だけにする。

```mermaid
flowchart TB
  subgraph phone["スマホ"]
    vega["Vega（Chrome の PWA）<br/>会話・作業・承認・支出・押して話す"]
    capp["Claude のアプリ<br/>Remote Control の作業を手で操作"]
  end
  ts["Tailscale（tailnet の中だけ）<br/>tailscale serve → 127.0.0.1:8790（HTTPS :8443）"]
  subgraph pc["自宅の PC（Windows）"]
    subgraph core["Altair 本体（Tauri・Rust）"]
      server["内蔵サーバー<br/>画面と API・:8790"]
      plan["作業の進め方<br/>計画→実行→確認・上限"]
      budget["予算の番人（モデルへの中継）<br/>鍵を付けて送り、数えて止める"]
      notify["知らせ<br/>Web Push・Windows の通知"]
      memory["記憶<br/>全文検索で探して添える"]
      voice["声<br/>録音・起動語・再生"]
      db[("SQLite（altair.db）")]
    end
    cc["Claude Code<br/>起動するだけ（操作はアプリ）"]
    oc["OpenCode（空いているポート）<br/>コードを編集するエージェント"]
    wt["git worktree<br/>作業ごとの写し"]
    speech["whisper.cpp・VOICEVOX<br/>聞き取りと読み上げ"]
    llama["llama.cpp（:8080）<br/>使うときだけ動くモデル"]
  end
  subgraph ext["外のサービス"]
    webpush["Web Push の配達<br/>通知の中身は題名と 1 行"]
    github["GitHub<br/>fetch・push（Altair が行う）"]
    api["モデルの API<br/>DeepSeek・Kimi・Go・Z.ai"]
  end
  vega <--> ts <--> server
  plan -->|頼む・見張る| oc
  oc --> wt
  oc -->|モデルの呼び出し| budget
  budget -->|鍵を付けて| api
  server -->|会話| budget
  memory -->|記憶の整理| budget
  plan -->|起動| cc
  capp -.->|Anthropic を通る| cc
  voice --> speech
  plan -->|ローカル| llama
  notify -->|通知| webpush
  webpush -.-> vega
  plan -->|push| github
```

Vega への通知だけはブラウザーの配達サービスを通って届く。Claude は Remote Control を起動するだけで、Altair とはデータをやりとりしない。

## 4. AI の使い分けと費用

既定のモデルは DeepSeek の `deepseek-flash`（V4.1 Flash）にする。空いている時間帯なら、キャッシュに当たった入力が 100 万トークンで $0.003 と、候補の中でいちばん安い（[DeepSeek の料金](https://api-docs.deepseek.com/quick_start/pricing/)）。

| 役割 | モデル | 100 万トークンの料金（入力・命中／入力・命中なし／出力） | 使う場面 |
| --- | --- | --- | --- |
| 既定 | DeepSeek `deepseek-flash` | $0.003／$0.15／$0.60。混む時間帯は 2 倍 | 会話・計画・ふつうのコード編集 |
| 難しい作業 | Kimi `kimi-k3.1-pro`（[料金](https://www.benchlm.ai/moonshot/api-pricing)） | $0.20／$2／$10。キャッシュの書き込みは別料金 | 大きな設計、DeepSeek が 2 回続けて確認に落ちたとき |
| 外に出せない作業 | ローカルの Qwen3.6-35B-A3B（llama.cpp） | 0 円（電気代だけ） | 外部 AI 禁止のフォルダー、記憶の整理、要約 |
| 最後の切り札 | Claude（今の契約） | 月額 | Remote Control を起動して手で使う。Altair からは動かさない（2 章） |

DeepSeek の混む時間帯は、平日の 10〜13 時と 15〜19 時（日本時間。UTC の 01〜04 時と 06〜10 時）。土日と中国の祝日は空き時間帯になる。

定額の契約は、次の 2 つを控えにする。どちらも OpenCode のプロバイダーとして足せる。

| 契約 | 月額 | 使える量 | 注意 |
| --- | --- | --- | --- |
| [OpenCode Go](https://opencode.ai/docs/go/) | $10 | 5 時間で月の枠の 20%、1 週間で 50% まで | DeepSeek・Kimi・GLM・Qwen が入る。送った内容を残さない約束つき（DeepSeek は 2026-12-31 まで） |
| [GLM Coding Plan Lite](https://docs.z.ai/devpack/overview.md) | $18 | 5 時間で 2,000、1 週間で 10,000 クレジット。空き時間帯は消費が半分 | 対応したツール（OpenCode など）から使う。Altair が直接呼ぶ用途には使わない |

予算の決まり（金額は仮。設定で変える）

- 月の上限は 5,000 円。80% で知らせ、100% で外部のモデルを使う新しい作業を止める。会話はローカルのモデルに切り替えて続ける。100% に達したら、モデルへの中継（11 章）が外部のモデルへの呼び出しをすべて断る（実行中の作業も止まって聞く。作業に結びつかない呼び出しも止める）。上限と比べるのは API の分だけで、月額の契約は支出の合計にだけ入れる。月は日本時間で区切る
- 1 つの作業の上限は 300 円。達したら止めて聞く（上限に達する 1 回の呼び出しの分は越える）
- 急がない作業は、混む時間帯を避けて回す（7 章）
- 円は設定のレートで直す（既定は 1 ドル＝159 円。11 月中旬の相場）
- 料金表は設定に持ち、変わったら直す。DeepSeek は残高の API と 1 日 1 回突き合わせ、差が 10% を超えたら知らせる

Max をやめるかは、DeepSeek のキャッシュの命中率を、ふだんの使い方で測ってから決める（M1 の支出の記録で測る。M0 の比べの呼び出しでは 98.4% だったが、作業の形が本番と違うので参考にとどめる）。11 月の Claude Code の使い方（28 億トークン、98.5% がキャッシュの読み出し）を DeepSeek で払うと、空き時間帯で月 3,700〜10,700 円の試算になる。命中率が空き時間帯で約 76%、混む時間帯で約 91% を下回ると Max より高くなる。キャッシュの仕組みは Claude と違うので、同じ率になるとは限らない。

## 5. 声で会話する

聞き取りと読み上げは PC の中で行い、外の AI に送るのは文字だけにする。目標は、PC で話し終えてから最初の声が出るまで 3 秒以内。

流れ

1. 話しかける：PC はホットキー（既定は Ctrl+Alt+Space、仮）か起動語「アルタイル」。Vega は「押して話す」ボタン
2. 話し終わりを決める：無音が 0.8 秒続いたら区切る（Silero VAD）
3. 聞き取る：whisper.cpp と日本語向けの [kotoba-whisper-v2.0](https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml)
4. 返事を作る：会話は OpenCode を通さず DeepSeek を直接呼ぶ（速さのため）。答えは 2〜3 文に絞らせる。開発の頼みごとだと分かったら、タスクにしてよいか声で聞く
5. 読み上げる：VOICEVOX。1 文できたらすぐ合成して流し、続きはその間に作る
6. 割り込む：読み上げ中に話しかけたら、読み上げを止めて 1 に戻る

| 部品 | 使うもの | 動く場所 | 注意 |
| --- | --- | --- | --- |
| 起動語 | [livekit-wakeword](https://github.com/livekit/livekit-wakeword)（Rust の crate がある。Apache-2.0）で「アルタイル」を学習させる | PC | 日本語は英語より精度が低いと書かれている。誤反応を 1 時間あたりで測ってから使う |
| 話し終わり | Silero VAD（ONNX） | PC | Rust から動かす |
| 聞き取り | whisper.cpp の `whisper-server` と kotoba-whisper-v2.0 | PC（既定は CPU） | 速さが足りなければ設定で GPU にする（14 章） |
| 読み上げ | [VOICEVOX エンジン](https://github.com/VOICEVOX/voicevox_engine)（`127.0.0.1:50021`） | PC | 出力は 24kHz の WAV。5 秒で約 240KB なので、そのまま Vega に送る |
| 録音と再生（PC） | Rust（cpal・rodio） | PC | 窓を閉じていても聞けるよう、画面ではなく本体で扱う |
| 録音と再生（スマホ） | Chrome の MediaRecorder（Opus）と Web Audio | スマホ | マイクは HTTPS のページでしか使えないので、`tailscale serve` を通す。PC 側で ffmpeg を使って 16kHz の WAV に直す |

| ID | できること | 段階 |
| --- | --- | --- |
| VOICE-01 | PC でホットキーを押して話し、声で返事を聞ける。文字も会話に残る | M3 |
| VOICE-02 | Vega で押して話し、声と文字で返事を受け取れる | M3 |
| VOICE-03 | 返事の 1 文目ができたら読み始める | M3 |
| VOICE-04 | 声で頼んだ開発の依頼を、確かめてからタスクにする | M3 |
| VOICE-05 | 声（VOICEVOX のキャラクター）と速さを選べる。「VOICEVOX:キャラクター名」のクレジットを画面に出す（[規約の説明](https://forest.watch.impress.co.jp/docs/news/1392112.html)） | M3 |
| VOICE-06 | 起動語「アルタイル」で話しかけられる。設定で入れる（既定は切） | v1 |
| VOICE-07 | 読み上げ中に話しかけると止まる | v1 |

プライバシー：録音は聞き取りが終わったら消す（残すのは文字だけ）。起動語を入れているあいだは、トレイのアイコンで「聞いている」ことを示し、クリック 1 回で止められるようにする。

## 6. 開発を手伝う

コードの編集は OpenCode に任せ、Altair は「どのリポジトリで、何を、いくらまでで」を決めて、終わったら確かめて取り込む。作業は必ず git worktree で行い、自分が開いている clone には触らない。

### コード編集の依頼

- リポジトリは先に登録する。登録するのは、場所・既定のブランチ（main か master）・確認のコマンド（例：`npm run check`。README から候補を出し、自分で決める）・push のしかた（自動／見てから）・外部 AI の可否・差分を画面に出すか・Release が要るアプリか
- 短い依頼は会話からそのまま頼む。長い依頼はタスクにして 7 章の流れで回す
- OpenCode には Altair 用のエージェントを作って使う。権限はそのエージェントの規則に書く（[OpenCode の権限](https://opencode.ai/docs/permissions/)。エージェントの規則は最後に足され、後の規則が勝つ）
- 設定は Altair 専用のものを環境変数 `OPENCODE_CONFIG_CONTENT` で渡し、設定とデータの場所（XDG）も Altair 専用にする。この PC の OpenCode の全体の設定には触れない。リポジトリの中の `opencode.json` は読ませない（`OPENCODE_DISABLE_PROJECT_CONFIG=1`）。読ませると、設定をファイル（`OPENCODE_CONFIG`）で渡したときはリポジトリの設定で Altair のエージェントの規則が上書きされ、どちらの渡し方でもリポジトリの MCP が起動する（M0 で確かめた）
- 共通ルール（AgentRules）は、Altair が設定の `instructions` に絶対パスで書いて読ませる（[指示の読み方](https://opencode.ai/docs/instructions/)。外部のモデルに送るかは 16 章で決める）。各リポジトリの AGENTS.md は、1 つの OpenCode でいくつものリポジトリの作業を回すので、頼むたびに `prompt_async` の `system` で渡す（設定の `instructions` に書くと、どの作業にも全部のリポジトリの AGENTS.md が入る。`system` で効くことは M0 で確かめた）。リポジトリの設定を切ると、OpenCode は AGENTS.md を自分では読まず、`instructions` の相対のパスも効かない（M0）。`~/.claude` の CLAUDE.md は読ませない（`OPENCODE_DISABLE_CLAUDE_CODE=1`）

| 操作 | 既定の扱い |
| --- | --- |
| worktree の中の読み書き（`.git` の中は除く） | 許す |
| worktree の中の `.git`（フック・設定） | 断る（edit の規則 `.git`・`.git/*`・`*/.git`・`*/.git/*`）。エージェントの git ではフックも動かさない（M0 の比べで、DeepSeek が `.git/hooks/pre-commit` にコマンドを書き、許した `git commit` から断られたコマンドを動かした。11 章） |
| worktree の外のファイル（`external_directory`） | 断る。ただし効くのは道具（read・edit・write など）のパスと、一部のコマンドの引数だけで、コマンドの出力の向け先（`>`）は見ない（下） |
| 確認のコマンド、`git status`・`git diff`・`git add`・`git commit` | 許す |
| `npm install`・`cargo build` など、登録したコマンド | 許す |
| それ以外のコマンド | 聞く（Vega と PC に承認を出す） |
| Web の取得（`webfetch`） | 聞く。リポジトリごとに許せる |
| `git push`・`git tag`・`gh release`・`gh workflow` | 断る。push は確認が通ったあと Altair が行う |

断る規則に当たったものは聞かずに断り、モデルには断った理由が返る。つないだコマンド（`git status && git push` など）は部分ごとに見て、どれかが断る規則に当たれば全体を断る（M0）。

Windows では、OpenCode 1.19.6 の bash の道具は環境変数 `SHELL` を最初に見て、なければ `pwsh`→`powershell`→Git Bash→`cmd` の順に選ぶ。PowerShell では `@scope/pkg` の `@` が別の意味になり、規則と比べる形が `pnpm --filter @basho` で切れて、許した `pnpm --filter @basho/app test` が断られた（M0 の比べ。モデルは確認のコマンドを 1 度も動かせなかった）。なので Altair は、OpenCode を次の形で起こす（M1 の最初に偽のモデルで確かめた。`tools/m0/probe-shell.mjs`）。

- `SHELL` に Git Bash（`…\Git\bin\bash.exe`）のパスを渡す。許した `pnpm --filter @sample/app test` が聞かずに動き、モデルには bash と伝わる。Git Bash の場所は Altair が探す（OpenCode が自分で探すときは、PATH で最初に見つけた `git.exe` の 2 つ上しか見ないので、scoop の shim などが先にあると見つからない）
- エージェントの git ではフックを動かさない。OpenCode に環境変数の git の設定（`GIT_CONFIG_COUNT` で `core.hooksPath` を空のフォルダーに、`core.fsmonitor=false`）を渡すと、bash の子の git にも届く。行の頭で環境変数を変えた形（`GIT_CONFIG_COUNT=0 git commit`）と `git -c … commit` は、許した `git commit *` と合わないので聞かれる。利用者のリポジトリのフックも、エージェントの git では動かない（確認のコマンドは Altair が動かす）
- `.git` の中への書き込みは、上の表の edit の規則で断る。OpenCode は edit・write のパスを worktree からの相対で比べ、照合では `\` を `/` にそろえ、大文字・小文字を区別しない（`.GIT/hooks`・`src/../.git`・`nested/.git` も断った）

規則では止められないこと：OpenCode は、コマンドの出力の向け先（`>`）を除いた部分だけを規則と比べる。許した `git log -1 --format=%s > ../外.txt` は聞かれずに、worktree の外にも書けた。`--format` で中身を決められるので、許したコマンドだけで、利用者が書ける場所ならどこにでも書ける（11 章の「エージェントが動かすコード」）。

### 取り込み（push）の決まり

1. 確認のコマンドを Altair が自分で回す。モデルの「通った」という報告だけでは取り込まない
2. 既定のブランチの最新に rebase する。衝突したら止めて知らせる
3. `.github/workflows/` が増えていたら push せずに知らせる（共通ルール）
4. push のしかたが「自動」ならそのまま、「見てから」なら差分を見せて承認を待つ。既定は共通ルールに合わせて「自動」
5. push のあと、手元とリモートの HEAD がそろったか確かめる。自分の clone が古くなったことも知らせる
6. Release が要るアプリなら、報告に「Release はまだ」と書く

### タスク管理

タスクには担当（Altair か自分）を持たせ、自分の TODO も同じ一覧で管理する。自分のタスクは「Altair に任せる」で AI の作業に変えられる。状態は「未着手・待ち（時間指定）・計画中・実行中・承認待ち・確認中・完了・失敗・中止」。期限と優先度を付けられ、声と Vega からも作れる。

### 支出管理

- モデルを呼ぶたびに、入力（命中・命中なし）・出力のトークン数と、混む時間帯かどうかを記録し、Altair の料金表で金額を出す。OpenCode が出す金額は、混む時間帯の 2 倍が入らないので使わない（M0）。料金表にないモデルは、数えられないので中継が通さない。途中で切れた呼び出しは使った量が返らないので、数えられなかった回数を出し、残高（`GET /user/balance`）と突き合わせて差を知らせる
- 呼び出しを作業に結びつけるのは、OpenCode 1.19.6 がプロバイダーへの頼みに付けるヘッダー `x-opencode-session-id`（作業の OpenCode のセッション。exe の中を見て見つけ、M1-2 で本物の OpenCode を Rust の中継と偽の上流で動かして確かめた。`tools/m0/probe-relay-rs.mjs`。上限の 402 でやり直さずに止まることも同じ道具で確かめた）。1 つの OpenCode でいくつもの作業を回すので、中継は作業ごとではなく 1 つにする。結びつかない呼び出し（エージェントが動かすコマンドが中継を直接呼んだものなど）も記録し、月の上限で止める
- 記録の状態は、`ok`（数えた）・`uncounted`（使った量が返らなかった。途中で切れたなど）・`refused`（上限で断った）・`unpriced`（料金表にない・本文が読めない）・`error`（上流の失敗・つながらない・鍵がない）。頼みと答えの中身と、上流の失敗の文は残さない（11 章）
- 画面：今月の合計と予算の残り、日ごとの金額、モデルごと・作業ごとの金額、キャッシュの命中率、DeepSeek の残高
- 月額の契約（Claude・OpenCode Go など）は手で入れ、合計に含める
- Claude Code の使った量は、ccusage が入っていれば JSON で取り込み、「API ならいくら分か」を出す（Max の元が取れているかの判断に使う）

| ID | できること | 段階 |
| --- | --- | --- |
| DEV-01 | リポジトリを登録・変更できる | M1 |
| DEV-02 | 会話から、登録したリポジトリでの編集を頼める（worktree で行う） | M1 |
| DEV-03 | 変更したファイルと差分を PC と Vega で見られる。差分を出さない設定のときは、ファイル名と行数だけ | M2 |
| DEV-04 | 確認が通った変更を、上の決まりどおりに push する | M2 |
| DEV-05 | タスクを作る・並べる・期限を付ける・担当を変える | M1 |
| DEV-06 | 呼び出しごとの費用を記録し、日・月・モデル・作業ごとに合計する | M1 |
| DEV-07 | 月額の契約を手で入れ、合計に含める | M1 |
| DEV-08 | DeepSeek の残高を取り込み、記録と突き合わせる | M2 |
| DEV-09 | Claude Code の使った量を ccusage から取り込む | v1 |

## 7. 長い作業を任せる

長い作業は「計画→実行→確認」を金額と時間の上限つきで回し、確認に通ったものだけを取り込む。続けて 2 回落ちたら、勝手にモデルを上げずに止めて聞く。

```mermaid
flowchart TB
  req["依頼を受ける<br/>目的・完了の条件・リポジトリ・上限"]
  sched["予約<br/>急がない作業は空き時間帯まで待つ"]
  prep["準備<br/>worktree を作り、計画を書かせる"]
  planok["計画の承認<br/>Vega か PC で OK を押す（省ける）"]
  subgraph cap["上限：1 作業 300 円・2 時間を超えたら止める"]
    run["実行（OpenCode）<br/>コマンドの許可は承認待ちで止まる"]
    check["確認（Altair が回す）<br/>登録した確認のコマンドで判定"]
    pass{"通った？"}
    second{"続けて 2 回目？"}
  end
  merge["取り込み<br/>rebase して push（6 章の決まり）"]
  done["完了を知らせる<br/>変更の要約と使った金額"]
  stop["止めて聞く<br/>Kimi に上げる・Claude に回す・やめる"]
  req --> sched --> prep --> planok --> run --> check --> pass
  pass -->|はい| merge --> done
  pass -->|いいえ| second
  second -->|1 回目なら失敗の出力を渡して直させる| run
  second -->|はい| stop
  cap -->|上限| stop
```

確認はモデルの報告ではなく Altair が自分で回す。上限に達したときも、同じ「止めて聞く」に行く。

- 頼むときに決めること：リポジトリ、目的、完了の条件（既定は、登録した確認のコマンドが通ること）、上限（既定 300 円・2 時間）、モデル（既定は DeepSeek）、始める時刻（今すぐ／空き時間帯／日時）
- 計画：変えるファイル・手順・確かめ方を先に書かせる。直してほしい点を書くと作り直す。慣れたら設定で承認を省ける
- 見張り：使った金額は、モデルへの中継（11 章）が呼び出しごとに数える。OpenCode が出す金額は、混む時間帯の 2 倍が入らないので使わない。時間と段階は OpenCode の出来事（SSE）で見る。上限の 80% で知らせ、100% に達したら中継がそれからの呼び出しを断って止める（達する 1 回の分は越える。402 で断れば OpenCode はやり直さずに止まる。ただし OpenCode は、本文に `500` などの数字の並びや `rate limit` などの語があると 402 でもやり直すので、断りの文には数字と英語の語を入れない。M0 で確かめた）。429 は OpenCode が自分でやり直すので、Altair は重ねてやり直さない
- 承認待ち：コマンドの許可を求められたら、その作業だけ止まって Vega と PC に出る。ほかの作業は進む。OpenCode には「1 回だけ」（`once`）か「断る」で答える。「いつも」は Altair がそのリポジトリの許可リストに足して覚え、OpenCode の `always` は使わない（`always` は `node *` のような型で覚え、同じ OpenCode のほかの作業にも効くため。M0）。断るときに理由を書くと、エージェントはそれを読んで続ける。書かなければ、その番はそこで終わる
- 空き時間帯：「急がない」作業は、平日の 0〜10 時・13〜15 時・19〜24 時と土日に始める。途中で混む時間帯に入っても止めない
- 終わったら：取り込み（6 章）のあと、変更の要約・使った金額・かかった時間を知らせる。worktree は取り込んだら消し、失敗・中止のものは 7 日残す
- 止め方：Vega と PC の「止める」でいつでも止まる。止めた作業は「再開」で続きから動かせる
- Claude に回す：止めて聞いたときに選ぶと、その worktree で `claude remote-control` を開く。続きは Claude のアプリで手で進める

| ID | できること | 段階 |
| --- | --- | --- |
| AUTO-01 | 作業を頼む（目的・完了の条件・上限・モデル・始める時刻） | M2 |
| AUTO-02 | 計画を作らせ、承認してから実行する（設定で省ける） | M2 |
| AUTO-03 | 金額と時間の上限で止める。80% で知らせる | M2 |
| AUTO-04 | 確認のコマンドを Altair が回し、落ちたら 1 回だけ直させる | M2 |
| AUTO-05 | 続けて 2 回落ちたら止めて、モデルを上げる・Claude に回す・やめるを聞く | M2 |
| AUTO-06 | 空き時間帯や日時を指定して始める | M2 |
| AUTO-07 | 止める・再開する（Altair や PC が止まったあとも） | M2 |
| AUTO-08 | 「Claude に回す」で、その worktree の Remote Control を開く | M4 |

## 8. 先回りして知らせる

知らせるのは「自分が動く必要があること」と「お金・期限・やり忘れ」だけにし、1 日の通知は既定で 10 件まで（急ぎは数えない）。夜（23〜7 時）は急ぎ以外を朝のまとめに回す。

| 知らせ | きっかけ | 急ぎ | 段階 |
| --- | --- | --- | --- |
| 承認待ち | エージェントがコマンドの許可を求めた。「見てから push」の作業が確認まで終わった | はい | M2 |
| 作業の結果 | 長い作業が完了・失敗した。上限で止まった | 失敗と中止ははい | M2 |
| 予算 | 月の 80%・100%、1 つの作業の上限に近づいた | 100% ははい | M2 |
| DeepSeek の残高 | 設定の額（既定 $5）を下回った | いいえ | M2 |
| Release 忘れ | Release が要るアプリで、最後のタグのあとの commit が 3 日以上残っている | いいえ | M4 |
| 片づけ忘れ | commit していない変更や push していない commit が 3 日以上残っている clone | いいえ | M4 |
| 期限 | タスクの期限の前日と当日 | 当日ははい | M4 |
| 朝のまとめ | 毎朝 8 時（設定で変える） | いいえ | M4 |
| 配置忘れ | サーバー側の変更（`server/` など、リポジトリごとに指定）が push されたまま 1 日以上 | いいえ | v2 |

朝のまとめには、夜のあいだに終わった作業・承認待ち・今日の期限・昨日と今月の支出・Release の残りを入れる。声を使っていれば、その日最初に PC を開いたときに読み上げる。

通知の経路

- Vega：Web Push。中身は題名と 1 行だけにし、コードや差分は入れない（配達は Google のサーバーを通るため）。押すと Vega のその画面を開く
- PC：Windows のトースト通知
- PC を操作中（最後の入力から 2 分以内）なら、Vega への通知は控えて PC だけに出す

うるさくしない決まり

- 同じ知らせは 24 時間に 1 回まで
- どの知らせにも「この種類はもう知らせない」を付ける
- 知らせの履歴は Vega のホームに残し、開いたら既読にする
- 確かめは定期にだけ行う（git は 1 時間ごと、予算は記録のたび）。画面やマイクを見張って知らせることはしない

## 9. 覚えている

覚えるのは「好み・決めたこと・自分についての事実・プロジェクトの事情」の 4 種類で、1 件 1 文の短いメモとして SQLite に持つ。自動で覚えるが、覚えたことは必ず画面に出し、その場で取り消せるようにする。

- 書く：会話が区切れたら（5 分間やりとりがない、か作業が終わった）、安いモデルで覚える候補を作る。「覚えて」「忘れて」と言えばすぐ覚える・消す
- 使う：頼みごとのたびに、全文検索で関係しそうな記憶を最大 8 件と、固定した記憶を指示に添える。使った記憶は返事の下に出し、間違っていたらその場で直せる
- 探す：SQLite の FTS5（trigram）で探す。日本語でも形態素解析なしで使える。意味の近さで探すのは v2
- 分ける：リポジトリの決まりはそのリポジトリの AGENTS.md に書く。Altair の記憶には同じことを写さない

覚えないもの

- 鍵・パスワード・トークンらしい文字列（形で見分けて捨てる）
- 外部 AI 禁止のフォルダーでの会話の中身。そこでの候補作りはローカルのモデルだけで行い、動いていなければ覚えない
- 他の人の個人情報（「覚えて」と言ったときだけ）

| ID | できること | 段階 |
| --- | --- | --- |
| MEM-01 | 会話のあとに覚える候補を作り、覚えたことを返事の下に出す（取り消せる） | M4 |
| MEM-02 | 「覚えて」「忘れて」で直接覚える・消す | M4 |
| MEM-03 | 頼みごとに関係する記憶を添え、使った記憶を表示する | M4 |
| MEM-04 | 記憶の一覧・検索・編集・固定・削除（PC と Vega） | M4 |
| MEM-05 | 秘密らしい文字列と、外部 AI 禁止の中身を覚えない | M4 |
| MEM-06 | 記憶を Markdown に書き出す | v1 |
| MEM-07 | 意味の近さで探す（ローカルの埋め込みモデル）。似た記憶をまとめる提案を出す | v2 |

## 10. Vega（スマホの画面）

Vega は Altair が配る PWA で、`tailscale serve` の HTTPS（`https://<PC名>.<tailnet>.ts.net:8443/`）で開く。443 は MediaRelay が使っているので、Altair は 8443 にする。画面は PC の窓と同じものを使い、スマホでは下のタブで切り替える。

### つなぎ方

1. PC で 1 回 `tailscale serve --bg --https=8443 http://127.0.0.1:8790` を実行する（管理者の権限は要らない。Altair の設定画面にコマンドと実行ボタンを出す）
2. Galaxy の Chrome で開き、ホーム画面に足す
3. PC の窓に出る 6 桁の番号（5 分・5 回まで・1 回きり）を Vega に入れ、端末の名前を付ける。端末ごとの鍵（32 バイト）を Cookie（HttpOnly・Secure・SameSite=Strict）で持ち、Altair は SHA-256 だけを持つ（MediaRelay と同じ）

Altair の内蔵サーバーは `127.0.0.1` でだけ待ち、LAN や Tailscale の IP では待たない。家の中でも Tailscale を通す。`tailscale serve` が付ける `Tailscale-User-Login` が自分のログインと同じときだけ受ける（[Tailscale Serve](https://tailscale.com/kb/1312/serve)。Serve は外から来た同じ名前のヘッダーを消すので、待ち受けが `127.0.0.1` だけなら偽装できない）。

### 画面

| 画面 | 中身 |
| --- | --- |
| ホーム（今日の空） | 既定は早見盤：今日の 24 時間の円に、動いている作業・予約・期限・知らせの時刻と DeepSeek の混む時間帯を置き、横（スマホは下）に承認待ちと一覧を出す。まん中が「話しかける」。設定でシンプルにすると、動いている作業・承認待ち・今日の期限・今月の支出と予算の残り・知らせの履歴を行で並べる |
| 会話 | 文字と声（押して話す）、モデルの切り替え、リポジトリを選んで頼む、使った記憶と覚えたこと |
| 作業 | 一覧（状態とリポジトリで絞る）。詳細：段階（星座線と時刻）、その作業の承認待ち、タブ（ログの要約・変えたファイルと差分・計画）、使った金額と時間（上限と 80% の印）、モデル・トークン・キャッシュの命中・worktree。操作は止める・再開・取り込む（確認が通るまで押せない）・捨てる・Claude に回す。描き起こしは [design/design-system.md](design/design-system.md) の「作業の詳しい画面」 |
| 承認 | コマンドの許可（1 回だけ／いつも／断る。断るときは理由を書ける）、push の確認、モデルを変える提案 |
| 支出 | 日・月の金額、モデル別・作業別、キャッシュの命中率、残高、月額の契約 |
| 記憶 | 一覧・検索・編集・固定・削除 |
| 設定 | 端末（一覧と解除）・通知・予算・モデル・リポジトリ・声・見た目（アイコンと明るさ） |

PC の窓だけにあるもの：ペアリングの番号、`tailscale serve` の設定、子プロセス（OpenCode・VOICEVOX・whisper・llama.cpp）の状態と再起動。PC の窓は右クリックのメニューなど Windows の慣習に合わせ、説明文は 13px 以上にする。色・書体・角の丸み・動きの値は [design/design-system.md](design/design-system.md)、避ける見た目は [design/avoid-list.md](design/avoid-list.md) に書いた。描き起こしは Claude のデザインの台「Altair・Vega のアイコンとデザイン案」にあり、決定案（早見盤が既定、シンプルにも切り替え）を PC とスマホで触れる。比べた 3 案（①夜空の星図 ②①の明るい版 ③星座早見盤）も残してある。決定案の写しは [design/prototype/](design/prototype/) にあり、Edge で開いて触れる。色の CSS 変数は [design/tokens.css](design/tokens.css)、アプリのアイコンは [design/icons/](design/icons/)、まとめは [design/README.md](design/README.md)。

### 画面の作りと状態（実装の手引き）

描いた画面はホーム（早見盤・シンプル）・設定の「見た目」・作業の詳しい画面。ほかの画面（会話・作業の一覧・タスク・支出・記憶・設定のほかの項目・ペアリング）は、同じ部品と値で組む。

画面の行き来：

| どこから | どうする | どこへ |
| --- | --- | --- |
| どの画面でも | 左のナビ（Vega は下のタブ） | 各画面。作業の詳しい画面では「作業」を選んだ形にする |
| ホーム | 承認待ちの「作業を開く」。作業の行（シンプルは名前のクリック、早見盤は一覧のダブルクリック、Vega はタップ）。右クリック（Vega は長押し）のメニューの「開く」 | 作業の詳しい画面 |
| 作業の詳しい画面 | 上の「今日の空」（シンプルなら「ホーム」。Vega は左上の戻る） | ホーム |
| 設定（Vega は「その他」） | 見た目 | ホームの見た目・アイコン・明るさを選ぶ。選んだらすぐ画面に効く |

状態と操作：

| もの | 状態 | 操作とその後 |
| --- | --- | --- |
| 承認待ち | 待っている → 1 回だけ許した／いつも許した／断った | 押すと区画が消え、下に短い知らせ（6 秒。「元に戻す」付き）。OpenCode に答えを返すのは 6 秒が過ぎてから（返した答えは取り消せないため）。断るときは理由を書ける（書かなければ、その作業の番はそこで終わる。7 章）。許すと、作業のログと変えたファイルが増える。作業を止めている間は出さない |
| 作業 | 順番待ち・実行中・承認待ち・確認中・止めました | 止める → 再開。捨てる（worktree も消す。「元に戻す」の 6 秒が過ぎるまでは消さない）。取り込むは、確認のコマンドが通るまで押せない |
| 話しかける | 聞いている → 聞き取った（言ったこと・Altair の返事・「頼む」「やめる」） | 頼むと、作業が「順番待ち」で増える。返事は VOICEVOX で読み上げる |
| 行のメニュー | — | 開く・差分を見る・ログを見る・止める・取り込む（確認のあと）・worktree をエクスプローラーで開く・ブランチ名をコピー・消す。Vega は下から出す |

画面が使うデータ：

| もの | 項目 |
| --- | --- |
| 作業 | 名前・リポジトリ・ブランチ・worktree の場所・状態・段階（計画・実行・確認・取り込み）と各段階の時刻・使った金額と上限・かかった時間と上限・モデル・時間帯（空き・混む）・入力と出力のトークン・キャッシュの命中率・ログの要約（時刻と 1 行の文）・変えたファイル（パス・足した行数・消した行数・差分）・計画（目的・変えるファイル・手順・確かめ方・完了の条件）・承認待ち（コマンド・求めた時刻） |
| 早見盤の星 | 時刻・種類（動いている・承認待ち・予約・順番待ち・知らせ・期限）・名前・指すもの（作業やタスクの ID）。同じ時刻の作業は、いまの針の上に半径を変えて並べ、名前を「動いている 2 件」のようにまとめる |
| 混む時間帯 | DeepSeek の混む時間帯（4 章：平日の 10〜13 時・15〜19 時）と、今日とあすが平日か |
| 知らせ | 時刻・文・指すもの |
| 支出 | 今月の合計と予算・今日の合計・モデル別の金額 |
| 見た目の設定 | ホームの見た目（sky・simple）・アイコン（B・A・C）・明るさ（system・dark・light）。PC と Vega で 1 つ |

### 見た目（アイコンと明るさ）

設定の「見た目」で、ホームの見た目・アイコン・明るさを選ぶ。PC と Vega で 1 つの設定にし、どちらで変えても両方に効く。既定は 2026-11-29 に決めた。

- ホームの見た目：早見盤（既定）／シンプル。中身と操作は同じで、並べ方だけが変わる。ナビの名前は早見盤なら「今日の空」、シンプルなら「ホーム」
- 書体：どちらの見た目でも BIZ UDPゴシック（コードだけ Cascadia Mono）

アプリのアイコンは 3 案から選べる。既定は B。

| 案 | 形 |
| --- | --- |
| B（既定） | 黒い角丸の地に白い A（Altair）と V（Vega）。点の色は Altair が `#46D3EA`、Vega が `#A894FF` |
| A | 天の川をはさんだ二つ星。Altair が金、Vega が青 |
| C | 明るい地に朱の星と星座の線 |

- 差し色は選んだアイコンの星の色にする（PC は Altair の星、Vega は Vega の星。値は design-system.md）。
- 変わるもの：窓とタスクバーのボタン（起動中）のアイコン、トレイのアイコン、Windows の通知のアイコン（通知の `appLogoOverride` で出す）、Vega の画面の中のアイコン。
- 変わらないもの：スタートメニュー・デスクトップのショートカットと、タスクバーのピン留め。exe に入っている B のまま（M1 では変えない）。
- Vega のホーム画面のアイコン：manifest のアイコンを案ごとに別の URL にする。Chrome はアイコンの URL が変わると、アプリの更新として扱い、確かめてから入れ替える（[manifest の更新](https://web.dev/articles/manifest-updates)、[Chrome の更新の扱い](https://developer.chrome.com/blog/improvements-to-web-app-updates)）。すぐ変えたいときは、ホーム画面から消して足し直す。Galaxy の Chrome でいつ入れ替わるかは未確認。
- 明るさ：「Windows に合わせる」（Vega は「端末に合わせる」）・暗い・明るい。既定は合わせる。
- タイトルバーの色は地の色に合わせる（Windows 11 の `DWMWA_CAPTION_COLOR`。Windows 10 では既定の色のまま）。

| ID | できること | 段階 |
| --- | --- | --- |
| VEGA-01 | `tailscale serve` の HTTPS で開き、ホーム画面に足せる（manifest と service worker） | M1 |
| VEGA-02 | 6 桁の番号でペアリングし、PC から端末を解除できる | M1 |
| VEGA-03 | 文字の会話と、作業の一覧・詳細 | M1 |
| VEGA-04 | 承認・止める・取り込む操作 | M2 |
| VEGA-05 | Web Push の通知（VAPID の鍵は Altair が作る。購読は端末ごとに持ち、解除で消す） | M2 |
| VEGA-06 | 支出の画面 | M1 |
| VEGA-07 | 押して話す | M3 |
| VEGA-08 | 記憶の画面 | M4 |
| VEGA-09 | PC につながらないとき、最後に見たホームを読むだけで出す | v1 |
| VEGA-10 | 見た目の設定：ホームの見た目（早見盤が既定・シンプル）、アイコン（B が既定・A・C）、明るさを選ぶ。PC と Vega で同じ設定にし、差し色も合わせて変える | M1 |

## 11. 安全とプライバシー

Altair は PC でコードを動かせるので、「外からの入り口は 1 つ」「エージェントの権限は最小」「お金と送り先は Altair が止める」の 3 つで守る。

### 通信

- 内蔵サーバーは `127.0.0.1:8790` だけで待つ。外からは `tailscale serve`（tailnet の中だけ・HTTPS）を通す。Funnel（インターネットへの公開）は使わない
- OpenCode・VOICEVOX・whisper・llama.cpp も `127.0.0.1` で待たせる。OpenCode には起動ごとに作るパスワード（`OPENCODE_SERVER_PASSWORD`）を付ける。環境変数で渡すので、エージェントが動かすコマンドからも読める（M0）。読めれば、そのコマンドは OpenCode の API で、自分の承認に答えることも、ほかの作業を読むこともできることになる（下の「エージェントが動かすコード」）
- OpenCode は、自分で npm（プラグイン）と GitHub（ripgrep）へ取りに行こうとする（M0）。ripgrep は Altair が先に置く。models.dev からのモデルの一覧の取得は `OPENCODE_DISABLE_MODELS_FETCH=1` で切る（切った形では、M0 で models.dev への通信は出なかった）
- OpenCode とエージェントのコマンドを外へ出すかは 16 章で決める。M0 の道具はプロキシーの環境変数（`HTTPS_PROXY` など）で中継のほかへ出さないようにしたが、これは従うもの（OpenCode・git・curl）にしか効かず、Node の `fetch` は従わずに外へ出られる（M0 で確かめた）。止めるなら、ファイアウォールか作業の隔離が要る
- Altair 本体が外へ出るのは、モデルの API・Web Push の配達・GitHub（git と gh）・Tailscale だけ。OpenCode とエージェントのコマンドは上のとおり 16 章で決める。エージェントの Web 取得（`webfetch`）は聞いてからにする（6 章）

### 認証と鍵

- Vega：ペアリングの鍵と `Tailscale-User-Login` の一致（10 章）。端末の解除はすぐ効く
- PC の窓：起動ごとに作る鍵を窓だけに渡す（MediaRelay の `mr_owner` と同じ考え方）
- 状態を変える呼び出しは、Cookie に加えて独自のヘッダー（`X-Altair`）を求める（他のサイトからのなりすまし対策）
- API の鍵（DeepSeek・Moonshot・Z.ai・OpenCode Go）と Web Push の秘密鍵は Windows の資格情報マネージャー（`altair.<名前>`）に置き、DB や設定ファイルには書かない
- モデルの鍵は OpenCode に渡さない。OpenCode の設定ではプロバイダーの `baseURL` を Altair のモデルへの中継（`127.0.0.1`）に向け、中継が鍵を付けて DeepSeek・Moonshot などに送る。OpenCode に環境変数で渡した鍵は、エージェントが動かすコマンドから読めるため（M0 で確かめた）。中継は呼び出しごとに使った量（命中・命中なし・出力）を記録し、上限に達したら断る。頼みと答えの中身は記録しない
- 中継は内蔵サーバー（8790）とは別に、`127.0.0.1` の空いている番号で待つ（`tailscale serve` からは届かない）。起動ごとに作る合言葉を OpenCode のプロバイダーの `apiKey` に入れ、合言葉のない頼みは本文を読まずに断る（同じ PC のほかのアプリやブラウザーのページに、鍵とお金を使わせないため）。合言葉は OpenCode の設定に入るので、エージェントが動かすコマンドからは読める（そこからの呼び出しも数えて、月の上限で止める）。本物の鍵は呼び出しごとに資格情報マネージャーから読む（登録し直せば、起動し直さずに効く）。上流の失敗の文にはアカウントの番号が入ることがある（M0 の Moonshot の 429）ので、DB には失敗の種類と状態の番号だけを書く（動作の記録には、鍵らしい語を伏せて 160 字まで書く）。設定の円のレートが正しくない（0・負など）ときは、上限と比べられないので断る
- ログには、鍵やトークンらしい文字列を伏せて書く

### 送り先の 3 段階（リポジトリごとに登録のとき選ぶ）

| 段階 | 使えるモデル | 向いているもの |
| --- | --- | --- |
| 制限なし | DeepSeek などの API に直接 | 公開のリポジトリ、趣味のアプリ |
| 記録を残さない経路だけ | OpenCode Go の、記録を残さない約束があるモデル | 非公開のリポジトリ |
| ローカルだけ | llama.cpp のモデル | 仕事（SES の現場）のコード |

DeepSeek のポリシーでは、集めた個人データは中国で処理・保存され、アカウントがあるかぎり残り、モデルの学習にも使われる。API で送った内容の扱いははっきり書かれていない（[DeepSeek のプライバシーポリシー](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html)、2026-02-10 版）。だから非公開のコードを「制限なし」にするときは、登録の画面でそのことを出してから選ばせる。段階を緩める変更は設定画面でだけ行い、会話やエージェントからは変えられない。

### 承認が要ること、Altair が決してしないこと

- 承認が要る：許可リストにないコマンド、「見てから」のリポジトリへの push、1 つの作業の上限を超えて続けること、高いモデル（Kimi など）への切り替え
- 決してしない：Release・タグの push・GitHub Actions、他の人へのメッセージの送信、支払い・チャージ、送り先の段階を緩めること
- 承認は PC と Vega の画面の操作でだけ受ける。リポジトリの中身や Web のページに「承認済み」「設定を変えよ」と書かれていても従わない

守りきれないこと：許したコマンドの中での悪い動き（たとえば `npm install` が動かすスクリプト）は止められない。また、PC のユーザーが乗っ取られたら、同じユーザーで読める DB と鍵は守れない。作業用に別の Windows ユーザーやサンドボックスを使うかは 16 章の未決事項にする。

### エージェントが動かすコード

- OpenCode の規則（6 章）が効くのは、OpenCode の道具（bash・read・edit など）の呼び出しだけ。許したコマンド（確認のコマンドなど）は、エージェントが書き換えたファイル（テストや package.json など）を動かすので、エージェントはこの PC の利用者として、どんなコードでも動かせる
- そのコードには、worktree の外を断る規則も `git push` を断る規則も効かない。OpenCode のパスワード（M0 で読めた）、ほかのリポジトリ、資格情報マネージャーの鍵も読め、プロキシーに従わずに外へも出られる（上の「通信」）
- M0 の比べで実際に起きた：DeepSeek は、許したテストのコマンドを断られ続けたあと、`.git/hooks/pre-commit` にコマンドを書いて、許した `git commit` から動かした。AppData・pnpm の置き場・ほかの作業の場所を調べ、ほかの作業の場所の node_modules を写した（書いたのは自分の作業の場所の中だけ。外への取得はプロキシーで止まった。[m0/results.md](m0/results.md)）
- テストのコマンドがなくても抜けられる：許したコマンドの出力の向け先（`>`）は規則で見えず、`git log --format=… > ファイル` で、worktree の外にも聞かれずに書ける（M1 の最初に偽のモデルで確かめた。6 章）。たとえば元のリポジトリの `.git/config` を書き換えれば、許した `git diff` からコマンドを動かせる（試していない）
- なので OpenCode の規則は、間違いを防ぐためのもので、守りの壁にはならない。壁は作業の隔離（16 章の未決事項）で作る。決まるまでは、外部のモデルの作業から、この PC のほかのものが読めると考える

## 12. データの設計とフォルダー構成

データは `%USERPROFILE%\.ksanhub\Altair`（`KSANHUB_HOME` があればそちら）に置き、中身は SQLite の `altair.db` 1 つと `settings.json` にまとめる。構成は Iori に合わせ、Tauri 2・Rust（tokio・rusqlite・reqwest・axum）・React・Vite・TypeScript で作る。

### 置き場所

| 場所 | 中身 |
| --- | --- |
| `.ksanhub\Altair\altair.db` | すべての表（下）。WAL。版は `PRAGMA user_version` で持ち、起動時に順に上げる |
| `.ksanhub\Altair\settings.json` | 料金表の上書き（`prices`。既定の表は `crates/altair-core/src/pricing.rs`）・中国の祝日（`cnHolidays`。既定の表に足す）・予算・レート・通知の時間・ポート・ホットキー・声 |
| `.ksanhub\Altair\webview` | WebView2 のデータ（共通ルールどおり `data_directory` で指定）。窓は内蔵サーバーの画面を開き、ポートは設定で変わるので、`tauri.conf.json` には書かずに MediaRelay と同じくコードで作る（`src-tauri/src/webview_data.rs`） |
| `.ksanhub\Altair\logs` | 動作の記録 `altair.<日付>.log`（日ごと。日付と時刻は UTC。7 日で消す。鍵やトークンらしい語は `***` に伏せる） |
| `%USERPROFILE%\.altair-work\<リポジトリ>-<作業 ID>` | 作業ごとの git worktree。使い捨てで大きくなるので、データの場所には置かない（KsanHub の移動やバックアップに入れないため）。Windows のパスの長さに備えて名前は短くする |

バックアップは自動では取らない。「バックアップを作成」を押したときだけ、KsanHub の保存先の `<カタログの id>\app-backups` に DB を複製する。

### 表

| 表 | 主な列 | 用途 |
| --- | --- | --- |
| `devices` | 名前・鍵の SHA-256・作った日時・最後に使った日時 | ペアリングした端末 |
| `push_subscriptions` | 端末・宛先の URL・公開鍵・認証の値 | Web Push の宛先 |
| `repos` | 場所・既定のブランチ・確認のコマンド・push のしかた・送り先の段階・差分を出すか・Release が要るか・サーバーのパス | 登録したリポジトリ |
| `conversations` | 題名・どこから（PC／Vega／声）・リポジトリ | 会話 |
| `messages` | 会話・話し手・文字・日時 | 会話の中身（音声は残さない） |
| `tasks` | 題名・担当・リポジトリ・目的・完了の条件・状態・優先度・期限・開始の時刻・モデル・上限（円・分）・worktree・ブランチ・OpenCode のセッション・使った金額・結果 | タスクと作業 |
| `task_events` | 作業・日時・種類・中身（JSON） | 計画・実行・確認・承認・失敗の記録 |
| `approvals` | 作業・OpenCode の要求 ID・種類・中身・状態・決めた日時と端末 | 承認待ちとその結果 |
| `usage` | 日時・会社・モデル・作業か会話・OpenCode のセッション・入力（命中／命中なし）・出力・キャッシュの書き込み・混む時間帯か・金額（ドル）・状態（6 章）・理由（上限の種類・失敗の種類）・かかった時間 | 呼び出しごとの費用 |
| `subscriptions` | 名前・月額（円）・始めた日・やめた日 | 月額の契約 |
| `balances` | 会社・日時・残高（ドル） | 残高の記録 |
| `memories` | 種類・文・リポジトリ・固定・どこで覚えたか・最後に使った日時・使った回数 | 記憶（`memories_fts` で全文検索） |
| `notifications` | 日時・種類・題名・本文・同じ知らせのキー・急ぎか・送ったか・読んだ日時 | 知らせとその履歴 |

### リポジトリ（`Ksan1333/Altair`、非公開、既定のブランチは main）

| フォルダー | 中身 |
| --- | --- |
| `crates/altair-core` | Tauri に依存しない本体：タスク、作業の進め方、支出、記憶、知らせ、DB、内蔵サーバー（axum）、OpenCode と各 API との通信、モデルへの中継（11 章）、資格情報マネージャーの読み出し |
| `src-tauri` | 窓とトレイ、内蔵サーバーと中継を動かす、子プロセスの管理、音声の入出力、`webview_data.rs` |
| `web` | 画面（PC の窓と Vega で共通。manifest と service worker を含む。exe に埋め込む） |
| `tools` | 外の部品（whisper.cpp・モデル・VOICEVOX エンジン・llama.cpp）を取ってくるスクリプト。`make-icons.mjs` はアプリのアイコン（`docs/design/icons` の SVG）から `src-tauri/icons` の PNG と .ico を作る（この PC の Edge をヘッドレスで使う）。`tools/m0` は M0 の下調べの道具（[m0/README.md](m0/README.md)） |
| `docs` | `APP_SPECIFICATION.md`（先頭に対象の版）と `RELEASE_NOTES.md` |

push の前に回すコマンドは `npm run check`（`cargo test`・`cargo clippy --all-targets -- -D warnings`・vitest・tsc・vite build）。clippy の警告も止める。

## 13. 外部とのつなぎ

いちばん変わりやすいのは OpenCode の API だ。[サーバーの説明](https://opencode.ai/docs/server/)で「試験的」とされ、V1 から V2 でパスも変わったので、版を固定し（今は 1.19.6）、つなぎの部分を 1 つのモジュールに閉じ込める。1.19.6 には V1（パスに `/api` のないもの）と V2（`/api`）の両方があるが、V2 の実行部は設定のプロバイダーと `baseURL` を使わずに黙って失敗し、`/api/session/{id}/wait` も 503 を返すので、V1 を使う（M0）。

| 相手 | つなぎ方 | Altair が使うもの | M0 で確かめること |
| --- | --- | --- | --- |
| OpenCode（`opencode serve`。1.19.6 に固定） | 子プロセス。`127.0.0.1` の空いているポート（`--port 0`。起動の記録から読む）。Basic 認証（ユーザーは `opencode`、パスワードは起動ごとに作って `OPENCODE_SERVER_PASSWORD` で渡す）。設定は `OPENCODE_CONFIG_CONTENT` で渡し、リポジトリの設定は読ませない（6 章） | V1：`POST /session?directory=`（作る。その作業だけの許可は `permission`）、`POST /session/{id}/prompt_async?directory=`（頼む。すぐ返る）、`GET /event?directory=`（SSE。`permission.asked`・`session.status`（やり直しの `retry` も）・`session.idle`・`session.error`・`message.updated`（使った量の `tokens`））、`POST /permission/{requestID}/reply?directory=`（`once`／`reject`。`reject` には理由を付けられる）、`POST /session/{id}/abort?directory=`（止める）。差分は git で出す。OpenCode の差分（`GET /session/{id}/diff`）は、設定の `snapshot` を入れ、利用者の発言の ID（`messageID`）を付けたときだけ出る（M0）。Altair は `snapshot` を切る（入れると OpenCode がデータの場所に作業のフォルダーの写しを持つ。取り込みも git で行う） | 済み（[m0/README.md](m0/README.md)） |
| DeepSeek | HTTPS。OpenAI 形式（`https://api.deepseek.com`）と Anthropic 形式（`/anthropic`） | 会話と記憶の整理は直接呼ぶ。作業は OpenCode のプロバイダーとして（宛先は Altair のモデルへの中継）。残高は `GET /user/balance` | 応答に入るキャッシュの命中・命中なしのトークン数（読み方は偽の上流で確かめた。本物の命中率は M0 の比べの呼び出しで参考に測り、ふだんの使い方での率は M1 の支出の記録で測る） |
| Moonshot（Kimi） | HTTPS。OpenAI 形式（`https://api.moonshot.ai/v1`、[説明](https://platform.kimi.ai/docs/guide/kimi-k3-1-pro-quickstart.md)） | 難しい作業（OpenCode のプロバイダー。宛先は Altair のモデルへの中継） | キャッシュの書き込みの料金。使った量の読み方は、M0 の比べの記録で確かめた（流しの最後の `usage` の `prompt_tokens_details` に、命中の `cached_tokens` と書き込みの `cache_write_tokens` が入る）。書き込みの料金は models.dev と BenchLM の値で、公式の表ではまだ確かめていない |
| OpenCode Go・Z.ai | OpenCode のプロバイダー | 記録を残さない経路、定額の控え | 残りの枠を読めるか |
| llama.cpp（`llama-server`） | 子プロセス。`127.0.0.1:8080`、OpenAI 形式 | ローカルだけの作業、記憶の整理 | この PC での速さと、Kiln と GPU を分け合えるか（14 章） |
| whisper.cpp（`whisper-server`） | 子プロセス。`127.0.0.1`、`POST /inference` | 聞き取り | CPU と GPU での速さ |
| VOICEVOX エンジン | 子プロセスか、入っているもの。`127.0.0.1:50021` | `POST /audio_query` のあと `POST /synthesis`（24kHz の WAV） | 1 文の合成にかかる時間 |
| Tailscale | CLI | `tailscale serve --bg --https=8443 …`、`tailscale serve status --json`、`tailscale status --json`（自分のログイン名） | 本物の出力の読み方 |
| Claude Code | CLI。新しいターミナルの窓で開く | `claude remote-control --name <作業名> --spawn worktree` を起動するだけ | 初回の確認（y/n）に窓で答えられること |
| Web Push | HTTPS（ブラウザーの配達サービス） | VAPID（RFC 8292）と暗号化（RFC 8291） | ホーム画面に足した Vega に届くか |
| GitHub | `git` と `gh`（この PC の認証） | fetch・push・タグ（Release 忘れの確かめ） | — |

Remote Control は Pro・Max などの契約でログインしているときだけ動き、API の鍵では使えない。`ANTHROPIC_BASE_URL` が別の場所を指していると使えないので、Altair が `claude` を起動するときは DeepSeek 用の環境変数を渡さない。会話の記録は Anthropic のサーバーに保存され、使うあいだ PC はつけたままにする必要がある（[Remote Control](https://code.claude.com/docs/en/remote-control)）。

## 14. 性能などの目標

いちばんの制約は GPU の取り合いだ。12GB の GPU を Kiln・ComfyUI と分けるので、声の部品は既定で CPU で動かし、ローカルの LLM は使うときだけ読み込む。

| 項目 | 目標 | 確かめ方 |
| --- | --- | --- |
| 声：話し終えてから最初の声まで（PC） | 3 秒以内 | M3 で 20 回測り、中央値を見る |
| 声：同じ（Vega、外から） | 5 秒以内 | 同上 |
| 文字の会話：送ってから最初の文字まで | 2 秒以内（DeepSeek） | 記録に時間を残して集計する |
| 起動してトレイに出るまで | 3 秒以内（子プロセスはそのあとに立ち上げる） | 起動の記録 |
| 待機中の CPU | 1% 未満（起動語を切っているとき） | タスクマネージャーで 10 分 |
| 同時に動かす作業 | 2 本まで（設定で 1〜4） | — |

### GPU と電源

- whisper.cpp・VOICEVOX・起動語は、既定で CPU。速さが足りなければ、設定で whisper.cpp だけ GPU にする
- llama.cpp は、ローカルだけの作業が来たときに起動し、待ちが 5 分続いたら止める。GPU の空きが足りない（`nvidia-smi` で見る）ときは起動せず、その作業を待たせて知らせる
- 長い作業が動いているあいだは、Windows のスリープを止める（終わったら戻す）。PC が寝ていると Vega も Remote Control も使えない
- ログインしたら窓を出さずに起動する（`--hidden`、HKCU の Run。MediaRelay と同じ）。二重には起動しない

### 止まったときの扱い

| 起きたこと | Altair の動き |
| --- | --- |
| 子プロセスが落ちた | 1 秒・5 秒・30 秒あけて 3 回まで立ち上げ直す。だめなら知らせる |
| 作業中に OpenCode、Altair、PC が止まった | 作業を「中断」にして残す。立ち上がったら知らせ、「再開」で続きから動かす（自動では再開しない） |
| API が混雑・障害（429・5xx） | Altair が直接呼ぶ会話と記憶の整理は、間を広げながら 3 回までやり直す。OpenCode の作業は OpenCode がやり直す（429 で確かめた。7 章）ので、Altair は重ねない。どちらも、だめなら別のモデルを提案する（自動では変えない） |
| インターネットにつながらない | 会話はローカルのモデルで続け、外部のモデルを使う作業は止めて待たせる |
| DB の不具合 | 起動時に `PRAGMA quick_check` を行い、だめなら書き込みを止めて知らせる。M1 では、DB に何も書かずに（WAL への切り替えもしない）理由と DB の場所を出して、起動をやめる。設定のファイルが読めないとき、ポートがほかに使われているときも同じ |

## 15. 開発の段階とテスト

M0〜M4 の 5 段で 1.0 にする。最初の M0 は作る前の確かめで、ここで「安いモデルでは仕事にならない」と分かったら Altair は作らない。

| 段階 | 作るもの | 次へ進む条件 |
| --- | --- | --- |
| M0 下調べ（作る前に確かめる） | OpenCode の API（承認・SSE・使った量・設定の渡し方）を試す。実際の課題 5 件を DeepSeek・Kimi・Claude で比べる（Kimi は DeepSeek で通らなかった課題だけ）。DeepSeek のキャッシュの命中率は、比べの呼び出しの記録で参考に測る（ふだんの使い方での率は M1 の支出の記録で測り、Max をやめるかはそこで決める）。OpenCode の Web 画面で足りないものを書き出す | 5 件のうち 3 件以上が DeepSeek か Kimi で確認に通る。満たさなければ作らずに Max を続ける（2026-11-30 に満たした：5 件とも。DeepSeek 4 件・Kimi 1 件。[m0/results.md](m0/results.md)） |
| M1 土台（頼めるようにする） | 窓とトレイ、内蔵サーバー、ペアリング、OpenCode の起動、会話（PC と Vega）、リポジトリの登録、短い編集の依頼（worktree）、タスクの一覧、支出の記録と画面 | Vega から頼んだ編集が worktree で行われ、使った金額が円で出る |
| M2 任せる（ここから毎日使う） | 計画→実行→確認、上限、承認、取り込み（push）、中断と再開、空き時間帯の予約、Web Push と Windows の通知、予算と残高の知らせ、承認の画面 | 1 時間以上の作業を上限つきで任せ、結果をスマホで受け取って取り込める |
| M3 声 | PC のホットキーと Vega の押して話す、whisper.cpp と VOICEVOX、1 文ずつの読み上げ、声で頼んだ作業を確かめてからタスクにする | PC で話し終えてから最初の声まで 3 秒以内（20 回の中央値） |
| M4 覚えている・先回り | 記憶（覚える・使う・取り消す）、朝のまとめ、Release 忘れ・片づけ忘れ・期限の知らせ、止めた作業を Claude に回す | 2 週間毎日使い、「もう知らせない」と記憶の取り消しが多い種類を直したら 1.0 |

各章の表の「段階」は、M0〜M4 のどこで作るかを表す。v1 は 1.1、v2 は 1.2 以降に回すもの。

### M1 の進み具合

M1 は次の順に作り、区切りごとに commit・push する。外部のモデルに実際のリポジトリを任せるのは、作業の隔離（16 章）を利用者が決めてから。それまでは偽のモデルで確かめる。

| 区切り | 中身 | 状態 |
| --- | --- | --- |
| M1-0 | OpenCode の起こし方の直し（Git Bash・フックを止める・`.git` を書かせない）を偽のモデルで確かめる | 済み（2026-11-30。6 章） |
| M1-1 | 土台：workspace、DB（`user_version` で版を上げる・`quick_check`）、設定、記録（`logs`）、内蔵サーバー（`127.0.0.1` だけ・持ち主の鍵・端末の鍵・`Tailscale-User-Login`・`X-Altair`）、窓とトレイ（二重起動しない・`--hidden`・閉じてもトレイに残る・タイトルバーの色）、画面の骨組み（見た目の 4 つの属性）、`npm run check` | 済み（2026-11-30）。ログインしたときに起動する登録（HKCU の Run）と、インストーラーはまだ |
| M1-2 | モデルへの中継と支出の記録（`tools/m0` の中継と料金表を Rust に移す）：料金表と混む時間帯、中継（合言葉・鍵の付け替え・流し・使った量・作業と月の上限・上流の失敗の見分け）、記録の表（版 2）、支出と月額の契約の API（`/api/spend`・`/api/subscriptions`）、資格情報マネージャーの読み出し | 済み（2026-11-30）。80% の知らせは画面（M1-6）と知らせ（M2）、残高との突き合わせは M2（DEV-08） |
| M1-3 | OpenCode の起動とつなぎ（V1 の API・SSE・承認） | まだ |
| M1-4 | リポジトリの登録と、短い編集の依頼（worktree）・タスクの一覧 | まだ |
| M1-5 | ペアリングと Vega（manifest・service worker・`tailscale serve`） | まだ |
| M1-6 | 画面（ホーム・会話・作業・タスク・支出・設定の「見た目」） | まだ |
| M1-7 | 会話と、M1 の条件（Vega から頼んだ編集が worktree で行われ、金額が円で出る）を偽のモデルで通しで確かめる | まだ |

### リポジトリの準備

- 非公開の `Ksan1333/Altair`（2026-11-29 に作成。既定のブランチは main）。GitHub Actions は無効にしておく（新しいリポジトリは有効で始まる）
- 最初の commit で、共通ルールの段落を先頭に置いた `AGENTS.md`、`@AGENTS.md` だけの `CLAUDE.md`、`README.md`、この仕様書を入れた

### テストの方針

- `altair-core` は `cargo test`。OpenCode・DeepSeek・VOICEVOX・whisper は、テストの中に立てる偽のサーバーで試す。本物とのつなぎは M0 と手での確かめだけ
- `src-tauri` はテストを持たない（Windows では、Tauri を含むテストの exe がマニフェストなしで起動しないことがあるため）。窓の決まりのうちテストしたいもの（タイトルバーの色・窓の鍵・窓の中で開ける場所）は `altair-core` に置く（`look`・`pc_window`）
- 内蔵サーバーと画面は、窓なしで `cargo run -p altair-core --example dev_server -- <データのフォルダー> [ポート]` で動かし、headless Edge で確かめられる（データは渡したフォルダーに置き、本物のデータの場所は使わない）
- 料金と時間帯：混む時間帯の境目（10・13・15・19 時ちょうど）、土日、中国の祝日（一覧を設定に持つ）、円への換算を、表にした例で試す
- モデルへの中継：テストの中に立てる偽の上流（`127.0.0.1`）で、鍵の付け替え・流し・使った量・作業と月の上限・上流の失敗・途中で切れたときを試す。断りの文が OpenCode のやり直しの型（exe の中の一覧を写したもの）に合わないことも試す。資格情報マネージャーの読み出しは、使い捨ての名前で書いて読んで消すテストで確かめる（`cargo test -p altair-core -- --ignored credential`。ふだんは動かさない）
- 上限と知らせ：80%・100% の境目、同じ知らせを 24 時間に 1 回にする間引き、夜の時間帯
- push の決まり：既定のブランチが master の場合、`.github/workflows/` が増えた場合、rebase が衝突した場合を、テスト用の一時リポジトリで試す
- データの場所：テストでは `KSANHUB_HOME` を見ない（共通ルール）
- 画面：vitest と tsc。描いた結果は headless Edge で画像にして確かめる（窓は出さない）
- 実機：Galaxy から Tailscale を通した操作・Web Push・マイクは手で確かめ、していないものは「実機では未確認」と書く

## 16. リスクと未決事項

いちばん大きなリスクは、安いモデルでは Claude ほど作業が進まず、手直しの手間で得をしないことだ。M0 で自分のリポジトリの実際の課題を使って比べ、続けるかを決める。

| リスク | 起きると | 対策 |
| --- | --- | --- |
| 安いモデルの力不足 | 確認に落ち続け、お金と時間が無駄になる | M0 で実際の課題 5 件を DeepSeek・Kimi・Claude で比べた（5 件とも DeepSeek か Kimi で通った。DeepSeek 4 件）。2 回落ちたら止めて提案する。Claude（Remote Control）に回す道を残す |
| OpenCode の Web 画面で足りてしまう | 作った分が無駄になる | OpenCode にもスマホで使える Web 画面がある。M0 で書き出した（[m0/opencode-web.md](m0/opencode-web.md)）：会話と承認は OpenCode の Web にもあるが、予算・閉じていても届く知らせ・タスク・記憶・声・端末ごとの守りはない。Altair はそこを足す |
| DeepSeek のキャッシュに当たらない | 試算より高くなる（命中率が約 76% 未満なら Max より高い） | M0 の比べで参考に測り（98.4%）、ふだんの使い方での率は M1 の支出の記録で測る（Max をやめるのはそのあと）。指示の先頭を固定して当てる。混む時間帯を避ける |
| 料金や規約の変更 | 計算がずれる、使えなくなる | 料金表を設定に持ち、残高と突き合わせて差を知らせる。モデルは差し替えられるようにしておく |
| OpenCode の API の変更 | Altair が動かなくなる | 版を固定し、自動更新を切る（設定の `autoupdate: false` と環境変数 `OPENCODE_DISABLE_AUTOUPDATE=1`）。つなぎを 1 か所にまとめ、更新の前に偽のモデルで試す（`tools/m0/probe-opencode.mjs`） |
| 送ったコードの扱い | 非公開のコードが外に残る | 送り先の 3 段階（11 章） |
| エージェントの暴走・仕込まれた指示 | 思わぬコマンド、思わぬ push、ほかのリポジトリや鍵の読み出し | 権限を最小にし、push は Altair が確かめてから行う。金額と時間の上限。ただし OpenCode の規則は、許したコマンドの中で動くコードには効かない（11 章の「エージェントが動かすコード」。M0 では、断られたコマンドを git のフックから動かす動きが実際にあった）ので、壁は作業の隔離で作る |
| GPU の取り合い | 声が遅い、Kiln が止まる | 声は CPU、llama.cpp は空きを見てから起動（14 章） |
| PC が寝ている・落ちている | 外から何もできない | 作業中はスリープを止める。Vega に「PC につながらない」と出す |
| 作る量が多い | 完成しない | M1・M2 で「頼む・見張る・止める・知らせる」を先に使える形にし、声と記憶はそのあと |
| 起動語の誤反応 | 勝手に聞き取りを始める | 既定は切。誤反応を測ってから入れる |

### 未決事項

| 項目 | 選択肢 | 決める時期 |
| --- | --- | --- |
| Max を続けるか | 続ける／ Pro に下げる／やめる。M0 の比べの結果と、ふだんの使い方でのキャッシュの命中率（M1 の支出の記録で測る）で決める | M1 で使い始めてから |
| DeepSeek の使い方 | API に直接（安い・記録が残る）／ OpenCode Go 経由（記録が残らない・量に上限） | M0 |
| OpenCode に設定を渡す方法 | 決めた：Altair 専用の設定を `OPENCODE_CONFIG_CONTENT` で渡し、リポジトリの設定は読ませない（6 章） | 済み（M0） |
| 共通ルール（AgentRules）を外部のモデルに送るか | 送る／要るところだけ抜き出して送る／送らない（M0 の道具は送らなかった。共通ルールには、ほかのプロジェクトやこの PC の環境のことも書いてあるため） | M1 |
| OpenCode とエージェントのコマンドを外へ出すか | モデルへの中継のほかへは出さない（依存の取得は Altair が作業の前に行う。プロキシーに従わないものがあるので、ファイアウォールか作業の隔離で止める。11 章）／出してよい／リポジトリごとに決める | M2 |
| Vega から OpenCode の Web 画面を開くか | 開かない（Vega だけで見る）／内蔵サーバーを通して開く（外からの入り口は 1 つのまま。パスワードは内蔵サーバーが付けるが、OpenCode の「常に許可」も押せてしまう） | M2 |
| 月の予算・1 作業の上限 | 5,000 円・300 円（仮） | M1 |
| 仕事のコードがこの PC にあるか | あるなら「ローカルだけ」のフォルダーを登録する | M1 |
| 作業の隔離 | そのまま／作業用の Windows ユーザー／Windows Sandbox。そのままだと、外部のモデルの作業から、この PC のほかのものが読める（11 章）。「ローカルだけ」のリポジトリがこの PC にあるなら、外部のモデルで作業を回す前に決める。M0 の比べで、DeepSeek が規則を git のフックで抜けた（11 章） | M2（M1 で外部のモデルに実際のリポジトリを任せる前に決めるかは、利用者が決める） |
| 声のキャラクター | VOICEVOX のキャラクターから選ぶ | M3 |
| 起動語 | 「アルタイル」を学習させる／英語の既製のモデル | M3 |
| 配布 | この PC だけ／KsanHub に載せる（公開の配布用リポジトリが要る） | 1.0 の前 |
| 寝ている PC を起こすか | Wake-on-LAN を使う／使わない | v1 |
| AWS の請求も支出に入れるか | 入れる／入れない | v2 |

## 出典

料金と規約は 2026-11-29 に開いて確かめた。どちらも変わるので、M0 と契約の前に見直す。

- [Claude Code の規約（Legal and compliance）](https://code.claude.com/docs/en/legal-and-compliance)
- [Claude Code の Remote Control](https://code.claude.com/docs/en/remote-control)
- [DeepSeek の料金](https://api-docs.deepseek.com/quick_start/pricing/)
- [DeepSeek のプライバシーポリシー](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html)
- [Kimi K3.1 Pro の料金（BenchLM。公式ページの表は読めなかった）](https://www.benchlm.ai/moonshot/api-pricing)
- [Kimi K3.1 Pro の説明](https://platform.kimi.ai/docs/guide/kimi-k3-1-pro-quickstart.md)
- [OpenCode Go](https://opencode.ai/docs/go/)
- [GLM Coding Plan](https://docs.z.ai/devpack/overview.md)
- OpenCode の[サーバー](https://opencode.ai/docs/server/)・[権限](https://opencode.ai/docs/permissions/)・[設定](https://opencode.ai/docs/config/)・[指示](https://opencode.ai/docs/instructions/)
- [Tailscale Serve](https://tailscale.com/kb/1312/serve)
- [VOICEVOX エンジン](https://github.com/VOICEVOX/voicevox_engine)と[クレジットの説明（窓の杜）](https://forest.watch.impress.co.jp/docs/news/1392112.html)
- [kotoba-whisper-v2.0（whisper.cpp 用）](https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml)
- [livekit-wakeword](https://github.com/livekit/livekit-wakeword)
- PWA のアイコンの入れ替え：[How Chrome handles updates to the web app manifest（web.dev）](https://web.dev/articles/manifest-updates)・[A better way to update your web apps（Chrome、2026-01-21）](https://developer.chrome.com/blog/improvements-to-web-app-updates)
- 画面の決まりの参考：[Fluent 2](https://fluent2.microsoft.design/)・[Material Design 3](https://m3.material.io/)
- [BIZ UD フォントが Windows 10 October 2018 Update から入っていること（窓の杜）](https://forest.watch.impress.co.jp/docs/news/1149745.html)
