//! The fighters that only play offline (the Jump Force list): no match with
//! another player takes one, whatever name or file it comes under.
//!
//! They are known by the start of their fingerprint. The build carries the
//! list; a newer one comes from where theirs is published, so a fighter
//! added there needs no new version of the game. What the catalogue offers
//! is never refused.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

use rugen_content::Library;

const BUILT_IN: &str = include_str!("offline_only.txt");
/// Unless `WUGEN_OFFLINE_ONLY` says otherwise.
const URL: &str =
    "https://github.com/WanderlanLima/Wugen-Jump-Force/releases/download/lista/offline_only.txt";
/// Hex digits kept of each fingerprint.
const DIGITS: usize = 16;

static NEWER: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// One start of a fingerprint per line; `#` starts a comment.
fn parse(text: &str) -> HashSet<String> {
    let hex = |l: &&str| l.len() == DIGITS && l.bytes().all(|b| b.is_ascii_hexdigit());
    let lines = text.lines().map(str::trim).filter(hex);
    lines.map(str::to_ascii_lowercase).collect()
}

fn built_in() -> &'static HashSet<String> {
    static SET: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    SET.get_or_init(|| parse(BUILT_IN))
}

fn kept(lib: &Library) -> PathBuf {
    lib.cache_dir().join("catalog").join("offline_only.txt")
}

fn read_kept(path: &Path) {
    let set = std::fs::read_to_string(path).map(|t| parse(&t));
    if let Ok(set) = set.map(Some) {
        *NEWER.lock().unwrap_or_else(|e| e.into_inner()) = set;
    }
}

/// The list kept from the last time, then the published one (once a run).
pub fn refresh(lib: &Library) {
    static ONCE: Once = Once::new();
    let path = kept(lib);
    ONCE.call_once(move || {
        read_kept(&path);
        let work = move || {
            let url = std::env::var("WUGEN_OFFLINE_ONLY").unwrap_or_else(|_| URL.into());
            let got = rugen_update::net::fetch_text(&url, 4 << 20).and_then(|text| {
                anyhow::ensure!(!parse(&text).is_empty(), "an empty list");
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(&path, text)?;
                Ok(())
            });
            match got {
                Ok(()) => read_kept(&path),
                Err(e) => log::info!("offline only: the list did not come: {e:#}"),
            }
        };
        let _ = std::thread::Builder::new()
            .name("offline-only".into())
            .spawn(work);
    });
}

fn listed(fingerprint: &str) -> bool {
    let Some(start) = fingerprint.get(..DIGITS) else {
        return false;
    };
    let newer = NEWER.lock().unwrap_or_else(|e| e.into_inner());
    built_in().contains(start) || newer.as_ref().is_some_and(|s| s.contains(start))
}

/// The fighter of this fingerprint only plays offline.
pub fn is(fingerprint: &str) -> bool {
    listed(fingerprint) && crate::catalog::by_fingerprint(fingerprint).is_none()
}

/// [`is`], of a fighter whose files are here: also a copy that the rules of
/// a room made of one.
pub fn is_here(lib: &Library, fingerprint: &str) -> bool {
    is(fingerprint) || is(&lib.original_of(fingerprint))
}

/// What the player reads.
pub fn why() -> String {
    crate::lang::t("select.extras_offline_only").to_string()
}

/// A whole fingerprint of the list.
#[cfg(test)]
pub fn one_for_tests() -> String {
    let one = built_in().iter().next().expect("a list");
    format!("{one}{}", "0".repeat(64 - DIGITS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_ones_are_kept_out() {
        assert!(built_in().len() > 1600);
        assert!(is(&one_for_tests()));
        assert!(!is(&"0".repeat(64)));
        assert!(!is("") && !is("abc"));
    }

    #[test]
    fn a_list_skips_what_is_not_a_fingerprint() {
        let l = parse("# note\n0123456789ABCDEF\n\nnot hexadecimal!\n0123\n");
        assert_eq!(l.into_iter().collect::<Vec<_>>(), ["0123456789abcdef"]);
    }
}
