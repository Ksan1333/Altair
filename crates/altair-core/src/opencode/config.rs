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
pub fn permission(webfetch: &str) -> Value {
    let mut bash = Map::new();
    bash.insert("*".into(), json!("ask"));
    for c in GIT_ALLOW.iter().chain(SAFE_ALLOW) {
        bash.insert((*c).into(), json!("allow"));
        bash.insert(format!("{c} *"), json!("allow"));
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
        // 聞き返しの道具は Altair の画面にまだないので使わせない（計画で聞く）
        "question": "deny",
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
        "question": "deny",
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
) -> Value {
    let permission = permission(webfetch);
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
        provider.insert(
            p.id.clone(),
            json!({ "options": { "baseURL": p.base_url, "apiKey": p.api_key }, "models": models }),
        );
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
        // 全体の規則も同じにして、既定の build などのエージェントでも緩くならないようにする
        "permission": permission.clone(),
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
        let p = permission("ask");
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
        let c = opencode_config(&links, DEFAULT_MODEL, &[], "ask", &[]);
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
        assert_eq!(c["agent"]["altair"]["permission"], c["permission"]);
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
        let c = opencode_config(&links, DEFAULT_MODEL, &[], "ask", &[]);
        assert_eq!(c["enabled_providers"], json!(["deepseek"]));
        assert!(c["provider"]["local"].is_null());
        let c = opencode_config(
            &links,
            DEFAULT_MODEL,
            &[],
            "ask",
            &[("altair-qwen3_8b:32k".into(), 32_768)],
        );
        assert_eq!(c["enabled_providers"], json!(["deepseek", "local"]));
        let m = &c["provider"]["local"]["models"]["altair-qwen3_8b:32k"]["limit"];
        assert_eq!(m["context"], 32_768);
        assert_eq!(m["output"], LOCAL_OUTPUT_LIMIT);
        assert_eq!(c["provider"]["local"]["options"]["apiKey"], "token");
    }
}
