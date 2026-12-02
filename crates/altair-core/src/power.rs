//! 作業中は PC をスリープさせない（仕様書 7 章・14 章。M2-2）。
//! `SetThreadExecutionState` はスレッドごとの決まりなので、決まったスレッドを 1 つ作り、そこで入れ切りする。
//! 画面は消えてよい（ES_DISPLAY_REQUIRED は付けない）。スレッドが終わると Windows が決まりを戻す。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 作業があるか（見張りが入れ、決まったスレッドが読む）
#[derive(Clone, Default)]
pub struct KeepAwake(Arc<AtomicBool>);

impl KeepAwake {
    /// 決まったスレッドを始める（Windows でないときは何もしない）
    pub fn start() -> Self {
        let me = Self::default();
        let flag = me.0.clone();
        let _ = std::thread::Builder::new()
            .name("altair-keep-awake".into())
            .spawn(move || {
                let mut on = false;
                // 持ち主（KeepAwake）がすべてなくなったら終わる
                while Arc::strong_count(&flag) > 1 {
                    let want = flag.load(Ordering::Relaxed);
                    if want != on {
                        set(want);
                        on = want;
                        tracing::info!(
                            "{}",
                            if on {
                                "作業があるので、PC をスリープさせません"
                            } else {
                                "作業がなくなったので、スリープの決まりを戻しました"
                            }
                        );
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                set(false);
            });
        me
    }

    pub fn set_busy(&self, busy: bool) {
        self.0.store(busy, Ordering::Relaxed);
    }

    pub fn busy(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(windows)]
fn set(on: bool) {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    // SAFETY: 引数は決まった旗だけ。戻り値（前の状態）は使わない
    unsafe {
        SetThreadExecutionState(if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        });
    }
}

#[cfg(not(windows))]
fn set(_on: bool) {}

/// 最後に PC を操作して（キー・マウス）からの時間（ミリ秒）。分からなければ None（テストでは常に None）
pub fn idle_ms() -> Option<u64> {
    if cfg!(test) {
        return None;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetTickCount;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: 大きさを入れた LASTINPUTINFO を渡すだけ
        if unsafe { GetLastInputInfo(&mut info) } == 0 {
            return None;
        }
        // SAFETY: 引数なし
        let now = unsafe { GetTickCount() };
        Some(u64::from(now.wrapping_sub(info.dwTime)))
    }
    #[cfg(not(windows))]
    {
        None
    }
}
