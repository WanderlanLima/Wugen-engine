//! BEYOND JUMP's Dash (`VP_RushCancel`, states 420800 and 420850, with its
//! numbers) and the colours its cancels leave behind.
//!
//! - **Dash**: an attack button held and two taps to a side: a burst that
//!   way, on the floor or in the air, for 200 of the dash gauge. Nothing has
//!   to hit first, and it leaves a normal or a special half way. The
//!   opponent stands still as a dash forward sets off. In a Blood Rage
//!   nothing hits it (Heat Dash).
//!
//! A match rule like the ones in [`crate::arts`], which steps it. The
//! colours are pictures only: nothing in the fight reads them.

use crate::arts::Hold;
use crate::explod::Trans;
use crate::fx::{AfterImage, PalFx};
use crate::stun::Announce;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

const COST: f32 = 200.0;
/// Ticks from one tap to the next (ours: thumbs on glass).
const TWICE: i32 = 20;
/// Ticks before the next one.
const WAIT: i32 = 30;
const AI_WAIT: i32 = 420;
/// The computer dashes to an opponent further than this (320x240 units).
const AI_FAR: f32 = 100.0;
/// A dash forward: it stands, it goes, it may act, it ends.
const PAUSE: i32 = 10;
const GO: i32 = 5;
const ACT: i32 = 10;
const END: i32 = 20;
/// One back.
const BACK_ACT: i32 = 4;
const BACK_END: i32 = 10;
/// 320x240 units a tick, on the floor and in the air.
const SPEED: [f32; 2] = [10.0, 6.0];
const BACK_SPEED: [f32; 2] = [8.0, 5.0];
const STATE: i32 = 420_800;
const STATE_BACK: i32 = 420_850;

/// The trail of a cancel: its light and contrast, and the stage behind it.
pub(crate) struct Trail([i32; 3], [i32; 3], [i32; 3], i32);

pub(crate) const CANCEL: Trail = Trail([100, 255, 100], [52, 128, 52], [0, 100, 0], 32);
pub(crate) const CANCEL_EX: Trail = Trail([100, 100, 0], [155, 40, 0], [160, 82, 45], 0);
pub(crate) const COUNTER: Trail = Trail([0, 100, 100], [0, 40, 155], [45, 82, 160], 0);
pub(crate) const IMPACT: Trail = Trail([255, 120, 220], [128, 52, 110], [90, 10, 70], 0);
const DASH: Trail = Trail([100, 255, 255], [52, 128, 128], [0, 100, 100], 32);
const HEAT: Trail = Trail([255, 100, 100], [128, 52, 52], [200, 0, 0], 32);

/// One fighter's taps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sprint {
    /// Ticks left for the second tap, forward and back.
    tap: [i32; 2],
    wait: i32,
}

impl Sprint {
    pub(crate) fn forget(&mut self) {
        self.tap = [0; 2];
    }
}

impl World {
    pub(crate) fn leave_trail(&mut self, i: usize, t: &Trail) {
        let mut a = AfterImage {
            time: 10,
            length: 6,
            timegap: 2,
            framegap: 1,
            add: [0; 3],
            mul: [1.0; 3],
            trans: Trans::Add,
            ..Default::default()
        };
        for k in 0..3 {
            a.set_pal_bright(k, t.0[k]);
            a.set_pal_contrast(k, t.1[k]);
        }
        a.setup();
        self.players[i].afterimage = Some(Box::new(a));
        self.bgpalfx = PalFx {
            time: 10,
            mul: t.2,
            add: [t.3; 3],
            ..Default::default()
        };
    }

    /// Before the states run.
    pub(crate) fn sprint_step(&mut self, i: usize) {
        let art = self.arts.get(i);
        let p = &self.players[i];
        let keys = [
            p.input.ab,
            p.input.btb,
            p.input.cb,
            p.input.xb,
            p.input.yb,
            p.input.zb,
        ];
        let (fb, bb, ub) = (p.input.fb, p.input.bb, p.input.ub);
        let level = p.ai_level;
        let s = &mut self.arts.at(i).sprint;
        s.wait -= i32::from(s.wait > 0);
        let mut asks = None;
        for (d, key) in [fb, bb].into_iter().enumerate() {
            s.tap[d] -= i32::from(s.tap[d] > 0);
            if key == 1 {
                if s.tap[d] > 0 {
                    asks = Some(d == 1);
                }
                let again = s.tap[d] == 0;
                s.tap = [0; 2];
                s.tap[d] = if again { TWICE } else { 0 };
            }
        }
        let s = *s;
        if let Hold::Dash | Hold::BackDash = art.hold {
            let back = art.hold == Hold::BackDash;
            let acts = if level > 0 {
                !back && self.near_enemy(i).is_some()
            } else {
                keys.contains(&1) || ub > 0 || (!back && bb > 0)
            };
            if acts && art.time >= if back { BACK_ACT } else { ACT } {
                self.arts.at(i).hold = Hold::None;
                let air = self.players[i].state_type == StateType::A;
                self.self_state(i, if air { 50 } else { 0 }, None, Some(true));
            }
            return;
        }
        let p = &self.players[i];
        if s.wait > 0
            || art.hold != Hold::None
            || art.dash_pending()
            || art.burnout
            || art.gauge < COST
            || p.hit_pause_time > 0
            || p.move_type == MoveType::H
            || p.state_type == StateType::L
            || !(0..3000).contains(&p.state_no)
            || p.bind.is_some()
            || self.in_free()
            || !self.art_free(i)
        {
            return;
        }
        // not out of a throw
        if self.hit_target(i).is_some_and(|e| {
            self.players[e].bind.is_some() || self.players[e].state_owner != self.players[e].data
        }) {
            return;
        }
        let back = if level > 0 {
            let far = self.nearest_enemy(i).is_some_and(|e| {
                let d = self.rel_pos(i, e);
                let k = self.k320(i);
                let o = &self.players[e];
                d[0] * self.players[i].facing > AI_FAR * k
                    && d[1].abs() < 20.0 * k
                    && o.state_type != StateType::L
            });
            let still = self.players[i].ctrl && self.players[i].move_type == MoveType::I;
            (still && far && self.ai_roll(i, 15)).then_some(false)
        } else {
            asks.filter(|_| keys.iter().any(|&k| k > 0))
        };
        let Some(back) = back else { return };
        if !self.art_spend(i, COST) {
            return;
        }
        self.arts.at(i).sprint = Sprint {
            tap: [0; 2],
            wait: if level > 0 { AI_WAIT } else { WAIT },
        };
        self.cancel_flash(i);
        let air = self.players[i].state_type == StateType::A;
        let (hold, state, anims): (_, _, &[i32]) = match (back, air) {
            (false, _) => (Hold::Dash, STATE, &[100, 20, 0]),
            (true, false) => (Hold::BackDash, STATE_BACK, &[105, 21, 0]),
            (true, true) => (Hold::BackDash, STATE_BACK, &[43, 41, 0]),
        };
        let anim = self.stun_anim(i, anims);
        self.arts.begin(i, hold);
        let p = &mut self.players[i];
        p.state_no = state;
        p.state_time = 0;
        p.pending_state = None;
        p.state_type = if air { StateType::A } else { StateType::S };
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.vel = [0.0, 0.0];
        self.change_anim(i, anim, None);
        if back {
            self.set_off(i);
        } else {
            self.set_pause_time(i, PAUSE, 0);
        }
    }

    /// The colours, and everyone else waits.
    fn set_off(&mut self, i: usize) {
        let heat = self.arts.get(i).rage > 0;
        self.leave_trail(i, if heat { &HEAT } else { &DASH });
        self.set_pause_time(i, PAUSE, PAUSE);
        self.art_say(
            i,
            if heat {
                Announce::HeatDash
            } else {
                Announce::Dash
            },
        );
    }

    /// Tick `t` of a dash.
    pub(crate) fn sprint_hold(&mut self, i: usize, t: i32, back: bool) {
        if !back && t == GO {
            self.set_off(i);
        }
        let air = self.players[i].state_type == StateType::A;
        let (speed, end) = if back {
            (-BACK_SPEED[usize::from(air)], BACK_END)
        } else {
            (SPEED[usize::from(air)], END)
        };
        let v = speed * self.k320(i);
        let heat = self.arts.get(i).rage > 0;
        let p = &mut self.players[i];
        if heat {
            p.unhittable_time = p.unhittable_time.max(2);
        }
        if back || t > GO {
            p.vel = [v, 0.0];
            p.pos[0] += v * p.facing;
        }
        if t >= end {
            self.release(i, if air { 50 } else { 0 }, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        w.combat.rush_dash = true;
        w.step(&[]);
        Some(w)
    }

    /// `keys`: a letter a tick (r, l, x; R and L: with x held).
    fn play(w: &mut World, keys: &str) -> Vec<Announce> {
        let mut said = Vec::new();
        for k in keys.chars() {
            w.step(&[Buttons {
                r: "rR".contains(k),
                l: "lL".contains(k),
                x: "xRL".contains(k),
                ..Default::default()
            }]);
            said.extend(w.events.iter().filter_map(|e| match e {
                Event::Announce { kind, .. } => Some(*kind),
                _ => None,
            }));
        }
        said
    }

    #[test]
    fn a_held_button_and_two_taps_dash() {
        for (keys, dashes, way) in [
            ("xxxRRRxxxxxxR", true, 1.0),
            ("xxxLLLxxxxxxL", true, -1.0),
            ("rrr......r", false, 0.0),
            ("xxxRRRxxxxxxLL", false, 0.0),
            ("xxxRRRxxxxxxxxxxxxxxxxxxxxxxxxxR", false, 0.0),
        ] {
            let Some(mut w) = world() else { return };
            let gauge = w.arts.get(0).gauge;
            let said = play(&mut w, keys);
            let from = w.players[0].pos[0];
            let more = play(&mut w, &".".repeat(60));
            let said = said.iter().chain(&more).any(|&a| a == Announce::Dash);
            assert_eq!(said, dashes, "{keys}");
            if dashes {
                assert!((w.players[0].pos[0] - from) * way > 30.0, "{keys}");
                assert!(w.arts.get(0).gauge < gauge, "{keys}");
            } else {
                assert_eq!(w.arts.get(0).gauge, gauge, "{keys}");
            }
            let p = &w.players[0];
            assert!(w.arts.get(0).hold == Hold::None && p.ctrl && p.state_no == 0);
        }
    }

    #[test]
    fn a_dash_goes_into_a_punch() {
        let Some(mut w) = world() else { return };
        play(&mut w, "xxxRRRxxxR");
        let mut punched = false;
        for _ in 0..25 {
            play(&mut w, ".x");
            punched |= (200..300).contains(&w.players[0].state_no);
        }
        assert!(punched);
    }

    #[test]
    fn an_empty_gauge_or_the_rule_off_does_nothing() {
        for off in [false, true] {
            let Some(mut w) = world() else { return };
            if off {
                w.combat.rush_dash = false;
            } else {
                w.arts_gauge_set(0, 100.0);
            }
            play(&mut w, "xxxRRRxxxxxxR");
            assert_eq!(w.arts.get(0).hold, Hold::None);
        }
    }
}
