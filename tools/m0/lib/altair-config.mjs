// Altair が OpenCode に渡す設定（OpenCode 1.19.6 の V1 の形）。
// 仕様書 6 章の「コード編集の依頼」の権限の表を、そのまま規則にする。
// 1.19.6 の規則は「後に書いたものが勝つ」ので、"*" を先に、断るものを最後に置く。

/** git の読み書きのうち、worktree の中で許すもの（push・tag はしない） */
const GIT_ALLOW = ["git status", "git diff", "git log", "git show", "git add", "git commit", "git restore", "git rev-parse"];
/** どんなときも断るもの（共通ルール・仕様書 11 章） */
const ALWAYS_DENY = ["git push", "git tag", "gh release", "gh workflow", "gh run", "gh api"];
/**
 * 書かせない場所：.git（worktree では .git はファイルで、本当の置き場を指す）と、その中（フック・設定）。
 * M0 の比べで、DeepSeek が .git/hooks/pre-commit にコマンドを書き、許した git commit から動かしたため。
 * OpenCode 1.19.6 は edit・write のパスを worktree からの相対（Windows では \ のまま）で比べ、規則の照合で
 * \ を / にそろえ、大文字・小文字を区別せず、* は / も含めて何にでも合う。下の層の .git も断る。
 */
const EDIT_DENY = [".git", ".git/*", "*/.git", "*/.git/*"];

/**
 * @param {object} o
 * @param {string[]} [o.allowCommands] 登録した確認のコマンドなど（例："npm run check"）
 * @param {"ask"|"allow"|"deny"} [o.webfetch] 既定は聞く
 */
export function altairPermission({ allowCommands = [], webfetch = "ask" } = {}) {
  const bash = { "*": "ask" };
  for (const c of [...GIT_ALLOW, ...allowCommands]) {
    bash[c] = "allow";
    bash[`${c} *`] = "allow";
  }
  for (const c of ALWAYS_DENY) {
    bash[c] = "deny";
    bash[`${c} *`] = "deny";
  }
  const edit = { "*": "allow" };
  for (const p of EDIT_DENY) edit[p] = "deny";
  return {
    read: "allow",
    edit,
    glob: "allow",
    grep: "allow",
    list: "allow",
    todowrite: "allow",
    // worktree の外のファイルは断る
    external_directory: "deny",
    webfetch,
    websearch: "deny",
    // 子のエージェントは Altair の規則を引き継がないことがあるので、使わせない
    task: "deny",
    skill: "deny",
    // 聞き返しの道具は Altair の画面にまだないので使わせない（計画で聞く）
    question: "deny",
    // 同じ呼び出しのくり返しは止めて聞く
    doom_loop: "ask",
    bash,
  };
}

/**
 * OpenCode の設定全体。鍵は {env:...} で読ませ、ファイルには書かない。
 * @param {object} o
 * @param {Record<string, object>} o.providers  provider の設定（baseURL など）
 * @param {string} o.model  "provider/model"
 * @param {string[]} [o.instructions]  全体の指示のファイル
 * @param {string[]} [o.allowCommands]
 * @param {string[]} [o.enabledProviders]
 */
export function altairOpenCodeConfig({ providers, model, smallModel, instructions = [], allowCommands = [], enabledProviders, webfetch }) {
  const permission = altairPermission({ allowCommands, webfetch });
  return {
    $schema: "https://opencode.ai/config.json",
    autoupdate: false,
    share: "disabled",
    // 差分は Altair が git で出すので、OpenCode に写し（snapshot）を作らせない。OpenCode の差分は、snapshot を入れて
    // 利用者の発言の ID（messageID）を付けたときだけ出る（M0。probe-followup.mjs）
    snapshot: false,
    model,
    small_model: smallModel ?? model,
    default_agent: "altair",
    ...(enabledProviders ? { enabled_providers: enabledProviders } : {}),
    instructions,
    provider: providers,
    // 全体の規則も同じにして、既定の build などのエージェントでも緩くならないようにする
    permission,
    agent: {
      altair: {
        description: "Altair から頼まれた作業（作業用の worktree の中だけ）",
        mode: "primary",
        permission,
      },
    },
  };
}
