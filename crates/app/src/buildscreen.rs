//! The BUILD page (`ui/build.toml`), before a fight in a Free Arena or an
//! Arena Brawl: which three of the fighter's moves go on the buttons 1, 2
//! and 3 ([`rugen_sim::skills::Build`]), and which blows its chain has. A recommended build and three of the
//! player's own for each fighter, kept in `builds.json`.
//!
//! A fighter's files rarely name its moves, so each is shown by the fighter
//! doing it, with what it did to somebody standing there
//! ([`rugen_sim::trial`]): found out by a thread while the page is open.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use rugen_sim::CharData;
use rugen_sim::skills::{
    BLOWS, Bonus, Build, CHAIN, PICKS, PLAIN, SLOTS, SPECIALS, Skills, ULTIMATE,
};
use rugen_sim::trial::{Link, Tie, Trial};
use serde_json::{Value, json};

use crate::film::{Camera, Reel};
use crate::game::Transition;
use crate::lang::{t, tf};
use crate::play::FightSetup;
use crate::uiscreen::MemImage;
use crate::versus::Portrait;

/// Builds of one's own for each fighter.
const OWN: usize = 3;
const FILE: &str = "builds.json";
/// What the names of the films begin with: each is big, and only the last is
/// needed.
pub const FILM: &str = "film";
/// Ticks between two [`BuildPage::poll`].
pub const EVERY: u64 = 4;

/// A fighter's builds as `builds.json` has them: the moves by the names of
/// their commands, so an update of the fighter does not mix them up.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    /// 0: the recommended one, else one of `own` from 1.
    using: usize,
    own: [Option<[String; PICKS]>; OWN],
    /// The chain of each of them: `a`, `b`, `c`, and `1` to `3` for the move
    /// on a button; the usual one when missing.
    chains: [Option<String>; OWN],
    /// The bonus of each; [`USUAL`] when missing.
    bonuses: [Option<Bonus>; OWN],
}

/// The bonus of the recommended build and of one whose player chose none.
const USUAL: Bonus = Bonus::Focus;

const LETTERS: &str = "abc123";

fn chain_of(text: &str) -> Option<[Option<u8>; CHAIN]> {
    let mut out = [None; CHAIN];
    for (k, c) in text.chars().enumerate() {
        *out.get_mut(k)? = Some(LETTERS.find(c)? as u8);
    }
    Some(out)
}

fn text_of(chain: &[Option<u8>; CHAIN]) -> String {
    let letter = |k: &u8| LETTERS.chars().nth(usize::from(*k));
    chain.iter().flatten().filter_map(letter).collect()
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
    // (before a button had moves of its own they could be in any order: the
    // first for each button stays)
    let mut set = [false; PICKS];
    for n in names.iter().filter(|n| !n.is_empty()) {
        let is = |s: &Option<rugen_sim::skills::Skill>| s.as_ref().is_some_and(|s| s.command == *n);
        let k = skills.iter().position(is)?;
        if set.get(k / 2) == Some(&false) {
            set[k / 2] = true;
            b.put(k as u8);
        }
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

/// What the window of the page shows in motion.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Show {
    Move(usize),
    Chain(Build),
}

/// What the page asks the thread for.
enum Ask {
    Chain(Build),
    /// (Further away, for a move that reaches there.)
    Film(Show, bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum View {
    #[default]
    Moves,
    Chain,
    Bonus,
}

/// What the thread found out.
enum News {
    /// The moves, how each is done with the usual buttons, and the
    /// fighter's name.
    Moves(Box<(Skills, [String; SLOTS], String)>),
    Tried(usize, Trial, Option<MemImage>),
    /// How the chain of a build went.
    Chain(Build, [Link; CHAIN]),
    /// A pose of a chain.
    Pose((u16, u16), MemImage),
    /// `None`: there is nothing to see.
    Film(Show, Option<(Reel, MemImage)>),
    Failed,
}

/// One player's side of the page.
struct Side {
    /// 0 or 1.
    player: usize,
    id: String,
    name: String,
    news: Option<Receiver<News>>,
    /// Builds whose chain the thread shall do, and the last one sent.
    asks: Option<Sender<Ask>>,
    asked: Option<Build>,
    done: Option<(Build, [Link; CHAIN])>,
    poses: HashSet<(u16, u16)>,
    /// The move in the window, the film asked for last, and the one there is
    /// with the name of its picture and the tick it began.
    show: Option<usize>,
    filmed: Option<Show>,
    film: Option<(Show, Option<Reel>, String)>,
    films: usize,
    since: usize,
    view: View,
    /// The place the next blow goes to.
    place: usize,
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
        let names = own.and_then(|k| self.saved.own.get(k)?.as_ref());
        let mut b = names
            .and_then(|n| build_of(n, s))
            .unwrap_or_else(|| Build::auto(s));
        let chain = own.and_then(|k| self.saved.chains.get(k)?.as_deref());
        if let Some(chain) = chain.and_then(chain_of) {
            let new = Build { chain, ..b };
            if new.fits(s) {
                b = new;
            }
        }
        b.bonus = own
            .and_then(|k| *self.saved.bonuses.get(k)?)
            .unwrap_or(USUAL);
        Some(b)
    }

    /// Keep `b`. The recommended build stays as it is: a change goes to the
    /// first of the player's own not used yet, else to the last.
    fn keep(&mut self, b: &Build) {
        let Some(s) = self.skills.as_ref() else {
            return;
        };
        let names = names_of(b, s);
        if self.saved.using == 0 {
            let free = self.saved.own.iter().position(Option::is_none);
            self.saved.using = free.unwrap_or(OWN - 1) + 1;
        }
        let k = self.saved.using - 1;
        self.saved.own[k] = Some(names);
        self.saved.chains[k] = (b.chain != PLAIN).then(|| text_of(&b.chain));
        self.saved.bonuses[k] = Some(b.bonus);
    }

    /// Put blow `c` in the chosen place of the chain, and go to the next.
    fn link(&mut self, c: u8) {
        let Some(mut b) = self.build() else { return };
        if b.link(self.place, c) {
            self.keep(&b);
            if c < BLOWS {
                self.place = (self.place + 1).min(CHAIN - 1);
            }
        }
    }

    fn unlink(&mut self) {
        let Some(mut b) = self.build() else { return };
        if b.length() > 1 {
            b.unlink();
            self.keep(&b);
            self.place = b.length();
        }
    }

    /// What belongs in the window now.
    fn shown(&self) -> Option<Show> {
        let b = self.build()?;
        if self.view == View::Chain {
            return Some(Show::Chain(b));
        }
        let first = || b.skills.iter().flatten().next().map(|k| usize::from(*k));
        self.show.or_else(first).map(Show::Move)
    }

    /// Have the chain on show done, and what belongs in the window filmed:
    /// once for each change.
    fn ask(&mut self) {
        let (Some(b), Some(tx)) = (self.build(), &self.asks) else {
            return;
        };
        if self.view == View::Chain && self.asked != Some(b) && tx.send(Ask::Chain(b)).is_ok() {
            self.asked = Some(b);
        }
        // (a move is tried first: that says how far it reaches)
        let show = self.shown().filter(|s| match s {
            Show::Move(k) => self.trials[*k].is_some(),
            Show::Chain(_) => true,
        });
        let far = |k: usize| self.trials[k].is_some_and(|t| t.far);
        if show.is_some()
            && show != self.filmed
            && let Some(s) = show
            && tx
                .send(Ask::Film(s, matches!(s, Show::Move(k) if far(k))))
                .is_ok()
        {
            self.filmed = show;
        }
    }

    /// Put move `k` on its button.
    fn put(&mut self, k: usize) {
        let (Some(mut b), Some(s)) = (self.build(), self.skills.as_ref()) else {
            return;
        };
        if k >= ULTIMATE || s[k].is_none() || b.ultimate == Some(k as u8) {
            return;
        }
        b.put(k as u8);
        self.keep(&b);
        self.slot = k / 2;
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
                Ok(News::Chain(b, links)) => self.done = Some((b, links)),
                Ok(News::Pose(key, img)) => {
                    self.poses.insert(key);
                    pics.push((self.pose(key), img));
                }
                Ok(News::Film(show, film)) => {
                    self.films += 1;
                    self.since = 0;
                    let name = format!("{FILM}{}_{}", self.player, self.films);
                    let reel = film.map(|(reel, img)| {
                        pics.push((name.clone(), img));
                        reel
                    });
                    self.film = Some((show, reel, name));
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

    /// The window: a film, or a word while there is none.
    fn window(&self) -> Value {
        let film = self.film.as_ref().filter(|f| Some(f.0) == self.shown());
        let reel = film.and_then(|f| f.1);
        json!({
            "has": reel.is_some(),
            "pic": film.map(|f| format!("mem:{}", f.2)).unwrap_or_default(),
            "crop": reel.map(|r| r.crop(self.since)).unwrap_or_default(),
            "waiting": film.is_none(),
            "none": film.is_some() && reel.is_none(),
        })
    }

    fn pose(&self, key: (u16, u16)) -> String {
        format!("pose{}_{}_{}", self.player, key.0, key.1)
    }

    fn letter(c: u8) -> String {
        let l = LETTERS.chars().nth(usize::from(c)).unwrap_or(' ');
        l.to_ascii_uppercase().to_string()
    }

    /// The places of the chain.
    fn places(&self, b: &Build) -> Vec<Value> {
        let links = self.done.filter(|d| d.0 == *b).map(|d| d.1);
        let n = b.length();
        (0..CHAIN)
            .map(|k| {
                let link = links.map(|l| l[k]).filter(|_| k < n);
                let pose = link.and_then(|l| l.pose).filter(|p| self.poses.contains(p));
                let tie = link.map(|l| l.tie);
                json!({
                    "used": k < n,
                    "next": k == n,
                    "letter": b.chain[k].map(Self::letter).unwrap_or_default(),
                    "has": pose.is_some(),
                    "pic": pose.map(|p| format!("mem:{}", self.pose(p))).unwrap_or_default(),
                    "damage": match link {
                        Some(l) if l.damage > 0 => tf("build.damage", &[("n", &l.damage)]),
                        None if k < n => "...".to_string(),
                        _ => String::new(),
                    },
                    // (nothing comes before the first)
                    "firm": k > 0 && tie == Some(Tie::Firm),
                    "loose": tie == Some(Tie::Loose),
                    "broken": tie == Some(Tie::Broken),
                    "on": self.place == k,
                    "off": self.place != k,
                    "action": format!("build:place:{k}"),
                })
            })
            .collect()
    }

    /// What can go in the chosen place.
    fn blows(&self, b: &Build) -> Vec<Value> {
        (0..BLOWS + PICKS as u8)
            .map(|c| {
                let mut test = *b;
                let slot = c.checked_sub(BLOWS).map(usize::from);
                let mut v = match slot {
                    Some(s) => self.card(b.skills[s]),
                    None => json!({
                        "has": false,
                        "name": tf("build.blow", &[("n", &Self::letter(c))]),
                    }),
                };
                v["letter"] = json!(Self::letter(c));
                v["skill"] = json!(slot.is_some());
                v["plain"] = json!(slot.is_none());
                v["cannot"] = json!(!test.link(self.place, c));
                v["action"] = json!(format!("build:link:{c}"));
                v
            })
            .collect()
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
        let bonus = self.build().unwrap_or_default().bonus;
        let wait = rugen_sim::pad::cool_of(k as u8, bonus);
        let wait = (wait + 30) / 60;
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
                Some(r) if r.hurt => t("build.hurt"),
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

/// The page is away: every move of a fighter has its place on the buttons now
/// ([`rugen_sim::pad`]), and what it will offer next are items and passives.
const OPEN: bool = false;

/// Does a fight like `setup` begin with this page? (Once: the builds are in
/// it from then on.)
pub fn wanted(setup: &FightSetup, training_free: bool) -> bool {
    use crate::game::Mode;
    let arena = match setup.mode {
        Some(Mode::Training) => training_free,
        _ => setup.sim.free || setup.sim.brawl,
    };
    OPEN && arena && setup.net.is_none() && setup.sim.builds.is_none() && !players(setup).is_empty()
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
                    asks: None,
                    asked: None,
                    done: None,
                    poses: HashSet::new(),
                    show: None,
                    filmed: None,
                    film: None,
                    films: 0,
                    since: 0,
                    view: View::Moves,
                    place: 0,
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
        let (asks, asked) = channel();
        (side.news, side.asks) = (Some(rx), Some(asks));
        let data_dir = self.data_dir.clone();
        let spawned = std::thread::Builder::new()
            .name("moves".into())
            .spawn(move || look(&def, &data_dir, &asked, &|n| tx.send(n).is_ok()));
        side.failed = spawned.is_err();
    }

    /// What came in since: whether anything did, and the new pictures. A film
    /// goes on by [`EVERY`] ticks.
    pub fn poll(&mut self) -> (bool, Vec<(String, MemImage)>) {
        self.begin();
        let Some(side) = self.sides.get_mut(self.at) else {
            return (false, Vec::new());
        };
        side.ask();
        let was = side.since;
        side.since += EVERY as usize;
        let reel = side.film.as_ref().and_then(|f| f.1);
        let moves = reel.is_some_and(|r| r.crop(was) != r.crop(side.since));
        let (heard, pics) = side.heard();
        (heard || moves, pics)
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
                    side.saved.chains[n - 1] = (b.chain != PLAIN).then(|| text_of(&b.chain));
                    side.saved.bonuses[n - 1] = Some(b.bonus);
                }
                side.saved.using = n;
                side.place = 0;
            }
            ("slot", Some(n)) if n < PICKS => {
                side.slot = n;
                side.show = side.build().and_then(|b| b.skills[n]).map(usize::from);
            }
            ("ult", _) => side.show = Some(ULTIMATE),
            ("move", Some(k)) if k < ULTIMATE => {
                side.put(k);
                side.show = Some(k);
            }
            ("view", _) if side.skills.is_some() => {
                side.view = match side.view {
                    View::Moves => View::Chain,
                    _ => View::Moves,
                };
                side.place = 0;
            }
            ("bonuses", _) if side.skills.is_some() => {
                side.view = match side.view {
                    View::Bonus => View::Moves,
                    _ => View::Bonus,
                };
            }
            ("bonus", Some(n)) => {
                if let (Some(bonus), Some(b)) = (Bonus::ALL.get(n), side.build())
                    && b.bonus != *bonus
                {
                    side.keep(&Build { bonus: *bonus, ..b });
                }
            }
            // (one after the last is where the chain grows)
            ("place", Some(n)) if side.build().is_some_and(|b| n <= b.length()) => {
                side.place = n.min(CHAIN - 1);
            }
            ("link", Some(c)) => side.link(c as u8),
            ("cut", _) => side.unlink(),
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
            ("back", _) if side.view != View::Moves => side.view = View::Moves,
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
        // (those the chosen button may have)
        let moves: Vec<Value> = Build::choices(side.slot)
            .filter(|&k| skills.is_some_and(|s| s[k].is_some()) && build.ultimate != Some(k as u8))
            .map(|k| {
                let mut c = side.card(Some(k as u8));
                let taken = build.skills[side.slot] == Some(k as u8);
                c["taken"] = json!(taken);
                c["free"] = json!(!taken);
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
            "ready": skills.is_some() && side.view == View::Moves,
            "known": skills.is_some(),
            "combo": skills.is_some() && side.view == View::Chain,
            "bonus_on": skills.is_some() && side.view == View::Bonus,
            "bonuses": bonuses(build.bonus),
            "bonus": tf("build.bonus", &[("n", &bonus_name(build.bonus).0)]),
            "film": side.window(),
            "places": side.places(&build),
            "blows": side.blows(&build),
            "total": match side.done.filter(|d| d.0 == build) {
                Some((_, l)) => {
                    let sum: i32 = l.iter().map(|l| l.damage).sum();
                    tf("build.total", &[("n", &sum)])
                }
                None => t("build.trying").to_string(),
            },
            "switch": match side.view {
                View::Moves => t("build.combo"),
                _ => t("build.skills"),
            },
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

/// A bonus' name and what it does.
fn bonus_name(b: Bonus) -> (&'static str, String) {
    use rugen_sim::pad;
    let than = |v: i32| (v - 100).abs();
    match b {
        Bonus::None => ("", String::new()),
        Bonus::Power => (
            t("build.power"),
            tf("build.power_does", &[("n", &than(pad::POWER))]),
        ),
        Bonus::Guard => (
            t("build.guard"),
            tf("build.guard_does", &[("n", &than(pad::GUARD))]),
        ),
        Bonus::Speed => (
            t("build.speed"),
            tf("build.speed_does", &[("n", &than(pad::SPEED))]),
        ),
        Bonus::Focus => (
            t("build.focus"),
            tf("build.focus_does", &[("n", &than(pad::FOCUS))]),
        ),
        Bonus::Energy => (
            t("build.energy"),
            tf("build.energy_does", &[("n", &than(pad::ENERGY))]),
        ),
    }
}

fn bonuses(on: Bonus) -> Vec<Value> {
    let card = |(n, b): (usize, &Bonus)| {
        let (name, does) = bonus_name(*b);
        json!({
            "name": name,
            "does": does,
            "on": *b == on,
            "off": *b != on,
            "action": format!("build:bonus:{n}"),
        })
    };
    Bonus::ALL.iter().enumerate().map(card).collect()
}

/// Load the fighter of `def` and do each of its moves; `told` is `false` once
/// nobody listens.
fn look(def: &Path, data_dir: &Path, asked: &Receiver<Ask>, told: &dyn Fn(News) -> bool) {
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
    let paint = rugen_content::Sprites::of(def, &data.sff);
    let mut sent = HashSet::new();
    let mut chain = |b: Build| {
        let links = rugen_sim::trial::chain(&range, &b, &mut |_| ());
        for p in links.iter().filter_map(|l| l.pose) {
            if sent.insert(p)
                && let Some(img) = paint.get(p)
                && !told(News::Pose(p, img))
            {
                return false;
            }
        }
        told(News::Chain(b, links))
    };
    let film = |show: Show, far: bool| {
        let mut cam = Camera::default();
        let mut see = |w: &rugen_sim::World| cam.see(w);
        match show {
            Show::Move(k) => rugen_sim::trial::watch(&range, k, far, &mut see),
            Show::Chain(b) => {
                rugen_sim::trial::chain(&range, &b, &mut see);
            }
        }
        told(News::Film(show, cam.film(&paint, &data.sff)))
    };
    // (only the last change of each kind counts)
    let mut answer = |first: Option<Ask>| {
        let (mut b, mut f) = (None, None);
        for a in first.into_iter().chain(asked.try_iter()) {
            match a {
                Ask::Chain(x) => b = Some(x),
                Ask::Film(show, far) => f = Some((show, far)),
            }
        }
        b.is_none_or(&mut chain) && f.is_none_or(|(show, far)| film(show, far))
    };
    for k in (0..SLOTS).filter(|&k| skills[k].is_some()) {
        // (what somebody waits for goes first)
        if !answer(None) {
            return;
        }
        let trial = rugen_sim::trial::trial(&range, k);
        let pic = trial.pose.and_then(|p| paint.get(p));
        if !told(News::Tried(k, trial, pic)) {
            return;
        }
    }
    while let Ok(a) = asked.recv() {
        if !answer(Some(a)) {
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
            asks: None,
            asked: None,
            done: None,
            poses: HashSet::new(),
            show: None,
            filmed: None,
            film: None,
            films: 0,
            since: 0,
            view: View::Moves,
            place: 0,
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
        assert_eq!(s.build().unwrap().skills, [Some(0), Some(3), Some(4)]);
        assert_eq!(s.slot, 1, "it is on show");
        s.put(5);
        assert_eq!(s.build().unwrap().skills, [Some(0), Some(3), Some(5)]);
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
    fn a_chain_is_kept_with_its_build() {
        let mut s = side();
        s.place = 3;
        s.link(1);
        assert_eq!((s.saved.using, s.place), (1, 4));
        s.link(BLOWS + 2);
        assert_eq!(s.saved.chains[0].as_deref(), Some("aaab3"));
        assert_eq!(s.build().unwrap().chain, [0, 0, 0, 1, 5].map(Some));
        // the moves change, the chain stays
        s.put(3);
        assert_eq!(s.saved.chains[0].as_deref(), Some("aaab3"));
        // a move cannot begin it
        s.place = 0;
        s.link(BLOWS);
        assert_eq!(s.saved.chains[0].as_deref(), Some("aaab3"));
        s.unlink();
        s.unlink();
        assert_eq!(s.build().unwrap().chain, PLAIN);
        assert_eq!((s.saved.chains[0].as_deref(), s.place), (None, 3));
        // the recommended one keeps the usual chain; so does a wrong text
        s.saved.chains[0] = Some("aaaaaa".into());
        assert_eq!(s.build().unwrap().chain, PLAIN);
        s.saved.chains[0] = Some("1a".into());
        assert_eq!(s.build().unwrap().chain, PLAIN);
        // a file from before the chains
        let old = r#"{"using":1,"own":[["m3","m1","m4"],null,null]}"#;
        let old: Saved = serde_json::from_str(old).unwrap();
        s.saved = old;
        // (its first move was one of button 2's)
        assert_eq!(s.build().unwrap().skills, [Some(1), Some(3), Some(4)]);
        assert_eq!(s.build().unwrap().chain, PLAIN);
    }

    #[test]
    fn a_bonus_is_kept_with_its_build() {
        let mut s = side();
        assert_eq!(s.build().unwrap().bonus, USUAL);
        let b = s.build().unwrap();
        s.keep(&Build {
            bonus: Bonus::Guard,
            ..b
        });
        assert_eq!((s.saved.using, s.build().unwrap().bonus), (1, Bonus::Guard));
        s.put(3);
        assert_eq!(s.build().unwrap().bonus, Bonus::Guard);
        let text = serde_json::to_string(&s.saved).unwrap();
        assert!(text.contains("\"guard\""), "{text}");
        assert_eq!(serde_json::from_str::<Saved>(&text).unwrap(), s.saved);
        s.saved.using = 0;
        assert_eq!(s.build().unwrap().bonus, USUAL);
    }

    #[test]
    fn the_window_shows_what_was_touched_last() {
        let mut s = side();
        assert_eq!(s.shown(), Some(Show::Move(0)));
        s.show = Some(ULTIMATE);
        assert_eq!(s.shown(), Some(Show::Move(ULTIMATE)));
        s.view = View::Chain;
        assert_eq!(s.shown(), s.build().map(Show::Chain));
        // a film of something else is not it
        s.film = Some((Show::Move(1), None, String::new()));
        assert_eq!(s.window()["waiting"], true);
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
        assert_eq!(
            build_of(&names, &skills()).unwrap().skills,
            s.build().unwrap().skills
        );
        // an update took one of them away: the recommended one instead
        let mut less = skills();
        less[3] = None;
        assert_eq!(build_of(&names, &less), None);
        std::fs::write(root.join(FILE), "{ not json").unwrap();
        assert!(load(&root).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
