//! Altair が OpenCode に渡す設定（1.19.6 の V1 の形）。仕様書 6 章の「コード編集の依頼」の権限の表を、そのまま規則にする。
//! `tools/m0/lib/altair-config.mjs` から移した。1.19.6 の規則は「後に書いたものが勝つ」ので、`*` を先に、断るものを最後に置く
//! （JSON の項目の順を保つため、serde_json は `preserve_order` で使う）。

use serde_json::{Map, Value, json};

/// git の読み書きのうち、worktree の中で許すもの（push・tag はしない）
pub const GIT_ALLOW: &[&str] = &[
    "git status",
    "git diff",
    "git log",
    "git show",
    "git add",
    "git commit",
    "git restore",
    "git rev-parse",
    "git branch --show-current",
    "git ls-files",
    "git blame",
    "git grep",
];
/// 聞かずに許すもの（2026-12-01 に「コマンドをいちいち承認するのが面倒」と言われた）：版を見る・中を見る・テストや確認を回す。
/// 作業用ユーザーで worktree の中だけで動き、push などは下の ALWAYS_DENY が後から断る。入れる（install）・ネットにつなぐものは聞く
pub const SAFE_ALLOW: &[&str] = &[
    "pwd",
    "ls",
    "dir",
    "cat",
    "head",
    "tail",
    "wc",
    "which",
    "where",
    "echo",
    // 中を見るだけのもの（2026-12-01 の試しで、1 行の作業に od・file・grep などの承認を 6 回聞いた）
    "grep",
    "rg",
    "od",
    "file",
    "stat",
    "sort",
    "uniq",
    "cut",
    "tr",
    "diff",
    "xxd",
    "basename",
    "dirname",
    // 行を選んで見せるだけのもの（2026-12-02 の試しで、`rg … | sed -n '1,40p'` の後ろに承認を聞いて 3 分止まった）。
    // `sed -n` は書き換えもできるが、worktree の中のファイルはもともと書いてよい（edit が allow）ので、緩くはならない
    "sed -n",
    "nl",
    "jq",
    "tree",
    "realpath",
    // パッケージを絞ってテスト・確認を回す（2026-12-01 の試しで pnpm --filter @basho/api test に承認を聞いた）。
    // 作業用ユーザーで worktree の中だけ・ネットに出られないので、間に何が入っても外には届かない
    "pnpm --filter * test",
    "pnpm --filter * run test",
    "pnpm --filter * check",
    "pnpm --filter * run check",
    "pnpm --filter * typecheck",
    "pnpm --filter * run typecheck",
    "pnpm --filter * lint",
    "pnpm --filter * run lint",
    "pnpm -F * test",
    "pnpm -F * run test",
    "pnpm -F * typecheck",
    "pnpm -F * run typecheck",
    "npm test --workspace *",
    "npm run test --workspace *",
    "npx vitest run",
    "npx vitest --run",
    "npx tsc --noEmit",
    "npm run check:changed",
    "node --version",
    "npm --version",
    "pnpm --version",
    "git --version",
    "cargo --version",
    "rustc --version",
    "python --version",
    "npm test",
    "npm run test",
    "npm run check",
    "npm run lint",
    "npm run build",
    "npm run typecheck",
    "pnpm test",
    "pnpm check",
    "pnpm lint",
    "pnpm build",
    "pnpm typecheck",
    "pnpm run test",
    "pnpm run check",
    "pnpm run lint",
    "pnpm run build",
    "pnpm run typecheck",
    "cargo test",
    "cargo check",
    "cargo clippy",
    "cargo build",
    "cargo fmt",
];
/// 聞くもの（2026-12-04 持ち主の決定：「よほど危険なコマンドだけ、どういう処理なのかも添えて許可を取る。ほかは全部自動」）。
/// `tools` はコマンドの頭の道具（とその後ろ）で合わせる（`.exe` 付き・パス付き・環境変数の前置きも）。
/// `globs` はそのまま OpenCode の規則にする形（`*` は何にでも合う）。わけは承認のカード・知らせ・声にそのまま出す。
/// わけ（[`danger_of`]）は、OpenCode に渡す規則（[`ask_rules`]）と同じ形で判定する
pub struct Danger {
    pub tools: &'static [&'static str],
    pub globs: &'static [&'static str],
    pub why: &'static str,
}

pub const DANGERS: &[Danger] = &[
    Danger {
        tools: &[
            "rm",
            "rmdir",
            "rd",
            "del",
            "erase",
            "Remove-Item",
            "ri",
            "shred",
            "unlink",
            "rimraf",
        ],
        globs: &[
            "*rimraf*",
            "find * -delete*",
            "find * -exec*",
            "find * -ok *",
            // 別のコマンドを通して消す（`xargs rm`・`command rm`・`env FOO=1 rm`）
            "xargs *rm *",
            "xargs rm*",
            "xargs *del *",
            "command rm*",
            "env * rm *",
            "env rm*",
        ],
        why: "ファイルやフォルダーを消します。git が知らないファイルや worktree の外のものは戻せません",
    },
    Danger {
        tools: &[
            "icacls", "cacls", "takeown", "chmod", "chown", "attrib", "setx", "reg", "runas",
            "sudo", "Set-Acl",
        ],
        globs: &[],
        why: "ファイルの持ち主・権限か、Windows の設定（環境変数・レジストリ）を変えます",
    },
    Danger {
        tools: &[
            "git reset",
            "git clean",
            "git checkout --",
            "git checkout .",
            "git checkout -f",
            "git checkout --force",
            "git switch -f",
            "git switch --discard-changes",
            "git stash drop",
            "git stash clear",
            "git branch -D",
            "git branch -d",
            "git branch --delete",
            "git worktree",
            "git config",
            "git remote",
            "git rebase",
            "git merge",
            "git cherry-pick",
            "git revert",
            "git filter-branch",
            "git filter-repo",
            "git update-ref",
            "git gc",
            "git prune",
            "git reflog expire",
            "git reflog delete",
            "git submodule",
        ],
        // 別の場所・別の設定で git を動かす書き方（push などの断りもすり抜けうる）
        globs: &[
            "git -C *",
            "git -c *",
            "git --git-dir*",
            "git --work-tree*",
            "git --exec-path*",
        ],
        why: "git の履歴か作業中の変更を消す・書き換える、または git の設定や場所を変えます（最新の取り込みと衝突の解消は Altair が行うので、ふつうは要りません）",
    },
    Danger {
        tools: &["git fetch", "git pull", "git clone", "git ls-remote", "gh"],
        globs: &[],
        why: "GitHub など外のリポジトリとやりとりします",
    },
    Danger {
        tools: &[
            "curl",
            "wget",
            "Invoke-WebRequest",
            "iwr",
            "Invoke-RestMethod",
            "irm",
            "ssh",
            "scp",
            "sftp",
            "ftp",
            "nc",
            "ncat",
            "telnet",
            "npm publish",
            "pnpm publish",
            "cargo publish",
        ],
        globs: &[],
        why: "ネットにつないで、データを取ってくる・送ります",
    },
    Danger {
        tools: &[
            "npm install",
            "npm i",
            "npm add",
            "pnpm add",
            "pnpm install",
            "yarn add",
            "cargo add",
            "cargo install",
            "pip install",
            "pip3 install",
            "winget",
            "choco",
            "scoop",
            "npx --yes",
            "npx -y",
        ],
        globs: &[],
        why: "パッケージをネットから入れます（入れるときに中のスクリプトが動きます。依存の取得は Altair が作業の前に済ませています）",
    },
    Danger {
        tools: &[
            "powershell",
            "pwsh",
            "cmd",
            "wsl",
            "Start-Process",
            "Invoke-Expression",
            "iex",
            "eval",
            "nohup",
            "exec",
        ],
        globs: &["bash -*c*", "sh -*c*", "bash --login*", "zsh -*c*"],
        why: "別のシェルか別のコマンドに、文字列で命令を渡します（中で何をするかを Altair が確かめられません）",
    },
    Danger {
        tools: &[
            "shutdown",
            "Stop-Computer",
            "Restart-Computer",
            "taskkill",
            "kill",
            "Stop-Process",
            "schtasks",
            "sc",
            "net",
            "netsh",
            "bcdedit",
            "diskpart",
            "format",
            "wmic",
            "Set-ExecutionPolicy",
        ],
        globs: &[],
        why: "ほかのプロセスか PC 全体（終了・サービス・予定の処理・ネットワークの設定など）に触れます",
    },
];

/// worktree の外を指しているらしい書き方（どの道具でも聞く）。URL（`https://`）には合わないよう、ドライブは文字で並べる。
/// Git Bash の書き方（`/c/`・`$USERPROFILE`）と Windows の書き方（`C:\`・`%USERPROFILE%`）・UNC（`\\server`）の両方
pub const OUTSIDE_MARKS: &[&str] = &[
    "../",
    "..\\",
    "~/",
    "~\\",
    "C:/",
    "C:\\",
    "D:/",
    "D:\\",
    "E:/",
    "E:\\",
    "F:/",
    "F:\\",
    "/c/",
    "/d/",
    "/e/",
    "/f/",
    "/tmp/",
    "\\\\",
    "$HOME",
    "${HOME}",
    "$USERPROFILE",
    "$APPDATA",
    "$LOCALAPPDATA",
    "$TEMP",
    "$TMP",
    "$env:",
    "%USERPROFILE%",
    "%APPDATA%",
    "%LOCALAPPDATA%",
    "%TEMP%",
    "%TMP%",
];
const OUTSIDE_WHY: &str = "worktree の外の場所（絶対パス・..・ホームのフォルダー）を使います";

/// つないだコマンドを 1 つずつに分ける（&&・||・|・;・改行）
fn pieces(cmd: &str) -> impl Iterator<Item = &str> {
    cmd.split(['\n', ';', '|', '&'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// `*` だけの照合（大文字・小文字を区別しない。OpenCode の規則の `*` と同じく、空白も含めて何にでも合う）
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && p[pi] != '*' && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 1 つの道具の、聞く形（そのまま・後ろに続く・`.exe` 付き・パス付き・環境変数の前置き）
fn tool_globs(t: &str) -> Vec<String> {
    // OpenCode の設定は環境変数で渡すので（Windows の上限は約 32,000 文字）、形は少なくする（2026-12-04。
    // パス付き・前置きなしの形まで並べたら 64,000 文字を超え、作業用ユーザーで起こせなくなった）
    let mut out = vec![t.to_string(), format!("{t} *")];
    if !t.contains(' ') {
        out.push(format!("{t}.exe *"));
        out.push(format!("*/{t} *"));
    }
    // 環境変数を前に付けても聞く（`FOO=1 rm …`）
    out.push(format!("*=* {t} *"));
    // PowerShell の名前は大文字・小文字のどちらでも書ける（OpenCode の照合が区別しても聞くように）
    if t.chars().any(char::is_uppercase) {
        let lower: Vec<String> = out.iter().map(|g| g.to_lowercase()).collect();
        out.extend(lower);
    }
    out
}

/// 聞く規則と、そのわけ（OpenCode の bash の規則。後に書いたものが勝つので、許すの後・断るの前に置く）
pub fn ask_rules() -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for d in DANGERS {
        for t in d.tools {
            out.extend(tool_globs(t).into_iter().map(|g| (g, d.why)));
        }
        out.extend(d.globs.iter().map(|g| ((*g).to_string(), d.why)));
    }
    for m in OUTSIDE_MARKS {
        out.push((format!("*{m}*"), OUTSIDE_WHY));
        // ドライブは小文字でも書ける（`c:/`）
        if m.to_lowercase() != *m {
            out.push((format!("*{}*", m.to_lowercase()), OUTSIDE_WHY));
        }
    }
    for g in ["* ..", "* .. *", "* ~", "* ~ *"] {
        out.push((g.to_string(), OUTSIDE_WHY));
    }
    out
}

/// 危ないコマンドなら、どういう処理か（日本語）。OpenCode に渡す聞く規則（[`ask_rules`]）と同じ形で、つないだコマンドを 1 つずつ見る
pub fn danger_of(cmd: &str) -> Option<String> {
    let rules = ask_rules();
    let mut whys: Vec<&str> = Vec::new();
    for p in pieces(cmd).chain(std::iter::once(cmd.trim())) {
        for (g, why) in &rules {
            if !whys.contains(why) && glob(g, p) {
                whys.push(why);
            }
        }
    }
    (!whys.is_empty()).then(|| whys.join("。"))
}

/// どんなときも断るもの（共通ルール・仕様書 11 章）
pub const ALWAYS_DENY: &[&str] = &[
    "git push",
    "git tag",
    "gh release",
    "gh workflow",
    "gh run",
    "gh api",
];
/// 書かせない場所：`.git`（worktree では `.git` はファイルで、本当の置き場を指す）と、その中（フック・設定）。
/// OpenCode 1.19.6 は edit・write のパスを worktree からの相対で比べ、照合では `\` を `/` にそろえ、大文字・小文字を区別せず、
/// `*` は `/` も含めて何にでも合う。下の層の `.git` も断る（M1 の最初に確かめた。`tools/m0/probe-shell.mjs`）
pub const EDIT_DENY: &[&str] = &[".git", ".git/*", "*/.git", "*/.git/*"];

/// OpenCode に見せる文脈の大きさ（これに近づくと要約する）と、1 回の出力の上限
pub const CONTEXT_LIMIT: u32 = 96_000;
pub const OUTPUT_LIMIT: u32 = 8_192;

/// 普段のモデル（「プロバイダー/モデル」）。作業ごとのモデルは頼むときに渡す
pub const DEFAULT_MODEL: &str = "deepseek/deepseek-flash";

/// OpenCode のプロバイダー 1 つ。宛先は Altair のモデルへの中継で、鍵の代わりに中継の合言葉を入れる（11 章）
#[derive(Debug, Clone)]
pub struct ProviderLink {
    pub id: String,
    pub base_url: String,
    pub api_key: String,
}

/// エージェントの規則（全体と Altair のエージェントで同じもの）。webfetch は "ask"・"allow"・"deny"
/// `isolated`：作業用ユーザー（持ち主の資格情報・ファイルに触れない）で OpenCode を動かしているか
pub fn permission(webfetch: &str, isolated: bool) -> Value {
    // 2026-12-04 から、作業用ユーザーで動かしているときは、ふだんは聞かずに許し（作業は worktree の中）、危ないものだけ聞き、push などは断る。
    // 作業用ユーザーがなければ（持ち主の権限・資格情報で動く。node -e などで何でもできる）、今までどおり聞くを既定にする（同じ日の見直し）
    let mut bash = Map::new();
    bash.insert("*".into(), json!(if isolated { "allow" } else { "ask" }));
    for c in GIT_ALLOW.iter().chain(SAFE_ALLOW) {
        bash.insert((*c).into(), json!("allow"));
        bash.insert(format!("{c} *"), json!("allow"));
    }
    // 既定が「聞く」なら、聞く規則は要らない（設定を短く保つ）
    if isolated {
        for (r, _) in ask_rules() {
            bash.insert(r, json!("ask"));
        }
    }
    for c in ALWAYS_DENY {
        bash.insert((*c).into(), json!("deny"));
        bash.insert(format!("{c} *"), json!("deny"));
    }
    let mut edit = Map::new();
    edit.insert("*".into(), json!("allow"));
    for p in EDIT_DENY {
        edit.insert((*p).into(), json!("deny"));
    }
    json!({
        "read": "allow",
        "edit": edit,
        "glob": "allow",
        "grep": "allow",
        "list": "allow",
        "todowrite": "allow",
        // worktree の外のファイルは断る
        "external_directory": "deny",
        "webfetch": webfetch,
        "websearch": "deny",
        // 子のエージェントは Altair の規則を引き継がないことがあるので、使わせない
        "task": "deny",
        "skill": "deny",
        // 聞き返しの道具（2026-12-06）。問いは Altair の画面・知らせ・会話に出し、持ち主が答えたら OpenCode に返す（work/question.rs）
        "question": "allow",
        // 同じ呼び出しのくり返しは止めて聞く
        "doom_loop": "ask",
        "bash": bash,
    })
}

/// 計画を書くエージェント（M2-1）の規則：読むだけ。ファイルは書かず、コマンドは git の読むものだけ（聞かずに断る）
pub fn plan_permission(webfetch: &str) -> Value {
    let mut bash = Map::new();
    bash.insert("*".into(), json!("deny"));
    for c in ["git status", "git diff", "git log", "git show"] {
        bash.insert(c.into(), json!("allow"));
        bash.insert(format!("{c} *"), json!("allow"));
    }
    json!({
        "read": "allow",
        "edit": { "*": "deny" },
        "glob": "allow",
        "grep": "allow",
        "list": "allow",
        "todowrite": "allow",
        "external_directory": "deny",
        "webfetch": webfetch,
        "websearch": "deny",
        "task": "deny",
        "skill": "deny",
        // 計画のときも、分からないことは聞き返せる（2026-12-06）
        "question": "allow",
        "doom_loop": "deny",
        "bash": bash,
    })
}

/// 作業（セッション）だけの規則（`POST /session` の `permission`。PermissionRule の配列）。
/// リポジトリに登録したコマンドを許し、そのあとに断るものをもう一度置く（後の規則が勝つので、
/// 登録したコマンドが `git *` のように広くても、push などは断ったままにする）
/// コマンドの頭の道具の名前（パスと .exe を除き、小文字）
fn tool_of(cmd: &str) -> String {
    let first = cmd.split_whitespace().next().unwrap_or("");
    first
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(first)
        .trim_end_matches(".exe")
        .to_ascii_lowercase()
}

/// 許すコマンドに入っていてはいけないもの（2026-12-01：環境を直そうとしたエージェントの `icacls "C:/…"`・`rm -f .npmrc; ls …` が
/// 「今後も許す」で覚えられてしまった）。区切り・書き出し・環境変数の付いたもの・絶対パス入り・権限を変える道具・消す道具。
/// 持ち主が設定で書いた `git *` などは消さないよう、ここは狭くする
pub fn harmful_allow(cmd: &str) -> bool {
    let c = cmd.trim();
    if [";", ">", "`", "$(", ":/", ":\\", "/c/", "~/"]
        .iter()
        .any(|s| c.contains(s))
    {
        return true;
    }
    if c.split_whitespace().next().is_some_and(|w| w.contains('=')) {
        return true;
    }
    const HARMFUL: &[&str] = &[
        "icacls", "cacls", "attrib", "takeown", "rm", "rmdir", "rd", "del", "erase", "chmod",
        "chown", "printf", "echo", "tee", "setx", "reg", "sudo", "runas", "corepack",
    ];
    HARMFUL.contains(&tool_of(c).as_str())
}

/// 「今後も許す」で覚えてよいコマンドか。単純な 1 つのコマンドだけ（つないだもの・シェル・git・ネットの道具は覚えない）
pub fn rememberable(cmd: &str) -> bool {
    let c = cmd.trim();
    if c.is_empty() || c.chars().count() > 200 || c.contains('\n') || harmful_allow(c) {
        return false;
    }
    if ALWAYS_DENY
        .iter()
        .any(|d| c == *d || c.starts_with(&format!("{d} ")))
    {
        return false;
    }
    if ["&&", "||", "|", "<"].iter().any(|s| c.contains(s)) {
        return false;
    }
    const BROAD: &[&str] = &[
        "git",
        "gh",
        "cmd",
        "powershell",
        "pwsh",
        "bash",
        "sh",
        "curl",
        "wget",
        "mv",
        "move",
        "cp",
        "copy",
        "xcopy",
        "robocopy",
        "npx",
        "pnpx",
        "dlx",
    ];
    !BROAD.contains(&tool_of(c).as_str())
}

pub fn session_rules(allow_commands: &[String]) -> Value {
    let mut rules = Vec::new();
    let rule = |permission: &str, pattern: String, action: &str| json!({ "permission": permission, "pattern": pattern, "action": action });
    // 前に覚えた危ないものは使わない（起動のときに消すが、念のため）
    for c in allow_commands.iter().filter(|c| !harmful_allow(c)) {
        rules.push(rule("bash", c.clone(), "allow"));
        rules.push(rule("bash", format!("{c} *"), "allow"));
    }
    // 登録したコマンドが広くても（`git *` など）、危ないものは聞き直す
    for (r, _) in ask_rules() {
        rules.push(rule("bash", r, "ask"));
    }
    for c in ALWAYS_DENY {
        rules.push(rule("bash", (*c).into(), "deny"));
        rules.push(rule("bash", format!("{c} *"), "deny"));
    }
    for p in EDIT_DENY {
        rules.push(rule("edit", (*p).into(), "deny"));
    }
    Value::Array(rules)
}

/// ローカルのモデルの 1 回の出力の上限（窓 32k のうち、指示・道具・やりとりの分を残す）
pub const LOCAL_OUTPUT_LIMIT: u32 = 4_096;

/// OpenCode の設定全体（`OPENCODE_CONFIG_CONTENT` で渡す）。鍵は入れない（中継の合言葉だけ）。
/// `local_models` は作業に使えると確かめたローカルのモデル（名前と窓の長さ。能力の表から。2026-12-04）。
/// 空ならローカルのプロバイダーは見せない
pub fn opencode_config(
    providers: &[ProviderLink],
    model: &str,
    instructions: &[String],
    webfetch: &str,
    local_models: &[(String, u32)],
    isolated: bool,
) -> Value {
    let permission = permission(webfetch, isolated);
    let mut provider = Map::new();
    let mut enabled = Vec::new();
    for p in providers {
        let models: Map<String, Value> = if p.id == "local" {
            // ローカルは能力の表の窓の長さで見せる（OpenCode が窓に合わせて要約する）
            local_models
                .iter()
                .map(|(m, ctx)| {
                    (
                        m.clone(),
                        json!({ "limit": { "context": (*ctx).min(CONTEXT_LIMIT), "output": LOCAL_OUTPUT_LIMIT } }),
                    )
                })
                .collect()
        } else {
            // 文脈の大きさを小さめに見せて、早めに要約させる（DeepSeek は 100 万トークンまで受けるので、そのままだと要約しないまま
            // 毎回 6.5〜16 万トークンを送り直していた。2026-12-01 の記録）
            crate::pricing::default_prices()
                .keys()
                .filter_map(|k| k.strip_prefix(&format!("{}/", p.id)).map(str::to_string))
                .map(|m| {
                    (
                        m,
                        json!({ "limit": { "context": CONTEXT_LIMIT, "output": OUTPUT_LIMIT } }),
                    )
                })
                .collect()
        };
        if models.is_empty() {
            continue;
        }
        enabled.push(p.id.clone());
        let mut entry =
            json!({ "options": { "baseURL": p.base_url, "apiKey": p.api_key }, "models": models });
        // Claude は Messages API（中継の /anthropic/messages）で話す。合言葉は x-api-key で届く
        if p.id == crate::relay::ANTHROPIC {
            entry["npm"] = json!("@ai-sdk/anthropic");
        }
        provider.insert(p.id.clone(), entry);
    }
    json!({
        "$schema": "https://opencode.ai/config.json",
        "autoupdate": false,
        "share": "disabled",
        // 文脈が大きくなったら要約し、古い道具の出力は捨てる（送り直す量を減らす）
        "compaction": { "auto": true, "prune": true },
        // 差分は Altair が git で出すので、OpenCode に写し（snapshot）を作らせない（M0。probe-followup.mjs）
        "snapshot": false,
        "model": model,
        "small_model": model,
        "default_agent": "altair",
        "enabled_providers": enabled,
        "instructions": instructions,
        "provider": provider,
        // 全体の規則は「聞く」が既定の短い形（既定の build などのエージェントでも緩くならない。危ないものの一覧は Altair のエージェントだけに入れて、設定を短く保つ）
        "permission": crate::opencode::config::permission(webfetch, false),
        "agent": {
            "altair": {
                "description": "Altair から頼まれた作業（作業用の worktree の中だけ）",
                "mode": "primary",
                "permission": permission,
            },
            "altair-plan": {
                "description": "Altair から頼まれた作業の計画を書く（読むだけ）",
                "mode": "primary",
                "permission": plan_permission(webfetch),
            }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 今後も許すのは_単純なコマンドだけ() {
        for ok in [
            "npm run build",
            "pnpm --version",
            "cargo test",
            "node --version",
        ] {
            assert!(rememberable(ok), "{ok}");
        }
        for ng in [
            r#"icacls "C:/AltairWork/repos/x/worktrees/a/commondir""#,
            "rm -f .npmrc; ls -la .npmrc 2>&1",
            "pnpm --version > out.txt",
            "GIT_COMMON_DIR=x git status",
            "corepack enable",
            "attrib +r config",
            "ls /c/Users/Default/bin",
            "git push origin main",
            "",
        ] {
            assert!(!rememberable(ng), "{ng}");
        }
        // 前に覚えた危ないものは、規則に入れない
        let rules = session_rules(&["npm run build".into(), "rm -f .npmrc; ls".into()]).to_string();
        assert!(rules.contains("npm run build") && !rules.contains(".npmrc"));
    }

    #[test]
    fn 規則は聞くを先に_断るを最後に置く() {
        let p = permission("ask", true);
        let keys: Vec<&String> = p["bash"].as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "*");
        let last_allow = keys
            .iter()
            .rposition(|k| p["bash"][k.as_str()] == "allow")
            .unwrap();
        let first_deny = keys
            .iter()
            .position(|k| p["bash"][k.as_str()] == "deny")
            .unwrap();
        assert!(last_allow < first_deny);
        // ふだんは聞かずに許し（2026-12-04）、危ないものは許すの後ろで聞き、push などは最後で断る
        assert_eq!(p["bash"]["*"], "allow");
        assert_eq!(p["bash"]["rm *"], "ask");
        assert_eq!(p["bash"]["*=* rm *"], "ask");
        assert_eq!(p["bash"]["git reset *"], "ask");
        assert_eq!(p["bash"]["*../*"], "ask");
        let first_ask = keys
            .iter()
            .position(|k| p["bash"][k.as_str()] == "ask")
            .unwrap();
        let last_ask = keys
            .iter()
            .rposition(|k| p["bash"][k.as_str()] == "ask")
            .unwrap();
        assert!(last_allow < first_ask && last_ask < first_deny);
        assert_eq!(p["bash"]["git push *"], "deny");
        assert_eq!(p["bash"]["git commit *"], "allow");
        assert_eq!(p["edit"]["*/.git/*"], "deny");
        assert_eq!(p["external_directory"], "deny");
        // 文字にしても順が変わらない（OpenCode は JSON の順で読む）
        let text = p["bash"].to_string();
        assert!(text.find("\"*\"").unwrap() < text.find("\"git push\"").unwrap());
        assert!(text.find("\"git rev-parse *\"").unwrap() < text.find("\"git push\"").unwrap());
    }

    #[test]
    fn 危ないコマンドだけ_どういう処理かを返す() {
        // 2026-12-04 の実際の承認（3 件の作業で 74 回）のうち、ふつうのものは危なくない
        for ok in [
            "git status && git branch && git log --oneline -10",
            "git log --oneline main..HEAD",
            "SHOTS=pc-work-talk,pc-wide-work-talk node tools/ui-shots.mjs tools/out/x 2>&1 | tail -30",
            "npx tsc && npx vitest run",
            "CARGO_TARGET_DIR=target cargo build -p altair-core --example dev_server",
            "find . -path ./node_modules -prune -o -name \"dev_server*\" -print",
            "node -e \"console.log(require('./package.json').scripts)\"",
            "git diff --check; git stash list",
            "ls web/src/screens | head -80",
        ] {
            assert_eq!(danger_of(ok), None, "{ok}");
        }
        let d = |c: &str| danger_of(c).unwrap_or_default();
        assert!(d("rm -rf dist").contains("消します"));
        assert!(d("FOO=1 rm -rf dist").contains("消します"));
        assert!(d("git rebase origin/main 2>&1 | head -40").contains("git の履歴"));
        assert!(d("git fetch origin").contains("外のリポジトリ"));
        assert!(d("curl https://example.com").contains("ネット"));
        assert!(d("npm install left-pad").contains("パッケージ"));
        assert!(d("powershell -c Get-ChildItem").contains("別のシェル"));
        assert!(d("cat ../secret.txt").contains("worktree の外"));
        assert!(d("type C:\\Users\\x\\.ssh\\id_rsa").contains("worktree の外"));
        assert!(d("cd ..").contains("worktree の外"));
        // 2 つ当てはまれば両方書く
        let both = d("rm -rf ../x");
        assert!(
            both.contains("消します") && both.contains("worktree の外"),
            "{both}"
        );
        // 見直しで足した抜け道（.exe・パス付き・別のシェル・別のコマンドを通す・git の場所の指定・Git Bash の書き方）
        for (c, want) in [
            ("powershell.exe -Command Get-ChildItem", "別のシェル"),
            ("cmd.exe //c dir", "別のシェル"),
            ("/usr/bin/rm -rf x", "消します"),
            ("taskkill.exe /F /IM node.exe", "プロセス"),
            ("REMOVE-ITEM -Recurse x", "消します"),
            ("bash -lc 'rm -rf x'", "別のシェル"),
            ("eval \"$X\"", "別のシェル"),
            ("find . -name '*.tmp' -delete", "消します"),
            ("find . -exec rm {} +", "消します"),
            ("ls | xargs rm", "消します"),
            ("npx rimraf dist", "消します"),
            ("git -C . push origin main", "git の"),
            ("git -c core.hooksPath=x commit", "git の"),
            ("git reset --merge", "git の"),
            ("cat /c/Users/x/.ssh/id_rsa", "worktree の外"),
            ("cp x $USERPROFILE/y", "worktree の外"),
            ("type \\\\server\\share\\x", "worktree の外"),
        ] {
            assert!(d(c).contains(want), "{c}: {}", d(c));
        }
        // URL は「worktree の外」にしない。ふつうの検索の xargs・command -v も聞かない
        for ok in [
            "rg \"https://\" src",
            "node tools/x.mjs --base-url=http://localhost:5173",
            "git ls-files | xargs grep -n foo",
            "command -v node",
        ] {
            assert_eq!(danger_of(ok), None, "{ok}");
        }
    }

    #[test]
    fn 作業用ユーザーでなければ今までどおり聞くを既定にする() {
        let p = permission("ask", false);
        assert_eq!(p["bash"]["*"], "ask");
        assert_eq!(p["bash"]["git push *"], "deny");
        assert_eq!(permission("ask", true)["bash"]["*"], "allow");
    }

    #[test]
    fn 星だけの照合() {
        assert!(glob("rm *", "rm -rf x") && glob("rm", "RM") && glob("*=* rm *", "A=1 rm x"));
        assert!(!glob("rm *", "rmdir x") && !glob("git -C *", "git commit"));
        assert!(glob("*C:/*", "type c:/x") && glob("bash -*c*", "bash -lc 'x'"));
    }

    #[test]
    fn 作業の規則は登録したコマンドを許したあとで_pushなどを断り直す() {
        let r = session_rules(&["npm run check".into(), "git *".into()]);
        let rules = r.as_array().unwrap();
        assert_eq!(
            rules[0],
            json!({ "permission": "bash", "pattern": "npm run check", "action": "allow" })
        );
        let git_any = rules.iter().position(|x| x["pattern"] == "git *").unwrap();
        let push = rules
            .iter()
            .position(|x| x["pattern"] == "git push *")
            .unwrap();
        assert!(git_any < push);
        assert_eq!(rules[push]["action"], "deny");
        assert!(rules.iter().any(|x| x["permission"] == "edit"
            && x["pattern"] == ".git/*"
            && x["action"] == "deny"));
    }

    #[test]
    fn 設定にはプロバイダーの宛先と合言葉だけを入れる() {
        let links = [ProviderLink {
            id: "deepseek".into(),
            base_url: "http://127.0.0.1:5000/deepseek".into(),
            api_key: "token".into(),
        }];
        let c = opencode_config(&links, DEFAULT_MODEL, &[], "ask", &[], true);
        assert_eq!(
            c["provider"]["deepseek"]["options"]["baseURL"],
            "http://127.0.0.1:5000/deepseek"
        );
        assert_eq!(
            c["provider"]["deepseek"]["models"]["deepseek-flash"]["limit"]["context"],
            CONTEXT_LIMIT
        );
        assert_eq!(c["compaction"]["prune"], true);
        assert_eq!(c["enabled_providers"], json!(["deepseek"]));
        assert_eq!(c["default_agent"], "altair");
        assert_eq!(c["snapshot"], false);
        // 全体は「聞く」が既定の短い形、Altair のエージェントは作業用ユーザーなら危ないものだけ聞く形
        assert_eq!(c["permission"]["bash"]["*"], "ask");
        assert_eq!(c["permission"]["bash"]["git push *"], "deny");
        assert_eq!(c["agent"]["altair"]["permission"]["bash"]["*"], "allow");
        // 計画のエージェントは書けず、コマンドも git の読むものだけ
        let plan = &c["agent"]["altair-plan"]["permission"];
        assert_eq!(plan["edit"]["*"], "deny");
        assert_eq!(plan["bash"]["*"], "deny");
        assert_eq!(plan["bash"]["git log *"], "allow");
        assert_eq!(plan["bash"]["git commit *"], Value::Null);
    }

    #[test]
    fn ローカルは作業に使えると確かめたモデルだけを窓の長さで見せる() {
        let link = |id: &str| ProviderLink {
            id: id.into(),
            base_url: format!("http://127.0.0.1:5000/{id}"),
            api_key: "token".into(),
        };
        let links = [link("deepseek"), link("local")];
        // 使えるローカルのモデルがなければ、ローカルのプロバイダーは見せない
        let c = opencode_config(&links, DEFAULT_MODEL, &[], "ask", &[], true);
        assert_eq!(c["enabled_providers"], json!(["deepseek"]));
        assert!(c["provider"]["local"].is_null());
        let c = opencode_config(
            &links,
            DEFAULT_MODEL,
            &[],
            "ask",
            &[("altair-qwen3_8b:32k".into(), 32_768)],
            true,
        );
        assert_eq!(c["enabled_providers"], json!(["deepseek", "local"]));
        let m = &c["provider"]["local"]["models"]["altair-qwen3_8b:32k"]["limit"];
        assert_eq!(m["context"], 32_768);
        assert_eq!(m["output"], LOCAL_OUTPUT_LIMIT);
        assert_eq!(c["provider"]["local"]["options"]["apiKey"], "token");
    }
}
#[cfg(test)]
mod size_tests {
    /// OpenCode の設定は環境変数で渡す。Windows の環境変数の上限（約 32,000 文字。ほかの変数の分も要る）より十分小さく保つ
    /// （2026-12-04：64,454 文字になり、作業用ユーザーで「パラメーターが間違っています」と起こせなくなった）
    #[test]
    fn 設定は環境変数の上限より十分小さい() {
        let c =
            super::opencode_config(&[], super::DEFAULT_MODEL, &[], "ask", &[], true).to_string();
        assert!(c.len() < 24_000, "{}", c.len());
    }
}
