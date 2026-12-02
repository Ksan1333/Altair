//! ほかのアプリが音を出しているかを見る（2026-12-01 ユーザーの希望「BGM は、ほかのアプリが音を出したら止めて」）。
//! 既定のスピーカーの音の場（WASAPI のセッション）を 0.7 秒ごとに見て、Altair とその子（WebView2）でない
//! アプリが音を出していれば、窓に `altair:otheraudio`（true）を知らせる。音が 3 秒止まったら false を知らせる。
//! 音の中身は読まない（音の大きさの目安だけを見る）。

use std::collections::HashSet;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

/// 見張りを始める（窓がなければ知らせない）
pub fn watch(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        #[cfg(windows)]
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let mut playing = false;
        let mut last_heard = Instant::now() - Duration::from_secs(60);
        let mut failed = false;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let now_on = match others_playing() {
                Ok(x) => {
                    failed = false;
                    x
                }
                Err(e) => {
                    if !failed {
                        tracing::warn!("ほかのアプリの音を見られません: {e}");
                        failed = true;
                    }
                    false
                }
            };
            if now_on {
                last_heard = Instant::now();
            }
            // 鳴り始めはすぐ、止んだのは 3 秒待ってから（曲の間・動画の一時停止で BGM が出たり止んだりしないように）
            let next = now_on || last_heard.elapsed() < Duration::from_secs(3);
            if next != playing {
                playing = next;
                if let Some(w) = app.get_webview_window(crate::webview_data::MAIN) {
                    let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('altair:otheraudio',{{detail:{playing}}}))"));
                }
            }
        }
    });
}

/// 自分（Altair）とその子孫のプロセスの番号
#[cfg(windows)]
fn own_pids() -> HashSet<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let me = std::process::id();
    let mut own = HashSet::from([me]);
    let mut pairs = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return own;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                pairs.push((e.th32ProcessID, e.th32ParentProcessID));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    // 子・孫・…を広げる
    loop {
        let before = own.len();
        for &(pid, parent) in &pairs {
            if own.contains(&parent) {
                own.insert(pid);
            }
        }
        if own.len() == before {
            break;
        }
    }
    own
}

#[cfg(windows)]
fn others_playing() -> Result<bool, String> {
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::core::Interface;
    let own = own_pids();
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        // スピーカーがなければ、鳴っていないとみなす
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return Ok(false);
        };
        let mgr: IAudioSessionManager2 =
            dev.Activate(CLSCTX_ALL, None).map_err(|e| e.to_string())?;
        let list = mgr.GetSessionEnumerator().map_err(|e| e.to_string())?;
        let n = list.GetCount().map_err(|e| e.to_string())?;
        for i in 0..n {
            let Ok(ctl) = list.GetSession(i) else {
                continue;
            };
            if ctl
                .GetState()
                .map(|s| s != AudioSessionStateActive)
                .unwrap_or(true)
            {
                continue;
            }
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            // Windows の効果音は数えない
            if ctl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if pid == 0 || own.contains(&pid) {
                continue;
            }
            let Ok(meter) = ctl.cast::<IAudioMeterInformation>() else {
                continue;
            };
            if meter.GetPeakValue().unwrap_or(0.0) > 0.001 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(not(windows))]
fn others_playing() -> Result<bool, String> {
    Ok(false)
}
