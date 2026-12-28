//! The BUILD page (`ui/build.toml`), before a fight in a Free Arena or an
//! Arena Brawl: which three of the fighter's moves go on the buttons 1, 2
//! and 3 ([`rugen_sim::skills::Build`]). A recommended build and three of the
//! player's own for each fighter, kept in `builds.json`.
//!
//! A fighter's files rarely name its moves, so each is shown by the fighter
//! doing it, with what it did to somebody standing there
//! ([`rugen_sim::trial`]): found out by a thread while the page is open.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rugen_sim::CharData;
use rugen_sim::skills::{Build, PICKS, SLOTS, SPECIALS, Skills, ULTIMATE};
use rugen_sim::trial::Trial;
use serde_json::{Value, json};

use crate::game::Transition;
use crate::lang::{t, tf};
use crate::play::FightSetup;
use crate::uiscreen::MemImage;
use crate::versus::Portrait;

/// Builds of one's own for each fighter.
const OWN: usize = 3;
const FILE: &str = "builds.json";

/// A fighter's builds as `builds.json` has them: the moves by the names of
/// their commands, so an update of the fighter does not mix them up.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    /// 0: the recommended one, else one of `own` from 1.
    using: usize,
    own: [Option<[String; PICKS]>; OWN],
}

type File = BTreeMap<String, Saved>;

fn load(root: &Path) -> File {
    let text = std::fs::read_to_string(root.join(FILE)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn store(root: &Path, id: &str, s: &Saved) {
    let mut all = load(root);
    all.insert(id.to_ascii_lowercase(), s.clone());
    let path = root.join(FILE);
    let part = root.join(format!("{FILE}.part"));
    let done = serde_json::to_string_pretty(&all)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&part, text))
        .and_then(|()| std::fs::rename(&part, &path));
    if let Err(e) = done {
        log::warn!("{}: {e}", path.display());
    }
}

/// `names` as a build of a fighter with `skills`, if it still can be one.
fn build_of(names: &[String; PICKS], skills: &Skills) -> Option<Build> {
    let mut b = Build::auto(skills);
    for (to, n) in b.skills.iter_mut().zip(names) {
        let is = |s: &Option<rugen_sim::skills::Skill>| s.as_ref().is_some_and(|s| s.command == *n);
        *to = if n.is_empty() {
            None
        } else {
            Some(skills.iter().position(is)? as u8)
        };
    }
    b.fits(skills).then_some(b)
}

fn names_of(b: &Build, skills: &Skills) -> [String; PICKS] {
    b.skills.map(|k| {
        k.and_then(|k| skills[usize::from(k)].as_ref())
            .map(|s| s.command.clone())
            .unwrap_or_default()
    })
}

/// What the thread found out.
enum News {
    /// The moves, how each is done with the usual buttons, and the
    /// fighter's name.
    Moves(Box<(Skills, [String; SLOTS], String)>),
    Tried(usize, Trial, Option<MemImage>),
    Failed,
}

/// One player's side of the page.
struct Side {
    /// 0 or 1.
    player: usize,
    id: String,
    name: String,
    news: Option<Receiver<News>>,
    skills: Option<Skills>,
    motions: [String; SLOTS],
    trials: [Option<Trial>; SLOTS],
    pics: [bool; SLOTS],
    saved: Saved,
    /// The button the next move goes on.
    slot: usize,
    failed: bool,
}

impl Side {
    fn build(&self) -> Option<Build> {
        let s = self.skills.as_ref()?;
        let own = self.saved.using.checked_sub(1);
        let own = own.and_then(|k| self.saved.own.get(k)?.as_ref());
        Some(
            own.and_then(|n| build_of(n, s))
                .unwrap_or_else(|| Build::auto(s)),
        )
    }

    /// Put move `k` on the chosen button. The recommended build stays as it
    /// is: the change goes to the first of the player's own not used yet,
    /// else to the last.
    fn put(&mut self, k: usize) {
        let (Some(mut b), Some(s)) = (self.build(), self.skills.as_ref()) else {
            return;
        };
        if k >= ULTIMATE || s[k].is_none() || b.ultimate == Some(k as u8) {
            return;
        }
        b.put(self.slot, k as u8);
        let names = names_of(&b, s);
        if self.saved.using == 0 {
            let free = self.saved.own.iter().position(Option::is_none);
            self.saved.using = free.unwrap_or(OWN - 1) + 1;
        }
        self.saved.own[self.saved.using - 1] = Some(names);
        self.slot = (self.slot + 1) % PICKS;
    }

    fn heard(&mut self) -> (bool, Vec<(String, MemImage)>) {
        let (mut moved, mut pics) = (false, Vec::new());
        while let Some(rx) = &self.news {
            match rx.try_recv() {
                Ok(News::Moves(m)) => {
                    (self.skills, self.motions) = (Some(m.0), m.1);
                    if self.name.is_empty() {
                        self.name = m.2.to_uppercase();
                    }
                }
                Ok(News::Tried(k, trial, img)) => {
                    self.trials[k] = Some(trial);
                    if let Some(img) = img {
                        self.pics[k] = true;
                        pics.push((self.pic(k), img));
                    }
                }
                Ok(News::Failed) => self.failed = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.failed |= self.skills.is_none();
                    self.news = None;
                }
            }
            moved = true;
        }
        (moved, pics)
    }

    fn pic(&self, k: usize) -> String {
        format!("build{}_{k}", self.player)
    }

    /// A move as a card shows it.
    fn card(&self, k: Option<u8>) -> Value {
        let Some(k) = k.map(usize::from) else {
            return json!({ "has": false, "none": true });
        };
        let sup = k >= SPECIALS;
        let name = if k == ULTIMATE {
            t("build.ultimate").to_string()
        } else if sup {
            tf("build.super", &[("n", &(k - SPECIALS + 1))])
        } else {
            tf("build.special", &[("n", &(k + 1))])
        };
        let trial = self.trials[k];
        let wait = rugen_sim::pad::COOL[usize::from(sup)] / 60;
        json!({
            "has": self.pics[k],
            "none": false,
            "pic": format!("mem:{}", self.pic(k)),
            "name": name,
            "motion": self.motions[k],
            "super": sup,
            "wait": tf("build.wait", &[("n", &wait)]),
            "damage": match trial {
                Some(r) if r.damage > 0 => tf("build.damage", &[("n", &r.damage)]),
                Some(_) => t("build.no_damage").to_string(),
                None => "...".to_string(),
            },
            "reach": match trial {
                Some(r) if r.far => t("build.far"),
                Some(r) if r.damage > 0 => t("build.near"),
                _ => "",
            },
            "far": trial.is_some_and(|t| t.far),
        })
    }
}

pub struct BuildPage {
    root: PathBuf,
    data_dir: PathBuf,
    fight: Option<(FightSetup, [Portrait; 2])>,
    sides: Vec<Side>,
    at: usize,
}

/// Does a fight like `setup` begin with this page? (Once: the builds are in
/// it from then on.)
pub fn wanted(setup: &FightSetup, training_free: bool) -> bool {
    use crate::game::Mode;
    let arena = match setup.mode {
        Some(Mode::Training) => training_free,
        _ => setup.sim.free || setup.sim.brawl,
    };
    arena && setup.net.is_none() && setup.sim.builds.is_none() && !players(setup).is_empty()
}

/// The sides somebody plays.
fn players(setup: &FightSetup) -> Vec<usize> {
    let training = setup.mode == Some(crate::game::Mode::Training);
    (0..2)
        .filter(|&i| setup.ai[i] == 0 && !(training && i == 1))
        .collect()
}

impl BuildPage {
    pub fn new(root: &Path, data_dir: &Path, setup: FightSetup, portraits: [Portrait; 2]) -> Self {
        let all = load(root);
        let sides = players(&setup)
            .into_iter()
            .map(|player| {
                let mut id = setup.ids[player].clone();
                if id.is_empty() {
                    let def = if player == 0 { &setup.p1 } else { &setup.p2 };
                    id = def
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }
                Side {
                    player,
                    name: portraits[player].name.to_uppercase(),
                    saved: all
                        .get(&id.to_ascii_lowercase())
                        .cloned()
                        .unwrap_or_default(),
                    id,
                    news: None,
                    skills: None,
                    motions: Default::default(),
                    trials: [None; SLOTS],
                    pics: [false; SLOTS],
                    slot: 0,
                    failed: false,
                }
            })
            .collect();
        let mut page = Self {
            root: root.to_path_buf(),
            data_dir: data_dir.to_path_buf(),
            fight: Some((setup, portraits)),
            sides,
            at: 0,
        };
        page.begin();
        page
    }

    /// Look at the fighter on show, once it is ready.
    fn begin(&mut self) {
        let (Some((setup, _)), Some(side)) = (&self.fight, self.sides.get_mut(self.at)) else {
            return;
        };
        if side.news.is_some() || side.skills.is_some() || side.failed {
            return;
        }
        let path = if side.player == 0 {
            &setup.p1
        } else {
            &setup.p2
        };
        let def = match crate::prepare::pending_of(path) {
            None => path.clone(),
            Some((stage, id)) => {
                use crate::prepare::State;
                let Some(p) = crate::prepare::get() else {
                    side.failed = true;
                    return;
                };
                match p.state(stage, &id) {
                    Some(State::Ready(r)) => r.1.def_path(&r.0),
                    Some(State::Failed(_)) | None => {
                        side.failed = true;
                        return;
                    }
                    Some(_) => {
                        p.prioritize(stage, &id);
                        return;
                    }
                }
            }
        };
        let (tx, rx) = channel();
        side.news = Some(rx);
        let data_dir = self.data_dir.clone();
        let spawned = std::thread::Builder::new()
            .name("moves".into())
            .spawn(move || look(&def, &data_dir, &|n| tx.send(n).is_ok()));
        side.failed = spawned.is_err();
    }

    /// What came in since: whether anything did, and the new pictures.
    pub fn poll(&mut self) -> (bool, Vec<(String, MemImage)>) {
        self.begin();
        self.sides
            .get_mut(self.at)
            .map_or((false, Vec::new()), Side::heard)
    }

    /// `build:<what>[:<n>]` without the prefix.
    pub fn action(&mut self, a: &str) -> Option<Transition> {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let n = arg.parse::<usize>().ok();
        let side = self.sides.get_mut(self.at)?;
        match (what, n) {
            ("tab", Some(n)) if n <= OWN => {
                // (one of its own begins as what is on show)
                if n > 0
                    && side.saved.own[n - 1].is_none()
                    && let (Some(b), Some(s)) = (side.build(), side.skills.as_ref())
                {
                    side.saved.own[n - 1] = Some(names_of(&b, s));
                }
                side.saved.using = n;
            }
            ("slot", Some(n)) if n < PICKS => side.slot = n,
            ("move", Some(k)) => side.put(k),
            ("go", _) => {
                if side.skills.is_some() {
                    store(&self.root, &side.id, &side.saved);
                } else if !side.failed {
                    return None;
                }
                self.at += 1;
                if self.at < self.sides.len() {
                    self.begin();
                    return None;
                }
                let (mut setup, portraits) = self.fight.take()?;
                let mut builds = [None; 2];
                for s in &self.sides {
                    builds[s.player] = s.build();
                }
                setup.sim.builds = Some(builds);
                return Some(Transition::Versus(setup, portraits));
            }
            ("back", _) => {
                if self.at > 0 {
                    self.at -= 1;
                    return None;
                }
                let mode = self.fight.take()?.0.mode?;
                return Some(Transition::Select(mode));
            }
            _ => {}
        }
        None
    }

    pub fn data(&self) -> Value {
        let Some(side) = self.sides.get(self.at) else {
            return Value::Null;
        };
        let build = side.build().unwrap_or_default();
        let on = |k: usize| build.skills.iter().position(|s| *s == Some(k as u8));
        let tabs: Vec<Value> = (0..=OWN)
            .map(|n| {
                let used = n == 0 || side.saved.own[n - 1].is_some();
                json!({
                    "label": if n == 0 {
                        t("build.recommended").to_string()
                    } else {
                        tf("build.own", &[("n", &n)])
                    },
                    "on": side.saved.using == n,
                    "off": side.saved.using != n,
                    "empty": !used,
                    "action": format!("build:tab:{n}"),
                })
            })
            .collect();
        let slots: Vec<Value> = (0..PICKS)
            .map(|n| {
                let mut c = side.card(build.skills[n]);
                c["n"] = json!(n + 1);
                c["on"] = json!(side.slot == n);
                c["off"] = json!(side.slot != n);
                c["action"] = json!(format!("build:slot:{n}"));
                c
            })
            .collect();
        let skills = side.skills.as_ref();
        let moves: Vec<Value> = (0..ULTIMATE)
            .filter(|&k| skills.is_some_and(|s| s[k].is_some()) && build.ultimate != Some(k as u8))
            .map(|k| {
                let mut c = side.card(Some(k as u8));
                let at = on(k);
                c["taken"] = json!(at.is_some());
                c["on"] = json!(at.map_or(String::new(), |n| (n + 1).to_string()));
                c["action"] = json!(format!("build:move:{k}"));
                c
            })
            .collect();
        let mut ult = side.card(build.ultimate);
        ult["wait"] = json!(t("build.full_ki"));
        json!({
            "name": side.name,
            "who": if self.sides.len() > 1 {
                tf("build.player", &[("n", &(side.player + 1))])
            } else {
                String::new()
            },
            "ready": skills.is_some(),
            "loading": skills.is_none() && !side.failed,
            "failed": side.failed,
            "tabs": tabs,
            "slots": slots,
            "ult": ult,
            "moves": moves,
            "pick": tf("build.pick", &[("n", &(side.slot + 1))]),
        })
    }
}

/// Load the fighter of `def` and do each of its moves; `told` is `false` once
/// nobody listens.
fn look(def: &Path, data_dir: &Path, told: &dyn Fn(News) -> bool) {
    let data = match CharData::load_with_data(def, data_dir) {
        Ok(d) => d,
        Err(e) => {
            log::warn!("the moves of {}: {e:#}", def.display());
            told(News::Failed);
            return;
        }
    };
    let skills = rugen_sim::skills::read(&data);
    let motions = std::array::from_fn(|k| {
        let name = skills[k].as_ref().map(|s| s.command.as_str());
        name.map(|n| crate::screeninfo::motion(def, n))
            .unwrap_or_default()
    });
    if !told(News::Moves(Box::new((
        skills.clone(),
        motions,
        data.display_name.clone(),
    )))) {
        return;
    }
    let Some(range) = rugen_sim::trial::range(&data) else {
        return;
    };
    for k in (0..SLOTS).filter(|&k| skills[k].is_some()) {
        let trial = rugen_sim::trial::trial(&range, k);
        let pic = trial
            .pose
            .and_then(|p| rugen_content::sprite_of(def, &data.sff, p));
        if !told(News::Tried(k, trial, pic)) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_sim::skills::Skill;

    fn skills() -> Skills {
        std::array::from_fn(|k| {
            Some(Skill {
                command: format!("m{k}"),
                state: 0,
                power: 0,
                states: Vec::new(),
            })
        })
    }

    fn side() -> Side {
        Side {
            player: 0,
            id: "kfm".into(),
            name: "KFM".into(),
            news: None,
            skills: Some(skills()),
            motions: Default::default(),
            trials: [None; SLOTS],
            pics: [false; SLOTS],
            saved: Saved::default(),
            slot: 0,
            failed: false,
        }
    }

    #[test]
    fn the_recommended_build_stays_and_a_change_is_ones_own() {
        let mut s = side();
        let auto = s.build().unwrap();
        s.put(3);
        assert_eq!(s.saved.using, 1);
        assert_eq!(s.build().unwrap().skills, [Some(3), Some(1), Some(4)]);
        assert_eq!(s.slot, 1, "the next move goes on the next button");
        s.put(5);
        assert_eq!(s.build().unwrap().skills, [Some(3), Some(5), Some(1)]);
        s.saved.using = 0;
        assert_eq!(s.build().unwrap(), auto);
        // the next change is another one's
        s.put(2);
        assert_eq!(s.saved.using, 2);
        // the ultimate has a button already
        let was = s.build();
        s.put(ULTIMATE);
        assert_eq!(s.build(), was);
    }

    #[test]
    fn builds_are_kept_by_the_names_of_their_moves() {
        let root = std::env::temp_dir().join(format!("rugen-builds-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut s = side();
        s.put(3);
        store(&root, "KFM", &s.saved);
        store(&root, "other", &Saved::default());
        let back = load(&root);
        assert_eq!(back.get("kfm"), Some(&s.saved));
        assert_eq!(back.len(), 2);
        let names = back["kfm"].own[0].clone().unwrap();
        assert_eq!(build_of(&names, &skills()), s.build());
        // an update took one of them away: the recommended one instead
        let mut less = skills();
        less[3] = None;
        assert_eq!(build_of(&names, &less), None);
        std::fs::write(root.join(FILE), "{ not json").unwrap();
        assert!(load(&root).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
