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
        let mut u = Self::known(catalog);
        u.settle(&crate::panel::get());
        let own = root.join("universes.json");
        if let Ok(text) = std::fs::read_to_string(&own)
            && !u.add(text.trim_start_matches('\u{feff}'))
        {
            log::warn!("{}: not a list of {{name, chars}}", own.display());
        }
        u
    }

    /// The built-in groups and the catalogue's, before what the owner's
    /// panel and the player say.
    pub fn known(catalog: Vec<Group>) -> Self {
        let mut u = Self::default();
        u.add(include_str!("universes.json"));
        u.add_groups(catalog);
        u
    }

    /// What the owner's panel says: the fighters' groups, the groups made and
    /// taken out, and the ones that come first.
    pub fn settle(&mut self, p: &crate::panel::Panel) {
        self.add_groups(p.made.iter().map(|n| Group {
            name: n.clone(),
            chars: Vec::new(),
        }));
        for (id, f) in &p.fighters {
            if let Some(w) = &f.world {
                self.add_groups(vec![Group {
                    name: w.clone(),
                    chars: vec![id.clone()],
                }]);
            }
        }
        self.drop_groups(&p.erased);
        let place = |n: &String| {
            let at = p.worlds.iter().position(|w| w == n);
            at.unwrap_or(usize::MAX)
        };
        let mut order: Vec<usize> = (0..self.names.len()).collect();
        order.sort_by_key(|&i| place(&self.names[i]));
        let mut now = vec![0; order.len()];
        for (to, &from) in order.iter().enumerate() {
            now[from] = to;
        }
        self.names = order.iter().map(|&i| self.names[i].clone()).collect();
        for at in self.of.values_mut() {
            *at = now[*at];
        }
    }

    fn add(&mut self, text: &str) -> bool {
        let Ok(groups) = serde_json::from_str::<Vec<Group>>(text) else {
            return false;
        };
        self.add_groups(groups);
        true
    }

    /// Their fighters are left in none.
    fn drop_groups(&mut self, gone: &[String]) {
        if gone.is_empty() {
            return;
        }
        let was = std::mem::take(&mut self.names);
        let mut now = vec![None; was.len()];
        for (at, name) in was.into_iter().enumerate() {
            if !gone.contains(&name) {
                now[at] = Some(self.names.len());
                self.names.push(name);
            }
        }
        self.of.retain(|_, at| match now[*at] {
            Some(to) => {
                *at = to;
                true
            }
            None => false,
        });
    }

    fn add_groups(&mut self, groups: impl IntoIterator<Item = Group>) {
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

    /// The owner's panel moves a fighter and puts a group first, over the
    /// catalogue's list.
    #[test]
    fn the_panel_has_the_last_word() {
        let g = |n: &str, c: &[&str]| Group {
            name: n.into(),
            chars: c.iter().map(|c| c.to_string()).collect(),
        };
        let mut u = Universes::known(vec![g("LIGA", &["Ryo", "Mia"]), g("ARENA", &["Kai"])]);
        let mut p = crate::panel::Panel::default();
        p.change("Mia", |f| f.world = Some("ARENA".into()));
        p.change("Zed", |f| f.world = Some("NOVO MUNDO".into()));
        p.worlds = vec!["NOVO MUNDO".into(), "ARENA".into()];
        u.settle(&p);
        let name = |id: &str| u.names[u.of(id)].as_str();
        assert_eq!(
            ["Ryo", "Mia", "Kai", "Zed"].map(name),
            ["LIGA", "ARENA", "ARENA", "NOVO MUNDO"]
        );
        assert_eq!(u.names[..2], ["NOVO MUNDO", "ARENA"]);
        assert_eq!(u.of("ninguem"), u.others());
    }

    /// One made is there while empty; one taken out leaves its fighters in
    /// none, whoever put them there, and gets them back when it is made again.
    #[test]
    fn universes_are_made_and_taken_out() {
        let liga = Group {
            name: "LIGA".into(),
            chars: vec!["Ryo".into(), "Mia".into()],
        };
        let mut p = crate::panel::Panel::default();
        p.found("NOVO");
        p.change("Zed", |f| f.world = Some("LIGA".into()));
        p.worlds = vec!["LIGA".into(), "NOVO".into()];
        let with = |p: &crate::panel::Panel| {
            let mut u = Universes::known(vec![liga.clone()]);
            u.settle(p);
            u
        };
        assert_eq!(with(&p).names[..2], ["LIGA", "NOVO"]);
        p.erase("LIGA");
        p.erase("NARUTO");
        let u = with(&p);
        assert_eq!(u.names[0], "NOVO");
        assert!(!u.names.iter().any(|n| n == "LIGA" || n == "NARUTO"));
        for id in ["Ryo", "Mia", "Zed", "SasukePTS"] {
            assert_eq!(u.of(id), u.others(), "{id}");
        }
        // the others keep theirs
        assert_eq!(u.names[u.of("gokussb")], "DRAGON BALL");
        p.found("LIGA");
        let u = with(&p);
        assert!(
            ["Ryo", "Mia", "Zed"]
                .iter()
                .all(|i| u.names[u.of(i)] == "LIGA")
        );
    }
}
