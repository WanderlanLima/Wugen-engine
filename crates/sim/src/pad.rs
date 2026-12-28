//! The buttons of a Free Arena and an Arena Brawl, which are another kind
//! of game: the stick only walks, so nothing asks for a motion.
//!
//! | button | does |
//! |--------|------|
//! | A | a blow; pressed on (or held) the fighter's own chain a, b, c |
//! | B | a heavy blow (its C) |
//! | X | a dash where the stick points: three charges that fill again |
//! | Y | guards while held, from any side |
//! | Z | its Y: a grab for BEYOND JUMP's fighters |
//! | S | its S: charges power |
//! | TAG | jumps (and flies); in a blow that touched, out of it into a jump |
//! | C with another | a special move: A B X Y, supers Z S, ultimate TAG |
//!
//! A special asks for nothing but its button ([`crate::skills`]); power and
//! whatever else the move needs stay the fighter's own rules.

use crate::free::Walker;
use crate::hit::MoveContact;
use crate::input::Buttons;
use crate::skills::{SLOTS, Skills, ULTIMATE};
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};
use std::sync::Arc;

/// Dashes a fighter holds, and the ticks one takes to come back.
pub const DASHES: u8 = 3;
pub const REFILL: i32 = 100;
/// How long a dash lasts, how fast (320x240 units a tick) and how long
/// nothing hits it.
pub(crate) const DASH: i32 = 11;
pub(crate) const DASH_SPEED: f32 = 10.0;
const SAFE: i32 = 6;
/// Ticks a press waits for its turn.
const KEEP: i32 = 12;
/// A held blow comes again after this many ticks, and is held for so many.
const AGAIN: i32 = 7;
const TAP: i32 = 2;
/// Two taps of the stick the same way this close together run for as long as
/// it is held; it may pass its middle for so long on the way to another.
const TWICE: i32 = 26;
const SWING: i32 = 4;
/// Held longer than this it was a walk, not a tap.
const HELD: i32 = 14;
/// An arena's guard lets through this much less: its enemies never stop
/// coming, and a guard that costs half of every blow is worth little.
const CHIP: i32 = 4;
/// The computer dashes to an enemy further than this (320x240 units).
const AI_FAR: f32 = 170.0;

/// A player's blow that would fall short by up to this much (320x240 units)
/// steps in, at most this fast, this far into the enemy and over no more
/// than so many ticks.
const LUNGE: f32 = 45.0;
const LUNGE_SPEED: f32 = 8.0;
const LUNGE_INTO: f32 = 6.0;
const LUNGE_TIME: i32 = 10;
/// Who got up is not hit for so long (until it attacks); longer by `AGAIN_UP`
/// each time, twice at most, when it was down within the last `CALM` ticks.
const LYING: i32 = 5110;
#[cfg(test)]
const GETTING_UP: i32 = 5120;
const RISE: i32 = 40;
const AGAIN_UP: i32 = 20;
const CALM: i32 = 360;
/// Who has been hit without a rest for so long is let go: thrown clear, and
/// left alone until it stands. (Not out of a super.)
const LONG: i32 = 210;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pad {
    pub charges: u8,
    pub refill: i32,
    /// The dash: ticks left and where to; and one asked for.
    pub dash: i32,
    pub to: [f32; 2],
    ask: i32,
    pub guard: bool,
    /// The buttons last tick.
    held: u16,
    /// The special asked for and how long that counts.
    want: u8,
    want_time: i32,
    /// A jump asked for in the middle of a blow, and how long that counts.
    leap: i32,
    /// The blow to send next (a, b, c), the attack seen last, how often the
    /// next one was tried, and the press being made.
    chain: u8,
    seen: i32,
    tries: u8,
    tap: i32,
    wait: i32,
    /// Stepping in: how near to come (stage units) and ticks left.
    lunge: f32,
    lunge_time: i32,
    /// Not up again yet; what is left of the peace after it; how often of late,
    /// and until when that counts.
    rising: bool,
    peace: i32,
    falls: u8,
    calm: i32,
    /// Ticks of being hit without a rest, and let go of.
    stun: i32,
    clear: bool,
    /// The stick's last tap (right, near), how long it counts, how long the
    /// stick has been let go, and the ticks of the run so far.
    tapped: [i8; 2],
    tapped_time: i32,
    loose: i32,
    pub run: i32,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            charges: DASHES,
            refill: 0,
            dash: 0,
            to: [0.0; 2],
            ask: 0,
            guard: false,
            held: 0,
            want: 0,
            want_time: 0,
            leap: 0,
            chain: 0,
            seen: -1,
            tries: 0,
            tap: 0,
            wait: 0,
            lunge: 0.0,
            lunge_time: 0,
            rising: false,
            peace: 0,
            falls: 0,
            calm: 0,
            stun: 0,
            clear: false,
            tapped: [0; 2],
            tapped_time: 0,
            loose: 0,
            run: 0,
        }
    }
}

impl Pad {
    /// Two taps of the stick begin a run, letting go ends it.
    fn stick_taps(&mut self, now: Buttons, was: Buttons, hurt: bool) {
        let way = |b: Buttons| {
            let axis = |plus: bool, minus: bool| i8::from(plus) - i8::from(minus);
            [axis(b.r, b.l), axis(b.d, b.u)]
        };
        let (to, from) = (way(now), way(was));
        self.tapped_time = (self.tapped_time - 1).max(0);
        self.run += i32::from(self.run > 0);
        if to == [0; 2] {
            self.loose += 1;
        } else {
            if from == [0; 2] {
                let [x, z] = self.tapped;
                if self.tapped_time > 0 && x * to[0] + z * to[1] > 0 {
                    (self.run, self.tapped_time) = (self.run.max(1), 0);
                } else {
                    (self.tapped, self.tapped_time) = (to, TWICE);
                }
            }
            self.loose = 0;
            if self.tapped_time <= TWICE - HELD {
                self.tapped_time = 0;
            }
        }
        if self.loose > SWING || now.y || hurt {
            self.run = 0;
        }
    }
}

/// What the glass shows of a fighter's buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadView {
    pub charges: u8,
    /// How much of the next charge is there, 0 to 1.
    pub filling: f32,
    /// The specials it has.
    pub skills: [bool; SLOTS],
}

impl World {
    /// Do the players' buttons mean what this module says?
    pub fn arena_keys(&self) -> bool {
        self.free.keys && self.in_free()
    }

    pub fn pad_view(&mut self, i: usize) -> Option<PadView> {
        if !self.arena_keys() || i >= self.players.len() {
            return None;
        }
        let w = self.walker(i).pad;
        let skills = self.pad_skills(i);
        Some(PadView {
            charges: w.charges,
            filling: w.refill as f32 / REFILL as f32,
            skills: std::array::from_fn(|k| skills[k].is_some()),
        })
    }

    fn pad_skills(&mut self, i: usize) -> Arc<Skills> {
        let d = self.players[i].data;
        if let Some((_, s)) = self.free.skills.iter().find(|(k, _)| *k == d) {
            return s.clone();
        }
        let s = Arc::new(crate::skills::read(&self.data[d]));
        self.free.skills.push((d, s.clone()));
        s
    }

    /// What a guarded blow of `d` takes: less in an arena, else all of it.
    pub(crate) fn arena_chip(&self, d: i32) -> i32 {
        if d > 0 && self.in_free() {
            (d / CHIP).max(1)
        } else {
            d
        }
    }

    /// Is `i` guarding with the button?
    pub(crate) fn pad_guards(&self, i: usize) -> bool {
        self.free.keys && self.in_free() && self.walker(i).pad.guard
    }

    /// Read a player's buttons; what is left in `b` is for its commands
    /// (and TAG for the jump).
    pub(crate) fn pad_read(&self, i: usize, w: &mut Walker, b: &mut Buttons) {
        let p = &self.players[i];
        let was = Buttons::from_bits(w.pad.held);
        let now = *b;
        let pad = &mut w.pad;
        pad.held = now.bits();
        pad.guard = false;
        pad.stick_taps(now, was, p.move_type == MoveType::H);
        (b.a, b.b, b.c) = (false, false, false);
        (b.x, b.y, b.z) = (false, false, false);
        if p.move_type != MoveType::A {
            pad.leap = 0;
        } else if now.t && !was.t && !now.c && !now.y {
            pad.leap = KEEP;
        }
        // the chain goes on once the last blow came out
        let blow = p.move_type == MoveType::A && (200..1000).contains(&p.state_no);
        if !blow {
            (pad.chain, pad.seen, pad.tries) = (0, -1, if now.a { pad.tries } else { 0 });
        } else if p.state_no != pad.seen {
            (pad.chain, pad.seen, pad.tries) = ((pad.chain + 1).min(2), p.state_no, 0);
        }
        if now.c {
            (b.s, b.t) = (false, false);
            let of = |b: Buttons| [b.a, b.b, b.x, b.y, b.z, b.s, b.t];
            let (on, before) = (of(now), of(was));
            // the one just pressed; one held since before C came second
            let new = (0..SLOTS).find(|&k| on[k] && !before[k]);
            let old = || (0..SLOTS).find(|&k| on[k] && !was.c);
            if let Some(k) = new.or_else(old) {
                (pad.want, pad.want_time) = (k as u8, KEEP);
            }
            return;
        }
        // (letting go of the two one after the other presses nothing)
        let new = |now: bool, before: bool| now && !before;
        if new(now.x, was.x) {
            pad.ask = KEEP;
        }
        pad.guard = now.y;
        if pad.guard {
            (b.u, b.d, b.l, b.r, b.s) = (false, false, false, false, false);
            let right = p.facing < 0.0;
            (b.l, b.r) = (!right, right);
            return;
        }
        b.c = now.b;
        b.y = now.z;
        pad.wait = (pad.wait - 1).max(0);
        if now.a && (!was.a || pad.wait == 0) && pad.tap == 0 {
            (pad.tap, pad.wait) = (TAP, AGAIN);
            pad.tries = pad.tries.saturating_add(1);
        }
        if pad.tap > 0 {
            pad.tap -= 1;
            // (a fighter whose chain goes another way gets the others too)
            let k = match pad.tries {
                0..=2 => pad.chain,
                n if blow => (pad.chain + n) % 3,
                _ => 0,
            };
            match k {
                0 => b.a = true,
                1 => b.b = true,
                _ => b.c = true,
            }
        }
    }

    /// The jump out of a blow that touched: the fighter's own rules say which
    /// (BEYOND JUMP: on the ground with the enemy in the air, in the air
    /// once). A press is over before the blow's pause is, so it is kept.
    fn pad_leap(&mut self, i: usize) {
        let leap = self.walker(i).pad.leap;
        let p = &mut self.players[i];
        if leap <= 0 || p.move_type != MoveType::A {
            return;
        }
        if (200..1000).contains(&p.state_no)
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded)
        {
            p.cmds.force("holdup", 1);
            p.cmds.force("up", 1);
        }
        if p.hit_pause_time <= 0 && !p.pause_bool {
            self.walker_mut(i).pad.leap -= 1;
        }
    }

    /// The special asked for counts as drawn on the stick.
    pub(crate) fn pad_force(&mut self, i: usize) {
        if !self.arena_keys() || self.players[i].ai_level > 0 {
            return;
        }
        self.pad_leap(i);
        let pad = self.walker(i).pad;
        if pad.want_time <= 0 {
            return;
        }
        let skills = self.pad_skills(i);
        let k = usize::from(pad.want);
        // (a fighter with one super does it on the ultimate's button too)
        let skill = skills[k]
            .as_ref()
            .or_else(|| (k == ULTIMATE).then(|| skills[..ULTIMATE].iter().flatten().last())?);
        let p = &mut self.players[i];
        let hold = p.hit_pause_time > 0 || p.pause_bool;
        if let Some(s) = skill {
            p.cmds.force(&s.command, 1);
        }
        if !hold {
            self.walker_mut(i).pad.want_time -= 1;
        }
    }

    /// Before the states run: dashes begin and fill.
    pub(crate) fn pad_step(&mut self, i: usize) {
        if !self.arena_keys() {
            return;
        }
        self.pad_let_go(i);
        self.pad_peace(i);
        let mut w = self.walker(i);
        let p = &self.players[i];
        if w.pad.charges < DASHES {
            w.pad.refill += 1;
            if w.pad.refill >= REFILL {
                (w.pad.charges, w.pad.refill) = (w.pad.charges + 1, 0);
            }
        }
        w.pad.ask = (w.pad.ask - 1).max(0);
        let u = self.depth_unit();
        let enemy = self.nearest_enemy(i);
        let mut to = w.stick;
        if p.ai_level > 0
            && w.pad.charges > 0
            && w.pad.dash == 0
            && let Some(e) = enemy
        {
            let far = self.free_dist(i, e) / u;
            let level = p.ai_level;
            if p.ctrl && far > AI_FAR && self.rng.below(480) < level as u32 {
                let a = self.toward(i, e);
                to = [libm::cosf(a), libm::sinf(a)];
                w.pad.ask = 1;
            }
        }
        let p = &self.players[i];
        let touched = p.move_type == MoveType::A
            && p.state_no < 3000
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded);
        let free = p.move_type == MoveType::I && (p.ctrl || p.in_guard_state());
        if w.pad.ask > 0
            && w.pad.charges > 0
            && w.pad.dash == 0
            && (free || touched)
            && p.alive()
            && p.bind.is_none()
            && p.state_owner == p.data
            && self.round.round_state() == 2
        {
            if to == [0.0; 2] {
                let a = self.heading(i);
                to = [libm::cosf(a), libm::sinf(a)];
            }
            w.pad.charges -= 1;
            (w.pad.ask, w.pad.dash, w.pad.to) = (0, DASH, to);
            w.stick = to;
            let air = p.state_type == StateType::A;
            let calm = p.ctrl && !p.in_guard_state() && p.state_type != StateType::C;
            *self.walker_mut(i) = w;
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(SAFE);
            p.palfx = crate::fx::PalFx {
                time: DASH,
                add: [40, 70, 120],
                ..Default::default()
            };
            if !calm {
                p.hitdef = None;
                p.move_type = MoveType::I;
                p.vel = [0.0; 2];
                self.change_state(i, if air { 50 } else { 0 }, None, Some(true));
            }
            return;
        }
        *self.walker_mut(i) = w;
        let p = &self.players[i];
        if p.state_no == 140
            && p.helper_index == 0
            && !w.pad.guard
            && self.data[p.anim_owner]
                .air
                .get(p.anim.action)
                .is_none_or(|a| p.anim.anim_time(a) >= 0)
        {
            // the guard is down (common1: "implemented within engine")
            let no = match p.state_type {
                StateType::C => 11,
                StateType::A => 51,
                _ => 0,
            };
            self.change_state(i, no, None, None);
        }
        if w.pad.guard
            && self.players[i].in_guard_state()
            && let Some(e) = enemy
        {
            // whoever comes round is still in front of it
            self.face(i, self.toward(i, e));
        }
    }

    /// Does computer `i` wait for its enemy to get up again?
    pub(crate) fn cpu_waits(&self, i: usize) -> bool {
        self.arena_keys()
            && self.players[i].ai_level > 0
            && self.players[i].helper_index == 0
            && self.round.round_state() == 2
            && self.nearest_enemy(i).is_some_and(|e| {
                let w = self.walker(e).pad;
                w.rising || w.clear || w.peace > 0
            })
    }

    /// Hit for too long: out of it.
    fn pad_let_go(&mut self, i: usize) {
        let mut w = self.walker(i).pad;
        let p = &self.players[i];
        if p.move_type != MoveType::H || !p.alive() {
            w.stun = 0;
            w.clear &= (5000..5300).contains(&p.state_no) && p.alive();
            self.walker_mut(i).pad = w;
            return;
        }
        w.stun += 1;
        let foe = self.nearest_enemy(i);
        let held = p.bind.is_some()
            || self.free.scene > 0
            || self.supertime > 0
            || foe.is_some_and(|e| (3000..5000).contains(&self.players[e].state_no));
        let go = w.stun >= LONG && !w.clear && !held;
        let falling = (5050..5120).contains(&p.state_no);
        w.clear |= go;
        self.walker_mut(i).pad = w;
        if go && !falling {
            if let Some(e) = foe {
                self.face(i, self.toward(i, e));
            }
            self.release(i, 5050, false);
            let k = self.depth_unit() / self.local_scale(i);
            let p = &mut self.players[i];
            p.state_type = StateType::A;
            p.ghv.fallflag = true;
            p.vel = [-3.0 * k, -5.0 * k];
        }
        if w.clear {
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(2);
        }
    }

    /// Who got up is left alone for a moment.
    fn pad_peace(&mut self, i: usize) {
        let mut w = self.walker(i).pad;
        let p = &mut self.players[i];
        w.calm = (w.calm - 1).max(0);
        // (some get up with a roll of their own, 5200 and on)
        if p.state_no == LYING {
            w.rising = true;
        } else if w.rising && (5120..5300).contains(&p.state_no) {
            // (so that nothing comes in on its very last tick)
            p.unhittable_time = p.unhittable_time.max(2);
        } else if w.rising && !(5000..5300).contains(&p.state_no) {
            w.rising = false;
            w.falls = if w.calm > 0 { (w.falls + 1).min(2) } else { 0 };
            w.calm = CALM;
            w.peace = RISE + AGAIN_UP * i32::from(w.falls);
            p.unhittable_time = p.unhittable_time.max(w.peace);
            p.palfx = crate::fx::PalFx {
                time: w.peace,
                add: [30, 30, 40],
                sinadd: [40, 40, 60],
                cycletime: [10; 4],
                ..Default::default()
            };
        } else if w.peace > 0 {
            w.peace -= 1;
            if p.move_type == MoveType::A && p.unhittable_time <= w.peace + 1 {
                // whoever attacks can be hit
                (w.peace, p.unhittable_time) = (0, 0);
                p.palfx = Default::default();
            }
        }
        self.walker_mut(i).pad = w;
    }

    /// Player `i` begins a blow at `e`: does it take a step to reach?
    pub(crate) fn pad_lunge(&mut self, i: usize, e: usize) {
        self.walker_mut(i).pad.lunge_time = 0;
        let (p, u) = (&self.players[i], self.depth_unit());
        let foe = &self.players[e];
        if p.ai_level > 0
            || !(200..3000).contains(&p.state_no)
            || p.state_type == StateType::A
            || !foe.alive()
            || foe.unhittable_time > 0
            || (self.walker(i).y - self.walker(e).y).abs() > 40.0 * u
        {
            return;
        }
        // where its first blow ends, and when that comes
        let data = &self.data[p.anim_owner];
        let Some(anim) = data.air.get(p.anim.action) else {
            return;
        };
        let k = self.data_scale(p.anim_owner) * data.konst("size.xscale").unwrap_or(1.0);
        let (mut wait, mut reach) = (0, None);
        for f in &anim.frames {
            if !f.clsn1.is_empty() {
                let far = f.clsn1.iter().map(|b| b[0].max(b[2])).max();
                reach = far.map(|x| x as f32 * k);
                break;
            }
            wait += f.time.max(0);
        }
        // (a blow without one is a shot)
        let Some(reach) = reach.filter(|r| *r > 0.0) else {
            return;
        };
        let (mut back, mut front) = (0.0f32, 0.0f32);
        for b in crate::collision::clsn_world(self, e, 2) {
            (back, front) = (back.max(-b[0].min(b[2])), front.max(b[0].max(b[2])));
        }
        let near = reach + back.min(front) - LUNGE_INTO * u;
        let [ahead, _] = self.free_rel(i, e);
        let ahead = ahead * self.players[i].facing;
        if ahead > near && ahead <= near + LUNGE * u {
            let w = self.walker_mut(i);
            (w.pad.lunge, w.pad.lunge_time) = (near, wait.clamp(4, LUNGE_TIME));
        }
    }

    /// The step of such a blow; never over an edge or through a wall.
    fn pad_step_in(&mut self, i: usize) {
        let w = self.walker(i).pad;
        let p = &self.players[i];
        if w.lunge_time <= 0 || !p.acted {
            return;
        }
        let u = self.depth_unit();
        let enemy = self.nearest_enemy(i).filter(|_| {
            p.move_type == MoveType::A
                && p.state_type != StateType::A
                && p.bind.is_none()
                && p.mctype == MoveContact::None
        });
        let left = enemy.map_or(0.0, |e| self.free_dist(i, e) - w.lunge);
        let Some(e) = enemy.filter(|_| left > 0.0) else {
            self.walker_mut(i).pad.lunge_time = 0;
            return;
        };
        let by = (left / w.lunge_time as f32).max(2.0 * u).min(left);
        let by = by.min(LUNGE_SPEED * u);
        let (at, a) = (self.free_spot(i), self.toward(i, e));
        let to = [at.x + libm::cosf(a) * by, at.z + libm::sinf(a) * by];
        let level = |y: f32| (y - self.walker(i).y).abs() <= crate::ground::STEP * u;
        if self.ground_at(to).is_some_and(level) {
            self.free_put(i, to[0], to[1]);
            self.walker_mut(i).pad.lunge_time -= 1;
        } else {
            self.walker_mut(i).pad.lunge_time = 0;
        }
    }

    /// Player `i` moved: a dash in the air carries it (on the ground it is
    /// a fast walk).
    pub(crate) fn pad_carry(&mut self, i: usize) {
        self.pad_step_in(i);
        let w = self.walker(i);
        if w.pad.dash <= 0 || !self.players[i].acted {
            return;
        }
        let p = &mut self.players[i];
        if p.move_type != MoveType::I || p.bind.is_some() {
            self.walker_mut(i).pad.dash = 0;
            return;
        }
        if p.state_type == StateType::A {
            p.vel = [0.0; 2];
            let (at, by) = (self.free_spot(i), DASH_SPEED * self.depth_unit());
            self.free_put(i, at.x + w.pad.to[0] * by, at.z + w.pad.to[1] * by);
        }
        self.walker_mut(i).pad.dash -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free::Free;
    use crate::{CharData, Stage};

    /// KFM with a scene of his own: 3900 stands him left of the middle of
    /// the screen, high up and down again.
    fn world(brawl: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let d = d
            .with_states(
                "test.cns",
                "[Statedef 3900]\ntype = A\nmovetype = A\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 3900, p]\ntype = PosSet\ntrigger1 = 1\nx = -100\ny = -(time % 40)\n\
                 [State 3900, e]\ntype = ChangeState\ntrigger1 = time = 300\nvalue = 0\nctrl = 1\n\
                 [Statedef 250]\ntype = S\nmovetype = A\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 250, j]\ntype = ChangeState\ntrigger1 = movecontact && command = \"holdup\"\n\
                 value = 41\n\
                 [State 250, e]\ntype = ChangeState\ntrigger1 = time = 60\nvalue = 0\nctrl = 1\n\
                 [Statedef 41]\ntype = S\nmovetype = I\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 41, e]\ntype = ChangeState\ntrigger1 = time = 200\nvalue = 0\nctrl = 1\n",
            )
            .expect("states");
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free = if brawl {
            Free::brawl(None)
        } else {
            Free::new(true)
        };
        for _ in 0..600 {
            w.step(&[]);
            if w.round.round_state() == 2 {
                break;
            }
        }
        w.step(&[]);
        assert!(w.arena_keys());
        Some(w)
    }

    fn keys(s: &str) -> Buttons {
        let has = |c| s.contains(c);
        Buttons {
            u: has('U'),
            d: has('D'),
            l: has('L'),
            r: has('R'),
            a: has('a'),
            b: has('b'),
            c: has('c'),
            x: has('x'),
            y: has('y'),
            z: has('z'),
            s: has('s'),
            t: has('t'),
        }
    }

    fn run(w: &mut World, n: usize, s: &str) {
        for _ in 0..n {
            w.step(&[keys(s), Buttons::default()]);
        }
    }

    #[test]
    fn each_special_has_its_button() {
        let Some(w) = world(false) else { return };
        for (keys, states) in [
            ("ca", 1000..1010),
            ("cb", 1010..1020),
            ("cx", 1020..1030),
            ("cz", 3000..3050),
            ("ct", 3050..3100),
        ] {
            for stick in ["", "U", "L"] {
                let mut w = w.clone();
                w.players[0].power = 3000;
                run(&mut w, 8, stick);
                let mut came = false;
                for _ in 0..KEEP {
                    run(&mut w, 1, &format!("{keys}{stick}"));
                    came |= states.contains(&w.players[0].state_no);
                }
                assert!(came, "{keys} {stick:?}: {}", w.players[0].state_no);
            }
        }
        // the last one without the power for it
        let mut w = w.clone();
        w.players[0].power = 0;
        run(&mut w, 10, "ct");
        assert!(w.players[0].state_no < 1000);
    }

    #[test]
    fn a_blow_that_touched_goes_into_a_jump() {
        // the press falls into the blow's pause and is over before it is
        let jumps = |brawl: bool, touch: MoveContact, press: &str| {
            let mut w = world(brawl)?;
            run(&mut w, 1, "");
            w.change_state(0, 250, None, None);
            run(&mut w, 2, "");
            (w.players[0].mctype, w.players[0].mctime) = (touch, 1);
            w.players[0].hit_pause_time = 10;
            run(&mut w, 2, press);
            run(&mut w, 14, "");
            Some(w.players[0].state_no == 41)
        };
        for brawl in [false, true] {
            let Some(hit) = jumps(brawl, MoveContact::Hit, "t") else {
                return;
            };
            assert!(hit);
            assert_eq!(jumps(brawl, MoveContact::Guarded, "t"), Some(true));
            // not one that touched nothing, nor without the button, nor by
            // the stick or a special's TAG
            assert_eq!(jumps(brawl, MoveContact::None, "t"), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, ""), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, "U"), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, "ct"), Some(false));
        }
    }

    #[test]
    fn a_guard_costs_less_in_an_arena_only() {
        for brawl in [false, true] {
            let Some(mut w) = world(brawl) else { return };
            assert_eq!(
                [40, 5, 1, 0, -8].map(|d| w.arena_chip(d)),
                [10, 1, 1, 0, -8]
            );
            w.free.on = false;
            assert_eq!(
                [40, 5, 1, 0, -8].map(|d| w.arena_chip(d)),
                [40, 5, 1, 0, -8]
            );
            w.depth.on = true;
            assert_eq!(w.arena_chip(40), 40);
        }
    }

    #[test]
    fn a_guard_holds_from_any_side() {
        let Some(w) = world(false) else { return };
        let u = w.depth_unit();
        for (x, z) in [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)] {
            let mut w = w.clone();
            w.free_put(0, 0.0, 0.0);
            w.free_put(1, x * u, z * u);
            run(&mut w, 20, "y");
            assert!(w.players[0].in_guard_state(), "{}", w.players[0].state_no);
            let at = w.free_spot(0);
            assert!((at.x.abs() + at.z.abs()) < 0.1, "it stays where it is");
            let (life, foe) = (w.players[0].life, w.players[1].life);
            for k in 0..40 {
                let b = Buttons {
                    a: k == 0,
                    ..Default::default()
                };
                w.step(&[keys("y"), b]);
            }
            assert_eq!(w.players[0].life, life, "from {x} {z}");
            assert_eq!(w.players[1].life, foe);
            // let go: free again
            run(&mut w, 60, "");
            assert_eq!(w.players[0].state_no, 0);
        }
    }

    #[test]
    fn two_taps_run_any_way() {
        for brawl in [false, true] {
            for way in ["R", "L", "U", "D", "UR", "DL"] {
                let gone = |twice: bool| {
                    let mut w = world(brawl)?;
                    // (out of the other's way)
                    let u = w.depth_unit();
                    w.free_put(0, 0.0, 0.0);
                    w.free_put(1, -90.0 * u, -90.0 * u);
                    run(&mut w, 4, if twice { way } else { "" });
                    run(&mut w, 4, "");
                    let from = w.free_spot(0);
                    run(&mut w, 15, way);
                    let to = w.free_spot(0);
                    let runs = w.walker(0).pad.run > 0;
                    // on while it is held, whichever way; over once let go
                    run(&mut w, 3, "");
                    run(&mut w, 3, "D");
                    assert_eq!(w.walker(0).pad.run > 0, runs, "{way}");
                    run(&mut w, 8, "");
                    assert_eq!(w.walker(0).pad.run, 0);
                    assert_eq!(w.players[0].state_no, 0, "{way}");
                    let (x, z) = (to.x - from.x, to.z - from.z);
                    Some((libm::sqrtf(x * x + z * z) / u, runs))
                };
                let Some(walk) = gone(false) else { return };
                let run = gone(true).unwrap();
                assert!(!walk.1 && run.1, "{way}");
                assert!(run.0 > walk.0 * 1.7, "{way}: {} {}", run.0, walk.0);
            }
        }
    }

    #[test]
    fn three_dashes_and_then_a_wait() {
        let Some(mut w) = world(true) else { return };
        for left in [2, 1, 0] {
            let from = w.free_spot(0).z;
            run(&mut w, 1, "Ux");
            run(&mut w, DASH as usize, "U");
            let gone = from - w.free_spot(0).z;
            assert!(gone > 90.0 * w.depth_unit(), "{gone}");
            run(&mut w, 4, "D");
            assert_eq!(w.walker(0).pad.charges, left);
        }
        let from = w.free_spot(0).z;
        run(&mut w, 1, "Dx");
        run(&mut w, 11, "D");
        assert!(w.free_spot(0).z - from < 70.0 * w.depth_unit());
        run(&mut w, REFILL as usize * 3, "");
        assert_eq!(w.walker(0).pad.charges, DASHES);
    }

    #[test]
    fn a_held_blow_keeps_coming() {
        let Some(mut w) = world(false) else { return };
        w.free_put(0, 0.0, 0.0);
        w.free_put(1, 35.0 * w.depth_unit(), 0.0);
        let life = w.players[1].life;
        let mut blows = 0;
        let mut was = 0;
        for _ in 0..120 {
            run(&mut w, 1, "a");
            let p = &w.players[0];
            blows += i32::from(p.move_type == MoveType::A && p.state_no != was);
            was = p.state_no;
        }
        assert!(blows >= 2 && w.players[1].life < life, "{blows}");
    }

    /// Where a fighter is on a phone's screen around the aim: its middle,
    /// its head and its feet.
    fn seen(w: &World, i: usize) -> [f32; 3] {
        let (s, u) = (w.free_spot(i), w.depth_unit());
        let y = s.y - w.players[i].pos[1].min(0.0) * w.local_scale(i);
        let [x, y, k, _] = w.free_point([s.x, s.z, y]);
        [(x - w.free.cam.x) / u, y / u - 60.0 * k, y / u]
    }

    /// The first fighter `gap` before the second, out of the turn of either.
    fn facing_off(brawl: bool, gap: f32) -> Option<World> {
        let mut w = world(brawl)?;
        let u = w.depth_unit();
        let at = w.free_spot(1);
        w.free_put(0, at.x - gap * u, at.z);
        Some(w)
    }

    #[test]
    fn a_blow_a_little_short_steps_in() {
        for brawl in [false, true] {
            // (his jab without it reaches this far)
            let reach = |ai: i32, gap: f32| -> Option<(bool, f32)> {
                let mut w = facing_off(brawl, gap)?;
                w.players[0].ai_level = ai;
                let (life, x) = (w.players[1].life, w.free_spot(0).x);
                if ai > 0 {
                    w.change_state(0, 200, None, Some(false));
                }
                for t in 0..12 {
                    run(&mut w, 1, if t < 2 && ai == 0 { "a" } else { "" });
                }
                let went = (w.free_spot(0).x - x) / w.depth_unit();
                Some((w.players[1].life < life, went))
            };
            let Some(near) = reach(0, 45.0) else { return };
            assert!(near.0, "{near:?}");
            let short = reach(0, 85.0).unwrap();
            assert!(short.0 && short.1 > 5.0, "{short:?}");
            assert!(short.1 <= LUNGE, "{short:?}");
            // too far is too far, and the computer walks
            let far = reach(0, 160.0).unwrap();
            assert!(!far.0 && far.1.abs() < 5.0, "{far:?}");
            let cpu = reach(8, 85.0).unwrap();
            assert!(!cpu.0 && cpu.1.abs() < 5.0, "{cpu:?}");
        }
    }

    #[test]
    fn who_gets_up_has_a_moment() {
        let up = |w: &mut World| {
            w.change_state(1, LYING, None, Some(false));
            run(w, 2, "");
            w.change_state(1, GETTING_UP, None, Some(false));
            for _ in 0..200 {
                run(w, 1, "");
                if w.players[1].state_no != GETTING_UP {
                    break;
                }
            }
            run(w, 1, "");
            w.players[1].unhittable_time
        };
        let Some(mut w) = facing_off(true, 40.0) else {
            return;
        };
        let first = up(&mut w);
        assert!((RISE - 3..=RISE).contains(&first), "{first}");
        let life = w.players[1].life;
        run(&mut w, 2, "a");
        run(&mut w, 20, "");
        assert_eq!(w.players[1].life, life, "left alone");
        // down again at once: longer; and it ends with a blow of its own
        let second = up(&mut w);
        assert!(second > first + AGAIN_UP - 4, "{second}");
        w.change_state(1, 200, None, Some(false));
        run(&mut w, 2, "");
        assert_eq!(w.players[1].unhittable_time, 0);
        run(&mut w, CALM as usize + 100, "");
        let third = up(&mut w);
        assert!(third <= RISE, "{third}");
    }

    #[test]
    fn hit_for_too_long_is_let_go() {
        let Some(mut w) = facing_off(true, 40.0) else {
            return;
        };
        let mut free = 0;
        for t in 0..900 {
            // hit again and again, whatever it does
            if t % 10 == 0 && w.players[1].unhittable_time == 0 {
                w.players[1].ghv.hittime = 20;
                w.change_state(1, 5001, None, Some(false));
                w.players[1].move_type = MoveType::H;
            }
            run(&mut w, 1, "");
            if t > 20 && w.players[1].ctrl {
                free = t;
                break;
            }
        }
        assert!(free > LONG && free < LONG + 200, "{free}");
        run(&mut w, 1, "");
        let p = &w.players[1];
        assert!(p.unhittable_time > 0, "and left alone");
        assert_eq!(w.walker(1).pad.stun, 0);
    }

    #[test]
    fn the_computer_waits_for_who_is_down() {
        let Some(mut w) = facing_off(true, 60.0) else {
            return;
        };
        w.players[0].ai_level = 8;
        w.change_state(1, LYING, None, Some(false));
        run(&mut w, 3, "");
        assert!(w.cpu_waits(0) && !w.cpu_waits(1));
        let (near, mut blows) = (w.free_dist(0, 1), 0);
        for _ in 0..200 {
            if !w.cpu_waits(0) {
                break;
            }
            blows += i32::from(w.players[0].move_type == MoveType::A);
            run(&mut w, 1, "");
        }
        assert!(blows == 0 && w.free_dist(0, 1) > near, "{blows}");
        assert!(!w.cpu_waits(0), "then it fights");
    }

    #[test]
    fn nobody_leaves_the_picture() {
        for brawl in [false, true] {
            let Some(mut w) = world(brawl) else { return };
            for p in &mut w.players {
                (p.ai_level, p.power) = (8, 3000);
            }
            for t in 0..2400 {
                w.step(&[]);
                if t % 300 == 0 {
                    // thrown as far as it goes
                    w.players[1].ghv.fallflag = true;
                    w.change_state(1, 5050, None, Some(false));
                    let p = &mut w.players[1];
                    (p.move_type, p.vel) = (MoveType::H, [-9.0, -9.0]);
                }
                for i in 0..2 {
                    let [x, top, y] = seen(&w, i);
                    assert!(x.abs() < 135.0, "{brawl} {t}: P{} at {x}", i + 1);
                    assert!(
                        top > -109.0 && y < 19.0,
                        "{brawl} {t}: P{} {top} {y}",
                        i + 1
                    );
                }
            }
        }
    }

    #[test]
    fn a_super_stays_in_its_place_whatever_the_camera_looks_at() {
        for yaw in [0.0f32, 1.3, 2.6, -2.0] {
            let Some(mut w) = world(true) else { return };
            w.free.cam.yaw = yaw;
            run(&mut w, 2, "");
            let from = w.free.cam;
            w.change_state(0, 3900, None, None);
            for t in 0..280 {
                run(&mut w, 1, "");
                let [x, top, y] = seen(&w, 0);
                assert!(x.abs() < 150.0, "{yaw} {t}: {x}");
                assert!(top > -109.0 && y < 19.0, "{yaw} {t}: {top} {y}");
            }
            let to = w.free.cam;
            let gone = libm::hypotf(to.x - from.x, to.z - from.z);
            assert!(gone < 30.0 * w.depth_unit(), "the camera ran {gone}");
            run(&mut w, 60, "");
            let s = w.free_spot(0);
            assert!(w.ground_at([s.x, s.z]).is_some(), "{s:?}");
        }
    }
}
