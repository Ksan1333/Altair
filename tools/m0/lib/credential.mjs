// Windows の資格情報マネージャーから、汎用の資格情報（altair.<名前>）を読む。
// 登録は `cmdkey /generic:altair.deepseek /user:altair /pass`（鍵は聞かれてから貼る）。読むのは PowerShell の CredReadW。
// 鍵はこの関数の戻り値にだけ置き、ファイル・記録・画面には出さない。
import { spawn } from "node:child_process";

const SCRIPT = String.raw`
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AltairCred {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  private struct CREDENTIAL {
    public int Flags; public int Type; public string TargetName; public string Comment;
    public System.Runtime.InteropServices.ComTypes.FILETIME LastWritten;
    public int CredentialBlobSize; public IntPtr CredentialBlob; public int Persist;
    public int AttributeCount; public IntPtr Attributes; public string TargetAlias; public string UserName;
  }
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  private static extern bool CredReadW(string target, int type, int flags, out IntPtr cred);
  [DllImport("advapi32.dll")]
  private static extern void CredFree(IntPtr cred);
  public static string Read(string target) {
    IntPtr p;
    if (!CredReadW(target, 1, 0, out p)) return null;
    try {
      var c = (CREDENTIAL)Marshal.PtrToStructure(p, typeof(CREDENTIAL));
      var bytes = new byte[c.CredentialBlobSize];
      Marshal.Copy(c.CredentialBlob, bytes, 0, bytes.Length);
      return Convert.ToBase64String(bytes);
    } finally { CredFree(p); }
  }
}
"@
$r = [AltairCred]::Read($env:ALTAIR_CRED_TARGET)
if ($null -eq $r) { exit 3 }
[Console]::Out.Write($r)
`;

/** 資格情報の中身（バイト列）を文字にする。cmdkey と多くの道具は UTF-16LE で入れる */
export function decodeBlob(buf) {
  if (buf.length >= 2 && buf.length % 2 === 0) {
    const s = buf.toString("utf16le");
    if (!/[\u0000-\u0008\uFFFD]/.test(s) && /^[\x20-\x7E]+$/.test(s)) return s;
  }
  return buf.toString("utf8");
}

/**
 * @param {string} target 例："altair.deepseek"
 * @returns {Promise<string|null>} なければ null
 */
export function readCredential(target, { timeoutMs = 180000 } = {}) {
  if (process.platform !== "win32") return Promise.reject(new Error("資格情報マネージャーは Windows だけ"));
  const encoded = Buffer.from(SCRIPT, "utf16le").toString("base64");
  return new Promise((resolve, reject) => {
    const child = spawn("powershell.exe", ["-NoProfile", "-NonInteractive", "-EncodedCommand", encoded], {
      env: { ...process.env, ALTAIR_CRED_TARGET: target },
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (err += d));
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error("PowerShell が答えない（資格情報を読めなかった）"));
    }, timeoutMs);
    child.on("exit", (code) => {
      clearTimeout(timer);
      if (code === 3) return resolve(null);
      if (code !== 0) return reject(new Error(`資格情報を読めなかった（${code}）: ${err.slice(0, 200)}`));
      resolve(decodeBlob(Buffer.from(out.trim(), "base64")).trim());
    });
  });
}
