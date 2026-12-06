//! 通信ポリシー（SPEC §3.3）。
//!
//! 通信はすべて Rust 側で行うため、Tauri の capabilities では宛先を縛れない。
//! そこで、外へ出る口をここの 2 つのクライアントに限り、宛先を検査する。
//! - 推論エンジン: ループバックのみ。プロキシとリダイレクトを使わない（会話が外へ出ないように）
//! - Hugging Face: huggingface.co のみ。別のホストへのリダイレクトは追わない

use std::{net::IpAddr, sync::OnceLock, time::Duration};

use reqwest::{Client, Url, redirect};

use crate::{Error, Result};

pub const HF_HOST: &str = "huggingface.co";

/// ループバックの URL か確かめて、解釈した結果を返す。
pub fn ensure_local(url: &str) -> Result<Url> {
    let parsed = Url::parse(url.trim()).map_err(|_| Error::Invalid(format!("URL の形式が正しくありません: {url}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::Policy(url.to_string()));
    }
    let local = match parsed.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
        None => false,
    };
    if !local {
        return Err(Error::Policy(format!(
            "{url}（推論エンジンは localhost / 127.0.0.1 のみ指定できます）"
        )));
    }
    Ok(parsed)
}

/// 推論エンジン用のクライアント。応答の待ち時間に上限を設けない（モデルの読み込みに数分かかる）。
pub fn engine_client() -> Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(redirect::Policy::none())
                .connect_timeout(Duration::from_secs(5))
                .build()
                .expect("HTTP クライアントを作れませんでした")
        })
        .clone()
}

/// Hugging Face 用のクライアント。
pub fn hf_client() -> Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() < 5 && attempt.url().host_str() == Some(HF_HOST) {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP クライアントを作れませんでした")
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ループバックだけを通す() {
        for ok in ["http://127.0.0.1:11434", "http://localhost:8080/", "http://LOCALHOST", "http://[::1]:11434", "http://127.0.0.2:1"] {
            assert!(ensure_local(ok).is_ok(), "{ok}");
        }
        for ng in [
            "http://192.168.1.10:11434",
            "http://example.com",
            "http://localhost.example.com",
            "http://localhost@example.com",
            "http://127.0.0.1.example.com",
            "file:///etc/passwd",
            "ftp://localhost",
            "not a url",
        ] {
            assert!(ensure_local(ng).is_err(), "{ng}");
        }
    }
}
