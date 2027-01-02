//! The sounds of the fight's own rules and the announcer's voice, after
//! BEYOND JUMP's `VP_FX.snd` (recorded by whoever makes Wugen): which one
//! goes with what. `scripts/fight_sounds.py` reads the keys here to cut the
//! file `motif/sound/fight.rgsnd` holds. Heard only, never part of the match.

use rugen_formats::snd::Snd;
use rugen_sim::stun::Announce;
use std::sync::{Arc, LazyLock};

/// Group and number in the file.
pub type Key = (i32, i32);

static PACK: LazyLock<Option<Snd>> = LazyLock::new(|| {
    let bytes = include_bytes!("../../../motif/sound/fight.rgsnd");
    rugen_formats::rgc::sounds::decode(Arc::new(bytes.to_vec()))
        .map_err(|e| log::warn!("fight.rgsnd: {e:#}"))
        .ok()
});

pub fn sound(key: Key) -> Option<&'static rugen_formats::snd::Sound> {
    PACK.as_ref()?.sounds.get(&key)
}

/// Volumes, 0 to 100.
const VOICE: i32 = 95;
const EFFECT: i32 = 60;
/// The swell under the opening's first words.
const SWELL: i32 = 40;
/// When the opening speaks its three lines, in ticks of the match (after
/// ROUND 1, before FIGHT; what comes later is left out).
const OPENING: [i32; 3] = [75, 245, 525];
/// Ticks a line keeps the lesser ones quiet.
const HOLD: i32 = 75;

const SWELL_KEY: Key = (7, 33);
/// What the opening says: one of these, line by line. The second one's middle
/// line is one of [`SAYINGS`].
const FIRST: [Key; 3] = [(7, 31), (7, 32), (7, 34)];
const SECOND: [Key; 2] = [(7, 36), (7, 35)];
const SAYINGS: [Key; 5] = [(7, 37), (7, 38), (7, 39), (7, 40), (7, 41)];

/// The announcer's word for a call-out (its language key).
fn voice(call: &str) -> Option<Key> {
    Some(match call {
        "fight.combo_breaker" => (110, 1),
        "fight.counter_breaker" => (110, 42),
        "fight.psychic_breaker" => (7, 22),
        "fight.counter_hit" => (2, 45),
        "fight.combo_10" | "fight.combo_15" => (2, 46),
        "fight.combo_20" | "fight.combo_25" => (2, 47),
        "fight.danger" => (2, 48),
        "fight.first_attack" => (2, 49),
        "fight.reversal" => (100, 4),
        _ => return None,
    })
}

/// The sounds of a rule at work.
fn effects(kind: Announce) -> &'static [Key] {
    match kind {
        Announce::Dizzy => &[(110, 16)],
        Announce::GuardBreak => &[(7, 3), (7, 4)],
        Announce::JustDefend => &[(7, 1)],
        Announce::Assist => &[(100, 39)],
        Announce::Breaker => &[(7, 7), (110, 36)],
        Announce::CounterBreaker => &[(7, 8), (110, 41)],
        Announce::PsychicBreaker => &[(7, 23), (110, 41)],
        Announce::MegaReady => &[(100, 23)],
        Announce::MegaBurst => &[(7, 46)],
        Announce::Clash => &[(100, 43), (100, 18)],
        Announce::WallHit => &[(2, 10), (2, 11)],
        Announce::WallBreak => &[(100, 53), (100, 51)],
        Announce::Critical => &[(100, 45), (110, 51)],
        Announce::Burnout => &[(100, 22)],
        Announce::GaugeReady => &[(100, 34)],
        Announce::DashCancel
        | Announce::DashCancelEx
        | Announce::DashCounter
        | Announce::Dash
        | Announce::HeatDash => &[(100, 33)],
        Announce::ImpactStart => &[(110, 36)],
        Announce::ImpactArmor => &[(100, 18)],
        Announce::RushImpact => &[(110, 51), (2, 10)],
        Announce::RushPunish => &[(110, 41), (2, 11)],
        Announce::Vow => &[(110, 43)],
        Announce::FlowReady => &[(100, 23)],
        Announce::FlowState => &[(110, 43)],
        Announce::FlowOver => &[(100, 49)],
        Announce::ImpactCounter => &[(110, 41), (110, 51)],
        Announce::RomanCancel => &[(110, 43)],
        Announce::HeatDrive => &[(100, 48)],
        Announce::ExcelDrive => &[(100, 48)],
        Announce::HeatOver => &[(100, 49)],
        Announce::BloodRage => &[(2, 29)],
        Announce::CriticalArt => &[(100, 55)],
        Announce::Comeback => &[(7, 44)],
        Announce::DuelAccepted => &[(110, 12)],
        Announce::SuddenDeath => &[(110, 15)],
        Announce::Parry => &[(7, 42), (7, 5)],
        Announce::PerfectParry => &[(7, 42), (7, 43)],
        Announce::ThrowEscape => &[],
        Announce::LegHurt | Announce::ArmHurt => &[(100, 54)],
        Announce::LegBroken | Announce::ArmBroken => &[(2, 14)],
        Announce::PowerBreak => &[(2, 16)],
        Announce::ShadowStrike => &[(7, 6)],
        Announce::ShadowCounter => &[(110, 39)],
        Announce::Item(n) => match n {
            1 | 16 => &[(7, 20)],
            2 | 6 => &[(7, 25)],
            4 => &[(7, 21)],
            7 => &[(100, 57)],
            8 => &[(110, 10)],
            9 => &[(110, 19)],
            10 => &[(110, 18)],
            11 => &[(7, 26)],
            12 => &[(7, 9)],
            13 => &[(7, 13)],
            14 => &[(7, 14)],
            15 => &[(7, 18)],
            17 => &[(110, 34)],
            18 => &[(7, 19)],
            _ => &[(100, 56)],
        },
        Announce::Dice(_) => &[(7, 26)],
        Announce::World(n) => match n {
            0 => &[(110, 3)],
            1 => &[(110, 5)],
            2 => &[(110, 6)],
            3 => &[(110, 2)],
            4 => &[(110, 7)],
            5 => &[(110, 9)],
            6 => &[(7, 10)],
            7 => &[(110, 8)],
            _ => &[(7, 11)],
        },
        Announce::WorldOver => &[(7, 12)],
        Announce::Season(0) => &[],
        Announce::Season(_) => &[(7, 0)],
        Announce::ArmorBreak => &[(2, 11)],
        Announce::ShieldOver => &[(110, 17)],
        Announce::Dodge => &[(100, 44)],
        Announce::ClassSkill => &[(2, 26)],
        Announce::LastBreath => &[(110, 10)],
        Announce::ChainLimit => &[(2, 20), (2, 21)],
        Announce::ChainBeat => &[(2, 33)],
        Announce::ReverseBeat => &[(2, 34)],
        Announce::ChainLink => &[(2, 35)],
        Announce::WildCounter => &[(100, 4)],
        Announce::SuperCancel => &[(7, 29)],
        Announce::HyperCancel => &[(7, 28)],
        Announce::DreamCancel => &[(7, 30)],
        Announce::MeteorCancel => &[(7, 27)],
        Announce::RushChain => &[(100, 34)],
        Announce::LethalHit => &[(2, 31)],
        Announce::Baroque => &[(100, 17)],
        Announce::DramaticDodge => &[(100, 44)],
        Announce::BreakSystem => &[(110, 16), (2, 16)],
        Announce::CriticalBlow => &[(2, 18), (110, 39)],
    }
}

/// What is due, in a match.
#[derive(Default)]
pub struct Cues {
    pub voices: bool,
    pub effects: bool,
    /// Ticks the announcer still speaks.
    busy: i32,
    /// Ticks of the opening; `None` once the fight is on.
    opening: Option<i32>,
    lines: [Option<Key>; 3],
    due: Vec<(Key, i32)>,
}

impl Cues {
    /// `dice` picks the opening.
    pub fn new(voices: bool, effects: bool, dice: u32) -> Self {
        let saying = SAYINGS[(dice / 2) as usize % SAYINGS.len()];
        let lines = if dice % 2 == 0 {
            FIRST
        } else {
            [SECOND[0], saying, SECOND[1]]
        };
        Self {
            voices,
            effects,
            opening: Some(0),
            lines: lines.map(Some),
            ..Default::default()
        }
    }

    fn put(&mut self, key: Key, volume: i32) {
        if !self.due.iter().any(|(k, _)| *k == key) {
            self.due.push((key, volume));
        }
    }

    /// One tick; `waiting`: the first round is not on yet.
    pub fn step(&mut self, waiting: bool) {
        self.busy -= i32::from(self.busy > 0);
        let Some(t) = self.opening.as_mut().filter(|_| waiting) else {
            self.opening = None;
            return;
        };
        *t += 1;
        let t = *t;
        for (at, line) in OPENING.into_iter().zip(self.lines) {
            if t == at
                && self.voices
                && let Some(line) = line
            {
                if at == OPENING[0] {
                    self.put(SWELL_KEY, SWELL);
                }
                self.busy = 2 * HOLD;
                self.put(line, VOICE);
            }
        }
    }

    /// A call-out went up. The breakers speak over anything.
    pub fn call_out(&mut self, call: &str) {
        let Some(key) = voice(call).filter(|_| self.voices) else {
            return;
        };
        if self.busy == 0 || call.ends_with("_breaker") {
            self.busy = HOLD;
            self.put(key, VOICE);
        }
    }

    pub fn rule(&mut self, kind: Announce) {
        if self.effects {
            for &key in effects(kind) {
                self.put(key, EFFECT);
            }
        }
    }

    /// The narrator wants to speak: only while the announcer does not.
    pub fn free(&mut self) -> bool {
        let free = self.busy == 0;
        if free {
            self.busy = 2 * HOLD;
        }
        free
    }

    pub fn take(&mut self) -> Vec<(Key, i32)> {
        std::mem::take(&mut self.due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_in_the_file() {
        let mut keys = vec![SWELL_KEY];
        keys.extend(FIRST.iter().chain(&SECOND).chain(&SAYINGS));
        for call in [
            "combo_breaker",
            "counter_breaker",
            "psychic_breaker",
            "counter_hit",
            "combo_10",
            "combo_25",
            "danger",
            "first_attack",
            "reversal",
        ] {
            keys.push(voice(&format!("fight.{call}")).unwrap());
        }
        let mut kinds = vec![
            Announce::Dizzy,
            Announce::GuardBreak,
            Announce::JustDefend,
            Announce::Assist,
            Announce::Breaker,
            Announce::CounterBreaker,
            Announce::PsychicBreaker,
            Announce::MegaReady,
            Announce::MegaBurst,
            Announce::Clash,
            Announce::WallHit,
            Announce::WallBreak,
            Announce::Critical,
            Announce::Burnout,
            Announce::GaugeReady,
            Announce::DashCancel,
            Announce::Dash,
            Announce::ImpactStart,
            Announce::ImpactArmor,
            Announce::RushImpact,
            Announce::RushPunish,
            Announce::ImpactCounter,
            Announce::Vow,
            Announce::FlowReady,
            Announce::FlowState,
            Announce::FlowOver,
            Announce::RomanCancel,
            Announce::HeatDrive,
            Announce::HeatOver,
            Announce::ExcelDrive,
            Announce::BloodRage,
            Announce::CriticalArt,
            Announce::Comeback,
            Announce::DuelAccepted,
            Announce::SuddenDeath,
            Announce::Parry,
            Announce::PerfectParry,
            Announce::LegHurt,
            Announce::LegBroken,
            Announce::PowerBreak,
            Announce::ShadowStrike,
            Announce::ShadowCounter,
            Announce::WorldOver,
            Announce::Season(1),
            Announce::ArmorBreak,
            Announce::ShieldOver,
            Announce::Dodge,
            Announce::ClassSkill,
            Announce::LastBreath,
            Announce::ChainLimit,
            Announce::ChainBeat,
            Announce::ReverseBeat,
            Announce::ChainLink,
            Announce::WildCounter,
            Announce::SuperCancel,
            Announce::HyperCancel,
            Announce::DreamCancel,
            Announce::MeteorCancel,
            Announce::RushChain,
            Announce::LethalHit,
            Announce::Baroque,
            Announce::DramaticDodge,
            Announce::BreakSystem,
            Announce::CriticalBlow,
        ];
        kinds.extend((0..=18).map(Announce::Item));
        kinds.extend((0..=8).map(Announce::World));
        for k in kinds {
            assert!(!effects(k).is_empty(), "{k:?}");
            keys.extend(effects(k));
        }
        for key in keys {
            let s = sound(key).unwrap_or_else(|| panic!("{key:?} is missing"));
            assert_eq!(&s.bytes()[..4], b"RIFF", "{key:?}");
        }
    }

    #[test]
    fn one_line_at_a_time() {
        let mut c = Cues::new(true, true, 0);
        for _ in 0..OPENING[0] {
            c.step(true);
        }
        assert_eq!(c.take(), [(SWELL_KEY, SWELL), (FIRST[0], VOICE)]);
        // the fight is on: the opening ends there
        for _ in 0..600 {
            c.step(false);
        }
        assert!(c.take().is_empty());
        c.call_out("fight.first_attack");
        c.call_out("fight.danger");
        assert!(!c.free());
        assert_eq!(c.take(), [((2, 49), VOICE)]);
        c.call_out("fight.combo_breaker");
        assert_eq!(c.take().len(), 1, "over anything");
        let mut off = Cues::new(false, false, 1);
        off.step(true);
        off.call_out("fight.danger");
        off.rule(Announce::Parry);
        assert!(off.take().is_empty());
    }
}
