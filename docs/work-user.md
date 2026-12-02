# 作業用ユーザーで OpenCode を動かす（M2-0）

Altair が動かすエージェント（OpenCode）を、持ち主とは別の Windows ユーザー `altair-work` で動かすための手順。
こうすると、エージェントは持ち主のフォルダー（`C:\Users\<持ち主>` の下。ドキュメント・鍵・ブラウザーのデータ）を読めず、
作業の場所 `C:\AltairWork` の中だけで動く（仕様書 16 章「作業の隔離」）。

ユーザーを作るのは管理者の操作なので、持ち主の同意で行う。やめたいときは「元に戻す」の手順で、いつでも持ち主のまま動かす形に戻せる。

## かんたんなやり方：Altair のボタンで（0.3.0 のあと）

1. Altair の設定の画面のブラックホールを押し、鍵の置き場の「作業用ユーザーの合言葉」の下にある「作業用ユーザーを用意する」を押す。
2. Windows の「このアプリがデバイスに変更を加えることを許可しますか」が出るので「はい」を押す（ここが管理者の操作。「いいえ」なら何も変わらない）。
3. 「作業用ユーザーを作りました」と出たら、トレイの Altair を右クリック →「終了」で終わらせ、もう一度起動する。

Altair が次をまとめて行う：32 文字の合言葉を作って資格情報マネージャー（`altair.work-user`）に入れる（画面にも出さず、持ち主は覚えなくてよい）、
`altair-work` を作る（もうあれば合言葉を入れ直す）、Users のグループに入れる、`C:\AltairWork` を作って権限を付ける、サインインの画面から隠す、
設定の `workUser`・`workRoot` を書く。合言葉を忘れた・下の手で作ったが合言葉が分からない、というときも、このボタンを押せば入れ直せる。

下の 1〜3 は、ボタンを使わずに手で行うやり方。

## 1. ユーザーと作業の場所を作る（管理者の PowerShell の窓で。Claude Code の `!` では打たない）

スタートメニューで「PowerShell」を右クリック →「管理者として実行」で開き、1 行ずつ打つ。
合言葉は 8 文字以上で、ほかで使っていないものにする（あとで鍵の置き場に入れるので、覚えておく必要はない）。

```powershell
$pw = Read-Host -AsSecureString "作業用ユーザーの合言葉"
New-LocalUser -Name altair-work -Password $pw -PasswordNeverExpires -UserMayNotChangePassword -Description "Altair の作業用"
Add-LocalGroupMember -SID S-1-5-32-545 -Member altair-work
New-Item -ItemType Directory -Force C:\AltairWork
icacls C:\AltairWork /inheritance:r /grant:r "${env:USERNAME}:(OI)(CI)F" "altair-work:(OI)(CI)M" "SYSTEM:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F"
```

- `altair-work` は Users のグループだけに入れる（管理者にはしない。`New-LocalUser` だけではどのグループにも入らず、ログオンできないことがある）。
- `C:\AltairWork` は、持ち主・`altair-work`・SYSTEM・Administrators だけが使える（ほかのユーザーには見えない）。
- サインインの画面に `altair-work` を出したくないときは、次の 1 行も打つ（出ていても困ることはない）。

```powershell
$k = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList"
if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
New-ItemProperty -Path $k -Name altair-work -Value 0 -PropertyType DWord -Force
```

## 2. 確かめる（同じ窓で）

```powershell
icacls C:\AltairWork
icacls "$env:USERPROFILE"
```

- 1 行目に `altair-work:(OI)(CI)(M)` があること。
- 2 行目（持ち主のフォルダー）に `altair-work` も `Users` も `Everyone` もないこと。あれば、エージェントが持ち主のファイルを読めてしまうので、Altair では作業用ユーザーを使わずに知らせてほしい。
- Git for Windows が `C:\Program Files\Git` に入っていること（持ち主だけの場所に入っていると、`altair-work` から Git Bash を使えない）。

## 3. Altair に合言葉と名前を入れる（ふつうの窓で）

合言葉を覚えていないときは、上の「かんたんなやり方」のボタンを押す（合言葉を作り直して入れ、2 行も書く）。

1. Altair の設定の画面のブラックホールを押し、鍵の置き場の「作業用ユーザーの合言葉」に 1 の合言葉を入れて「落とす」。
   合言葉は資格情報マネージャーの `altair.work-user` に入り、二度と画面には出ない。
2. Altair をトレイから終了する。
3. `%USERPROFILE%\.ksanhub\Altair\settings.json` に次の 2 行を足す（`workRoot` は書かなければ `C:\AltairWork`）。

   ```json
   "workUser": "altair-work",
   "workRoot": "C:\\AltairWork"
   ```

4. Altair を起動する。次に作業を頼んだとき、Altair が次のものを作業の場所に作る。

| 場所 | 中身 |
|---|---|
| `C:\AltairWork\bin` | OpenCode と ripgrep の写し（持ち主の場所の exe は `altair-work` から読めないため。変わったときだけ写し直す） |
| `C:\AltairWork\opencode` | OpenCode の設定・データ・`serve.log` |
| `C:\AltairWork\repos\<リポジトリの ID>` | リポジトリの写し（bare）。頼むたびに、元のリポジトリのブランチと origin の最新を取り込む |
| `C:\AltairWork\wt\<リポジトリ>-<8 文字>` | 作業ごとの worktree（ブランチ `altair/<8 文字>`） |

`C:\AltairWork\repos` の権限は Altair が閉じる（作業用ユーザーは中を見られるが、直下に足せない）。写しの `config` と worktree の `commondir`・`gitdir` も、作業用ユーザーからは書き換えられないようにする。読むことは止めない（前の版は読むことまで止めていて、作業用ユーザーの git が動かなかった。Altair を入れ替えると、次に作業を始めたときに付け直す）。Altair が持ち主として動かす fetch・push に、作業用ユーザーが書いた設定のコマンドを動かさせないため。写しの config に Altair が書いていない設定があると「写しの設定に、Altair が書いていないもの」と出て止まる。そのときはその写し（`C:\AltairWork\repos\<ID>`）を消してから頼み直す。

うまく起きないときは `C:\AltairWork\opencode\serve.log` と Altair の記録（`%USERPROFILE%\.ksanhub\Altair\logs`）を見る。
ログオンできないときは「作業用ユーザー（altair-work）でログオンできません」と作業の失敗の理由に出る（合言葉の入れ間違いが多い。鍵の置き場で入れ直す）。

## Rust のリポジトリを任せるとき（2026-12-02）

持ち主の Rust（`%USERPROFILE%\.cargo`・`.rustup`）は作業用ユーザーから読めないので、確認のコマンドの `cargo` が見つからずに作業の前の確かめで落ちる。
作業の場所に作業用ユーザーの Rust を別に入れる（持ち主のふつうの Git Bash で。管理者は要らない。`C:\AltairWork` の権限を受け継ぐので、作業用ユーザーも書ける）。

```bash
mkdir -p /c/AltairWork/rust && cd /c/AltairWork/rust
curl -sSfL -o rustup-init.exe https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe
RUSTUP_HOME='C:\AltairWork\rust\rustup' CARGO_HOME='C:\AltairWork\rust\cargo' ./rustup-init.exe -y --no-modify-path --profile minimal --default-toolchain stable -c clippy
rm rustup-init.exe
```

`C:\AltairWork\rust\cargo\bin` があると、Altair は作業用ユーザーで動かすコマンドに `RUSTUP_HOME`・`CARGO_HOME`・`CARGO_TARGET_DIR`（`rust\target`。作業どうしでビルドの成果物を分け合う）・`CARGO_NET_OFFLINE=true` を渡し、`cargo\bin` を PATH の前に足す。
crate は作業の前に Altair が持ち主の権限で `cargo fetch --locked` して置き場に取っておく（作業用ユーザーはネットに出ないため）。
作業の中で新しい crate を足すと、取っていないので確認で落ちる（止めて聞く）。そのときは頼み直すと、作業の前にまた取る。
版を上げるときは `RUSTUP_HOME`・`CARGO_HOME` を同じにして `rustup update`。ビルドの成果物が大きくなったら `C:\AltairWork\rust\target` を消してよい（次の確認で作り直す）。

## 元に戻す

1. Altair を終了し、`settings.json` の `workUser` を `""` にする（作業は持ち主のまま、`%USERPROFILE%\.altair-work` で動く）。
2. 要らなければ、鍵の置き場で「作業用ユーザーの合言葉」を消す。
3. ユーザーと作業の場所も消すなら、管理者の PowerShell の窓で次を打つ（作業の場所の中の worktree に取り込んでいない変更があれば、先に取り込むか捨てる）。

```powershell
Remove-LocalUser -Name altair-work
Remove-Item -Recurse -Force C:\AltairWork
```

`C:\Users\altair-work`（作業用ユーザーのプロフィール）は、設定 →「アカウント」→「その他のユーザー」から消せないときは、
「システムの詳細設定」→「ユーザー プロファイル」で消す。
