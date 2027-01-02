//! The fight rules of an online match. The official server, and any server
//! that says nothing, plays with none of the offline mechanics. The host of a
//! Wugen Server can turn them on, one by one: the server names them in its
//! info (`fight_rules`), and both games must play with the same ones.
//!
//! The names travel inside the game version each player declares ready with
//! (`rugen 0.8.0-w1 rules:fury+parry`). The server refuses a match whose two
//! versions differ, so a game that does not know the rules, or read others,
//! never starts it; viewers and shared replays read them from there too.

use crate::config::GameCfg;
use crate::play::{CombatRules, MovementRules, SimRules};
use crate::verify::Copies;
use rugen_content::fit::Limits;

/// The mechanics of a one-against-one fight, by the names of [`CombatRules`].
/// Those of teams and of Survival are not here.
const MECHANICS: [&str; 32] = [
    "dizzy",
    "guard_break",
    "just_defend",
    "burst",
    "clash",
    "wall_hit",
    "critical",
    "dash_cancel",
    "roman_cancel",
    "heat_drive",
    "fury",
    "dramatic_zoom",
    "duel",
    "parry",
    "throw_escape",
    "limbs",
    "power_break",
    "shadow",
    "items",
    "meta",
    "seasons",
    "chain_limit",
    "chain_beat",
    "reverse_beat",
    "chain_link",
    "wild_counter",
    "recovery",
    "super_cancel",
    "rush_chain",
    "lethal_hit",
    "dramatic_dodge",
    "break_system",
];
/// Named apart: it needs `break_system`.
const CRITICAL_BLOW: &str = "critical_blow";
/// One more jump in the air, the air dash and the fast fall.
const MOVES: [&str; 3] = ["air_jumps", "air_dash", "fast_fall"];

/// Not a mechanic: the fighters play as their balanced copies
/// ([`rugen_fair::balance`]) and long combos weaken.
const BALANCED: &str = "balanced";
/// Not mechanics either: every fighter plays as its author made it, and
/// nothing is blocked for what it can do...
const FREE: &str = "free";
/// ...or the official server's limits count, and what they block plays as a
/// copy that keeps to them.
const LIMITS: &str = "official";
/// Only the catalogue's fighters play, whichever of those counts.
const CATALOG: &str = "catalog";
/// The limits of the balanced copies the host moved: `hit_300`, or `hit_off`
/// ([`Limits`]). What is not named is as usual.
const MOVED: [(&str, std::ops::RangeInclusive<u16>); 4] = [
    ("hit_", 100..=1000),
    ("combo_", 100..=1000),
    ("scene_", 150..=1000),
    ("stop_", 30..=900),
];
/// How the fighters come, the one that counts first.
const FIGHTERS: [&str; 3] = [BALANCED, LIMITS, FREE];

const TAG: &str = " rules:";

/// A name of [`MOVED`]: which limit, and where to (`None`: off).
fn moved(name: &str) -> Option<(&'static str, Option<u16>)> {
    let (k, range) = MOVED.iter().find(|(k, _)| name.starts_with(k))?;
    let v = &name[k.len()..];
    if v == "off" {
        return Some((k, None));
    }
    let n = v.parse::<u16>().ok().filter(|n| range.contains(n))?;
    // (one way to write each: both games compare the names)
    (n.to_string() == v).then_some((k, Some(n)))
}

/// About the fighters, not a mechanic of the fight.
fn of_fighters(name: &str) -> bool {
    name == CATALOG || FIGHTERS.contains(&name) || moved(name).is_some()
}

/// Which offline mechanics a match plays with; none: the official rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FightRules(Vec<String>);

impl FightRules {
    /// The names a server gave, in one order for everybody.
    pub fn new(mut names: Vec<String>) -> Self {
        names.sort();
        names.dedup();
        Self(names)
    }

    pub fn official(&self) -> bool {
        self.0.is_empty()
    }

    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|n| n == name)
    }

    pub fn balanced(&self) -> bool {
        self.has(BALANCED)
    }

    fn known(name: &str) -> bool {
        MECHANICS.contains(&name)
            || MOVES.contains(&name)
            || name == CRITICAL_BLOW
            || name == CATALOG
            || FIGHTERS.contains(&name)
            || moved(name).is_some()
    }

    /// Only the catalogue's fighters may play.
    pub fn catalog_only(&self) -> bool {
        self.has(CATALOG)
    }

    /// The limits of a server that plays balanced.
    pub fn fighter_limits(&self) -> Limits {
        let mut l = Limits::default();
        for (k, v) in self.0.iter().filter_map(|n| moved(n)) {
            *match k {
                "hit_" => &mut l.hit,
                "combo_" => &mut l.combo,
                "scene_" => &mut l.scene,
                _ => &mut l.stop,
            } = v;
        }
        l
    }

    fn fighters(&self) -> Option<&'static str> {
        FIGHTERS.into_iter().find(|n| self.has(n))
    }

    /// [`copies`](Self::copies) where nothing but the pick is asked: a
    /// fighter that may not play as it is comes as its copy.
    pub fn copies_unasked(&self) -> Copies {
        match self.copies() {
            Copies::Asked => Copies::Blocked,
            c => c,
        }
    }

    /// When a fighter comes as a copy.
    pub fn copies(&self) -> Copies {
        match self.fighters() {
            Some(BALANCED) => Copies::Balanced(self.fighter_limits()),
            Some(LIMITS) => Copies::Blocked,
            Some(_) => Copies::Never,
            None => Copies::Asked,
        }
    }

    /// The servers' analysis blocks nobody here.
    pub fn lenient(&self) -> bool {
        matches!(self.copies(), Copies::Balanced(_) | Copies::Never)
    }

    /// A rule this game does not have: it cannot play here.
    pub fn unknown(&self) -> Option<&str> {
        self.0.iter().map(String::as_str).find(|n| !Self::known(n))
    }

    /// The game version to declare, rules included.
    pub fn engine(&self) -> String {
        let mut e = crate::matchup::engine();
        if !self.official() {
            e.push_str(TAG);
            e.push_str(&self.0.join("+"));
        }
        e
    }

    /// The rules in a declared version; `None`: another version, or a rule
    /// this game does not have.
    pub fn read(engine: &str) -> Option<Self> {
        let mine = crate::matchup::engine();
        let rules = match engine.strip_prefix(&mine)? {
            "" => Self::default(),
            r => Self::new(
                r.strip_prefix(TAG)?
                    .split('+')
                    .map(str::to_string)
                    .collect(),
            ),
        };
        rules.unknown().is_none().then_some(rules)
    }

    /// The mechanics, with what every offline fight has when there are any.
    fn combat(&self, base: bool) -> CombatRules {
        let limits = self.fighter_limits();
        let ease = |l: Option<u16>| match l {
            Some(n) if self.balanced() => n,
            None if self.balanced() => u16::MAX,
            _ => 0,
        };
        let on = |n: &str| self.has(n);
        CombatRules {
            more_ctrls: base,
            root_power: base,
            round_ready: base,
            counter: on("burst"),
            dizzy: on("dizzy"),
            guard_break: on("guard_break"),
            just_defend: on("just_defend"),
            burst: on("burst"),
            clash: on("clash"),
            wall_hit: on("wall_hit"),
            critical: on("critical"),
            dash_cancel: on("dash_cancel"),
            // (offline only: a server would have to know it)
            rush_dash: false,
            rush_impact: false,
            flow_grid: false,
            vow: false,
            excel_drive: false,
            roman_cancel: on("roman_cancel"),
            heat_drive: on("heat_drive"),
            fury: on("fury"),
            dramatic_zoom: on("dramatic_zoom"),
            duel: on("duel"),
            parry: on("parry"),
            throw_escape: on("throw_escape"),
            limbs: on("limbs"),
            power_break: on("power_break"),
            shadow: on("shadow"),
            items: on("items"),
            meta: on("meta"),
            seasons: on("seasons"),
            chain_limit: on("chain_limit"),
            chain_beat: on("chain_beat"),
            reverse_beat: on("reverse_beat"),
            chain_link: on("chain_link"),
            wild_counter: on("wild_counter"),
            recovery: on("recovery"),
            super_cancel: on("super_cancel"),
            rush_chain: on("rush_chain"),
            lethal_hit: on("lethal_hit"),
            dramatic_dodge: on("dramatic_dodge"),
            break_system: on("break_system"),
            critical_blow: on("critical_blow"),
            combo_ease: self.balanced(),
            ease_from: ease(limits.combo),
            scene_most: ease(limits.scene),
            // teams
            assist: false,
            assist_wide: false,
            baroque: false,
            tag_dash: false,
            power_share: false,
            turns_bonus: false,
        }
    }

    /// How a match between two players is simulated.
    pub fn online(&self) -> SimRules {
        SimRules {
            // (limits alone leave the fight the official one)
            combat: (self.balanced() || self.count() > 0).then(|| self.combat(true)),
            skip: true,
            ..Default::default()
        }
    }

    /// The moves in the air, on top of the room's own (its ARENA has them).
    pub fn moves(&self, g: &mut GameCfg) {
        if self.has("air_jumps") {
            g.air_jumps = g.air_jumps.max(1);
        }
        g.air_dash |= self.has("air_dash");
        g.fast_fall |= self.has("fast_fall");
    }

    /// A fight against a bot of the room's bracket, played here alone: the
    /// same mechanics as against a person.
    pub fn alone(&self, arena: bool) -> SimRules {
        let mut g = GameCfg {
            air_jumps: i32::from(arena),
            air_dash: arena,
            fast_fall: arena,
            ..Default::default()
        };
        self.moves(&mut g);
        SimRules {
            movement: Some(MovementRules {
                air_jumps: g.air_jumps,
                air_dash: g.air_dash,
                fast_fall: g.fast_fall,
            }),
            colours: true,
            skip: true,
            combat: Some(self.combat(true)),
            ..Default::default()
        }
    }

    /// How the fighters come, in words: a title and what it means.
    fn said(&self) -> Option<[&'static str; 2]> {
        use crate::lang::t;
        Some(match self.fighters()? {
            BALANCED => [t("fightrules.balanced"), t("fightrules.balanced_note")],
            LIMITS => [t("fightrules.limits"), t("fightrules.limits_note")],
            _ => [t("fightrules.free"), t("fightrules.free_note")],
        })
    }

    fn mechanics(&self) -> impl Iterator<Item = &String> {
        self.0.iter().filter(|n| !of_fighters(n))
    }

    /// The mechanics alone: how the fighters come is said apart.
    fn count(&self) -> usize {
        self.mechanics().count()
    }

    /// One line for a server or a room.
    pub fn line(&self) -> String {
        let mut said: Vec<String> = self.said().iter().map(|[t, _]| t.to_string()).collect();
        if self.catalog_only() {
            said.push(crate::lang::t("fightrules.catalog").into());
        }
        let n = self.count();
        if n > 0 || said.is_empty() {
            said.push(crate::lang::tf("fightrules.line", &[("n", &n)]));
        }
        said.join(" · ")
    }

    /// The limits of a balanced server, in words.
    fn limits_said(&self) -> String {
        use crate::lang::{t, tf};
        let l = self.fighter_limits();
        let off = || t("fightrules.no_limit").to_string();
        let num = |v: Option<u16>| v.map_or_else(off, |n| n.to_string());
        let secs = |v: Option<u16>| {
            v.map_or_else(off, |n| {
                let s = format!("{:.1}", f32::from(n) / 60.0);
                format!("{} s", s.trim_end_matches(".0"))
            })
        };
        [
            tf("fightrules.limit_hit", &[("n", &num(l.hit))]),
            tf("fightrules.limit_combo", &[("n", &num(l.combo))]),
            tf("fightrules.limit_scene", &[("n", &num(l.scene))]),
            tf("fightrules.limit_stop", &[("n", &secs(l.stop))]),
        ]
        .join(" / ")
    }

    /// The mechanics as OPTIONS names them.
    fn names(&self) -> Vec<&'static str> {
        self.mechanics()
            .map(|n| crate::lang::t(&format!("options.{n}")))
            .collect()
    }

    /// What the server does to the fighters, then the names in pieces that
    /// fit a dialog, the last with where to learn what they do: titles and
    /// texts.
    pub fn pages(&self) -> Vec<(String, String)> {
        use crate::lang::{t, tf};
        const PAGE: usize = 190;
        let page = |title: &str, note: &str| (title.to_string(), note.to_string());
        let mut pages = Vec::new();
        if let Some([title, note]) = self.said() {
            pages.push(page(title, note));
        }
        if self.balanced() {
            pages.push(page(t("fightrules.limits_here"), &self.limits_said()));
        }
        if self.catalog_only() {
            pages.push(page(t("fightrules.catalog"), t("fightrules.catalog_note")));
        }
        if self.count() == 0 && !pages.is_empty() {
            return pages;
        }
        let mut texts = vec![String::new()];
        for name in self.names() {
            let p = texts
                .last_mut()
                .filter(|p| p.is_empty() || p.chars().count() + name.chars().count() + 3 <= PAGE);
            match p {
                Some(p) if p.is_empty() => p.push_str(name),
                Some(p) => {
                    p.push_str(" / ");
                    p.push_str(name);
                }
                None => texts.push(name.to_string()),
            }
        }
        if let Some(p) = texts.last_mut() {
            p.push_str(". ");
            p.push_str(t("fightrules.help"));
        }
        let title = tf("fightrules.title", &[("n", &self.count())]);
        pages.extend(texts.into_iter().map(|x| (title.clone(), x)));
        pages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> FightRules {
        let names = MECHANICS
            .iter()
            .chain(&MOVES)
            .chain([&CRITICAL_BLOW])
            .chain(&FIGHTERS)
            .chain([&CATALOG]);
        FightRules::new(names.map(|n| n.to_string()).collect())
    }

    #[test]
    fn a_brisk_match_never_asks_about_a_copy() {
        let mut names = vec![vec![]];
        names.extend(FIGHTERS.map(|f| vec![f.to_string()]));
        for n in names {
            let r = FightRules::new(n);
            assert!(r.copies_unasked() != Copies::Asked);
            if r.copies() != Copies::Asked {
                assert!(r.copies_unasked() == r.copies());
            }
        }
    }

    #[test]
    fn a_balanced_server_says_so_apart_from_the_mechanics() {
        let of = |v: &[&str]| FightRules::new(v.iter().map(|n| n.to_string()).collect());
        let only = of(&["balanced"]);
        // (what it does, and by which limits)
        assert_eq!((only.count(), only.pages().len()), (0, 2));
        assert_eq!(only.line(), only.pages()[0].0);
        let both = of(&["parry", "balanced"]);
        assert_eq!((both.count(), both.pages().len()), (1, 3));
        assert_eq!(both.pages()[0], only.pages()[0]);
        assert_ne!(both.pages()[0].0, both.pages()[2].0);
        assert_eq!(of(&["parry"]).pages().len(), 1);
        // the limits alone change who comes, not the fight
        for (name, copies, lenient) in [
            ("free", Copies::Never, true),
            ("official", Copies::Blocked, false),
        ] {
            let r = of(&[name]);
            assert_eq!((r.copies(), r.lenient()), (copies, lenient));
            assert!(r.online().combat.is_none() && !r.official());
            assert_eq!((r.count(), r.pages().len()), (0, 1));
            assert_ne!(r.pages()[0].0, only.pages()[0].0);
            assert_eq!(FightRules::read(&r.engine()), Some(r));
        }
        assert!(of(&["free", "parry"]).online().combat.is_some());
        assert_eq!(of(&[]).copies(), Copies::Asked);
    }

    #[test]
    fn the_host_moves_the_limits_and_asks_for_the_catalogue() {
        let of = |v: &[&str]| FightRules::new(v.iter().map(|n| n.to_string()).collect());
        let usual = of(&["balanced"]);
        assert_eq!(usual.fighter_limits(), Limits::default());
        let c = usual.online().combat.unwrap();
        assert_eq!((c.ease_from, c.scene_most), (250, 450));
        let r = of(&["balanced", "hit_200", "stop_off", "combo_off", "catalog"]);
        let l = r.fighter_limits();
        assert_eq!((l.hit, l.stop, l.combo), (Some(200), None, None));
        assert_eq!(l.scene, Limits::default().scene);
        assert_eq!(r.copies(), Copies::Balanced(l));
        assert_eq!(r.online().combat.unwrap().ease_from, u16::MAX);
        assert_eq!((r.count(), r.pages().len()), (0, 3));
        assert!(r.catalog_only() && r.unknown().is_none());
        assert!(r.pages()[1].1.contains("200"), "{:?}", r.pages());
        assert_eq!(FightRules::read(&r.engine()), Some(r));
        // the catalogue counts for the others too, and changes no fight
        for n in ["free", "official"] {
            let r = of(&[n, "catalog"]);
            assert!(r.catalog_only() && r.online().combat.is_none());
            assert_eq!(r.pages().len(), 2);
        }
        for bad in [
            "hit_",
            "hit_5",
            "hit_0350",
            "hit_+350",
            "stop_99999",
            "hit_on",
        ] {
            assert_eq!(of(&[bad]).unknown(), Some(bad));
        }
    }

    #[test]
    fn the_version_carries_the_rules() {
        let none = FightRules::default();
        assert_eq!(none.engine(), crate::matchup::engine());
        assert_eq!(FightRules::read(&none.engine()), Some(none.clone()));
        let plain = SimRules {
            skip: true,
            ..Default::default()
        };
        assert_eq!(none.online(), plain);
        let r = FightRules::new(vec!["parry".into(), "fury".into(), "parry".into()]);
        assert!(r.engine().ends_with(" rules:fury+parry"));
        assert_eq!(FightRules::read(&r.engine()), Some(r.clone()));
        let c = r.online().combat.unwrap();
        assert!(c.parry && c.fury && c.round_ready && !c.items && !c.counter);
        let newer = FightRules::new(vec!["parry".into(), "from_the_future".into()]);
        assert_eq!(newer.unknown(), Some("from_the_future"));
        assert_eq!(FightRules::read(&newer.engine()), None);
        assert_eq!(FightRules::read("rugen 0.1.0"), None);
        assert!(all().unknown().is_none());
        // every one has a name on the OPTIONS page
        let keys = all().0.into_iter().filter(|n| !of_fighters(n));
        for (key, name) in keys.zip(all().names()) {
            assert!(!name.contains("options."), "{key}");
        }
    }

    /// The network plays ahead on guesses and corrects itself: with every
    /// mechanic on, a fight that is rolled back again and again ends exactly
    /// as the one played straight through.
    #[test]
    fn every_mechanic_survives_a_rollback() {
        use rugen_sim::Buttons;
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = base.join("reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return;
        }
        let mut cfg = crate::online::match_config(&Default::default(), &Default::default());
        all().moves(&mut cfg.game);
        let world = |seed: u64| {
            let setup = crate::play::FightSetup {
                sim: SimRules {
                    movement: all().alone(false).movement,
                    ..all().online()
                },
                life: None,
                p1: kfm.clone(),
                p2: kfm.clone(),
                stage: None,
                ai: [0, 0],
                net: None,
                tutorial: false,
                ids: Default::default(),
                mode: None,
                fighter_size: None,
                arena_ai: None,
                round_time: None,
                teams: None,
                run: None,
                seed: Some(seed),
            };
            let motif = base.join("motif/themes/ink");
            crate::play::Match::load(&setup, &motif, &root.join("data"), &cfg)
                .expect("KFM match")
                .world
                .clone()
        };
        for seed in [3, 11] {
            // mashed buttons, held for a few frames each, walking in often
            let mut x: u64 = seed * 7919;
            let mut rnd = |n: u64| {
                x = x
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (x >> 33) % n
            };
            let mut held = [0u16; 2];
            let inputs: Vec<[u16; 2]> = (0..3000)
                .map(|_| {
                    for (side, h) in held.iter_mut().enumerate() {
                        if rnd(5) == 0 {
                            let toward = if side == 0 { 8 } else { 4 };
                            *h = match rnd(4) {
                                0 => toward,
                                1 => toward | 1 << (4 + rnd(9)),
                                _ => (rnd(1 << 13) & rnd(1 << 13)) as u16,
                            };
                        }
                    }
                    held
                })
                .collect();
            let go = |w: &mut rugen_sim::World, i: [u16; 2]| {
                assert_eq!(w.step_checked(&i.map(Buttons::from_bits)), None);
            };
            let (mut straight, mut net) = (world(seed), world(seed));
            assert!(straight.combat.burst && straight.combat.round_ready);
            for (f, i) in inputs.iter().enumerate() {
                go(&mut straight, *i);
                if f % 7 == 6 {
                    // eight frames on the wrong guess, then the real input
                    let mut guess = net.clone();
                    for _ in 0..8 {
                        go(&mut guess, [i[1], i[0] ^ 0x1f0]);
                    }
                }
                go(&mut net, *i);
                if f % 60 == 0 {
                    assert_eq!(net.deep_checksum(), straight.deep_checksum(), "{f}");
                }
            }
            assert_eq!(net.deep_checksum(), straight.deep_checksum());
        }
    }
}
