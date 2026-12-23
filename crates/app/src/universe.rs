//! The worlds the fighters come from (NARUTO, DRAGON BALL...): the groups of
//! the character select. The list is built in (`universes.json`, the groups
//! of BEYOND JUMP). The catalogue's own list ([`crate::catalog`]) adds to it and
//! wins over it, and a `universes.json` of the same form in the game's folder
//! over both. A fighter in neither is under OTHERS.

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Group {
    pub name: String,
    pub chars: Vec<String>,
}

#[derive(Default, PartialEq)]
pub struct Universes {
    pub names: Vec<String>,
    of: HashMap<String, usize>,
}

/// "Zero (MMZ)" and "zero_mmz" are the same fighter.
pub fn key(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Universes {
    pub fn load(root: &Path, catalog: Vec<Group>) -> Self {
        let mut u = Self::default();
        u.add(include_str!("universes.json"));
        u.add_groups(catalog);
        let own = root.join("universes.json");
        if let Ok(text) = std::fs::read_to_string(&own)
            && !u.add(text.trim_start_matches('\u{feff}'))
        {
            log::warn!("{}: not a list of {{name, chars}}", own.display());
        }
        u
    }

    fn add(&mut self, text: &str) -> bool {
        let Ok(groups) = serde_json::from_str::<Vec<Group>>(text) else {
            return false;
        };
        self.add_groups(groups);
        true
    }

    fn add_groups(&mut self, groups: Vec<Group>) {
        for g in groups {
            let name = g.name.trim().to_uppercase();
            if name.is_empty() {
                continue;
            }
            let at = self
                .names
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| {
                    self.names.push(name);
                    self.names.len() - 1
                });
            for c in g.chars {
                self.of.insert(key(&c), at);
            }
        }
    }

    /// The index of a fighter's group; [`Self::others`] for none.
    pub fn of(&self, id: &str) -> usize {
        // the copy for online play stands with the original
        let id = id.trim_end_matches(rugen_content::fit::ID);
        self.of.get(&key(id)).copied().unwrap_or(self.others())
    }

    pub fn others(&self) -> usize {
        self.names.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fighters_know_their_world() {
        let mut u = Universes::load(Path::new("/nowhere"), Vec::new());
        let name = |u: &Universes, id: &str| u.names.get(u.of(id)).cloned();
        assert_eq!(name(&u, "SasukePTS").as_deref(), Some("NARUTO"));
        assert_eq!(name(&u, "gokussb").as_deref(), Some("DRAGON BALL"));
        assert_eq!(name(&u, "zero_mmz").as_deref(), Some("MEGA MAN"));
        assert_eq!(name(&u, "kfm"), None);
        // the player's own list adds and wins
        assert!(u.add(r#"[{"name":"Mugen","chars":["kfm","SasukePTS"]}]"#));
        assert_eq!(name(&u, "kfm").as_deref(), Some("MUGEN"));
        assert_eq!(name(&u, "SasukePTS").as_deref(), Some("MUGEN"));
        assert!(!u.add("{}"));
        // so does the catalogue's
        let league = Group {
            name: "Smash League".into(),
            chars: vec!["Kaito".into(), "Ichigo".into()],
        };
        let u = Universes::load(Path::new("/nowhere"), vec![league]);
        assert_eq!(name(&u, "kaito").as_deref(), Some("SMASH LEAGUE"));
        assert_eq!(name(&u, "Ichigo").as_deref(), Some("SMASH LEAGUE"));
    }
}
