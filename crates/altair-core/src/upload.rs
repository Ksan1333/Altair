//! 会話に付ける画像と PDF（2026-12-03 ユーザーの希望「画像・PDF を読む」）。
//! - 画像（PNG・JPEG・WebP・GIF）は DB に置き、ひとことの文には `<image id="…" name="…"/>` の印だけを残す。
//!   モデルへは、新しいものから [`IMAGES_SENT`] 枚までを中身ごと渡す。DeepSeek は画像を読めないので、
//!   画像のある回は画像を読めるモデル（[`VISION_MODEL`]）に頼む
//! - PDF は、この PC の中で文字を取り出して、文字のファイルとして付ける（スキャンした画像だけの PDF は読めない）
//!
//! 何のファイルかは、名前でなく中身の頭で決める

/// 画像を読めるモデル（Kimi。OpenAI と同じ形の `image_url` を受ける）
pub const VISION_MODEL: &str = "moonshotai/kimi-k3.1-pro";
/// 1 枚の大きさ・PDF の大きさ（バイト）
pub const IMAGE_MAX: usize = 5 * 1024 * 1024;
pub const PDF_MAX: usize = 20 * 1024 * 1024;
/// モデルへ中身ごと渡す画像の数（新しいものから。古いものは名前だけ）
pub const IMAGES_SENT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 画像（MIME）
    Image(&'static str),
    Pdf,
}

/// 中身の頭から、何のファイルかを決める
pub fn sniff(b: &[u8]) -> Option<Kind> {
    if b.starts_with(b"%PDF-") {
        Some(Kind::Pdf)
    } else if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(Kind::Image("image/png"))
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind::Image("image/jpeg"))
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(Kind::Image("image/webp"))
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(Kind::Image("image/gif"))
    } else {
        None
    }
}

/// PDF から文字を取り出す。壊れた PDF で止まらないよう、取り出しの中の panic も失敗として返す
pub fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    let got = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    let text = match got {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => return Err(format!("PDF を読めませんでした（{e}）")),
        Err(_) => {
            return Err(
                "PDF を読めませんでした（中身が壊れているか、対応していない形です）".into(),
            );
        }
    };
    // 行末の空白と、3 行以上続く空行を詰める
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim().replace('\0', "");
    if out.chars().filter(|c| !c.is_whitespace()).count() < 20 {
        return Err("この PDF から文字を取り出せませんでした（スキャンした画像だけの PDF は読めません。ページを画像にして付けてください）".into());
    }
    Ok(out)
}

/// 名前を、印の中に書ける形にする
pub fn clean_name(name: &str) -> String {
    let n: String = name
        .chars()
        .filter(|c| !c.is_control() && !"\"<>".contains(*c))
        .take(120)
        .collect();
    let n = n.trim();
    if n.is_empty() {
        "画像".into()
    } else {
        n.to_string()
    }
}

/// ひとことの文に残す印
pub fn marker(id: &str, name: &str) -> String {
    format!("<image id=\"{id}\" name=\"{}\"/>", clean_name(name))
}

/// 文を、印（id・名前）とそれ以外に分ける。`None` は文、`Some` は画像
pub fn parts(text: &str) -> Vec<(String, Option<(String, String)>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("<image id=\"") {
        let after = &rest[at + "<image id=\"".len()..];
        let parsed = after.split_once("\" name=\"").and_then(|(id, tail)| {
            let (name, tail) = tail.split_once("\"/>")?;
            let ok = !id.is_empty()
                && id.len() <= 40
                && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                && !name.contains('\n');
            ok.then(|| (id.to_string(), name.to_string(), tail))
        });
        match parsed {
            Some((id, name, tail)) => {
                if at > 0 {
                    out.push((rest[..at].to_string(), None));
                }
                out.push((String::new(), Some((id, name))));
                rest = tail;
            }
            None => {
                // 印の形でなければ、そのまま文にする
                let cut = at + "<image id=\"".len();
                out.push((rest[..cut].to_string(), None));
                rest = &rest[cut..];
            }
        }
    }
    if !rest.is_empty() {
        out.push((rest.to_string(), None));
    }
    out
}

/// 印を「［画像：名前］」に替えた文（中身を渡さない画像・題名・読み上げ用）
pub fn plain(text: &str) -> String {
    if !text.contains("<image id=\"") {
        return text.to_string();
    }
    let s: String = parts(text)
        .into_iter()
        .map(|(t, img)| img.map_or(t, |(_, name)| format!("［画像：{name}］")))
        .collect();
    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 中身の頭で種類を決める() {
        assert_eq!(sniff(b"%PDF-1.7\n"), Some(Kind::Pdf));
        assert_eq!(
            sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
            Some(Kind::Image("image/png"))
        );
        assert_eq!(
            sniff(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(Kind::Image("image/jpeg"))
        );
        assert_eq!(
            sniff(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(Kind::Image("image/webp"))
        );
        assert_eq!(sniff(b"GIF89a"), Some(Kind::Image("image/gif")));
        // SVG や実行ファイルは受けない
        assert_eq!(sniff(b"<svg xmlns"), None);
        assert_eq!(sniff(b"MZ\x90"), None);
    }

    #[test]
    fn 印を分ける_替える() {
        let m = marker("01a2-3b", "画面\"<の>写真.png");
        assert_eq!(m, "<image id=\"01a2-3b\" name=\"画面の写真.png\"/>");
        let text = format!("これは何？\n\n{m}\nと <image id=\"x y\" name=\"だめ\"/>");
        let p = parts(&text);
        assert_eq!(p[0], ("これは何？\n\n".to_string(), None));
        assert_eq!(
            p[1].1,
            Some(("01a2-3b".to_string(), "画面の写真.png".to_string()))
        );
        assert!(
            p.iter().filter(|x| x.1.is_some()).count() == 1,
            "id が変な印は画像にしない"
        );
        assert!(plain(&text).starts_with("これは何？\n\n［画像：画面の写真.png］"));
        assert_eq!(plain("ふつうの文"), "ふつうの文");
    }

    #[test]
    fn 壊れた_pdf_は理由を返す() {
        assert!(
            pdf_text(
                b"%PDF-1.7
broken"
            )
            .is_err()
        );
    }
}
