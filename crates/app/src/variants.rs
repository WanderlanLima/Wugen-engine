//! The forms of one fighter (Goku, Goku SSJ...) share a card on the
//! character select. The known ones are built in (`variants.json`), an id
//! made of another's and a form's name joins it (`Broly` and `BrolySS2`),
//! the project's owner arranges more in the panel ([`crate::panel`]), and
//! what the player joins or splits is kept in the game's folder, over all
//! of them.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::universe::key;

/// The player's own changes, in the game's folder.
const FILE: &str = "variants.json";

/// What may follow a fighter's id in the id of one of its forms.
const FORMS: [&str; 42] = [
    "super", "kaioken", "shinjuku", "ultimate", "awakened", "hokage", "legend", "saiyan", "adult",
    "young", "teen", "future", "fused", "beast", "majin", "gear", "part", "alter", "final", "tybw",
    "base", "blue", "boss", "form", "god", "kid", "mui", "old", "pts", "jus", "ssj", "ssg", "ssb",
    "ssr", "war", "dbs", "ui", "ue", "ss", "mk", "ex", "v",
];

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Own {
    /// Fighters that share a card, the first one in front.
    together: Vec<Vec<String>>,
    /// Fighters with a card of their own.
    apart: Vec<String>,
}

#[derive(Default)]
pub struct Variants {
    known: HashMap<String, (usize, usize)>,
    /// What the project's owner arranged for every player.
    panel: Own,
    own: Own,
}

/// Whose card a fighter is on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Card {
    Own(usize),
    Known(usize),
    Of(String),
    Alone(usize),
}

/// The copy for online play stands with the original.
fn id_key(id: &str) -> String {
    key(id.trim_end_matches(rugen_content::fit::ID))
}

/// Nothing but the names and numbers of forms.
fn is_form(rest: &str) -> bool {
    rest.is_empty()
        || rest
            .strip_prefix(|c: char| c.is_ascii_digit())
            .is_some_and(is_form)
        || FORMS
            .iter()
            .any(|f| rest.strip_prefix(f).is_some_and(is_form))
}

impl Variants {
    pub fn load(root: &Path) -> Self {
        let own = match std::fs::read_to_string(root.join(FILE)) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .inspect_err(|e| log::warn!("{FILE}: {e}"))
                .unwrap_or_default(),
            Err(_) => Own::default(),
        };
        let p = crate::panel::get();
        Self {
            own,
            ..Self::known(p.together.clone(), p.apart.clone())
        }
    }

    /// The built-in cards and the owner's, without a player's.
    fn known(together: Vec<Vec<String>>, apart: Vec<String>) -> Self {
        let lists: Vec<Vec<String>> =
            serde_json::from_str(include_str!("variants.json")).unwrap_or_default();
        let mut known = HashMap::new();
        for (g, ids) in lists.iter().enumerate() {
            for (k, id) in ids.iter().enumerate() {
                known.insert(key(id), (g, k));
            }
        }
        Self {
            known,
            panel: Own { together, apart },
            own: Own::default(),
        }
    }

    /// For the owner, who changes the panel itself.
    pub fn of_panel(p: &crate::panel::Panel) -> Self {
        Self {
            own: Own {
                together: p.together.clone(),
                apart: p.apart.clone(),
            },
            ..Self::known(Vec::new(), Vec::new())
        }
    }

    /// The changes made, for the panel: shared cards, cards apart.
    pub fn into_lists(self) -> (Vec<Vec<String>>, Vec<String>) {
        (self.own.together, self.own.apart)
    }

    /// The owner's arrangement with the player's over it.
    fn arranged(&self) -> Own {
        let mine: HashSet<&String> = self
            .own
            .together
            .iter()
            .flatten()
            .chain(&self.own.apart)
            .collect();
        let mut all = self.panel.clone();
        for g in &mut all.together {
            g.retain(|k| !mine.contains(k));
        }
        all.together.retain(|g| g.len() > 1);
        all.apart.retain(|k| !mine.contains(k));
        all.together.extend(self.own.together.iter().cloned());
        all.apart.extend(self.own.apart.iter().cloned());
        all
    }

    pub fn save(&self, root: &Path) {
        let part = root.join(format!("{FILE}.part"));
        let done = serde_json::to_string_pretty(&self.own)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, root.join(FILE)));
        if let Err(e) = done {
            log::warn!("{FILE}: {e}");
        }
    }

    /// The fighters (`id` and universe) by card: each in one, the one shown
    /// first in front.
    pub fn cards(&self, fighters: &[(&str, usize)]) -> Vec<Vec<usize>> {
        let keys: Vec<String> = fighters.iter().map(|f| id_key(f.0)).collect();
        let at: HashMap<(&str, usize), usize> = keys
            .iter()
            .zip(fighters)
            .enumerate()
            .map(|(i, (k, f))| ((k.as_str(), f.1), i))
            .collect();
        // without the player's changes
        let base = |k: &str, world: usize| -> Card {
            if let Some(&(g, _)) = self.known.get(k) {
                return Card::Known(g);
            }
            // the shortest id here that this one is a form of
            let of = k
                .char_indices()
                .map(|(i, _)| i)
                .skip(3)
                .find(|&i| is_form(&k[i..]) && at.contains_key(&(&k[..i], world)))
                .map_or(k, |i| &k[..i]);
            match self.known.get(of) {
                Some(&(g, _)) => Card::Known(g),
                None => Card::Of(format!("{world}:{of}")),
            }
        };
        let arranged = self.arranged();
        let mut own: HashMap<&str, (usize, usize)> = HashMap::new();
        for (g, ids) in arranged.together.iter().enumerate() {
            own.extend(ids.iter().enumerate().map(|(k, id)| (id.as_str(), (g, k))));
        }
        let apart: HashSet<&str> = arranged.apart.iter().map(String::as_str).collect();
        // a form that comes later joins the card the player arranged
        let mut led: HashMap<Card, usize> = HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            if let Some(&(g, 0)) = own.get(k.as_str()) {
                led.insert(base(k, fighters[i].1), g);
            }
        }
        let mut cards: Vec<Vec<usize>> = Vec::new();
        let mut seen: HashMap<Card, usize> = HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            let card = if let Some(&(g, _)) = own.get(k.as_str()) {
                Card::Own(g)
            } else if apart.contains(k.as_str()) {
                Card::Alone(i)
            } else {
                let b = base(k, fighters[i].1);
                led.get(&b).map_or(b, |&g| Card::Own(g))
            };
            let c = *seen.entry(card).or_insert_with(|| {
                cards.push(Vec::new());
                cards.len() - 1
            });
            cards[c].push(i);
        }
        for card in &mut cards {
            card.sort_by_key(|&i| {
                let k = keys[i].as_str();
                (
                    own.get(k).map_or(usize::MAX, |o| o.1),
                    self.known.get(k).map_or(usize::MAX, |o| o.1),
                    k.len(),
                    k.to_string(),
                )
            });
        }
        cards
    }

    fn forget(&mut self, k: &str) {
        self.own.apart.retain(|a| a != k);
        for g in &mut self.own.together {
            g.retain(|a| a != k);
        }
        self.own.together.retain(|g| g.len() > 1);
    }

    /// One card for all of `ids`, the first in front.
    pub fn join(&mut self, ids: &[&str]) {
        let mut keys: Vec<String> = Vec::new();
        for k in ids.iter().map(|id| id_key(id)) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        for k in &keys {
            self.forget(k);
        }
        if keys.len() > 1 {
            self.own.together.push(keys);
        }
    }

    /// `id` leaves the card it shares with `card` for one of its own.
    pub fn split(&mut self, id: &str, card: &[&str]) {
        let k = id_key(id);
        let rest: Vec<&str> = card.iter().copied().filter(|c| id_key(c) != k).collect();
        self.join(&rest);
        self.forget(&k);
        self.own.apart.push(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(v: &Variants, ids: &[(&'static str, usize)]) -> Vec<Vec<&'static str>> {
        let c = v.cards(ids);
        c.iter()
            .map(|c| c.iter().map(|&i| ids[i].0).collect())
            .collect()
    }

    #[test]
    fn forms_share_a_card() {
        let v = Variants::load(Path::new("/nowhere"));
        let ids = [
            ("GokuUI", 1),
            ("GokuBlack", 1),
            ("Goku", 1),
            ("Kaito", 9),
            ("KaitoSSJ2", 9),
            ("Kaitoro", 9),
            ("kaito_v3", 9),
            // the same name elsewhere is somebody else
            ("KaitoGod", 4),
            // a form with nobody to belong to
            ("BrunoSSB", 9),
        ];
        assert_eq!(
            cards(&v, &ids),
            [
                vec!["Goku", "GokuUI"],
                vec!["GokuBlack"],
                vec!["Kaito", "kaito_v3", "KaitoSSJ2"],
                vec!["Kaitoro"],
                vec!["KaitoGod"],
                vec!["BrunoSSB"],
            ]
        );
    }

    #[test]
    fn the_player_joins_and_splits() {
        let root = std::env::temp_dir().join(format!("rugen-variants-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut v = Variants::load(&root);
        let ids = [("Goku", 1), ("GokuSS", 1), ("GokuUI", 1), ("GokuBlack", 1)];
        v.split("GokuUI", &["Goku", "GokuSS", "GokuUI"]);
        assert_eq!(
            cards(&v, &ids),
            [vec!["Goku", "GokuSS"], vec!["GokuUI"], vec!["GokuBlack"]]
        );
        v.join(&["GokuBlack", "GokuUI"]);
        v.save(&root);
        let mut v = Variants::load(&root);
        assert_eq!(
            cards(&v, &ids),
            [vec!["Goku", "GokuSS"], vec!["GokuBlack", "GokuUI"]]
        );
        // one that comes later still finds its card
        let more = [("GokuSSB", 1), ids[0], ids[1]];
        assert_eq!(cards(&v, &more), [vec!["Goku", "GokuSS", "GokuSSB"]]);
        // the last two part: two cards, and joining them again undoes it
        v.split("GokuSS", &["Goku", "GokuSS"]);
        assert_eq!(cards(&v, &ids[..2]), [vec!["Goku"], vec!["GokuSS"]]);
        v.join(&["Goku", "GokuSS"]);
        assert_eq!(cards(&v, &ids[..2]), [vec!["Goku", "GokuSS"]]);
        assert!(v.own.apart.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What the owner arranged holds until the player says otherwise.
    #[test]
    fn the_player_is_over_the_owner() {
        let ids = [("Ryo", 9), ("Mia", 9), ("Kai", 9)];
        let mut v = Variants::known(vec![vec!["ryo".into(), "mia".into()]], Vec::new());
        assert_eq!(cards(&v, &ids), [vec!["Ryo", "Mia"], vec!["Kai"]]);
        v.split("Mia", &["Ryo", "Mia"]);
        assert_eq!(cards(&v, &ids), [vec!["Ryo"], vec!["Mia"], vec!["Kai"]]);
    }
}
