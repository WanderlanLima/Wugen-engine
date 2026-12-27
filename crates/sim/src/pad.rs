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
//! | TAG | jumps (and flies) |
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
/// The computer dashes to an enemy further than this (320x240 units).
const AI_FAR: f32 = 170.0;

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
    /// The blow to send next (a, b, c), the attack seen last, how often the
    /// next one was tried, and the press being made.
    chain: u8,
    seen: i32,
    tries: u8,
    tap: i32,
    wait: i32,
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
            chain: 0,
            seen: -1,
            tries: 0,
            tap: 0,
            wait: 0,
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
        (b.a, b.b, b.c) = (false, false, false);
        (b.x, b.y, b.z) = (false, false, false);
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

    /// The special asked for counts as drawn on the stick.
    pub(crate) fn pad_force(&mut self, i: usize) {
        if !self.arena_keys() || self.players[i].ai_level > 0 {
            return;
        }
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

    /// Player `i` moved: a dash in the air carries it (on the ground it is
    /// a fast walk).
    pub(crate) fn pad_carry(&mut self, i: usize) {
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
                 [State 3900, e]\ntype = ChangeState\ntrigger1 = time = 300\nvalue = 0\nctrl = 1\n",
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
    fn a_guard_holds_from_any_side() {
        let Some(w) = world(false) else { return };
        let u = w.depth_unit();
        for (x, z) in [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)] {
            let mut w = w.clone();
            w.free_put(0, 0.0, 0.0);
            w.free_put(1, x * u, z * u);
            run(&mut w, 20, "y");
            assert!(w.players[0].in_guard_state(), "{}", w.players[0].state_no);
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
