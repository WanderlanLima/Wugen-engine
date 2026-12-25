//! The player's own record of online matches (`online_history.json`), kept on
//! this device: it stays when a server is deleted or changes its address, and
//! no server ever reads it.

use crate::official::same_server;
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "online_history.json";
/// Matches kept one by one; older ones only count in the totals.
const KEEP: usize = 1000;
/// Seconds within which one match number is one match.
const SAME_MATCH: u64 = 60;

/// One finished match, from this player's side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fight {
    /// Unix time it ended.
    pub at: u64,
    pub server: String,
    /// The key the server proved to hold: the same after its address changes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_key: String,
    pub server_name: String,
    pub match_id: u64,
    pub ranked: bool,
    pub won: bool,
    /// Ended early: `flee` or `disconnect`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ending: String,
    /// The two reports disagreed: the server counted it for nobody.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disputed: bool,
    pub foe_id: u64,
    pub foe: String,
    /// Our fighter, then theirs.
    pub fighters: [String; 2],
    /// Rounds won: ours, then theirs.
    pub score: [u32; 2],
}

impl Fight {
    /// Fought on the server at `addr`, which holds `key` (empty: unknown).
    /// The key decides: another server may answer at an address used before.
    pub fn on(&self, addr: &str, key: &str) -> bool {
        if key.is_empty() || self.server_key.is_empty() {
            return same_server(&self.server, addr);
        }
        self.server_key == key
    }

    fn same_foe(&self, o: &Fight) -> bool {
        self.foe_id == o.foe_id && self.on(&o.server, &o.server_key)
    }
}

/// The file: newest last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub fights: Vec<Fight>,
    /// Won and lost before the matches kept.
    pub older: [u32; 2],
}

/// An opponent and our matches against them.
#[derive(Clone, Debug, PartialEq)]
pub struct Rival {
    pub name: String,
    pub won: u32,
    pub lost: u32,
}

/// What a list of matches adds up to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub won: u32,
    pub lost: u32,
    /// Matches in a row with the latest result (`won` says which).
    pub streak: u32,
    pub streak_won: bool,
    /// Most fought first.
    pub rivals: Vec<Rival>,
}

impl History {
    pub fn load(root: &Path) -> Self {
        let path = root.join(FILE);
        let Ok(bytes) = std::fs::read(&path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            // never written over: what is in it may still be rescued
            log::warn!("history: {e}; kept as {FILE}.bad");
            let _ = std::fs::rename(&path, root.join(format!("{FILE}.bad")));
            Self::default()
        })
    }

    fn save(&self, root: &Path) {
        // whole or not at all: a phone may kill the game at any moment
        let tmp = root.join(format!("{FILE}.tmp"));
        let saved = serde_json::to_vec(self)
            .map_err(std::io::Error::other)
            .and_then(|b| std::fs::write(&tmp, b))
            .and_then(|()| std::fs::rename(&tmp, root.join(FILE)));
        if let Err(e) = saved {
            log::warn!("history: not saved: {e}");
        }
    }

    fn add(&mut self, f: Fight) -> bool {
        // a server restored from a backup numbers its matches from there again
        let known = |o: &Fight| {
            o.match_id == f.match_id
                && o.at.abs_diff(f.at) < SAME_MATCH
                && o.on(&f.server, &f.server_key)
        };
        if self.fights.iter().any(known) {
            return false;
        }
        self.fights.push(f);
        while self.fights.len() > KEEP {
            let old = self.fights.remove(0);
            if !old.disputed {
                self.older[usize::from(!old.won)] += 1;
            }
        }
        true
    }

    /// The matches on one server (address and key), or all of them, newest first.
    pub fn on<'a>(&'a self, server: Option<(&'a str, &'a str)>) -> Vec<&'a Fight> {
        let here = |f: &&Fight| server.is_none_or(|(addr, key)| f.on(addr, key));
        self.fights.iter().rev().filter(here).collect()
    }
}

/// Add up `fights` (newest first). A disputed match counts for nobody.
pub fn sum(fights: &[&Fight]) -> Summary {
    let mut s = Summary::default();
    let mut rivals: Vec<(&Fight, Rival)> = Vec::new();
    let mut streak_over = false;
    for f in fights.iter().filter(|f| !f.disputed) {
        let one = [u32::from(f.won), u32::from(!f.won)];
        s.won += one[0];
        s.lost += one[1];
        if s.streak == 0 {
            s.streak_won = f.won;
        }
        streak_over |= f.won != s.streak_won;
        s.streak += u32::from(!streak_over);
        match rivals.iter_mut().find(|(o, _)| o.same_foe(f)) {
            Some((_, r)) => {
                r.won += one[0];
                r.lost += one[1];
            }
            // the newest match has the name they use now
            None => rivals.push((
                f,
                Rival {
                    name: f.foe.clone(),
                    won: one[0],
                    lost: one[1],
                },
            )),
        }
    }
    s.rivals = rivals.into_iter().map(|(_, r)| r).collect();
    s.rivals.sort_by_key(|r| std::cmp::Reverse(r.won + r.lost));
    s
}

/// Keep a finished match.
pub fn note(root: &Path, f: Fight) {
    let mut h = History::load(root);
    if h.add(f) {
        h.save(root);
    }
}

/// The server counted match `id` for nobody.
pub fn dispute(root: &Path, server: &str, id: u64) {
    let mut h = History::load(root);
    let hit = |f: &&mut Fight| f.match_id == id && same_server(&f.server, server);
    if let Some(f) = h.fights.iter_mut().rev().find(hit) {
        f.disputed = true;
        h.save(root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fight(id: u64, server: &str, key: &str, foe: u64, won: bool) -> Fight {
        Fight {
            match_id: id,
            server: server.into(),
            server_key: key.into(),
            foe_id: foe,
            foe: format!("FOE{foe}"),
            won,
            ..Default::default()
        }
    }

    #[test]
    fn a_server_keeps_its_matches_when_its_address_changes() {
        let mut h = History::default();
        assert!(h.add(fight(1, "https://a.example", "k1", 7, true)));
        assert!(
            !h.add(fight(1, "https://b.example", "k1", 7, true)),
            "same match"
        );
        assert!(h.add(fight(2, "https://b.example", "k1", 7, false)));
        assert!(h.add(fight(1, "https://c.example", "", 7, true)));
        let here = h.on(Some(("https://b.example", "k1")));
        assert_eq!(here.iter().map(|f| f.match_id).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(h.on(Some(("https://c.example", ""))).len(), 1);
        // another server at an address used before
        assert!(h.on(Some(("https://b.example", "k2"))).is_empty());
        // account 7 of another server is somebody else
        let s = sum(&h.on(None));
        assert_eq!((s.won, s.lost, s.rivals.len()), (2, 1, 2));
        assert_eq!((s.rivals[0].won, s.rivals[0].lost), (1, 1));
    }

    #[test]
    fn a_restored_server_may_repeat_match_numbers() {
        let mut h = History::default();
        let mut f = fight(9, "https://a.example", "k1", 7, true);
        assert!(h.add(f.clone()));
        f.at += 3600;
        assert!(h.add(f));
    }

    #[test]
    fn streaks_and_disputes() {
        let mut h = History::default();
        for (id, won) in [(1, false), (2, true), (3, true), (4, false)] {
            h.add(fight(id, "https://a.example", "", id, won));
        }
        h.fights[3].disputed = true;
        let s = sum(&h.on(None));
        assert_eq!((s.won, s.lost), (2, 1));
        assert_eq!((s.streak, s.streak_won), (2, true));
        assert_eq!(sum(&[]), Summary::default());
    }

    #[test]
    fn old_matches_stay_in_the_totals() {
        let mut h = History::default();
        for id in 0..KEEP as u64 + 3 {
            h.add(fight(id, "https://a.example", "", 1, id != 1));
        }
        assert_eq!((h.fights.len(), h.older), (KEEP, [2, 1]));
    }

    #[test]
    fn the_file_survives_and_a_damaged_one_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("wugen-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        note(&dir, fight(5, "https://a.example", "", 1, true));
        dispute(&dir, "https://a.example/", 5);
        assert!(History::load(&dir).fights[0].disputed);
        std::fs::write(dir.join(FILE), "{broken").unwrap();
        assert!(History::load(&dir).fights.is_empty());
        assert!(dir.join(format!("{FILE}.bad")).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
