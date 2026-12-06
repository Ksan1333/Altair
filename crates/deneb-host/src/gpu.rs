//! GPU のメモリと空き RAM の取得（F-SET-02）。
//! NVIDIA 以外の環境では何も返さないだけで動き続ける（設定の手入力を使う）。

use std::sync::OnceLock;

use nvml_wrapper::Nvml;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vram_total: u64,
    pub vram_free: u64,
}

/// 初期化に時間がかかるので、最初に要るまで読み込まない（起動時間のため）
fn nvml() -> Option<&'static Nvml> {
    static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
    NVML.get_or_init(|| Nvml::init().ok()).as_ref()
}

/// 1 枚目の GPU の値。取れなければ None
pub fn read() -> Option<GpuInfo> {
    let dev = nvml()?.device_by_index(0).ok()?;
    let mem = dev.memory_info().ok()?;
    Some(GpuInfo {
        name: dev.name().unwrap_or_default(),
        vram_total: mem.total,
        vram_free: mem.free,
    })
}

/// そのフォルダがあるドライブの空き容量。分からなければ None
pub fn disk_free(path: &std::path::Path) -> Option<u64> {
    let target = path.to_string_lossy().to_lowercase();
    sysinfo::Disks::new_with_refreshed_list()
        .iter()
        .filter(|d| target.starts_with(&d.mount_point().to_string_lossy().to_lowercase()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

pub fn ram_free() -> u64 {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.available_memory()
}
