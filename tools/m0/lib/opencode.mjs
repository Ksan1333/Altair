// OpenCode（opencode serve）を子プロセスで起こし、V1 の API（/session など。/api の付かないもの）で話す。
// /api/... の V2 のメソッドは、M0 で V1 と比べたときのもの（1.19.6 の V2 の実行部は設定のプロバイダーを使わない）。
// 1.19.6 で確かめた形に合わせている。版を上げたら M0 の probe をもう一度回す。
import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const OPENCODE_VERSION = "1.19.6";
const here = path.dirname(fileURLToPath(import.meta.url));

export function opencodeBin() {
  const exe = process.platform === "win32" ? "opencode.exe" : "opencode";
  const bin = path.join(here, "..", "node_modules", "opencode-ai", "bin", exe);
  if (!fs.existsSync(bin)) throw new Error(`OpenCode が見つからない: ${bin}（tools/m0 で npm ci を実行する）`);
  return bin;
}

/**
 * 外への通信を止める環境変数（偽のモデルで試すとき用）。127.0.0.1 だけに届き、ほかは閉じた番号の
 * 中継に向くので失敗する。models.dev の取得も止まるので、同梱の一覧を使わせる。
 * 効くのはプロキシーの環境変数に従うもの（OpenCode・git・curl）だけで、Node の fetch などは止まらない（probe-proxy.mjs）。
 */
export const OFFLINE_ENV = {
  HTTPS_PROXY: "http://127.0.0.1:9",
  HTTP_PROXY: "http://127.0.0.1:9",
  https_proxy: "http://127.0.0.1:9",
  http_proxy: "http://127.0.0.1:9",
  NO_PROXY: "127.0.0.1,localhost",
  no_proxy: "127.0.0.1,localhost",
  OPENCODE_DISABLE_MODELS_FETCH: "1",
};

/**
 * Git for Windows の bash.exe（…\Git\bin\bash.exe。PATH を整えてから本物の bash を起こす入り口）を探す。
 * OpenCode 1.19.6 は Windows で、環境変数 SHELL がなければ pwsh → powershell → Git Bash → cmd の順に選ぶ。
 * PowerShell では `pnpm --filter @scope/pkg` の @ が別の意味（スプラット）になり、規則と比べる形が切れて、
 * 許したコマンドが断られた（M0 の比べ。docs/m0/results.md）。なので Altair は SHELL にこのパスを渡す。
 * OpenCode が自分で探すときは、PATH で最初に見つけた git.exe の 2 つ上の bin\bash.exe だけを見るので、
 * scoop の shim（scoop\shims\git.exe）や ucrt64\bin\git.exe が先にあると見つからない。
 * @returns {string|undefined}
 */
export function gitBashPath() {
  if (process.platform !== "win32") return undefined;
  const isFile = (p) => {
    try {
      return fs.statSync(p).isFile();
    } catch {
      return false;
    }
  };
  const candidates = [process.env.OPENCODE_GIT_BASH_PATH, path.join(process.env.ProgramFiles ?? "C:\\Program Files", "Git", "bin", "bash.exe")];
  let gits = [];
  try {
    gits = execFileSync("where", ["git"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], windowsHide: true }).split(/\r?\n/).filter(Boolean);
  } catch {
    // git が PATH にない
  }
  // …\Git\cmd\git.exe・…\Git\mingw64\bin\git.exe・…\Git\ucrt64\bin\git.exe から Git の入れ先を探す（usr\bin があるところ）
  for (const g of gits) {
    for (let d = path.dirname(g), i = 0; i < 3; i++, d = path.dirname(d)) {
      if (fs.existsSync(path.join(d, "usr", "bin"))) candidates.push(path.join(d, "bin", "bash.exe"));
    }
  }
  return candidates.find((p) => p && isFile(p));
}

/**
 * エージェントの git でフックを動かさない環境変数（git 2.31 からの GIT_CONFIG_COUNT。-c と同じ強さで、
 * リポジトリの .git/config より勝つ）。M0 の比べで、DeepSeek が .git/hooks/pre-commit にコマンドを書き、
 * 許した git commit から動かしたため。core.fsmonitor も、設定のコマンドを動かさないように切る。
 * 利用者が自分のリポジトリに置いたフックも、エージェントの git では動かない（確認のコマンドは Altair が動かす）。
 * @param {string} hooksDir 空のフォルダー（データの場所の中。worktree の外）
 */
export function noHooksGitEnv(hooksDir) {
  return {
    GIT_CONFIG_COUNT: "2",
    GIT_CONFIG_KEY_0: "core.hooksPath",
    GIT_CONFIG_VALUE_0: hooksDir,
    GIT_CONFIG_KEY_1: "core.fsmonitor",
    GIT_CONFIG_VALUE_1: "false",
  };
}

/** env の PATH（Windows では Path のこともある）の前に dir を足す。名前の違う PATH を 2 つ作らない */
export function prependPath(env, dir) {
  const key = Object.keys(env).find((k) => k.toUpperCase() === "PATH") ?? "PATH";
  return { ...env, [key]: env[key] ? `${dir}${path.delimiter}${env[key]}` : dir };
}

/**
 * 本物の DeepSeek・Kimi で動かすときの OpenCode の env。
 * - allowNet が false（既定）なら、プロキシーの環境変数で 127.0.0.1（中継）のほかへ出さない
 *   （OpenCode と、従う子のコマンドだけ。Node の fetch のように従わないものは止まらない）
 * - ripgrep は先に置いたもの（setup.mjs）を使わせる（OpenCode が GitHub へ取りに行かないように）
 * - リポジトリの opencode.json は読ませない（規則を緩められる・MCP を起こされるため。docs/m0/README.md の 1 章）
 */
export function realRunEnv({ dataRoot, config, rgDir, allowNet = false }) {
  if (process.platform === "win32" && !gitBashPath()) throw new Error("Git Bash（Git for Windows の bin\\bash.exe）が見つからない。OpenCode が PowerShell を使うと、許したテストのコマンドが断られる");
  const env = childEnv(dataRoot, {
    ...(allowNet ? {} : OFFLINE_ENV),
    OPENCODE_DISABLE_MODELS_FETCH: "1",
    OPENCODE_CONFIG_CONTENT: JSON.stringify(config),
    OPENCODE_DISABLE_PROJECT_CONFIG: "1",
  });
  return rgDir ? prependPath(env, rgDir) : env;
}

/**
 * 子に渡す環境変数。親の鍵らしい変数は渡さず、渡すものは extra で明示する（渡したものは OpenCode の子のコマンドからも読める）。
 * Windows では SHELL に Git Bash を渡し（起こした窓が PowerShell でも Git Bash でも同じになるように）、エージェントの git ではフックを動かさない。
 * extra に SHELL: undefined を渡すと SHELL を消す（直す前の形を試すとき。probe-shell.mjs）
 */
export function childEnv(dataRoot, extra = {}) {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (/(_API_KEY|_TOKEN|_SECRET|PASSWORD)$/i.test(k)) continue;
    if (/^(OPENCODE_|XDG_)/.test(k)) continue;
    if (/^(https?_proxy|no_proxy)$/i.test(k)) continue;
    if (/^(SHELL|GIT_CONFIG_(COUNT|KEY_\d+|VALUE_\d+|PARAMETERS))$/i.test(k)) continue;
    env[k] = v;
  }
  const hooksDir = path.join(dataRoot, "no-hooks");
  fs.mkdirSync(hooksDir, { recursive: true });
  const shell = process.platform === "win32" ? gitBashPath() : process.env.SHELL;
  return {
    ...env,
    ...(shell ? { SHELL: shell } : {}),
    ...noHooksGitEnv(hooksDir),
    // OpenCode の設定・データ・キャッシュを、この PC の全体の場所から切り離す
    XDG_CONFIG_HOME: path.join(dataRoot, "config"),
    XDG_DATA_HOME: path.join(dataRoot, "data"),
    XDG_CACHE_HOME: path.join(dataRoot, "cache"),
    XDG_STATE_HOME: path.join(dataRoot, "state"),
    OPENCODE_DISABLE_AUTOUPDATE: "1",
    // ~/.claude の CLAUDE.md・skill を読ませない（Altair が渡す指示だけにする）
    OPENCODE_DISABLE_CLAUDE_CODE: "1",
    ...extra,
  };
}

/**
 * opencode serve を起こす。ポートは 0（空いている番号）にして、起動の行から読む。
 * @returns {Promise<{url:string,password:string,client:OpenCodeClient,child:import('node:child_process').ChildProcess,stop:()=>Promise<void>,logPath:string}>}
 */
export async function startOpenCode({ dataRoot, cwd, env = {}, port = 0, logPath, timeoutMs = 60000 }) {
  fs.mkdirSync(dataRoot, { recursive: true });
  const password = randomBytes(24).toString("base64url");
  const fullEnv = childEnv(dataRoot, { ...env, OPENCODE_SERVER_PASSWORD: password });
  const log = fs.createWriteStream(logPath ?? path.join(dataRoot, "serve.log"), { flags: "a" });
  const child = spawn(opencodeBin(), ["serve", "--port", String(port), "--hostname", "127.0.0.1", "--print-logs", "--log-level", "INFO"], {
    cwd: cwd ?? dataRoot,
    env: fullEnv,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  child.stdout.pipe(log);
  child.stderr.pipe(log);
  const url = await new Promise((resolve, reject) => {
    let buf = "";
    const timer = setTimeout(() => reject(new Error("opencode serve が起動しない（serve.log を見る）")), timeoutMs);
    const onData = (chunk) => {
      buf += chunk.toString();
      const m = buf.match(/listening on (http:\/\/127\.0\.0\.1:\d+)/);
      if (m) {
        clearTimeout(timer);
        child.stdout.off("data", onData);
        resolve(m[1]);
      }
    };
    child.stdout.on("data", onData);
    child.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`opencode serve が終了した（${code}）`));
    });
  });
  const client = new OpenCodeClient(url, password);
  await client.health();
  const stop = async () => {
    if (child.exitCode !== null) return;
    child.kill();
    await new Promise((r) => {
      const t = setTimeout(r, 5000);
      child.on("exit", () => {
        clearTimeout(t);
        r();
      });
    });
    log.end();
  };
  return { url, password, client, child, stop, logPath: log.path };
}

/**
 * 出来事（V1 の GET /event?directory=…）を 1 本だけ読み、ためて、条件で待てるようにする。
 * V2 の POST /api/session/{id}/wait は 1.19.6 では 503（未実装）なので、終わりは session.idle で待つ。
 */
export class EventHub {
  constructor(client, path = "/event") {
    this.events = [];
    this.waiters = new Set();
    this.listeners = new Set();
    this.errors = [];
    this.connected = new Promise((resolve) => (this.resolveConnected = resolve));
    this.sub = client.subscribe(
      path,
      (e) => this.push(e),
      (err) => this.errors.push(String(err)),
    );
  }
  push(e) {
    e.receivedAt = Date.now();
    // V1 の出来事は properties、V2 は data に中身がある。どちらでも data で読めるようにする
    if (e.data === undefined && e.properties !== undefined) e.data = e.properties;
    this.events.push(e);
    if (e.type === "server.connected") this.resolveConnected();
    for (const l of this.listeners) l(e);
    for (const w of this.waiters) {
      if (w.pred(e)) {
        this.waiters.delete(w);
        clearTimeout(w.timer);
        w.resolve(e);
      }
    }
  }
  on(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  /** これから来る出来事のうち、pred に合う最初のもの */
  waitFor(pred, timeoutMs = 120000, label = "event") {
    return new Promise((resolve, reject) => {
      const w = { pred, resolve };
      w.timer = setTimeout(() => {
        this.waiters.delete(w);
        reject(new Error(`待ちきれなかった: ${label}`));
      }, timeoutMs);
      this.waiters.add(w);
    });
  }
  waitIdle(sessionID, timeoutMs) {
    return this.waitFor((e) => e.type === "session.idle" && e.data?.sessionID === sessionID, timeoutMs, `session.idle ${sessionID}`);
  }
  close() {
    this.sub.abort();
  }
}

export class OpenCodeError extends Error {
  constructor(status, method, p, body) {
    super(`${method} ${p} → ${status}: ${body.slice(0, 500)}`);
    this.status = status;
    this.body = body;
  }
}

export class OpenCodeClient {
  constructor(baseUrl, password) {
    this.base = baseUrl;
    this.auth = "Basic " + Buffer.from(`opencode:${password}`).toString("base64");
  }

  async req(method, p, { query, body, signal } = {}) {
    const u = new URL(p, this.base);
    for (const [k, v] of Object.entries(query ?? {})) if (v !== undefined) u.searchParams.set(k, String(v));
    const res = await fetch(u, {
      method,
      headers: { authorization: this.auth, ...(body !== undefined ? { "content-type": "application/json" } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal,
    });
    const text = await res.text();
    if (!res.ok) throw new OpenCodeError(res.status, method, p, text);
    if (!text) return null;
    return res.headers.get("content-type")?.includes("json") ? JSON.parse(text) : text;
  }

  health() {
    return this.req("GET", "/api/health");
  }
  /** 作業ごとのフォルダー（worktree）は location.directory で指す */
  createSession({ agent, model, directory }) {
    return this.req("POST", "/api/session", { body: { agent, model, location: { directory } } }).then((r) => r.data);
  }
  session(id) {
    return this.req("GET", `/api/session/${id}`).then((r) => r.data);
  }
  /** 並んだら返る（終わるのは待たない） */
  prompt(id, text, { delivery } = {}) {
    return this.req("POST", `/api/session/${id}/prompt`, { body: { prompt: { text }, ...(delivery ? { delivery } : {}) } }).then((r) => r.data);
  }
  wait(id, { signal } = {}) {
    return this.req("POST", `/api/session/${id}/wait`, { signal });
  }
  interrupt(id) {
    return this.req("POST", `/api/session/${id}/interrupt`);
  }
  permissions(id) {
    return this.req("GET", `/api/session/${id}/permission`).then((r) => r.data);
  }
  /** reply: "once" | "always" | "reject" */
  replyPermission(id, requestID, reply, message) {
    return this.req("POST", `/api/session/${id}/permission/${requestID}/reply`, { body: { reply, ...(message ? { message } : {}) } });
  }
  messages(id) {
    return this.req("GET", `/api/session/${id}/message`, { query: { order: "asc", limit: 200 } });
  }
  agents(directory) {
    return this.req("GET", "/api/agent", { query: directory ? { "location[directory]": directory } : {} });
  }
  savedPermissions(directory) {
    return this.req("GET", "/api/permission/saved", { query: directory ? { "location[directory]": directory } : {} });
  }
  // ---- V1（/session など）。1.19.6 の V2 は設定のプロバイダーを使えないので、Altair は V1 を使う ----
  /** 作業のフォルダーは ?directory= で指す。permission は作業ごとの規則（PermissionRule[]） */
  createSessionV1({ directory, agent, model, title, permission }) {
    return this.req("POST", "/session", { query: { directory }, body: { ...(title ? { title } : {}), ...(agent ? { agent } : {}), ...(model ? { model } : {}), ...(permission ? { permission } : {}) } });
  }
  sessionV1(id, directory) {
    return this.req("GET", `/session/${id}`, { query: { directory } });
  }
  /** 受け付けたら 204 で返る。model は { providerID, modelID } */
  promptAsyncV1(id, directory, { text, agent, model, system }) {
    return this.req("POST", `/session/${id}/prompt_async`, {
      query: { directory },
      body: { parts: [{ type: "text", text }], ...(agent ? { agent } : {}), ...(model ? { model } : {}), ...(system ? { system } : {}) },
    });
  }
  abortV1(id, directory) {
    return this.req("POST", `/session/${id}/abort`, { query: { directory } });
  }
  permissionsV1(directory) {
    return this.req("GET", "/permission", { query: { directory } });
  }
  /** reply: "once" | "always" | "reject" */
  replyPermissionV1(requestID, directory, reply, message) {
    return this.req("POST", `/permission/${requestID}/reply`, { query: { directory }, body: { reply, ...(message ? { message } : {}) } });
  }
  messagesV1(id, directory) {
    return this.req("GET", `/session/${id}/message`, { query: { directory } });
  }
  /** V1 の diff（V2 にはまだない）。directory は作業のフォルダー */
  diffV1(id, directory, messageID) {
    return this.req("GET", `/session/${id}/diff`, { query: { directory, ...(messageID ? { messageID } : {}) } });
  }
  vcsDiff(directory) {
    return this.req("GET", "/vcs/diff", { query: { directory } });
  }

  /**
   * SSE を読む。onEvent(event) を出来事ごとに呼ぶ。止めるときは返した abort() を呼ぶ。
   * path は "/api/event" か "/api/session/{id}/event?after=..."
   */
  subscribe(p, onEvent, onError) {
    const controller = new AbortController();
    const done = (async () => {
      const res = await fetch(new URL(p, this.base), { headers: { authorization: this.auth, accept: "text/event-stream" }, signal: controller.signal });
      if (!res.ok) throw new OpenCodeError(res.status, "GET", p, await res.text());
      const decoder = new TextDecoder();
      let buf = "";
      let fields = { data: [] };
      for await (const chunk of res.body) {
        buf += decoder.decode(chunk, { stream: true });
        let nl;
        while ((nl = buf.indexOf("\n")) >= 0) {
          const line = buf.slice(0, nl).replace(/\r$/, "");
          buf = buf.slice(nl + 1);
          if (line === "") {
            if (fields.data.length) {
              const data = fields.data.join("\n");
              let parsed;
              try {
                parsed = JSON.parse(data);
              } catch {
                parsed = { raw: data };
              }
              onEvent({ sseEvent: fields.event, sseId: fields.id, ...parsed });
            }
            fields = { data: [] };
          } else if (line.startsWith("data:")) fields.data.push(line.slice(5).replace(/^ /, ""));
          else if (line.startsWith("event:")) fields.event = line.slice(6).trim();
          else if (line.startsWith("id:")) fields.id = line.slice(3).trim();
        }
      }
    })().catch((e) => {
      if (e.name !== "AbortError" && onError) onError(e);
    });
    return { abort: () => controller.abort(), done };
  }
}
