//! BEYOND JUMP's Flow Grid (`VP_Roman`, with its numbers).
//!
//! - One meter for both sides fills by itself. Full, it goes to the side
//!   with more dash gauge (to both when they are even) for a while.
//! - That side's forward + START in the middle of a move, landed or not, is
//!   a **Flow State** instead of a Roman Cancel: free to act at once for 200
//!   of the gauge, and for some seconds its normals and specials hurt a
//!   tenth more and hold it up half as long. Nobody took it: it starts over.
//!
//! A match rule like the ones in [`crate::arts`], which steps it.

use crate::arts::Hold;
use crate::fx::PalFx;
use crate::hit::{MoveContact, attr};
use crate::stun::Announce;
use crate::team::TeamMode;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

const COST: f32 = 200.0;
/// Ticks to fill, ticks it can be taken, ticks a Flow State lasts.
pub const FILL: i32 = 800;
pub const OFFER: i32 = 400;
pub const STATE: i32 = 800;
/// Ticks the one that took it goes on alone.
const PAUSE: i32 = 50;
const MORE: f32 = 1.1;
/// Hits of a combo that hold up less.
const QUICK_HITS: i32 = 5;

/// The meter of a match; all zero as a round begins.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    /// How far it has filled.
    pub fill: i32,
    /// Ticks left to take it, and who may.
    pub offer: i32,
    pub sides: [bool; 2],
    /// Ticks left of a side's Flow State.
    pub on: [i32; 2],
}

impl World {
    /// Once a tick of a running round, before the fighters' own rules.
    pub(crate) fn flow_step(&mut self) {
        let simul = |s: usize| self.team_mode(s) == TeamMode::Simul;
        if self.in_free() || simul(0) || simul(1) {
            return;
        }
        let Some(leads) = self.side_leader(0).zip(self.side_leader(1)) else {
            return;
        };
        if self.players[leads.0].pause_bool && self.players[leads.1].pause_bool {
            return;
        }
        let mut f = self.arts.flow;
        for side in 0..2 {
            if f.on[side] > 0 {
                f.on[side] -= 1;
                if f.on[side] == 0 {
                    f = Flow::default();
                    self.art_say([leads.0, leads.1][side], Announce::FlowOver);
                }
                self.arts.flow = f;
                return;
            }
        }
        if f.offer > 0 {
            f.offer -= 1;
            if f.offer == 0 {
                f = Flow::default();
            }
        } else {
            f.fill += 1;
            if f.fill >= FILL {
                let has = |i: usize| {
                    let a = self.arts.get(i);
                    if a.burnout { 0.0 } else { a.gauge }
                };
                let (a, b) = (has(leads.0), has(leads.1));
                (f.offer, f.sides) = (OFFER, [a >= b, b >= a]);
                for (side, i) in [leads.0, leads.1].into_iter().enumerate() {
                    if f.sides[side] {
                        self.art_say(i, Announce::FlowReady);
                    }
                }
            }
        }
        self.arts.flow = f;
    }

    /// Fighter `i` takes the meter; true when it did. Before the Roman
    /// Cancel, whose command it is.
    pub(crate) fn flow_take(&mut self, i: usize) -> bool {
        let f = self.arts.flow;
        let side = self.players[i].team as usize;
        if f.offer == 0 || !f.sides.get(side).copied().unwrap_or(false) {
            return false;
        }
        let a = self.arts.get(i);
        let p = &self.players[i];
        if a.burnout
            || a.gauge < COST
            || a.hold != Hold::None
            || p.move_type != MoveType::A
            || !(200..5000).contains(&p.state_no)
            || p.bind.is_some()
            || !self.art_free(i)
            || self.side_leader(side) != Some(i)
        {
            return false;
        }
        // not out of a throw
        if self.hit_target(i).is_some_and(|e| {
            let o = &self.players[e];
            o.bind.is_some() || o.state_owner != o.data
        }) {
            return false;
        }
        let wants = if p.ai_level > 0 {
            p.mctype != MoveContact::None && self.ai_roll(i, 60)
        } else {
            p.input.sb == 1 && p.input.fb > 0
        };
        if !wants || !self.art_spend(i, COST) {
            return false;
        }
        self.arts.flow = Flow::default();
        self.arts.flow.on[side] = STATE;
        self.cancel_flash(i);
        let air = self.players[i].state_type == StateType::A;
        self.players[i].move_type = MoveType::I;
        self.self_state(i, if air { 50 } else { 0 }, None, Some(true));
        self.players[i].vel = self.players[i].vel.map(|v| v * 0.5);
        self.set_pause_time(i, PAUSE, PAUSE);
        self.bgpalfx = PalFx {
            time: 30,
            add: [-128; 3],
            ..Default::default()
        };
        self.art_shake(20, 180.0, -4.0);
        self.art_say(i, Announce::FlowState);
        true
    }

    /// What a Flow State makes of a hit by `root`.
    pub(crate) fn flow_damage(&self, root: usize) -> f32 {
        if self.flowing(root) { MORE } else { 1.0 }
    }

    pub(crate) fn flowing(&self, i: usize) -> bool {
        let p = &self.players[i];
        p.helper_index == 0
            && self
                .arts
                .flow
                .on
                .get(p.team as usize)
                .is_some_and(|&t| t > 0)
            && p.hitdef
                .as_ref()
                .is_none_or(|h| h.attr & (attr::AT_HA | attr::AT_HT | attr::AT_HP) == 0)
    }

    /// How long its own blow holds `i` up, in the tick it landed: half in a
    /// Flow State or after a declaration, not at all in an Excel Drive. Only
    /// the first hits of a combo, which would not end otherwise.
    pub(crate) fn quick_blow(&mut self, i: usize) {
        let p = &self.players[i];
        let hard = attr::AT_HA | attr::AT_HT | attr::AT_HP;
        if !p.mhv.frame
            || p.hit_pause_time <= 0
            || p.hitdef.as_ref().is_some_and(|h| h.attr & hard != 0)
            || self
                .hit_target(i)
                .is_some_and(|e| self.players[e].received_hits > QUICK_HITS)
        {
            return;
        }
        let half = (self.combat.flow_grid && self.flowing(i)) || self.vowed(p.team as usize);
        if self.arts.get(i).excel {
            self.players[i].hit_pause_time = 0;
        } else if half {
            let p = &mut self.players[i];
            p.hit_pause_time -= p.hit_pause_time / 2;
        }
    }

    /// The meter for the screen: how full (0..1), whose turn, whose state.
    pub fn flow_meter(&self) -> Option<(f32, [bool; 2], [bool; 2])> {
        if !self.combat.flow_grid || self.in_free() {
            return None;
        }
        let f = self.arts.flow;
        let on = f.on.map(|t| t > 0);
        let full = if on[0] || on[1] {
            f.on[0].max(f.on[1]) as f32 / STATE as f32
        } else if f.offer > 0 {
            f.offer as f32 / OFFER as f32
        } else {
            f.fill as f32 / FILL as f32
        };
        Some((
            full.clamp(0.0, 1.0),
            if f.offer > 0 { f.sides } else { [false; 2] },
            on,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arts::GAUGE_MAX;
    use crate::headless::{MatchSpec, build_world};
    use crate::input::Buttons;
    use crate::world::Event;

    fn world() -> Option<World> {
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
        while w.round.round_state() != 2 {
            w.step(&[]);
        }
        (w.combat.flow_grid, w.combat.roman_cancel) = (true, true);
        w.step(&[]);
        Some(w)
    }

    fn said(w: &World) -> Vec<(usize, Announce)> {
        let said = w.events.iter().filter_map(|e| match e {
            Event::Announce { side, kind } => Some((*side, *kind)),
            _ => None,
        });
        said.collect()
    }

    #[test]
    fn it_fills_goes_to_the_fuller_gauge_and_starts_over() {
        let Some(mut w) = world() else { return };
        let mut heard = Vec::new();
        for _ in 0..FILL + 5 {
            // (the gauge comes back by itself)
            w.arts.at(1).gauge = 300.0;
            w.step(&[]);
            heard.extend(said(&w));
        }
        assert_eq!(heard, [(0, Announce::FlowReady)]);
        assert_eq!(w.arts.flow.sides, [true, false]);
        for _ in 0..OFFER {
            w.step(&[]);
        }
        assert!(w.arts.flow.offer == 0 && w.arts.flow.fill < 20);
    }

    /// A punch in the air is enough for the side it is for; the other one
    /// gets nothing out of it.
    #[test]
    fn its_side_takes_it_out_of_a_miss() {
        for mine in [true, false] {
            let Some(mut w) = world() else { return };
            w.arts.flow = Flow {
                fill: FILL,
                offer: OFFER,
                sides: [mine, !mine],
                ..Default::default()
            };
            let gauge = w.arts.get(0).gauge;
            let x = Buttons {
                x: true,
                ..Default::default()
            };
            w.step(&[x]);
            w.step(&[x]);
            w.step(&[]);
            assert!((200..300).contains(&w.players[0].state_no));
            w.step(&[Buttons {
                r: true,
                s: true,
                ..Default::default()
            }]);
            let took = said(&w).contains(&(0, Announce::FlowState));
            assert_eq!(took, mine);
            assert_eq!(w.arts.flow.on[0] > 0, mine);
            assert_eq!(w.arts.get(0).gauge < gauge, mine);
            if mine {
                let hit = w.arts_damage(0, 1, 100);
                assert!((108..=111).contains(&hit), "{hit}");
                for _ in 0..STATE + PAUSE + 5 {
                    w.step(&[]);
                }
                assert_eq!(w.arts.flow.on, [0, 0]);
            }
        }
    }

    /// Ticks the punch of P1 holds it up, with `rule` set.
    fn held_up(rule: impl Fn(&mut World)) -> Option<i32> {
        let mut w = world()?;
        let r = Buttons {
            r: true,
            ..Default::default()
        };
        for _ in 0..200 {
            w.step(&[r]);
        }
        for _ in 0..20 {
            w.step(&[]);
        }
        rule(&mut w);
        let x = Buttons {
            x: true,
            ..Default::default()
        };
        w.step(&[x]);
        let mut held = 0;
        for _ in 0..40 {
            w.step(&[]);
            held += i32::from(w.players[0].hit_pause_time > 0);
        }
        assert!(w.players[1].life < w.players[1].life_max, "it landed");
        Some(held)
    }

    #[test]
    fn its_blows_hold_it_up_less() {
        let Some(plain) = held_up(|_| ()) else { return };
        let flow = held_up(|w| w.arts.flow.on[0] = STATE).unwrap();
        let excel = held_up(|w| w.arts.at(0).excel = true).unwrap();
        assert!(
            plain > 3 && flow < plain && excel < flow,
            "{plain} {flow} {excel}"
        );
    }

    #[test]
    fn a_gauge_is_full_at_the_start_and_both_may() {
        let Some(mut w) = world() else { return };
        for _ in 0..FILL + 5 {
            w.step(&[]);
        }
        assert_eq!(w.arts.get(0).gauge, GAUGE_MAX);
        assert_eq!(w.arts.flow.sides, [true, true]);
    }
}
