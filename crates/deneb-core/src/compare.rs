//! 比較の実行方式（F-CMP-02）。2 つのモデルが同時に載らないなら逐次で動かす。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    Parallel,
    Sequential,
}

/// 2 モデルの必要量の合計が、使える VRAM に収まるなら同時に動かす。
/// `available` は「いま空いている量 + Ollama がすでに載せている量」。
/// 分からなければ安全側（逐次）にする。
pub fn plan(left_need: u64, right_need: u64, available: Option<u64>) -> RunMode {
    match available {
        Some(v) if left_need.saturating_add(right_need) <= v => RunMode::Parallel,
        _ => RunMode::Sequential,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 収まるときだけ同時に動かす() {
        assert_eq!(plan(4, 6, Some(10)), RunMode::Parallel);
        assert_eq!(plan(5, 6, Some(10)), RunMode::Sequential);
        assert_eq!(plan(1, 1, None), RunMode::Sequential);
        assert_eq!(plan(u64::MAX, u64::MAX, Some(u64::MAX - 1)), RunMode::Sequential);
    }
}
