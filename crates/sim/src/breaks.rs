//! The Break System and the Critical Blow of BEYOND JUMP (`VP_Break.zss`,
//! `VP_Action.zss` and `VP_CriticalHit.zss` by V-Nix, with their numbers
//! where nothing else is said).
//!
//! Every hit but a hyper's wears a gauge down that nothing fills again, not
//! even a new round. Empty: a break. The fighter goes down and its life
//! gets shorter for the rest of the match, by 5, 10 and 15 %, while it takes
//! the hits after it better. Three breaks at most, and a fighter with three
//! is open to the **Critical Blow** (back + Z + C, once a round): nothing
//! stops it, nothing blocks it, and who takes it is left dizzy.
//!
//! The module turns Ikemen's dizziness into this; here the two are apart.
//!
//! Match rules like the ones in [`crate::arts`], which steps them.

use crate::arts::Hold;
use crate::fx::PalFx;
use crate::hit::{MoveContact, attr};
use crate::stun::Announce;
use crate::team::TagPhase;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

pub const BREAKS: u8 = 3;
/// Points lost per point of damage.
const WEAR: f32 = 1.8;
/// Each break: percent of the life gone (times the break's number), and
/// percent of defence won.
const SHORTER: i32 = 5;
const GUTS: f32 = 0.2;
const PAUSE: i32 = 30;
const LAST_PAUSE: i32 = 60;
/// The Critical Blow: life taken (of 1000), the ticks it can land in, its
/// end, its reach from axis to axis and its step a tick (320x240 units).
const BLOW: i32 = 240;
const BLOW_HITS: std::ops::RangeInclusive<i32> = 5..=18;
const BLOW_END: i32 = 35;
const BLOW_NEAR: [f32; 2] = [85.0, 50.0];
const BLOW_STEP: f32 = 3.0;
const BLOW_PAUSE: i32 = 30;
const BLOW_STATE: i32 = 1_515_202_000;
/// Ticks two buttons may be apart (ours: thumbs on glass).
const KEYS: i32 = 4;

/// One fighter's breaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Breaks {
    pub count: u8,
    pub points: i32,
    /// 0 until the fight's first tick.
    pub max: i32,
    /// Broken in this combo: no more points lost until it acts again.
    limit: bool,
    /// This round's Critical Blow is gone.
    spent: bool,
    landed: bool,
}

impl Breaks {
    /// What a new round leaves.
    pub(crate) fn kept(self) -> Self {
        Self {
            count: self.count,
            points: self.points,
            max: self.max,
            ..Default::default()
        }
    }

    /// Share of a hit that still hurts.
    pub(crate) fn guts(self) -> f32 {
        1.0 / (1.0 + GUTS * f32::from(self.count))
    }

    /// How much of the gauge is left, 0 to 1.
    pub fn left(self) -> f32 {
        if self.max == 0 {
            1.0
        } else {
            (self.points as f32 / self.max as f32).clamp(0.0, 1.0)
        }
    }
}

impl World {
    /// An unblocked hit of `damage` landed on `g`.
    pub(crate) fn break_hit(&mut self, g: usize, hit: u32, damage: i32) {
        if !self.combat.break_system
            || self.players[g].helper_index != 0
            || hit & attr::AT_AH != 0
            || damage <= 0
        {
            return;
        }
        let b = self.breaks_of(g);
        if b.count >= BREAKS || b.limit || b.max == 0 {
            return;
        }
        let lost = libm::roundf(damage as f32 * WEAR * b.guts()) as i32;
        b.points = (b.points - lost).max(0);
    }

    /// Once a tick of the fight, before the states run.
    pub(crate) fn break_step(&mut self, i: usize) {
        if self.breaks_of(i).max == 0 {
            let p = &self.players[i];
            let life = p.life_max.max(1);
            // (its own number is for its own life, not for the options')
            let d = &self.data[p.data];
            let own = |key: &str| d.konst(key).filter(|v| *v > 0.0);
            let share = own("data.dizzypoints").map_or(1.0, |v| {
                (v / own("data.life").unwrap_or(1000.0)).clamp(0.25, 4.0)
            });
            let max = (life as f32 * share) as i32;
            let b = self.breaks_of(i);
            (b.max, b.points) = (max, max);
        }
        let p = &self.players[i];
        let hurt = p.move_type == MoveType::H && !p.ghv.guarded;
        let free = p.ctrl || p.move_type == MoveType::A;
        let own = p.state_owner == p.data;
        let b = self.breaks_of(i);
        if free {
            b.limit = false;
        }
        if hurt && own && b.points == 0 && b.count < BREAKS && self.art_free(i) {
            self.broken(i);
        }
        if self.combat.critical_blow {
            self.blow_step(i);
        }
    }

    fn broken(&mut self, i: usize) {
        let b = self.breaks_of(i);
        b.count += 1;
        b.limit = true;
        b.max = b.max * 6 / 5;
        let last = b.count >= BREAKS;
        b.points = if last { 0 } else { b.max };
        let n = i32::from(b.count);
        let p = &mut self.players[i];
        p.life_max = (p.life_max - p.life_max * n * SHORTER / 100).max(1);
        p.life = p.life.min(p.life_max);
        // down it goes
        p.ghv.fall_recover = false;
        p.ghv.down_recovertime = 30;
        p.ghv.fallflag = true;
        p.palfx = PalFx {
            time: 30,
            add: [255, 150, 0],
            sinadd: [-255, -150, 0],
            cycletime: [120, 0, 0, 0],
            ..Default::default()
        };
        self.art_shake(30, 130.0, 4.0);
        self.break_dark();
        self.set_pause_time(i, if last { LAST_PAUSE } else { PAUSE }, 0);
        self.art_say(i, Announce::BreakSystem);
    }

    /// The opponent a Critical Blow could be for.
    fn blow_target(&self, i: usize, near: [f32; 2]) -> Option<usize> {
        let s = self.local_scale(i) / self.s240();
        self.enemy_roots(i).into_iter().find(|&e| {
            let (o, d) = (&self.players[e], self.rel_pos(i, e));
            self.arts.get(e).breaks.count >= BREAKS
                && self.lanes_meet(i, e)
                && !o.standby
                && o.alive()
                && o.tag == TagPhase::None
                && o.ledge.is_none()
                && o.bind.is_none()
                && o.state_owner == o.data
                && !matches!(o.state_type, StateType::A | StateType::L)
                && d[0].abs() * s < near[0]
                && d[1].abs() * s < near[1]
        })
    }

    fn blow_step(&mut self, i: usize) {
        let p = &self.players[i];
        // the first of the two buttons may have started a normal already
        let begun = (200..700).contains(&p.state_no)
            && p.state_time <= KEYS
            && p.mctype == MoveContact::None;
        let a = self.arts.get(i);
        if a.breaks.spent
            || a.hold != Hold::None
            || !matches!(p.state_type, StateType::S | StateType::C)
            || !(p.move_type == MoveType::I && (p.ctrl || p.state_no < 200) || begun)
            || !self.art_free(i)
        {
            return;
        }
        let wants = if p.ai_level > 0 {
            match self.blow_target(i, [60.0, 20.0]) {
                Some(e) => {
                    let o = &self.players[e];
                    let low = o.life * 4 <= o.life_max;
                    self.ai_roll(i, if low { 150 } else { 50 })
                }
                None => false,
            }
        } else {
            let near = 1..=KEYS;
            p.input.bb > 0
                && near.contains(&p.input.zb)
                && near.contains(&p.input.cb)
                // (not wasted on somebody it can do nothing to)
                && self
                    .enemy_roots(i)
                    .into_iter()
                    .any(|e| self.arts.get(e).breaks.count >= BREAKS)
        };
        if !wants {
            return;
        }
        let anim = self.stun_anim(i, &[220, 210, 200, 250, 240, 230, 0]);
        let side = self.nearest_enemy(i).map_or(0.0, |e| self.rel_pos(i, e)[0]);
        self.arts.begin(i, Hold::Blow);
        let b = self.breaks_of(i);
        (b.spent, b.landed) = (true, false);
        let p = &mut self.players[i];
        p.cmds.reset();
        p.pending_state = None;
        p.state_no = BLOW_STATE;
        p.state_time = 0;
        p.state_type = StateType::S;
        p.move_type = MoveType::A;
        p.ctrl = false;
        p.hitdef = None;
        p.vel = [0.0, 0.0];
        p.unhittable_time = p.unhittable_time.max(2);
        if side != 0.0 {
            p.facing = side.signum();
        }
        p.palfx = PalFx {
            time: 10,
            add: [255, 155, 0],
            sinadd: [-255, -155, 0],
            cycletime: [40, 0, 0, 0],
            ..Default::default()
        };
        self.change_anim(i, anim, None);
        self.art_shake(10, 130.0, 4.0);
        self.break_dark();
        self.set_pause_time(i, BLOW_PAUSE, 0);
        self.art_say(i, Announce::CriticalBlow);
    }

    /// The Critical Blow, tick `t`.
    pub(crate) fn blow_hold(&mut self, i: usize, t: i32) {
        let u = self.k320(i);
        let landed = self.breaks_of(i).landed;
        let p = &mut self.players[i];
        p.unhittable_time = p.unhittable_time.max(2);
        if BLOW_HITS.contains(&t) && !landed {
            if let Some(e) = self.blow_target(i, BLOW_NEAR) {
                self.breaks_of(i).landed = true;
                self.blow_lands(i, e);
            } else {
                let p = &mut self.players[i];
                p.pos[0] += BLOW_STEP * u * p.facing;
            }
        }
        if t >= BLOW_END || self.round.round_state() != 2 {
            self.players[i].move_type = MoveType::I;
            self.release(i, 0, true);
        }
    }

    fn blow_lands(&mut self, i: usize, e: usize) {
        self.arts_hit(e);
        let limbs = self.combat.limbs;
        if limbs {
            self.perk_hurt_limbs(e);
        }
        let p = &mut self.players[e];
        p.life = (p.life - (p.life_max * BLOW / 1000).max(1)).max(1);
        p.pending_state = None;
        p.hit_pause_time = 0;
        p.unhittable_time = 0;
        p.ghv.hitshaketime = 0;
        p.ghv.hittime = 0;
        self.begin_dizzy(e);
        self.art_sound(i, 5, 3);
        self.art_shake(20, 160.0, 4.0);
        self.break_dark();
        self.set_pause_time(i, BLOW_PAUSE, 0);
    }

    fn break_dark(&mut self) {
        self.bgpalfx = PalFx {
            time: 30,
            add: [-128; 3],
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{MatchSpec, build_world};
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
        let c = &mut w.combat;
        (c.break_system, c.critical_blow) = (true, true);
        w.players[0].power = 0;
        w.arts_gauge_set(0, 0.0);
        w.events.clear();
        Some(w)
    }

    fn said(w: &mut World) -> Vec<Announce> {
        let out = w
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Announce { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        w.events.clear();
        out
    }

    /// P2 out of points, in a hit.
    fn crack(w: &mut World) {
        w.break_hit(1, attr::AT_NA, 10_000);
        let o = &mut w.players[1];
        (o.move_type, o.ctrl, o.ghv.guarded) = (MoveType::H, false, false);
        w.break_step(1);
    }

    fn act(w: &mut World) {
        let o = &mut w.players[1];
        (o.move_type, o.ctrl) = (MoveType::I, true);
        w.break_step(1);
    }

    #[test]
    fn three_breaks_shorten_the_life_and_no_more() {
        let Some(mut w) = world() else { return };
        w.players[1].life_max = 1000;
        w.break_step(1);
        w.break_hit(1, attr::AT_HA, 500);
        assert_eq!(w.arts.get(1).breaks.left(), 1.0, "not by a hyper");
        w.break_hit(1, attr::AT_NA, 100);
        let b = w.arts.get(1).breaks;
        assert_eq!(b.max - b.points, 180);
        for (n, life) in [(1, 950), (2, 855), (3, 727), (3, 727)] {
            crack(&mut w);
            let o = &w.players[1];
            assert_eq!((w.arts.get(1).breaks.count, o.life_max), (n, life));
            assert!(o.life <= o.life_max);
            // the rest of the combo wears nothing down
            crack(&mut w);
            assert_eq!(w.arts.get(1).breaks.count, n);
            act(&mut w);
        }
        assert_eq!(said(&mut w), [Announce::BreakSystem; 3]);
        // it takes hits better, and a new round does not mend it
        assert_eq!(w.arts_damage(0, 1, 160), 100);
        w.arts_new_round();
        assert_eq!(w.arts.get(1).breaks.count, 3);
        assert_eq!(w.arts.get(1).breaks.left(), 0.0);
    }

    /// Through the real ticks, with P1's buttons.
    #[test]
    fn a_critical_blow_needs_three_breaks_and_comes_once_a_round() {
        use crate::input::Buttons;
        for breaks in [2, 3] {
            let Some(mut w) = world() else { return };
            w.step(&[]);
            w.breaks_of(1).count = breaks;
            w.players[0].pos[0] = w.players[1].pos[0] - 50.0;
            let (life, max) = (w.players[1].life, w.players[1].life_max);
            let mut got = Vec::new();
            let mut dizzy = false;
            for t in 0..90 {
                let b = Buttons {
                    l: true,
                    z: t % 45 > 2,
                    c: t % 45 > 3,
                    ..Default::default()
                };
                w.step(&[b]);
                got.extend(said(&mut w));
                dizzy |= w.players[1].stun.phase == crate::stun::StunPhase::Dizzy;
            }
            assert_eq!(dizzy, breaks == 3);
            if breaks == 3 {
                assert_eq!(got, [Announce::CriticalBlow]);
                assert!(w.players[1].life <= life - max * BLOW / 1000);
            } else {
                assert!(got.is_empty());
            }
        }
    }

    #[test]
    fn the_computer_uses_a_critical_blow_too() {
        let Some(mut w) = world() else { return };
        w.break_step(0);
        w.break_step(1);
        w.players[0].ai_level = 8;
        w.players[0].pos[0] = w.players[1].pos[0] - 40.0;
        for _ in 0..500 {
            w.break_step(0);
        }
        assert!(said(&mut w).is_empty());
        w.breaks_of(1).count = 3;
        for _ in 0..500 {
            w.break_step(0);
        }
        assert_eq!(said(&mut w), [Announce::CriticalBlow]);
    }
}
