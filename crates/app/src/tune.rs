//! What the project's owner makes stronger or weaker, fighter by fighter: a
//! percentage of its life, attack, defence and power. Part of the signed
//! panel ([`crate::panel`]), written in the Modo Adm.
//!
//! It holds in fights on this device. Online each fighter is as its author
//! made it: both games and the server that checks the result must simulate
//! the same fight, and the server knows no panel (its rooms have limits of
//! their own, [`crate::fightrules`]). A recording keeps the values it was
//! played with ([`crate::play::SimRules::tuned`]).

use rugen_sim::World;
use serde::{Deserialize, Serialize};

/// Data slots of a fight: two teams and their supports.
pub const SLOTS: usize = 2 * rugen_sim::team::MAX_MEMBERS + 2;
/// The least and the most the owner can give, and the step of a tap.
pub const RANGE: std::ops::RangeInclusive<u16> = 50..=200;
pub const STEP: u16 = 5;
const NORMAL: u16 = 100;

/// In percent of what the fighter has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tune {
    pub life: u16,
    pub attack: u16,
    pub defence: u16,
    pub power: u16,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            life: NORMAL,
            attack: NORMAL,
            defence: NORMAL,
            power: NORMAL,
        }
    }
}

pub type Tuned = [Tune; SLOTS];

/// What can be tuned, as the actions and the owner call it.
pub const PARTS: [(&str, &str); 4] = [
    ("life", "VIDA"),
    ("attack", "DANO"),
    ("defence", "DEFESA"),
    ("power", "BARRA"),
];

impl Tune {
    pub fn is_normal(&self) -> bool {
        *self == Self::default()
    }

    pub fn part(&mut self, name: &str) -> Option<&mut u16> {
        Some(match name {
            "life" => &mut self.life,
            "attack" => &mut self.attack,
            "defence" => &mut self.defence,
            "power" => &mut self.power,
            _ => return None,
        })
    }

    pub fn get(mut self, name: &str) -> u16 {
        self.part(name).map_or(NORMAL, |p| *p)
    }

    /// A tap: up or down a step, inside [`RANGE`].
    pub fn step(&mut self, name: &str, up: bool) {
        if let Some(p) = self.part(name) {
            let to = if up {
                *p + STEP
            } else {
                p.saturating_sub(STEP)
            };
            *p = to.clamp(*RANGE.start(), *RANGE.end());
        }
    }

    /// `VIDA 120% · DANO 90%`: what is not normal.
    pub fn said(self) -> String {
        let all = PARTS.iter().filter(|p| self.get(p.0) != NORMAL);
        let all = all.map(|p| format!("{} {}%", p.1, self.get(p.0)));
        all.collect::<Vec<_>>().join(" · ")
    }

    /// Whatever a file says, a fight gets values that make sense.
    fn sane(mut self) -> Self {
        for (p, _) in PARTS {
            if let Some(v) = self.part(p) {
                *v = (*v).clamp(*RANGE.start(), *RANGE.end());
            }
        }
        self
    }
}

/// The panel's values for the fighters of `w`; `None`: all are normal.
pub fn of_panel(w: &World) -> Option<Tuned> {
    let p = crate::panel::get();
    let mut out = [Tune::default(); SLOTS];
    for (slot, d) in out.iter_mut().zip(&w.data) {
        if let Some(f) = p.fighter(&crate::panel::dir_id(&d.dir)) {
            *slot = f.tune.sane();
        }
    }
    out.iter().any(|t| !t.is_normal()).then_some(out)
}

/// Give the fighters of a fresh world their values.
pub fn apply(w: &mut World, tuned: &Tuned) {
    let part = |v: i32, pct: u16| (i64::from(v) * i64::from(pct) / 100).max(1) as i32;
    for (d, t) in w.data.iter_mut().zip(tuned) {
        let t = t.sane();
        if !t.is_normal() {
            log::info!("balance: {}: {}", d.name, t.said());
        }
        for (name, pct) in [("data.attack", t.attack), ("data.defence", t.defence)] {
            if pct != NORMAL {
                let v = d.konst(name).unwrap_or(100.0) * f32::from(pct) / 100.0;
                std::sync::Arc::make_mut(d).consts.insert(name.into(), v);
            }
        }
    }
    for p in &mut w.players {
        let Some(t) = tuned.get(p.data).map(|t| t.sane()) else {
            continue;
        };
        if t.life != NORMAL {
            p.life_max = part(p.life_max, t.life);
            p.life = part(p.life, t.life).min(p.life_max);
        }
        if t.power != NORMAL {
            p.power_max = part(p.power_max, t.power);
            p.power = p.power.min(p.power_max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_stay_inside_the_range() {
        let mut t = Tune::default();
        t.step("attack", true);
        t.step("life", false);
        assert_eq!(t.said(), "VIDA 95% · DANO 105%");
        for _ in 0..60 {
            t.step("attack", true);
            t.step("life", false);
        }
        assert_eq!((t.attack, t.life), (200, 50));
        assert!(Tune::default().is_normal() && Tune::default().said().is_empty());
        let wild: Tune = serde_json::from_str(r#"{"life":60000,"power":0}"#).unwrap();
        assert_eq!((wild.sane().life, wild.sane().power), (200, 50));
        assert_eq!(wild.attack, 100, "what is not said is normal");
    }
}
