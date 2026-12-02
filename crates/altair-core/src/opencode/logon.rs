//! 作業用の Windows ユーザーで OpenCode を起こす（仕様書 15 章「作業用ユーザーで動かすときに変えること」・16 章「作業の隔離」）。
//!
//! - 合言葉は資格情報マネージャーの `altair.work-user`（鍵の置き場で入れる）。ここでは読んで渡すだけで、記録には出さない
//! - 環境変数は、そのユーザーのもの（`CreateEnvironmentBlock`）に Altair の決めたものを重ねる。持ち主の `USERPROFILE` などは渡さない
//! - `CreateProcessWithLogonW`（管理者の権限は要らない）で、止めた形で起こし、Job に入れてから動かす（Altair が落ちても残さない）
//! - 子の出力は、cmd のリダイレクトで作業の場所の serve.log に書かせる（別のユーザーの子とは、パイプを分け合えないため）

use super::job::Job;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::Security::{
    LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LogonUserW,
};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessWithLogonW,
    GetExitCodeProcess, LOGON_WITH_PROFILE, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// そのユーザーの環境変数（プロフィールの USERPROFILE・APPDATA・PATH など）を読む
pub fn user_env(user: &str, password: &str) -> std::io::Result<Vec<(OsString, OsString)>> {
    let (u, d, p) = (
        wide(OsStr::new(user)),
        wide(OsStr::new(".")),
        wide(OsStr::new(password)),
    );
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: 文字列はどれも 0 で終わる UTF-16。成功したら token は CloseHandle で閉じる
    if unsafe {
        LogonUserW(
            u.as_ptr(),
            d.as_ptr(),
            p.as_ptr(),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    let mut block: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: token は LogonUserW が返した有効なハンドル
    let ok = unsafe { CreateEnvironmentBlock(&mut block, token, 0) };
    // SAFETY: token はここで 1 度だけ閉じる
    unsafe { CloseHandle(token) };
    if ok == 0 || block.is_null() {
        // ログオンは通ったが、そのユーザーの環境を読めない（プロフィールの読み込みの具合で「アクセスが拒否されました」になる。
        // 2026-12-01、OpenCode を起こしたあとの確認のコマンドで起きた）。PC 全体の変数とそのユーザーのプロフィールの場所から組み立てる
        tracing::info!(
            "作業用ユーザーの環境を読めないので、組み立てます（{}）",
            std::io::Error::last_os_error()
        );
        return Ok(super::env::fallback_user_env(user, std::env::vars_os()));
    }
    // 環境の塊は「名前=値\0名前=値\0\0」の UTF-16
    let mut out = Vec::new();
    // SAFETY: block は CreateEnvironmentBlock が返した、\0\0 で終わる UTF-16 の並び。読み終えたら返す
    unsafe {
        let mut p = block as *const u16;
        loop {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            if len == 0 {
                break;
            }
            let entry = OsString::from_wide(std::slice::from_raw_parts(p, len));
            let s = entry.to_string_lossy().into_owned();
            // 「=C:=C:\」のような、= で始まる隠れた変数は飛ばす
            if let Some(i) = s[1..].find('=').map(|i| i + 1) {
                out.push((OsString::from(&s[..i]), OsString::from(&s[i + 1..])));
            }
            p = p.add(len + 1);
        }
        DestroyEnvironmentBlock(block);
    }
    Ok(out)
}

/// 環境変数を CreateProcess に渡す形（名前の順に並べ、\0\0 で終える）にする
pub fn env_block(vars: &[(OsString, OsString)]) -> Vec<u16> {
    let mut sorted: Vec<&(OsString, OsString)> = vars.iter().collect();
    sorted.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut b = Vec::new();
    for (k, v) in sorted {
        b.extend(k.encode_wide());
        b.push(u16::from(b'='));
        b.extend(v.encode_wide());
        b.push(0);
    }
    if b.is_empty() {
        b.push(0);
    }
    b.push(0);
    b
}

/// 別のユーザーで動いている子
pub struct LogonChild {
    process: HANDLE,
    pid: u32,
}

// ハンドルはどのスレッドからでも使える
unsafe impl Send for LogonChild {}
unsafe impl Sync for LogonChild {}

impl LogonChild {
    pub fn id(&self) -> u32 {
        self.pid
    }

    pub fn alive(&self) -> bool {
        // SAFETY: process は起こしたときのハンドルで、Drop まで有効
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }

    /// 終わっていれば終了コード（動いている間は None）
    pub fn exit_code(&self) -> Option<i32> {
        if self.alive() {
            return None;
        }
        let mut code = 0u32;
        // SAFETY: process は Drop まで有効。終わったプロセスの終了コードを読むだけ
        (unsafe { GetExitCodeProcess(self.process, &mut code) } != 0).then_some(code as i32)
    }

    pub fn kill(&self) {
        // SAFETY: 同上。もう終わっていれば失敗するだけ
        unsafe { TerminateProcess(self.process, 1) };
    }
}

impl Drop for LogonChild {
    fn drop(&mut self) {
        // SAFETY: 起こしたときのハンドルを 1 度だけ閉じる
        unsafe { CloseHandle(self.process) };
    }
}

/// `command_line` を `user` で起こす。止めた形で起こして Job に入れ、入れられてから動かす
pub fn spawn_as(
    user: &str,
    password: &str,
    command_line: &str,
    cwd: &Path,
    vars: &[(OsString, OsString)],
    job: Option<&Job>,
) -> std::io::Result<LogonChild> {
    let (u, d, p) = (
        wide(OsStr::new(user)),
        wide(OsStr::new(".")),
        wide(OsStr::new(password)),
    );
    let mut cmd = wide(OsStr::new(command_line));
    let dir = wide(cwd.as_os_str());
    let env = env_block(vars);
    // SAFETY: STARTUPINFOW は数とポインターだけなので 0 で埋めてから大きさを入れる
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    // SAFETY: 同上
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: 文字列と環境の塊は、この関数の間だけ生きる Vec。cmd は書き換えられてよい
    let ok = unsafe {
        CreateProcessWithLogonW(
            u.as_ptr(),
            d.as_ptr(),
            p.as_ptr(),
            LOGON_WITH_PROFILE,
            std::ptr::null(),
            cmd.as_mut_ptr(),
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            env.as_ptr().cast(),
            dir.as_ptr(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let child = LogonChild {
        process: pi.hProcess,
        pid: pi.dwProcessId,
    };
    let in_job = job.is_some_and(|j| j.assign(pi.hProcess as std::os::windows::io::RawHandle));
    if job.is_some() && !in_job {
        tracing::warn!(
            "作業用ユーザーの OpenCode を Job に入れられませんでした（Altair が落ちると残ることがあります）"
        );
    }
    // SAFETY: pi.hThread は止めて起こした最初のスレッド。動かしてから閉じる
    unsafe {
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
    }
    Ok(child)
}

/// cmd の 1 つの引数として囲む（" は使えないので断る）
pub fn quote(s: &str) -> Option<String> {
    (!s.contains('"')).then(|| format!("\"{s}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 環境の塊は名前の順で_0_0_で終わる() {
        let vars = [("b", "2"), ("A", "1")].map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let b = env_block(&vars);
        let text = String::from_utf16(&b).unwrap();
        assert_eq!(text, "A=1\0b=2\0\0");
        assert_eq!(env_block(&[]), [0, 0]);
        assert_eq!(
            quote(r"C:\a b\x.exe").as_deref(),
            Some("\"C:\\a b\\x.exe\"")
        );
        assert_eq!(quote("a\"b"), None);
    }
}
