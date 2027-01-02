//! BEYOND JUMP's Declaration of Victory (`VP_Dramatic`, with its numbers).
//!
//! START held in the first round's intro, one against one: "I win this".
//! From then on the one that said it fights with half its life, but takes
//! two fifths of the damage, starts every round with full power, fills its
//! gauges faster and is held up half as long by its own blows. Losing one
//! round loses it the match. Only the first to ask gets to.
//!
//! (There a tap is enough. Here one ends a presentation and confirms a
//! colour, so it is held.)
//!
//! A match rule like the ones in [`crate::arts`], which steps it.

use crate::arts::GAUGE_MAX;
use crate::fx::PalFx;
use crate::hit::attr;
use crate::stun::Announce;
use crate::team::TeamMode;
use crate::world::World;

/// Ticks START is held.
pub const HOLD: i32 = 45;
const TAKES: f32 = 0.4;
const POWER: i32 = 3;
const GAUGE: f32 = 2.0;
const PAUSE: i32 = 60;
/// One computer in twenty.
const AI_PER_MILLE: u32 = 50;

/// What the sides of a match said; kept from round to round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vows {
    pub made: [bool; 2],
    /// It was shown, once in a match.
    shown: bool,
    /// The computers had their chance.
    asked: bool,
    /// The round whose start was paid out.
    round: i32,
}

impl World {
    /// Once a tick, intros too.
    pub(crate) fn vow_step(&mut self) {
        let single = (0..2).all(|s| self.team_mode(s) == TeamMode::Single);
        if !single || self.in_free() {
            return;
        }
        let Some(leads) = self.side_leader(0).zip(self.side_leader(1)) else {
            return;
        };
        let leads = [leads.0, leads.1];
        let no = self.round.round_no as i32;
        match self.round.round_state() {
            0 | 1 if no == 1 => self.vow_ask(leads),
            2 => {
                let v = self.arts.vows;
                let Some(side) = v.made.iter().position(|&m| m) else {
                    return;
                };
                let i = leads[side];
                if v.round != no {
                    self.arts.vows.round = no;
                    self.vow_round(i);
                } else if self.players[i].alive() && !self.players[i].pause_bool {
                    let p = &mut self.players[i];
                    p.power = (p.power + POWER).min(p.power_max);
                    let a = self.arts.at(i);
                    if !a.burnout {
                        a.gauge = (a.gauge + GAUGE).min(GAUGE_MAX);
                    }
                }
            }
            _ => {}
        }
    }

    fn vow_ask(&mut self, leads: [usize; 2]) {
        if self.arts.vows.made != [false; 2] {
            return;
        }
        let chance = self.round.round_state() == 1 && !self.arts.vows.asked;
        for (side, i) in leads.into_iter().enumerate() {
            let yes = if self.players[i].ai_level > 0 {
                chance && self.rng.below(1000) < AI_PER_MILLE as _
            } else {
                self.players[i].input.sb >= HOLD
            };
            if yes {
                self.arts.vows.made[side] = true;
                self.cancel_flash(i);
                break;
            }
        }
        self.arts.vows.asked |= chance;
    }

    /// A round of the one that said it begins.
    fn vow_round(&mut self, i: usize) {
        let p = &mut self.players[i];
        p.life_max = (p.life_max / 2).max(1);
        p.life = p.life.min(p.life_max);
        p.power = p.power_max;
        if std::mem::replace(&mut self.arts.vows.shown, true) {
            return;
        }
        self.cancel_flash(i);
        let x = self.players[i].pos[0] * self.local_scale(i);
        self.art_zoom(x, 1.33, PAUSE, 0.9);
        self.set_pause_time(i, PAUSE, 0);
        self.bgpalfx = PalFx {
            time: PAUSE,
            add: [-100; 3],
            ..Default::default()
        };
        self.art_say(i, Announce::Vow);
    }

    /// Side `side` said it would win.
    pub fn vowed(&self, side: usize) -> bool {
        self.combat.vow && self.arts.vows.made.get(side).copied().unwrap_or(false)
    }

    /// What of a hit on root `g` is left.
    pub(crate) fn vow_damage(&self, g: usize) -> f32 {
        if self.vowed(self.players[g].team as usize) {
            TAKES
        } else {
            1.0
        }
    }

    /// Its blows hold it up half as long.
    pub(crate) fn vow_quick(&mut self, i: usize) {
        if !self.vowed(self.players[i].team as usize) {
            return;
        }
        let p = &mut self.players[i];
        let hard = attr::AT_HA | attr::AT_HT | attr::AT_HP;
        if p.mhv.frame && p.hitdef.as_ref().is_none_or(|h| h.attr & hard == 0) {
            p.hit_pause_time -= p.hit_pause_time / 2;
        }
    }

    /// Side `winner` took a round: the match, when the other one had said
    /// it would win.
    pub(crate) fn vow_lost(&mut self, winner: usize) {
        if self.vowed(1 - winner) {
            let need = self.round.config.match_wins;
            self.round.wins[winner] = self.round.wins[winner].max(need);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{MatchSpec, build_world};
    use crate::input::Buttons;
    use crate::world::Event;

    /// A match whose first player holds START for `held` ticks.
    fn world(held: i32) -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let mut w = build_world(&MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: None,
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: Default::default(),
            round_time: None,
            ai: [0, 0],
            fighter_size: Default::default(),
            seed: crate::headless::LEGACY_SEED,
        })
        .expect("world");
        w.combat.vow = true;
        let s = Buttons {
            s: true,
            ..Default::default()
        };
        let mut n = 0;
        while w.round.round_state() != 2 {
            w.step(&[if n < held { s } else { Buttons::default() }]);
            n += 1;
        }
        Some(w)
    }

    #[test]
    fn a_tap_says_nothing() {
        let Some(mut w) = world(10) else { return };
        w.step(&[]);
        assert!(!w.vowed(0) && !w.vowed(1));
        assert_eq!(w.players[0].life, w.players[1].life);
    }

    #[test]
    fn half_the_life_and_the_match_in_one_round() {
        let Some(mut w) = world(HOLD + 20) else {
            return;
        };
        assert!(w.vowed(0) && !w.vowed(1));
        for _ in 0..3 {
            w.step(&[]);
        }
        let (a, b) = (&w.players[0], &w.players[1]);
        assert_eq!((a.life, a.life_max), (b.life / 2, b.life_max / 2));
        assert_eq!(a.power, a.power_max);
        assert_eq!(w.arts_damage(1, 0, 100), 40);
        assert_eq!(w.arts_damage(0, 1, 100), 100);
        w.players[0].life = 0;
        let mut over = None;
        for _ in 0..3000 {
            w.step(&[]);
            over = w.events.iter().find_map(|e| match e {
                Event::MatchOver(s) => Some(*s),
                _ => None,
            });
            if over.is_some() {
                break;
            }
        }
        assert_eq!(over, Some(1));
        assert_eq!(w.round.round_no, 1);
    }

    /// It holds in the next round, and winning still takes two.
    #[test]
    fn it_lasts_the_match() {
        let Some(mut w) = world(HOLD + 20) else {
            return;
        };
        w.step(&[]);
        w.players[1].life = 0;
        for _ in 0..4000 {
            w.step(&[]);
            if w.round.round_no == 2 && w.round.round_state() == 2 {
                break;
            }
        }
        assert_eq!(w.round.round_no, 2);
        w.step(&[]);
        w.step(&[]);
        assert!(w.vowed(0));
        assert_eq!(w.players[0].life_max, w.players[1].life_max / 2);
    }
}
