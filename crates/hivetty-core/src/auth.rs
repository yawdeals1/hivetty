//! Who is calling on Hivetty's pipes. Each pane gets a token derived from a per-user key, so the
//! app can tell which pane a request comes from and tokens survive a restart.
//!
//! This keeps agents and scripts to their own panes. It is not a wall against malware already
//! running as the same Windows user, which could read another process's memory.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

/// Token variable in each pane's environment.
pub const ENV_TOKEN: &str = "HIVETTY_TOKEN";
/// Token the session host is started with (removed from its environment at once).
pub const ENV_HOST_TOKEN: &str = "HIVETTY_HOST_TOKEN";

pub fn new_key() -> Vec<u8> {
    [Uuid::new_v4().into_bytes(), Uuid::new_v4().into_bytes()].concat()
}

fn mac(key: &[u8], what: &str) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(what.as_bytes());
    m
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

pub fn pane_token(key: &[u8], pane: Uuid) -> String {
    format!("{pane}.{}", hex(&mac(key, &format!("pane:{pane}")).finalize().into_bytes()))
}

/// The pane a token belongs to, if it is genuine.
pub fn pane_of(key: &[u8], token: &str) -> Option<Uuid> {
    let (pane, sig) = token.split_once('.')?;
    let pane = Uuid::parse_str(pane).ok()?;
    mac(key, &format!("pane:{pane}")).verify_slice(&unhex(sig)?).ok()?;
    Some(pane)
}

pub fn host_token(key: &[u8]) -> String {
    hex(&mac(key, "session-host").finalize().into_bytes())
}

/// Compare secrets without leaking where they differ.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_name_one_pane() {
        let (key, a, b) = (new_key(), Uuid::new_v4(), Uuid::new_v4());
        let t = pane_token(&key, a);
        assert_eq!(pane_of(&key, &t), Some(a));
        assert_eq!(pane_of(&new_key(), &t), None);
        // another pane's id with this pane's signature
        assert_eq!(pane_of(&key, &t.replace(&a.to_string(), &b.to_string())), None);
        for bad in ["", ".", &a.to_string(), &format!("{a}."), &format!("{a}.zz"), &format!("{a}.é")] {
            assert_eq!(pane_of(&key, bad), None);
        }
        assert!(same(&host_token(&key), &host_token(&key)) && !same(&host_token(&key), &t));
    }
}
