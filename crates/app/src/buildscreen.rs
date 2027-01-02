//! The BUILD page (`ui/build.toml`), before a fight in a Free Arena or an
//! Arena Brawl: the two items and the passive a player takes along
//! ([`rugen_sim::skills::Build`]). A recommended build and three of the
//! player's own for each fighter, kept in `builds.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rugen_sim::pad;
use rugen_sim::skills::{Bonus, Build, ITEMS};
use serde_json::{Value, json};

use crate::game::Transition;
use crate::lang::{t, tf};
use crate::play::FightSetup;
use crate::versus::Portrait;

/// Builds of one's own for each fighter.
const OWN: usize = 3;
const FILE: &str = "builds.json";
/// The recommended build: life, ki, and moves that cost less of it.
const USUAL: Build = Build {
    items: [Some(0), Some(1)],
    bonus: Bonus::Focus,
};

/// A fighter's builds as `builds.json` has them. (What the file kept before
/// there were items has other names and is let go.)
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    /// 0: the recommended one, else one of `kits` from 1.
    using: usize,
    kits: [Option<Build>; OWN],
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

/// Ticks between two looks at the page's effects ([`BuildPage::tick`]).
pub const EVERY: u32 = 2;
/// The pictures of an effect, four by four in its sheet, and how many of them
/// pass in a second: the light along a card, the one in a ring, a burst.
const SHOTS: u32 = 16;
const EDGE_RATE: u32 = 16;
const GLOW_RATE: u32 = 20;
const HIT_RATE: u32 = 30;

/// What the line under the cards tells of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum About {
    Item(u8),
    Bonus(Bonus),
}

/// One player's side of the page.
struct Side {
    /// 0 or 1.
    player: usize,
    id: String,
    name: String,
    saved: Saved,
    about: Option<About>,
    /// What was chosen a moment ago, and the tick it was: it bursts.
    hit: Option<(About, u32)>,
    /// The fighter standing, once it was read.
    sprite: Option<PathBuf>,
    reading: Option<Receiver<Option<PathBuf>>>,
}

/// What the player last took along for the fighter `def`.
pub fn kept(root: &Path, def: &Path) -> Build {
    let id = def.file_stem().map(|n| n.to_string_lossy().to_lowercase());
    let all = load(root);
    id.and_then(|id| all.get(&id)).map_or(USUAL, Saved::build)
}

impl Side {
    fn build(&self) -> Build {
        self.saved.build()
    }
}

impl Saved {
    fn build(&self) -> Build {
        let own = self.using.checked_sub(1);
        let mut b = own.and_then(|k| *self.kits.get(k)?).unwrap_or(USUAL);
        // (a file somebody wrote: only what is on the page, and no two alike)
        for n in &mut b.items {
            *n = n.filter(|n| ITEMS.contains(n));
        }
        if b.items[0] == b.items[1] {
            b.items[1] = None;
        }
        b
    }
}

impl Side {
    /// Keep `b`. The recommended build stays as it is: a change goes to the
    /// first of the player's own not used yet, else to the last.
    fn keep(&mut self, b: Build) {
        if self.saved.using == 0 {
            let free = self.saved.kits.iter().position(Option::is_none);
            self.saved.using = free.unwrap_or(OWN - 1) + 1;
        }
        self.saved.kits[self.saved.using - 1] = Some(b);
    }

    /// Take item `n` along or leave it; a third takes the place of the first.
    fn item(&mut self, n: u8) {
        self.about = Some(About::Item(n));
        let mut b = self.build();
        b.items = match b.items {
            [a, c] if a == Some(n) => [c, None],
            [a, c] if c == Some(n) => [a, None],
            [None, c] => [Some(n), c],
            [a, None] => [a, Some(n)],
            [_, c] => [c, Some(n)],
        };
        self.keep(b);
    }

    /// Take this passive along; the one it has is left.
    fn bonus(&mut self, bonus: Bonus) {
        self.about = Some(About::Bonus(bonus));
        let b = self.build();
        let bonus = if b.bonus == bonus { Bonus::None } else { bonus };
        self.keep(Build { bonus, ..b });
    }

    fn takes(&self, a: About) -> bool {
        let b = self.build();
        match a {
            About::Item(n) => b.items.contains(&Some(n)),
            About::Bonus(o) => b.bonus == o,
        }
    }

    fn bursts(&self, a: About) -> bool {
        self.hit.is_some_and(|h| h.0 == a)
    }
}

pub struct BuildPage {
    root: PathBuf,
    fight: Option<(FightSetup, [Portrait; 2])>,
    sides: Vec<Side>,
    at: usize,
    ticks: u32,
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

/// The part of a sheet with picture `n` of an effect.
fn shot(n: u32) -> String {
    let n = n % SHOTS;
    let at = |v: u32| f64::from(v) / 4.0;
    format!("{} {} 0.25 0.25", at(n % 4), at(n / 4))
}

/// Read the fighter `def` as it stands, once for each version of it: the
/// picture is kept in `cache`.
fn stand(def: PathBuf, cache: &Path) -> Receiver<Option<PathBuf>> {
    use std::hash::{Hash, Hasher};
    let mut of = std::hash::DefaultHasher::new();
    def.hash(&mut of);
    // (one in a package has no file of its own: then the package's)
    if let Some(m) = def.ancestors().find_map(|p| std::fs::metadata(p).ok()) {
        (m.len(), m.modified().ok()).hash(&mut of);
    }
    let dir = cache.join("standing").join(format!("{:016x}", of.finish()));
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let file = dir.join("stand.png");
        let there = file.exists()
            || rugen_content::standing_look(&def, &dir).unwrap_or_else(|e| {
                log::warn!("{}: standing: {e}", def.display());
                false
            });
        let _ = tx.send(there.then_some(file));
    });
    rx
}

impl BuildPage {
    pub fn new(root: &Path, cache: &Path, setup: FightSetup, portraits: [Portrait; 2]) -> Self {
        let all = load(root);
        let sides = players(&setup)
            .into_iter()
            .map(|player| {
                let mut id = setup.ids[player].clone();
                let def = if player == 0 { &setup.p1 } else { &setup.p2 };
                if id.is_empty() {
                    id = def
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }
                let saved = all.get(&id.to_ascii_lowercase());
                Side {
                    player,
                    name: match portraits[player].name.as_str() {
                        "" => id.to_uppercase(),
                        name => name.to_uppercase(),
                    },
                    saved: saved.cloned().unwrap_or_default(),
                    id,
                    about: None,
                    hit: None,
                    sprite: None,
                    reading: Some(stand(def.clone(), cache)),
                }
            })
            .collect();
        Self {
            root: root.to_path_buf(),
            fight: Some((setup, portraits)),
            sides,
            at: 0,
            ticks: 0,
        }
    }

    /// [`EVERY`] ticks went by. True when there is more to show than the next
    /// picture of the effects ([`BuildPage::effects`]).
    pub fn tick(&mut self) -> bool {
        self.ticks += EVERY;
        let now = self.ticks;
        let mut news = false;
        for s in &mut self.sides {
            if s.hit.is_some_and(|h| (now - h.1) * HIT_RATE / 60 >= SHOTS) {
                s.hit = None;
                news = true;
            }
            if let Some(rx) = &s.reading {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => {}
                    got => {
                        s.sprite = got.ok().flatten();
                        s.reading = None;
                        news = true;
                    }
                }
            }
        }
        news
    }

    pub fn effects(&self) -> Value {
        let hit = self.sides.get(self.at).and_then(|s| s.hit);
        json!({
            "edge": shot(self.ticks * EDGE_RATE / 60),
            "glow": shot(self.ticks * GLOW_RATE / 60),
            "hit": shot(hit.map_or(0, |h| (self.ticks - h.1) * HIT_RATE / 60)),
        })
    }

    /// `build:<what>[:<n>]` without the prefix.
    pub fn action(&mut self, a: &str) -> Option<Transition> {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let n = arg.parse::<usize>().ok();
        let side = self.sides.get_mut(self.at)?;
        match (what, n) {
            ("tab", Some(n)) if n <= OWN => {
                // (one of its own begins as what is on show)
                let b = side.build();
                if let Some(k) = n.checked_sub(1) {
                    side.saved.kits[k].get_or_insert(b);
                }
                side.saved.using = n;
                side.about = None;
            }
            ("item" | "bonus", Some(n)) => {
                if what == "bonus" {
                    side.bonus(*Bonus::ALL.get(n)?);
                } else {
                    side.item(*ITEMS.iter().find(|i| usize::from(**i) == n)?);
                }
                let on = side.about.filter(|a| side.takes(*a));
                side.hit = on.map(|a| (a, self.ticks));
            }
            ("go", _) => {
                store(&self.root, &side.id, &side.saved);
                self.at += 1;
                if self.at < self.sides.len() {
                    return None;
                }
                let (mut setup, portraits) = self.fight.take()?;
                let mut builds = [None; 2];
                for s in &self.sides {
                    builds[s.player] = Some(s.build());
                }
                setup.sim.builds = Some(builds);
                return Some(Transition::Versus(setup, portraits));
            }
            ("back", _) => {
                if self.at > 0 {
                    self.at -= 1;
                    return None;
                }
                return self.fight.take()?.0.pick_again();
            }
            _ => {}
        }
        None
    }

    pub fn data(&self) -> Value {
        let Some(side) = self.sides.get(self.at) else {
            return Value::Null;
        };
        let build = side.build();
        let tabs: Vec<Value> = (0..=OWN)
            .map(|n| {
                json!({
                    "label": if n == 0 {
                        t("build.recommended").to_string()
                    } else {
                        tf("build.own", &[("n", &n)])
                    },
                    "on": side.saved.using == n,
                    "off": side.saved.using != n,
                    "empty": n > 0 && side.saved.kits[n - 1].is_none(),
                    "action": format!("build:tab:{n}"),
                })
            })
            .collect();
        let items: Vec<Value> = ITEMS
            .iter()
            .map(|n| {
                let at = build.items.iter().position(|i| i.as_ref() == Some(n));
                json!({
                    "name": t(&format!("items.{n}")),
                    "pic": item_pic(*n),
                    "place": at.map(|k| (k + 1).to_string()).unwrap_or_default(),
                    "on": at.is_some(),
                    "off": at.is_none(),
                    "hit": side.bursts(About::Item(*n)),
                    "action": format!("build:item:{n}"),
                })
            })
            .collect();
        let bonuses: Vec<Value> = Bonus::ALL
            .iter()
            .enumerate()
            .map(|(n, b)| {
                let w = words(*b);
                json!({
                    "name": w.name,
                    "big": w.big,
                    "does": w.short,
                    "pic": bonus_pic(n),
                    "on": *b == build.bonus,
                    "off": *b != build.bonus,
                    "hit": side.bursts(About::Bonus(*b)),
                    "action": format!("build:bonus:{n}"),
                })
            })
            .collect();
        let mut slots: Vec<Value> = (build.items.iter().enumerate())
            .map(|(k, i)| {
                let place = tf("build.slot_item", &[("n", &(k + 1))]);
                json!({
                    "name": match i {
                        Some(n) => t(&format!("items.{n}")).to_string(),
                        None => format!("{place} {}", t("build.no_item")),
                    },
                    "kind": "",
                    "pic": i.map(item_pic).unwrap_or_default(),
                    "on": i.is_some(),
                    "off": i.is_none(),
                    "blue": i.is_some(),
                    "gold": false,
                    "plus": i.is_none(),
                })
            })
            .collect();
        let taken = Bonus::ALL.iter().position(|b| *b == build.bonus);
        slots.push(json!({
            "name": if taken.is_some() { words(build.bonus).name } else { t("build.no_passive") },
            "kind": t("build.passive"),
            "pic": taken.map(bonus_pic).unwrap_or_default(),
            "on": taken.is_some(),
            "off": taken.is_none(),
            "blue": false,
            "gold": taken.is_some(),
            "plus": false,
        }));
        let (name, pic, does) = match side.about {
            Some(About::Item(n)) => (
                t(&format!("items.{n}")),
                item_pic(n),
                t(&format!("build_items.{n}")).to_string(),
            ),
            Some(About::Bonus(b)) => {
                let w = words(b);
                let at = Bonus::ALL.iter().position(|o| *o == b);
                (w.name, bonus_pic(at.unwrap_or_default()), w.does)
            }
            None => ("", String::new(), t("build.how").to_string()),
        };
        let taken_items = build.items.iter().flatten().count();
        json!({
            "name": side.name,
            "who": if self.sides.len() > 1 {
                tf("build.player", &[("n", &(side.player + 1))])
            } else {
                String::new()
            },
            "sprite": side.sprite.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            "tabs": tabs,
            "slots": slots,
            "items": items,
            "items_n": format!("{taken_items} / {}", build.items.len()),
            "bonuses": bonuses,
            "bonus_n": format!("{} / 1", i32::from(taken.is_some())),
            "about": {
                "name": name,
                "pic": pic,
                "blue": !matches!(side.about, Some(About::Bonus(_))),
                "gold": matches!(side.about, Some(About::Bonus(_))),
            },
            "does": does,
            "fx": self.effects(),
        })
    }
}

/// The picture of item `n`, in the motif.
fn item_pic(n: u8) -> String {
    format!("build/item_{n}.webp")
}

/// The picture of the passive `n` of [`Bonus::ALL`].
fn bonus_pic(n: usize) -> String {
    format!("build/bonus_{n}.webp")
}

/// What is said of a passive: all of it, and on its card a number and what
/// that is of.
struct Words {
    name: &'static str,
    does: String,
    big: String,
    short: String,
}

fn words(b: Bonus) -> Words {
    let pct = |v: i32| format!("{:+}%", v - 100);
    // (what comes back in less time is that much faster)
    let (key, n, big) = match b {
        Bonus::None => {
            return Words {
                name: "",
                does: String::new(),
                big: String::new(),
                short: String::new(),
            };
        }
        Bonus::Power => ("power", pad::POWER, pct(pad::POWER)),
        Bonus::Guard => ("guard", pad::GUARD, pct(pad::GUARD)),
        Bonus::Speed => (
            "speed",
            pad::SPEED,
            format!("+{}%", (pad::SPEED - 100).abs()),
        ),
        Bonus::Focus => ("focus", pad::FOCUS, pct(pad::FOCUS)),
        Bonus::Energy => ("energy", pad::ENERGY, pct(pad::ENERGY)),
        Bonus::Drain => ("drain", 100 + pad::DRAIN, format!("{}%", pad::DRAIN)),
        Bonus::Fury => ("fury", pad::FURY, pct(pad::FURY)),
        Bonus::Last => ("last", 100, "1x".to_string()),
    };
    let n = (n - 100).abs();
    let say = |k: String| tf(&k, &[("n", &n), ("life", &pad::FURY_AT)]);
    Words {
        name: t(&format!("build.{key}")),
        does: say(format!("build.{key}_does")),
        big,
        short: say(format!("build.{key}_short")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side() -> Side {
        Side {
            player: 0,
            id: "kfm".into(),
            name: "KFM".into(),
            saved: Saved::default(),
            about: None,
            hit: None,
            sprite: None,
            reading: None,
        }
    }

    #[test]
    fn the_recommended_build_stays_and_a_change_is_ones_own() {
        let mut s = side();
        assert_eq!(s.build(), USUAL);
        s.item(12);
        assert_eq!((s.saved.using, s.build().items), (1, [Some(1), Some(12)]));
        s.item(1);
        assert_eq!(s.build().items, [Some(12), None], "left at home");
        s.item(16);
        assert_eq!(s.build().items, [Some(12), Some(16)]);
        s.bonus(Bonus::Last);
        assert_eq!((s.saved.using, s.build().bonus), (1, Bonus::Last));
        s.saved.using = 0;
        assert_eq!(s.build(), USUAL);
        // the next change is another one's; the same passive again leaves it
        s.bonus(USUAL.bonus);
        assert_eq!((s.saved.using, s.build().bonus), (2, Bonus::None));
        s.bonus(Bonus::Fury);
        assert_eq!((s.saved.using, s.build().items), (2, USUAL.items));
    }

    #[test]
    fn builds_are_kept_for_each_fighter() {
        let root = std::env::temp_dir().join(format!("rugen-builds-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // a file from before the items: its fighters begin anew
        let old = r#"{"kfm":{"using":1,"own":[["m3","m1","m4"],null,null],
            "chains":["aab",null,null],"bonuses":["guard",null,null]}}"#;
        std::fs::write(root.join(FILE), old).unwrap();
        let mut s = side();
        s.saved = load(&root)["kfm"].clone();
        assert_eq!(s.build(), USUAL);
        s.item(9);
        store(&root, "KFM", &s.saved);
        store(&root, "other", &Saved::default());
        let back = load(&root);
        assert_eq!((back.get("kfm"), back.len()), (Some(&s.saved), 2));
        // what no page offers is left out
        s.saved.kits[0] = Some(Build {
            items: [Some(4), Some(200)],
            bonus: Bonus::Guard,
        });
        assert_eq!(s.build().items, [None; 2]);
        std::fs::write(root.join(FILE), "{ not json").unwrap();
        assert!(load(&root).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn every_item_has_a_name_a_picture_and_a_word() {
        let motif = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif");
        let picture = |key: &str| {
            let twice = format!("{}@2x.webp", key.trim_end_matches(".webp"));
            let file = [key, &twice].map(|k| motif.join(k));
            let file = file.iter().find(|f| f.exists()).expect(key);
            crate::uiscreen::load_image(file).expect(key);
        };
        for n in ITEMS {
            for key in [format!("items.{n}"), format!("build_items.{n}")] {
                assert!(!t(&key).is_empty() && t(&key) != key, "{key}");
            }
            picture(&format!("hud3d/item_{n}.webp"));
            picture(&item_pic(n));
        }
        for (n, b) in Bonus::ALL.into_iter().enumerate() {
            picture(&bonus_pic(n));
            let w = words(b);
            for text in [w.name, &w.does, &w.short, &w.big] {
                let key = text.starts_with("build.") || text.contains('{');
                assert!(!text.is_empty() && !key, "{b:?}: {text}");
            }
        }
        assert_eq!(words(Bonus::Focus).big, format!("{}%", pad::FOCUS - 100));
    }

    #[test]
    fn an_effect_passes_through_its_sheet() {
        assert_eq!(shot(0), "0 0 0.25 0.25");
        assert_eq!(shot(7), "0.75 0.25 0.25 0.25");
        assert_eq!(shot(16 + 12), "0 0.75 0.25 0.25");
    }
}
