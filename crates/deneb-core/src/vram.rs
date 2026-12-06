//! VRAM 適合判定（SPEC §7）。

use serde::{Deserialize, Serialize};

const OVERHEAD: u64 = 1024 * 1024 * 1024;

/// KV キャッシュの計算に使う GGUF のメタデータ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvMeta {
    pub n_layers: u64,
    pub n_kv_heads: u64,
    pub head_dim: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// 快適
    Comfortable,
    /// ぎりぎり
    Tight,
    /// CPU 併用
    CpuMix,
    /// 不可
    Impossible,
    /// VRAM 容量が分からず判定できない
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VramEstimate {
    pub required_bytes: u64,
    pub file_bytes: u64,
    pub kv_bytes: u64,
    /// メタデータから計算できたか（false ならファイルサイズからの概算）
    pub from_metadata: bool,
    pub n_ctx: u64,
    pub vram_bytes: Option<u64>,
    pub ram_free_bytes: Option<u64>,
    pub fit: Fit,
    pub message: String,
}

/// KV キャッシュ(byte) = 2 × n_layers × n_ctx × n_kv_heads × head_dim × 2(fp16)
pub fn kv_cache_bytes(meta: KvMeta, n_ctx: u64) -> u64 {
    2u64.saturating_mul(meta.n_layers)
        .saturating_mul(n_ctx)
        .saturating_mul(meta.n_kv_heads)
        .saturating_mul(meta.head_dim)
        .saturating_mul(2)
}

/// 必要 VRAM を推定する。戻り値は (必要量, KV キャッシュ)。
/// メタデータがなければ「ファイルサイズ × 1.2 + 1.0GB」で概算する。
pub fn required_bytes(file_bytes: u64, meta: Option<KvMeta>, n_ctx: u64) -> (u64, u64) {
    match meta {
        Some(m) => {
            let kv = kv_cache_bytes(m, n_ctx);
            (file_bytes.saturating_add(kv).saturating_add(OVERHEAD), kv)
        }
        None => (((file_bytes as f64) * 1.2) as u64 + OVERHEAD, 0),
    }
}

/// 判定基準（SPEC §7.2）
pub fn judge(required: u64, vram: Option<u64>, ram_free: Option<u64>) -> Fit {
    let Some(vram) = vram.filter(|v| *v > 0) else {
        return Fit::Unknown;
    };
    let ratio = required as f64 / vram as f64;
    if ratio <= 0.85 {
        Fit::Comfortable
    } else if ratio <= 1.0 {
        Fit::Tight
    } else if ratio <= 1.0 + (ram_free.unwrap_or(0) as f64 / vram as f64) * 0.5 {
        Fit::CpuMix
    } else {
        Fit::Impossible
    }
}

pub fn fit_message(fit: Fit) -> &'static str {
    match fit {
        Fit::Comfortable => "快適に動きます",
        Fit::Tight => "ぎりぎりです。コンテキスト長を短くすると余裕ができます",
        Fit::CpuMix => "VRAM に載りきらず CPU と併用します。速度が大幅に落ちます",
        Fit::Impossible => "VRAM と空きメモリの合計が足りず、動かせません",
        Fit::Unknown => "VRAM の容量が分からないため判定できません。設定で入力してください",
    }
}

pub fn estimate(file_bytes: u64, meta: Option<KvMeta>, n_ctx: u64, vram: Option<u64>, ram_free: Option<u64>) -> VramEstimate {
    let (required, kv) = required_bytes(file_bytes, meta, n_ctx);
    let fit = judge(required, vram, ram_free);
    VramEstimate {
        required_bytes: required,
        file_bytes,
        kv_bytes: kv,
        from_metadata: meta.is_some(),
        n_ctx,
        vram_bytes: vram,
        ram_free_bytes: ram_free,
        fit,
        message: fit_message(fit).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn kvキャッシュは仕様の式どおり() {
        let m = KvMeta { n_layers: 32, n_kv_heads: 4, head_dim: 256 };
        assert_eq!(kv_cache_bytes(m, 8192), 2 * 32 * 8192 * 4 * 256 * 2);
    }

    #[test]
    fn 必要量はファイルとkvと固定オーバーヘッドの和() {
        let m = KvMeta { n_layers: 10, n_kv_heads: 2, head_dim: 100 };
        let (req, kv) = required_bytes(5 * GB, Some(m), 1000);
        assert_eq!(kv, 2 * 10 * 1000 * 2 * 100 * 2);
        assert_eq!(req, 5 * GB + kv + GB);
    }

    #[test]
    fn メタデータがなければ概算する() {
        let (req, kv) = required_bytes(10 * GB, None, 8192);
        assert_eq!(kv, 0);
        assert_eq!(req, 12 * GB + GB);
    }

    #[test]
    fn 判定の境界() {
        let v = Some(100 * GB);
        assert_eq!(judge(85 * GB, v, None), Fit::Comfortable);
        assert_eq!(judge(85 * GB + 1, v, None), Fit::Tight);
        assert_eq!(judge(100 * GB, v, None), Fit::Tight);
        // RAM 空き 40GB → 1.0 + 0.4 × 0.5 = 1.2 まで CPU 併用
        assert_eq!(judge(120 * GB, v, Some(40 * GB)), Fit::CpuMix);
        assert_eq!(judge(121 * GB, v, Some(40 * GB)), Fit::Impossible);
        assert_eq!(judge(101 * GB, v, None), Fit::Impossible);
    }

    #[test]
    fn vramが不明なら判定しない() {
        assert_eq!(judge(GB, None, Some(GB)), Fit::Unknown);
        assert_eq!(judge(GB, Some(0), Some(GB)), Fit::Unknown);
        assert_eq!(estimate(GB, None, 1, None, None).fit, Fit::Unknown);
    }
}
