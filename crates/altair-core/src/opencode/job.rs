//! Windows の Job。閉じると中のプロセス（OpenCode と、その子の bash・テストのコマンド）がまとめて止まる。
//! Altair が落ちても、Windows が Job の最後の参照を閉じるので、OpenCode が残らない。

use std::os::windows::io::RawHandle;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

pub struct Job(HANDLE);

// Job のハンドルは、どのスレッドからでも使える
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    /// 閉じたら中を止める Job を作る
    pub fn kill_on_close() -> Option<Self> {
        // SAFETY: 名前なしの Job を作り、作れたときだけ設定する。失敗したら閉じる
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size,
            ) == 0
            {
                CloseHandle(h);
                return None;
            }
            Some(Self(h))
        }
    }

    /// プロセスを入れる。入れられたら true
    pub fn assign(&self, process: RawHandle) -> bool {
        // SAFETY: process は動いている子のハンドル（tokio の Child が持っている間に呼ぶ）
        unsafe { AssignProcessToJobObject(self.0, process as HANDLE) != 0 }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: kill_on_close で作ったハンドルを 1 度だけ閉じる
        unsafe {
            CloseHandle(self.0);
        }
    }
}
