//! Windows の資格情報マネージャー（汎用の資格情報 `altair.<名前>`）。API の鍵はここだけに置く（仕様書 11 章）。
//! 登録は `cmdkey /generic:altair.deepseek /user:altair /pass`（鍵は聞かれてから貼る）。
//! 読んだ鍵は呼んだ側に返すだけで、記録・画面・ファイルには出さない。

/// 資格情報の中身（バイト列）を文字にする。cmdkey と多くの道具は UTF-16LE で入れる
pub fn decode_blob(b: &[u8]) -> String {
    if b.len() >= 2 && b.len().is_multiple_of(2) {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        if let Ok(s) = String::from_utf16(&units)
            && s.chars().all(|c| (' '..='~').contains(&c))
        {
            return s;
        }
    }
    String::from_utf8_lossy(b).into_owned()
}

/// 汎用の資格情報を読む。なければ（空なら）None
#[cfg(windows)]
pub fn read(target: &str) -> Option<String> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };
    let name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut p: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: name は 0 で終わる UTF-16。成功したら p は CredFree で返すまで有効
    let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) };
    if ok == 0 || p.is_null() {
        return None;
    }
    // SAFETY: p は CredReadW が返した有効な CREDENTIALW。中身を写してから返す
    let text = unsafe {
        let c = &*p;
        let text = if c.CredentialBlobSize == 0 || c.CredentialBlob.is_null() {
            String::new()
        } else {
            decode_blob(std::slice::from_raw_parts(
                c.CredentialBlob,
                c.CredentialBlobSize as usize,
            ))
        };
        CredFree(p as *const _);
        text
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(not(windows))]
pub fn read(_target: &str) -> Option<String> {
    None
}

/// 汎用の資格情報を書く（この Windows ユーザーで、ログオンをまたいで残す）。中身は UTF-16LE で入れる（cmdkey と同じ）
#[cfg(windows)]
pub fn write(target: &str, secret: &str) -> std::io::Result<()> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW,
    };
    let mut name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut user: Vec<u16> = "altair".encode_utf16().chain(Some(0)).collect();
    let mut blob: Vec<u8> = secret
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let cred = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        Comment: std::ptr::null_mut(),
        // SAFETY: FILETIME は数だけの構造体なので 0 で埋めてよい（書くときは無視される）
        LastWritten: unsafe { std::mem::zeroed() },
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: std::ptr::null_mut(),
        UserName: user.as_mut_ptr(),
    };
    // SAFETY: cred の指す先は、どれもこの関数の間だけ生きる Vec
    let ok = unsafe { CredWriteW(&cred, 0) };
    // 中身の写しを残さない
    blob.iter_mut().for_each(|b| *b = 0);
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn write(_target: &str, _secret: &str) -> std::io::Result<()> {
    Err(std::io::Error::other("資格情報マネージャーは Windows だけ"))
}

/// 汎用の資格情報を消す。もともとなければ何もしない
#[cfg(windows)]
pub fn delete(target: &str) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
    let name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    // SAFETY: name は 0 で終わる UTF-16
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
        Ok(())
    } else {
        Err(e)
    }
}

#[cfg(not(windows))]
pub fn delete(_target: &str) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 中身の読み方() {
        let utf16: Vec<u8> = "sk-test-key"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert_eq!(decode_blob(&utf16), "sk-test-key");
        assert_eq!(decode_blob(b"sk-test-key"), "sk-test-key");
        // 奇数の長さや、UTF-16 として読むと記号以外になるものは UTF-8 で読む
        assert_eq!(decode_blob(b"abc"), "abc");
        assert_eq!(decode_blob("鍵".as_bytes()), "鍵");
    }

    /// 本物の資格情報マネージャーで、書いて・読んで・消す（ふだんは動かさない：`cargo test -p altair-core -- --ignored credential`）。
    /// 使うのは使い捨ての名前で、ログオンの間だけ残る形（CRED_PERSIST_SESSION）。altair.deepseek などの本物の鍵には触れない
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn credential_本物で書いて読んで消す() {
        use windows_sys::Win32::Security::Credentials::{
            CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredWriteW,
        };
        let target = format!("altair.selftest-{}", crate::new_id());
        let secret = "selftest-not-a-real-key";
        let mut name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
        let mut user: Vec<u16> = "altair".encode_utf16().chain(Some(0)).collect();
        let mut blob: Vec<u8> = secret
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        // SAFETY: すべての指す先は、この関数の間だけ生きる Vec
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_SESSION,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user.as_mut_ptr(),
        };
        assert_ne!(unsafe { CredWriteW(&cred, 0) }, 0, "書けない");
        let got = read(&target);
        let deleted = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        assert_eq!(got.as_deref(), Some(secret));
        assert_ne!(deleted, 0, "消せない");
        assert_eq!(read(&target), None, "消えていない");
        assert_eq!(read("altair.selftest-does-not-exist"), None);
    }
}
