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

const TAG: &str = " rules:";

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
            || name == BALANCED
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
            combat: (!self.official()).then(|| self.combat(true)),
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
            combat: Some(self.combat(true)),
            ..Default::default()
        }
    }

    /// The mechanics alone: how fighters are balanced is said apart.
    fn count(&self) -> usize {
        self.0.iter().filter(|n| *n != BALANCED).count()
    }

    /// One line for a server or a room.
    pub fn line(&self) -> String {
        let n = self.count();
        let on = crate::lang::tf("fightrules.line", &[("n", &n)]);
        match (self.balanced(), n) {
            (true, 0) => crate::lang::t("fightrules.balanced").into(),
            (true, _) => format!("{} · {on}", crate::lang::t("fightrules.balanced")),
            _ => on,
        }
    }

    /// The titles of [`Self::pages`].
    pub fn title(&self, page: usize) -> String {
        if self.balanced() && page == 0 {
            return crate::lang::t("fightrules.balanced").into();
        }
        crate::lang::tf("fightrules.title", &[("n", &self.count())])
    }

    /// The mechanics as OPTIONS names them.
    fn names(&self) -> Vec<&'static str> {
        self.0
            .iter()
            .filter(|n| *n != BALANCED)
            .map(|n| crate::lang::t(&format!("options.{n}")))
            .collect()
    }

    /// What a balanced server does to the fighters, then the names in pieces
    /// that fit a dialog, the last with where to learn what they do.
    pub fn pages(&self) -> Vec<String> {
        const PAGE: usize = 190;
        let mut pages = Vec::new();
        if self.balanced() {
            pages.push(crate::lang::t("fightrules.balanced_note").to_string());
            if self.count() == 0 {
                return pages;
            }
        }
        pages.push(String::new());
        for name in self.names() {
            let p = pages
                .last_mut()
                .filter(|p| p.is_empty() || p.chars().count() + name.chars().count() + 3 <= PAGE);
            match p {
                Some(p) if p.is_empty() => p.push_str(name),
                Some(p) => {
                    p.push_str(" / ");
                    p.push_str(name);
                }
                None => pages.push(name.to_string()),
            }
        }
        if let Some(p) = pages.last_mut() {
            p.push_str(". ");
            p.push_str(crate::lang::t("fightrules.help"));
        }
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
            .chain([&CRITICAL_BLOW, &BALANCED]);
        FightRules::new(names.map(|n| n.to_string()).collect())
    }

    #[test]
    fn a_balanced_server_says_so_apart_from_the_mechanics() {
        let of = |v: &[&str]| FightRules::new(v.iter().map(|n| n.to_string()).collect());
        let only = of(&["balanced"]);
        assert_eq!((only.count(), only.pages().len()), (0, 1));
        assert_eq!(only.line(), only.title(0));
        let both = of(&["parry", "balanced"]);
        assert_eq!((both.count(), both.pages().len()), (1, 2));
        assert_eq!(both.pages()[0], only.pages()[0]);
        assert_ne!(both.title(0), both.title(1));
        assert_eq!(of(&["parry"]).pages().len(), 1);
    }

    #[test]
    fn the_version_carries_the_rules() {
        let none = FightRules::default();
        assert_eq!(none.engine(), crate::matchup::engine());
        assert_eq!(FightRules::read(&none.engine()), Some(none.clone()));
        assert_eq!(none.online(), SimRules::default());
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
        let keys = all().0.into_iter().filter(|n| n != BALANCED);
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
