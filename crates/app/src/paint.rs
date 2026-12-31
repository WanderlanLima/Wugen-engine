//! What the project's owner says a fighter's moves leave on an Arena Brawl's
//! ground ([`rugen_sim::elements::Paint`]), move by move: part of the signed
//! panel ([`crate::panel`]), written in the Modo Adm.
//!
//! What is not published yet lies in the Wugen folder too ([`FILE`]): it
//! holds at once on that device, and the published game and the test one,
//! each with a private folder of its own, share it. It is gone once the panel
//! says the same.
//!
//! A recording keeps what it was played with
//! ([`crate::play::SimRules::painted`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rugen_content::Library;
use rugen_sim::World;
use rugen_sim::elements::{Choice, Paint};
use rugen_sim::skills::Skills;
use serde::{Deserialize, Serialize};

use crate::panel::{Panel, dir_id, id_key};

pub const FILE: &str = "elementos.json";

/// By data slot of a fight.
pub type Painted = [Paint; crate::tune::SLOTS];

/// What is said of one fighter; its moves by the names of their commands, so
/// an update of the fighter does not mix them up.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    #[serde(skip_serializing_if = "auto")]
    pub all: Choice,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub moves: BTreeMap<String, Choice>,
}

fn auto(c: &Choice) -> bool {
    *c == Choice::Auto
}

/// Each choice as the actions and the owner call it.
pub const CHOICES: [(Choice, &str); 7] = [
    (Choice::Auto, "AUTOMÁTICO"),
    (Choice::Nothing, "SEM EFEITO"),
    (Choice::Fire, "FOGO"),
    (Choice::Ice, "GELO"),
    (Choice::Shock, "ELETRICIDADE"),
    (Choice::Volt, "RAIO AMARELO"),
    (Choice::Laser, "LASER"),
];

pub fn name(c: Choice) -> &'static str {
    let of = CHOICES.iter().find(|x| x.0 == c);
    of.map_or("", |x| x.1)
}

impl Said {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Of a move, or of all the fighter does.
    pub fn get(&self, command: Option<&str>) -> Choice {
        match command {
            Some(c) => self.moves.get(c).copied().unwrap_or_default(),
            None => self.all,
        }
    }

    pub fn set(&mut self, command: Option<&str>, to: Choice) {
        match command {
            None => self.all = to,
            Some(c) if to == Choice::Auto => {
                self.moves.remove(c);
            }
            Some(c) => {
                self.moves.insert(c.to_string(), to);
            }
        }
    }

    /// As a fight takes it.
    pub fn paint(&self, skills: &Skills) -> Paint {
        Paint {
            all: self.all,
            moves: std::array::from_fn(|k| {
                let s = skills[k].as_ref();
                s.map(|s| self.get(Some(&s.command))).unwrap_or_default()
            }),
        }
    }

    /// `TUDO: GELO · 2 GOLPES DEFINIDOS`.
    pub fn said(&self) -> String {
        let mut out = Vec::new();
        if self.all != Choice::Auto {
            out.push(format!("TUDO: {}", name(self.all)));
        }
        match self.moves.len() {
            0 => {}
            1 => out.push("1 GOLPE DEFINIDO".into()),
            n => out.push(format!("{n} GOLPES DEFINIDOS")),
        }
        if out.is_empty() {
            return "AUTOMÁTICO".into();
        }
        out.join(" · ")
    }
}

type All = BTreeMap<String, Said>;

fn of_panel(p: &Panel) -> All {
    let some = p.fighters.iter().filter(|(_, f)| !f.paint.is_empty());
    some.map(|(k, f)| (k.clone(), f.paint.clone())).collect()
}

fn read(file: &Path) -> Option<All> {
    let text = std::fs::read_to_string(file).ok()?;
    match serde_json::from_str(&text) {
        Ok(a) => Some(a),
        Err(e) => {
            log::warn!("{FILE}: {e}");
            None
        }
    }
}

/// The draft takes what was written last on this device, by whichever of the
/// two games.
pub fn adopt(lib: &Library, draft: &mut Panel) {
    let Some(all) = read(&lib.root.join(FILE)) else {
        return;
    };
    let keys: Vec<String> = of_panel(draft).into_keys().collect();
    for k in keys.iter().chain(all.keys()) {
        let said = all.get(k).cloned().unwrap_or_default();
        draft.change(k, |f| f.paint = said);
    }
}

/// Write what the draft says, or take the file away when that is `live`'s.
pub fn keep(lib: &Library, draft: &Panel, live: &Panel) {
    let (file, all) = (lib.root.join(FILE), of_panel(draft));
    let done = if all == of_panel(live) {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        let tmp = file.with_extension("tmp");
        serde_json::to_string_pretty(&all)
            .map_err(std::io::Error::other)
            .and_then(|t| std::fs::write(&tmp, t))
            .and_then(|()| std::fs::rename(&tmp, &file))
    };
    if let Err(e) = done {
        log::warn!("{FILE}: {e}");
    }
}

static HERE: OnceLock<PathBuf> = OnceLock::new();

/// Where the file is, before any fight.
pub fn start(lib: &Library) {
    let _ = HERE.set(lib.root.join(FILE));
}

/// What is said of the fighters of `w`; `None`: nothing.
pub fn of_world(w: &World) -> Option<Painted> {
    let own = HERE.get().and_then(|f| read(f));
    let all = own.unwrap_or_else(|| of_panel(&crate::panel::get()));
    let mut out = Painted::default();
    for (slot, d) in out.iter_mut().zip(&w.data) {
        if let Some(said) = all.get(&id_key(&dir_id(&d.dir))) {
            log::info!("elements: {}: {}", d.name, said.said());
            *slot = said.paint(&rugen_sim::skills::read(d));
        }
    }
    (out != Painted::default()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_follows_the_name_of_a_move() {
        let mut s = Said::default();
        s.set(Some("skill_2"), Choice::Ice);
        s.set(Some("skill_1"), Choice::Nothing);
        assert_eq!(s.said(), "2 GOLPES DEFINIDOS");
        let skill = |command: &str| {
            Some(rugen_sim::skills::Skill {
                command: command.into(),
                state: 0,
                power: 0,
                states: Vec::new(),
            })
        };
        let mut skills = Skills::default();
        (skills[0], skills[3]) = (skill("skill_2"), skill("other"));
        let p = s.paint(&skills);
        assert_eq!((p.moves[0], p.moves[3]), (Choice::Ice, Choice::Auto));
        s.set(Some("skill_1"), Choice::Auto);
        s.set(Some("skill_2"), Choice::Auto);
        assert!(s.is_empty());
        s.set(None, Choice::Fire);
        assert_eq!(s.said(), "TUDO: FOGO");
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, r#"{"all":"fire"}"#);
    }

    #[test]
    fn the_two_games_share_what_is_not_published() {
        let root = std::env::temp_dir().join(format!("rugen-paint-{}", std::process::id()));
        // (without a chars/ of its own the library would look elsewhere)
        std::fs::create_dir_all(root.join("chars")).unwrap();
        let lib = Library::discover(Some(&root));
        let live = Panel::default();
        let mut mine = Panel::default();
        mine.change("Rukia", |f| f.paint.set(Some("skill_1"), Choice::Ice));
        keep(&lib, &mine, &live);
        // the other game, whose draft says something older
        let mut other = Panel::default();
        other.change("Ace", |f| f.paint.set(None, Choice::Fire));
        other.change("Ace", |f| f.boss = true);
        adopt(&lib, &mut other);
        assert_eq!(of_panel(&other), of_panel(&mine));
        assert!(other.fighter("Ace").unwrap().boss, "the rest stays");
        // published: nothing is left to share
        keep(&lib, &mine, &mine);
        assert!(!root.join(FILE).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
