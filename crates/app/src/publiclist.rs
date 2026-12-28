//! The servers every player sees in ONLINE. The owner registers each by its
//! key in the Modo Adm (CONTROLE), and they travel in the signed panel
//! ([`crate::panel`]). No address is kept there: the game asks
//! [`rugen_net::beacon`] where that key answers now, and the server there has
//! to prove it.

use serde::{Deserialize, Serialize};

/// More than a screen of them helps nobody, and each is asked every time.
pub const MOST: usize = 16;
/// Letters of a name.
pub const NAME: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Public {
    /// Its public key, in lower case hex.
    pub key: String,
    /// What the list says while the server does not answer.
    pub name: String,
}

impl Public {
    /// Stands for the address while it is not known.
    pub fn nowhere(&self) -> String {
        format!("key:{}", self.key)
    }
}

/// The server code in a text: Wugen Server copies it alone, a message may say
/// more around it.
pub fn code(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 64 && w.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// The registered ones, as the panel in force has them.
pub fn all() -> Vec<Public> {
    let mut all = crate::panel::get().control.servers.clone();
    all.retain(|p| code(&p.key).as_ref() == Some(&p.key));
    all.truncate(MOST);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_found_in_a_message() {
        let key = "ab".repeat(32);
        assert_eq!(code(&key).as_deref(), Some(&*key));
        let said = format!("Código: {}\nvaleu!", key.to_uppercase());
        assert_eq!(code(&said).as_deref(), Some(&*key));
        assert_eq!(code(&key[1..]), None);
        assert_eq!(code(&format!("{key}0")), None);
        assert_eq!(code("https://a.trycloudflare.com"), None);
    }
}
