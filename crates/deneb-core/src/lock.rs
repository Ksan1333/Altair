//! 起動ロック（F-SET-05）。パスコードは Argon2 のハッシュだけを保存する。
//!
//! これは画面の鍵で、DB の暗号化ではない（ファイルを直接開けば読める）。設定画面にもそう書いている。

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};

use crate::{Error, Result, db::Store};

const KEY: &str = "lock_hash";

impl Store {
    pub fn lock_enabled(&self) -> Result<bool> {
        Ok(self.get_raw(KEY)?.is_some())
    }

    /// パスコードを設定する。すでにあれば現在のパスコードが要る
    pub fn lock_set(&self, current: Option<&str>, new_code: &str) -> Result<()> {
        if new_code.chars().count() < 4 {
            return Err(Error::Invalid("パスコードは 4 文字以上にしてください".into()));
        }
        if self.lock_enabled()? && !self.lock_verify(current.unwrap_or(""))? {
            return Err(Error::Invalid("現在のパスコードが違います".into()));
        }
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(new_code.as_bytes(), &salt)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        self.set_raw(KEY, &hash.to_string())
    }

    /// パスコードが合っているか。ロックがなければ常に true
    pub fn lock_verify(&self, code: &str) -> Result<bool> {
        let Some(stored) = self.get_raw(KEY)? else {
            return Ok(true);
        };
        let hash = PasswordHash::new(&stored).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(Argon2::default().verify_password(code.as_bytes(), &hash).is_ok())
    }

    pub fn lock_clear(&self, current: &str) -> Result<()> {
        if !self.lock_verify(current)? {
            return Err(Error::Invalid("パスコードが違います".into()));
        }
        self.delete_raw(KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 設定と確認と解除() {
        let s = Store::open_in_memory().unwrap();
        assert!(!s.lock_enabled().unwrap());
        assert!(s.lock_verify("何でも").unwrap());
        assert!(s.lock_set(None, "123").is_err(), "短すぎる");

        s.lock_set(None, "1234").unwrap();
        assert!(s.lock_enabled().unwrap());
        assert!(s.lock_verify("1234").unwrap());
        assert!(!s.lock_verify("0000").unwrap());
        assert!(!s.get_raw("lock_hash").unwrap().unwrap().contains("1234"), "平文で保存しない");

        assert!(s.lock_set(Some("違う"), "5678").is_err());
        s.lock_set(Some("1234"), "5678").unwrap();
        assert!(s.lock_verify("5678").unwrap());

        assert!(s.lock_clear("1234").is_err());
        s.lock_clear("5678").unwrap();
        assert!(!s.lock_enabled().unwrap());
    }
}
