//! The fighters the player gave a star on the character select, in a file of
//! their own in the game's folder: the profile is written from several pages.

use std::collections::BTreeSet;
use std::path::Path;

const FILE: &str = "favourites.json";

/// By the fighter's id, in lower case; the copy for online play stands with
/// the original.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favourites(BTreeSet<String>);

fn key(id: &str) -> String {
    id.trim_end_matches(rugen_content::fit::ID)
        .to_ascii_lowercase()
}

impl Favourites {
    pub fn load(root: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(root.join(FILE)) else {
            return Self::default();
        };
        serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map(Self)
            .inspect_err(|e| log::warn!("{FILE}: {e}"))
            .unwrap_or_default()
    }

    pub fn has(&self, id: &str) -> bool {
        self.0.contains(&key(id))
    }

    /// Give `id` its star, or take it back; kept at once.
    pub fn turn(&mut self, id: &str, root: &Path) {
        let k = key(id);
        if !self.0.remove(&k) {
            self.0.insert(k);
        }
        let part = root.join(format!("{FILE}.part"));
        let done = serde_json::to_string_pretty(&self.0)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, root.join(FILE)));
        if let Err(e) = done {
            log::warn!("{FILE}: {e}");
        }
    }
}
