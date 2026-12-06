//! ストリームの切れ目の処理。TCP の塊は行や UTF-8 の途中で切れるので、バイトのまま行に分ける。

#[derive(Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    /// 受け取ったバイト列を足し、完成した行を返す（改行は除く）
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let rest = self.buf.split_off(pos + 1);
            let line = std::mem::replace(&mut self.buf, rest);
            let text = String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string();
            if !text.is_empty() {
                lines.push(text);
            }
        }
        lines
    }

    /// 改行なしで終わった最後の行
    pub fn finish(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.buf);
        let text = String::from_utf8_lossy(&line).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 行の途中で切れても復元する() {
        let mut b = LineBuffer::default();
        assert!(b.push(b"ab").is_empty());
        assert_eq!(b.push(b"c\r\nde\n\nf"), vec!["abc", "de"]);
        assert_eq!(b.finish().as_deref(), Some("f"));
        assert_eq!(b.finish(), None);
    }

    #[test]
    fn 日本語の途中で切れても文字化けしない() {
        let bytes = "日本語\n".as_bytes();
        let mut b = LineBuffer::default();
        assert!(b.push(&bytes[..4]).is_empty());
        assert_eq!(b.push(&bytes[4..]), vec!["日本語"]);
    }
}
