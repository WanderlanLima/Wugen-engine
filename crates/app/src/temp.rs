//! Temporary fighters: the ones the catalogue brought for a fight (picked on
//! the select before they were on this device, or drawn to fill a
//! tournament) rather than from the CATALOGUE page.
//!
//! They are listed in `cache/temporary.json`. When the session ends (QUIT,
//! or at the next launch when the game was closed another way) the KEEP
//! page asks which stay; a tournament's fillers are asked about when the
//! cup ends. `[content] ask_keep = false` skips the question: the
//! temporary fighters are deleted. A fighter got from the CATALOGUE page
//! (or kept) leaves the list: it is the player's.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Why a fighter was downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// From the CATALOGUE page: the player's for good.
    Catalog,
    /// Picked on a select before it was here.
    Select,
    /// Drawn to fill a tournament.
    Cup,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Temp {
    pub id: String,
    pub name: String,
    /// The downloaded file.
    pub file: PathBuf,
    pub origin: Origin,
    /// The session that brought it ([`session`]).
    pub session: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    items: Vec<Temp>,
}

/// This run of the game: its start time.
pub fn session() -> u64 {
    static S: OnceLock<u64> = OnceLock::new();
    *S.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_millis() as u64)
    })
}

fn path(root: &Path) -> PathBuf {
    root.join("cache").join("temporary.json")
}

fn read(root: &Path) -> List {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write(root: &Path, l: &List) {
    let p = path(root);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("json.tmp");
    let ok = serde_json::to_string_pretty(l)
        .map_err(std::io::Error::other)
        .and_then(|t| std::fs::write(&tmp, t))
        .and_then(|()| std::fs::rename(&tmp, &p));
    if let Err(e) = ok {
        log::warn!("temporary fighters not saved: {e}");
    }
}

/// Serialises the read-modify-write of the list (download threads and the UI).
fn guard() -> std::sync::MutexGuard<'static, ()> {
    static M: std::sync::Mutex<()> = std::sync::Mutex::new(());
    M.lock().unwrap_or_else(|e| e.into_inner())
}

/// A download for `origin` landed at `file`: temporary unless it came from
/// the CATALOGUE page (which also makes a temporary one the player's).
pub fn landed(root: &Path, id: &str, name: &str, file: &Path, origin: Origin) {
    let _g = guard();
    let mut l = read(root);
    l.items.retain(|t| !t.id.eq_ignore_ascii_case(id));
    if origin != Origin::Catalog {
        l.items.push(Temp {
            id: id.to_string(),
            name: name.to_string(),
            file: file.to_path_buf(),
            origin,
            session: session(),
        });
    }
    write(root, &l);
}

/// Every temporary fighter whose file is still here.
pub fn all(root: &Path) -> Vec<Temp> {
    read(root)
        .items
        .into_iter()
        .filter(|t| t.file.exists())
        .collect()
}

/// The ones a session before this one left (the game was closed without QUIT).
pub fn left_over(root: &Path) -> Vec<Temp> {
    all(root)
        .into_iter()
        .filter(|t| t.session != session())
        .collect()
}

/// This session's, of one origin (all origins when `None`).
pub fn this_session(root: &Path, origin: Option<Origin>) -> Vec<Temp> {
    all(root)
        .into_iter()
        .filter(|t| t.session == session() && origin.is_none_or(|o| o == t.origin))
        .collect()
}

/// `ids` become the player's: off the list, the files stay.
pub fn keep(root: &Path, ids: &[String]) {
    let _g = guard();
    let mut l = read(root);
    l.items
        .retain(|t| !ids.iter().any(|i| i.eq_ignore_ascii_case(&t.id)));
    write(root, &l);
}

/// Delete `ids`' files and take them off the list. Returns how many went.
pub fn discard(root: &Path, ids: &[String]) -> usize {
    let _g = guard();
    let mut l = read(root);
    let mut gone = 0;
    l.items.retain(|t| {
        if !ids.iter().any(|i| i.eq_ignore_ascii_case(&t.id)) {
            return true;
        }
        let r = if t.file.is_dir() {
            std::fs::remove_dir_all(&t.file)
        } else {
            std::fs::remove_file(&t.file)
        };
        match r {
            Ok(()) => {
                log::info!("temporary fighter {} deleted", t.id);
                gone += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                log::warn!("temporary fighter {} not deleted: {e}", t.id);
                return true;
            }
        }
        false
    });
    write(root, &l);
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_fighters_are_kept_or_deleted() {
        let root = std::env::temp_dir().join(format!("rugen-temp-{}", std::process::id()));
        let chars = root.join("chars");
        std::fs::create_dir_all(&chars).unwrap();
        let file = |n: &str| {
            let p = chars.join(format!("{n}.rgc"));
            std::fs::write(&p, "x").unwrap();
            p
        };
        let (a, b, c) = (file("A"), file("B"), file("C"));
        landed(&root, "A", "Aa", &a, Origin::Select);
        landed(&root, "B", "Bb", &b, Origin::Cup);
        landed(&root, "C", "Cc", &c, Origin::Catalog);
        assert_eq!(all(&root).len(), 2, "the catalogue's is the player's");
        let is_temp = |id: &str| all(&root).iter().any(|t| t.id.eq_ignore_ascii_case(id));
        assert!(is_temp("a"));
        assert_eq!(this_session(&root, Some(Origin::Cup)).len(), 1);
        assert!(left_over(&root).is_empty(), "all of this session");
        // getting it from the catalogue page makes it the player's
        landed(&root, "A", "Aa", &a, Origin::Catalog);
        assert!(!is_temp("A"));
        keep(&root, &["B".into()]);
        assert!(all(&root).is_empty());
        landed(&root, "B", "Bb", &b, Origin::Cup);
        assert_eq!(discard(&root, &["b".into()]), 1);
        assert!(!b.exists() && a.exists() && c.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
