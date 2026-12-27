//! The per-user key behind pane tokens (`hivetty_core::auth`): random, created once, stored
//! encrypted for this Windows user in `<data>\pipe.key`.

use std::sync::OnceLock;

pub fn key() -> &'static [u8] {
    static KEY: OnceLock<Vec<u8>> = OnceLock::new();
    KEY.get_or_init(|| {
        let path = crate::config::data_dir().join("pipe.key");
        if let Some(k) = std::fs::read(&path).ok().and_then(|b| crate::chromium::dpapi_unprotect(&b)).filter(|k| k.len() == 32) {
            return k;
        }
        let k = hivetty_core::auth::new_key();
        let saved = crate::chromium::dpapi_protect(&k).ok_or_else(|| "encrypting failed".to_string()).and_then(|b| crate::config::write_atomic(&path, &b).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            hivetty_core::logln!("hivetty: couldn't save {}: {e}; shells kept running won't reattach after a restart", path.display());
        }
        k
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn dpapi_roundtrip() {
        let k = hivetty_core::auth::new_key();
        let b = crate::chromium::dpapi_protect(&k).unwrap();
        assert_ne!(b, k);
        assert_eq!(crate::chromium::dpapi_unprotect(&b), Some(k));
    }
}
