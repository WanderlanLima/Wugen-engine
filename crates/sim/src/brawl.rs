//! Arena Brawl: a Free Arena ([`crate::free`]) with hills and wilder
//! physics, after BEYOND JUMP's `arena-brawl`.
//!
//! The ground has a height ([`crate::ground`]). A fighter's own y stays what
//! its states know, counted from the floor under it; the floor's height is
//! kept beside it, so its feet are at `y - pos.y`. Flying is standing on a
//! floor that is up in the air: every move for the ground works there.
//!
//! On top: faster walks and runs, longer jumps that steer, big hits that
//! throw twice as far, a blow from above that spikes, walls that stop who
//! was thrown at them, and attacks that clash.
//!
//! The ground itself is a plain Free Arena's too.

use crate::free::{Free, Walker};
use crate::ground::{Ground, STEP};
use crate::hit::HitType;
use crate::player::Bind;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};
use std::sync::Arc;

/// Times the fighter's own.
const WALK: f32 = 1.6;
const RUN: f32 = 1.8;
const DASH: f32 = 1.6;
/// A jump is this much higher, and as much longer.
const JUMP: f32 = 1.35;
/// A jump goes along at this many times the fighter's own jump, or walk,
/// and turns to the stick by this share a tick; a blow in the air slows it.
const LEAP: f32 = 1.4;
const STEER: f32 = 0.15;
const BRAKE: f32 = 0.97;
/// Flight takes up speed and loses it by these shares a tick: along, up.
const GLIDE: f32 = 0.25;
const CLIMBS: f32 = 0.3;
/// No picture of a pose in the air stays longer than this.
const BEAT: i32 = 6;
/// Flight, times the walk: along, and faster yet when it is only along.
const FLY: f32 = 2.6;
const FLY_ALONG: f32 = 1.6;
/// Up, times the jump's speed; down is faster.
const RISE: f32 = 0.45;
const SINK: f32 = 1.4;
/// Power a tick of it takes.
const DRAIN: f32 = 1.2;
/// An attack in flight closes on the enemy's height this fast.
const HOME: f32 = 3.0;
/// The highest anybody flies over the ground, or over a cliff this near; and
/// over a drop it comes down to that by so much a tick.
const CEILING: f32 = 170.0;
const CLIFF: f32 = 48.0;
const SETTLE: f32 = 5.0;
/// So far off the floor a second press flies.
const OFF: f32 = 8.0;
/// A fall is a big hit from this share of the jump's speed: thrown so much
/// further and higher.
const BIG: f32 = 0.6;
const LAUNCH: [f32; 2] = [2.0, 1.2];
const SPIKE: f32 = 1.3;
/// Into a wall, to be heard: from this speed (320x240 units a tick).
const WALL: f32 = 3.6;
/// A jump against a ledge this much over the feet gets up on it.
const CLIMB: f32 = 45.0;
/// Out of a valley without power to fly: a ledge this much over them.
const OUT: f32 = 140.0;
/// The computer jumps up on what is no higher than this, and looks for its
/// way again after so many ticks.
const HOP: f32 = 130.0;
/// The same without an Arena Brawl's jumps, and what its way goes over.
const LOW_HOP: f32 = 95.0;
const LOW_WAY: f32 = 60.0;
/// Going somewhere and no further than this after so many ticks, it tries any
/// other way for a while.
const STUCK: (f32, i32) = (16.0, 90);
const ASTRAY: i32 = 45;
/// Who stands without control, held by nothing, has it back by then.
const IDLES: i32 = 45;
const WAY: i32 = 20;
/// Fighters keep this far from a wall.
const BODY: f32 = 8.0;
/// How far off a wall is seen along a fighter's line.
const LOOK: f32 = 120.0;
/// Without a 3D ground: left, right, far, near.
const FLAT: [f32; 4] = [-1000.0, 1000.0, -1000.0, 1000.0];
/// Who is thrown is told that the picture ends this far from where its state
/// began ([`World::brawl_edges`]), and so much before that it may be sent
/// back, for so many ticks.
const FLING: f32 = 600.0;
const NEARLY: f32 = 60.0;
const BACK: i32 = 20;
/// The same for a blow that goes on to the end of the picture; past its enemy
/// it slows down on the way there, from the first of these to the last.
const LUNGE: f32 = 400.0;
const SLOWS: [f32; 2] = [250.0, 600.0];
/// The fighters start this much further apart.
const APART: f32 = 1.7;

/// The computer lands after so many ticks up there without a reason, and
/// takes so many of a hundred of its chance jumps.
const IDLE: i32 = 45;
const LEAPS: u32 = 40;
/// Flying into somebody this near (across, and in height) knocks it away
/// this fast, less every tick, and not again for so long.
const RAM: [f32; 2] = [34.0, 50.0];
const SHOVE: f32 = 11.0;
const EASES: f32 = 0.88;
const DAZED: i32 = 30;

/// What a fighter does in an Arena Brawl.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bout {
    /// Where it was last seen, and the last place there with ground.
    last: Option<[f32; 2]>,
    safe: Option<[f32; 2]>,
    pub fly: bool,
    /// Ticks flown, how fast it goes on the floor's plane, and up.
    flown: i32,
    glide: [f32; 2],
    climb: f32,
    /// A jump about to leave the ground, and how fast it then goes.
    leap: bool,
    air: Option<[f32; 2]>,
    /// The jump button: down now, pressed in the air, and what it does.
    held: bool,
    want: bool,
    lift: i8,
    /// Power taken but not yet a whole point.
    spent: f32,
    /// Walked off an edge: it falls next tick.
    fell: bool,
    /// Ticks since a wall stopped it, and how much higher that is.
    blocked: i32,
    over: f32,
    /// Thrown at a wall since it was hit.
    bounced: bool,
    /// The state of who is hit or in a blow, and where that began.
    toss: Option<(i32, [f32; 2])>,
    /// The way it was thrown, once it came to the end of that, and for how
    /// many ticks more it is not sent back.
    flung: Option<[f32; 2]>,
    back: i32,
    /// The computer: ticks it has flown with nobody up there.
    idle: i32,
    /// What it made of the jump it is asking for.
    leaps: Option<bool>,
    /// Knocked away by one flying into it: how fast it still goes, and
    /// ticks until that can happen again.
    shove: [f32; 2],
    dazed: i32,
    /// The computer: where it goes first to get round a wall, and ticks
    /// until it looks again.
    way: Option<[f32; 2]>,
    look: i32,
    /// The last place it got away from, and ticks since.
    spot: [f32; 2],
    stuck: i32,
}

impl Bout {
    /// Hit anew: it goes where that throws it.
    pub fn struck(&mut self) {
        (self.toss, self.flung, self.back) = (None, None, 0);
        self.bounced = false;
    }

    /// Did a wall stop it just now?
    pub fn stopped(&self) -> bool {
        self.blocked > 0
    }
}

impl Free {
    /// An Arena Brawl over `ground` (`None`: a flat one).
    pub fn brawl(ground: Option<Arc<Ground>>) -> Self {
        let mut f = Self::new(true);
        (f.brawl, f.ground) = (true, ground);
        f
    }
}

impl World {
    pub fn in_brawl(&self) -> bool {
        self.free.brawl && self.in_free()
    }

    /// Is `i` flying?
    pub fn flies(&self, i: usize) -> bool {
        self.in_brawl() && self.walker(i).bout.fly
    }

    /// How high over the ground `i` flies (stage units), 0 when it does not.
    pub fn flight(&self, i: usize) -> f32 {
        if !self.flies(i) {
            return 0.0;
        }
        let at = self.free_spot(i);
        let ground = self.ground_at([at.x, at.z]).unwrap_or(at.y);
        (at.y - ground).max(0.0)
    }

    /// Past where the fight goes? (No wall is there to see.)
    fn outside(&self, at: [f32; 2]) -> bool {
        self.free.ground.as_ref().is_none_or(|g| g.ends(at))
    }

    pub(crate) fn brawl_walls(&self) -> [f32; 4] {
        if let Some(g) = &self.free.ground {
            return g.span;
        }
        FLAT.map(|v| v * self.depth_unit())
    }

    /// The middle of the fight's ground.
    fn brawl_home(&self) -> [f32; 2] {
        self.free.ground.as_ref().map_or([0.0; 2], |g| g.home)
    }

    /// The ground's height at a place; `None` in a wall.
    pub fn ground_at(&self, at: [f32; 2]) -> Option<f32> {
        if !self.in_free() {
            return Some(0.0);
        }
        let [l, r, far, near] = self.brawl_walls();
        if at[0] < l || at[0] > r || at[1] < far || at[1] > near {
            return None;
        }
        match &self.free.ground {
            Some(g) => g.open(at).then(|| g.at(at)).flatten(),
            None => Some(0.0),
        }
    }

    /// The ends of `i`'s line (as [`World::line_bounds`]) as its states see
    /// them. Nothing holds a fighter but what is there to be seen: a wall
    /// near by is an end. Many a blow waits for the end of the picture,
    /// though, and so does who it throws: for them it comes so far from where
    /// that state began ([`LUNGE`], [`FLING`]), and they go through it.
    pub(crate) fn brawl_edges(&self, i: usize, (l, r): (f32, f32)) -> (f32, f32) {
        if !self.in_free() {
            return (l, r);
        }
        let u = self.depth_unit();
        let (p, w) = (&self.players[i], self.walker(i));
        let airborne = p.state_type == StateType::A || w.bout.fly;
        let step = if airborne { STEP * u / 3.0 } else { STEP * u };
        let most = w.y - p.pos[1] * self.local_scale(i) + step;
        let at = self.free_spot(i);
        let (sn, cs) = (libm::sinf(at.ang), libm::cosf(at.ang));
        let left = if p.helper_index == 0 && self.acts(i) {
            let strikes = p.move_type == MoveType::A && p.state_owner == p.data;
            let by = if strikes { LUNGE } else { FLING };
            by * u - self.flown(i, [at.x, at.z])
        } else {
            f32::MAX
        };
        let end = |s: f32| {
            let wall = (1..=(LOOK / 4.0) as i32)
                .map(|n| n as f32 * 4.0 * u)
                .find(|d| {
                    let to = [at.x + cs * s * d, at.z + sn * s * d];
                    self.ground_at(to).is_none_or(|y| y > most)
                })
                .map_or(f32::MAX, |d| (d - BODY * u).max(0.0));
            wall.min(left)
        };
        (l.max(at.x - end(-1.0)), r.min(at.x + end(1.0)))
    }

    /// Is `i` hit, held or in the middle of a blow?
    fn acts(&self, i: usize) -> bool {
        let p = &self.players[i];
        p.move_type != MoveType::I || p.state_owner != p.data
    }

    /// How far `at` is from where the state `i` is in began.
    fn flown(&self, i: usize, at: [f32; 2]) -> f32 {
        let from = self.walker(i).bout.toss;
        from.filter(|(no, _)| *no == self.players[i].state_no)
            .map_or(0.0, |(_, [x, z])| libm::hypotf(at[0] - x, at[1] - z))
    }

    fn flown_from(&self, w: &Walker, at: [f32; 2]) -> f32 {
        let from = w.bout.toss;
        from.map_or(0.0, |(_, [x, z])| libm::hypotf(at[0] - x, at[1] - z))
    }

    /// Who was thrown as far as that, or at a wall, is sent back by the state
    /// it gets then, up and to its enemy, as off the edge of a 2D screen. Here
    /// it goes on the way it went and comes down. `from`: where it was, `now`:
    /// where its states put it. Returns where it is.
    fn brawl_onward(
        &mut self,
        i: usize,
        w: &mut Walker,
        from: [f32; 2],
        now: [f32; 2],
    ) -> [f32; 2] {
        let u = self.depth_unit();
        let p = &self.players[i];
        if !self.acts(i) {
            (w.bout.toss, w.bout.flung, w.bout.back) = (None, None, 0);
            return now;
        }
        if w.bout.toss.is_none_or(|(no, _)| no != p.state_no) {
            w.bout.toss = Some((p.state_no, from));
        }
        let d = [now[0] - from[0], now[1] - from[1]];
        let long = libm::hypotf(d[0], d[1]);
        if p.move_type != MoveType::H {
            let far = self.flown_from(w, now) / u;
            // (one that is elsewhere at once does not go there)
            if p.state_owner != p.data || far <= SLOWS[0] || long > 60.0 * u {
                return now;
            }
            let foe = self.nearest_enemy(i).map(|e| self.free_spot(e));
            if foe.is_none_or(|e| (now[0] - e.x) * d[0] + (now[1] - e.z) * d[1] <= 0.0) {
                return now;
            }
            let k = ((SLOWS[1] - far) / (SLOWS[1] - SLOWS[0])).clamp(0.0, 1.0);
            let to = [from[0] + d[0] * k, from[1] + d[1] * k];
            self.free_put(i, to[0], to[1]);
            return to;
        }
        let far = self.flown_from(w, now);
        if far > (FLING - NEARLY) * u && w.bout.flung.is_none() && long > 0.1 * u {
            w.bout.flung = Some([d[0] / long, d[1] / long]);
        }
        if far > (FLING - NEARLY) * u {
            w.bout.back = BACK;
        }
        let Some([x, z]) = w.bout.flung else {
            return now;
        };
        if w.bout.back <= 0 {
            w.bout.flung = None;
            return now;
        }
        w.bout.back -= 1;
        // (by its own speed: a push or a hold may move it any way)
        let v = p.vel[0] * p.facing;
        let goes = v * (libm::cosf(w.ang) * x + libm::sinf(w.ang) * z);
        let p = &mut self.players[i];
        if goes < 0.0 {
            w.bout.back = BACK;
            p.vel[0] = -p.vel[0];
        }
        if goes < 0.0 || v == 0.0 {
            p.vel[1] = p.vel[1].max(0.0);
        }
        let back = (d[0] * x + d[1] * z).min(0.0);
        if goes >= 0.0 || back == 0.0 {
            return now;
        }
        let to = [now[0] - 2.0 * back * x, now[1] - 2.0 * back * z];
        self.free_put(i, to[0], to[1]);
        to
    }

    /// `i`'s jump speed and gravity, in its own units.
    fn spring(&self, i: usize) -> [f32; 2] {
        let d = &self.data[self.players[i].data];
        let v = d.konst("velocity.jump.y").unwrap_or(-8.4).abs();
        let g = d.konst("movement.yaccel").unwrap_or(0.44).abs();
        let s = self.depth_unit() / self.local_scale(i);
        [
            if v < 1.0 { 8.4 * s } else { v },
            if g < 0.01 { 0.44 * s } else { g },
        ]
    }

    /// The jump button: in the air it flies, and flying it goes up, or down
    /// with the down key. True when the button is taken.
    pub(crate) fn brawl_button(&self, i: usize, w: &mut Walker, held: bool, down: bool) -> bool {
        let p = &self.players[i];
        let press = held && !w.bout.held;
        w.bout.held = held;
        w.bout.lift = 0;
        if w.bout.fly {
            w.bout.lift = i8::from(held) * if down { -1 } else { 1 };
            return true;
        }
        let up = -p.pos[1] * self.local_scale(i) > OFF * self.depth_unit();
        if p.state_type == StateType::A && p.ctrl && p.move_type == MoveType::I {
            w.bout.want |= press && up && self.players[self.power_owner(i)].power > 0;
            return true;
        }
        false
    }

    /// How high `i`'s feet are, over everything.
    fn feet(&self, i: usize) -> f32 {
        self.walker(i).y - self.players[i].pos[1].min(0.0) * self.local_scale(i)
    }

    /// The computer jumps by chance as it does in the 2D fight, where that
    /// is a way in; here it may walk round, and jumps to who is over it.
    /// Once for every press.
    pub(crate) fn brawl_leaps(&mut self, i: usize, w: &mut Walker, jump: bool) -> bool {
        if !jump {
            w.bout.leaps = None;
            return false;
        }
        if self.players[i].state_type == StateType::A {
            return true;
        }
        if let Some(yes) = w.bout.leaps {
            return yes;
        }
        let over = self
            .nearest_enemy(i)
            .is_some_and(|e| self.feet(e) - self.feet(i) > 30.0 * self.depth_unit());
        let yes = over || self.rng.below(100) < LEAPS;
        w.bout.leaps = Some(yes);
        yes
    }

    /// The computer: over a wall, or after an enemy that is up there.
    /// Returns whether it jumps.
    pub(crate) fn brawl_cpu(&mut self, i: usize, w: &mut Walker) -> bool {
        let Some(e) = self.nearest_enemy(i) else {
            return false;
        };
        let u = self.depth_unit();
        let higher = (self.feet(e) - self.feet(i)) / u;
        let p = &self.players[i];
        let airborne = p.state_type == StateType::A;
        let wall = w.bout.blocked > 0;
        w.bout.lift = 0;
        // (one thrown up there comes down by itself)
        let foe = &self.players[e];
        let flies = self.walker(e).bout.fly;
        let up_there = flies || (higher > 90.0 && foe.move_type != MoveType::H);
        if w.bout.fly {
            w.bout.idle = if up_there || wall { 0 } else { w.bout.idle + 1 };
            w.bout.lift = if w.bout.idle > IDLE {
                -1
            } else if wall || higher > 12.0 {
                1
            } else if higher < -12.0 {
                -1
            } else {
                0
            };
            return false;
        }
        w.bout.idle = 0;
        if !p.ctrl {
            return false;
        }
        let power = self.players[self.power_owner(i)].power;
        let far_up = (up_there && higher > 50.0) || (wall && w.bout.over > CLIMB * u);
        if airborne {
            // near the top of the jump
            w.bout.want = far_up && power > 200 && p.vel[1] > -1.0;
            return false;
        }
        if wall && w.bout.over > HOP * u && power <= 200 && w.keep <= 0 && w.bout.way.is_none() {
            // no power to fly
            self.brawl_along(w);
            return false;
        }
        (wall || (up_there && higher > 50.0 && self.rng.below(40) == 0))
            && p.state_type == StateType::S
    }

    /// Along a wall for a while.
    fn brawl_along(&mut self, w: &mut Walker) {
        let side = if self.rng.below(2) == 0 { 1.0 } else { -1.0 };
        let [x, z] = w.stick;
        w.goal = [-z * side, x * side];
        w.keep = 40;
    }

    /// The computer without an Arena Brawl's jumps and flight: does it jump
    /// up on what stopped it?
    pub(crate) fn brawl_hops(&mut self, i: usize, w: &mut Walker) -> bool {
        let p = &self.players[i];
        if w.bout.blocked <= 0 || !p.ctrl || p.state_type != StateType::S {
            return false;
        }
        if w.bout.over <= LOW_HOP * self.depth_unit() {
            return true;
        }
        if w.keep <= 0 && w.bout.way.is_none() {
            self.brawl_along(w);
        }
        false
    }

    /// The computer wants to walk and gets nowhere: any other way for a while.
    pub(crate) fn brawl_stuck(&mut self, i: usize, w: &mut Walker) -> bool {
        let at = self.free_spot(i);
        let [x, z] = w.bout.spot;
        let off = libm::hypotf(at.x - x, at.z - z);
        if off > STUCK.0 * self.depth_unit() || !self.players[i].ctrl {
            // (a run has no control either, and is let go of at a wall)
            if off > STUCK.0 * self.depth_unit() {
                (w.bout.spot, w.bout.stuck) = ([at.x, at.z], 0);
            }
            return false;
        }
        w.bout.stuck += 1;
        if w.bout.stuck < STUCK.1 {
            return false;
        }
        let a = self.rng.below(360) as f32 * std::f32::consts::PI / 180.0;
        w.goal = [libm::cosf(a), libm::sinf(a)];
        (w.keep, w.bout.stuck, w.bout.way) = (ASTRAY, 0, None);
        true
    }

    /// The computer's way to `e` when a wall is between them.
    pub(crate) fn brawl_way(&self, i: usize, e: usize, w: &mut Walker) -> Option<[f32; 2]> {
        let g = self.free.ground.as_ref().filter(|_| self.in_free())?;
        let u = self.depth_unit();
        let (at, to) = (self.free_spot(i), self.free_spot(e));
        let (at, to) = ([at.x, at.z], [to.x, to.z]);
        let off = |q: [f32; 2]| libm::hypotf(q[0] - at[0], q[1] - at[1]);
        w.bout.look -= 1;
        if w.bout.look <= 0 || w.bout.way.is_some_and(|q| off(q) < 20.0 * u) {
            let brawl = self.in_brawl();
            let flies = w.bout.fly || self.players[self.power_owner(i)].power > 200;
            let climb = match (brawl, flies) {
                (true, true) => f32::MAX,
                (true, false) => HOP * u,
                _ => LOW_WAY * u,
            };
            w.bout.look = WAY;
            w.bout.way = (!g.clear(at, to, climb))
                .then(|| g.way(at, to, climb))
                .flatten();
        }
        let q = w.bout.way?;
        let far = off(q);
        (far > u).then(|| [(q[0] - at[0]) / far, (q[1] - at[1]) / far])
    }

    /// One that was falling when a blow put it in a state for the ground,
    /// or one far under the floor: nothing else stops it there.
    fn brawl_sinks(&mut self, i: usize) {
        let deep = OFF * 10.0 * self.depth_unit() / self.local_scale(i);
        let p = &mut self.players[i];
        // (the common states of a fall go under it a little by themselves)
        let stands = (matches!(p.state_type, StateType::S | StateType::C)
            || p.physics == rugen_cns::state::Physics::S)
            && !(5000..5300).contains(&p.state_no);
        if p.bind.is_none() && p.vel[1] > 0.0 && p.pos[1] > if stands { 0.0 } else { deep } {
            (p.pos[1], p.old_pos[1], p.vel[1]) = (0.0, 0.0, 0.0);
        }
    }

    /// Before the states run.
    pub(crate) fn brawl_step(&mut self) {
        if !self.in_free() {
            return;
        }
        if !self.free.placed {
            self.free.placed = true;
            let [hx, hz] = self.brawl_home();
            for i in 0..self.players.len() {
                let at = self.free_spot(i);
                let mut to = [hx + at.x * APART, hz + at.z];
                if self.ground_at(to).is_none() {
                    to = [hx, hz];
                }
                self.free_put(i, to[0], to[1]);
                let y = self.ground_at(to).unwrap_or(0.0);
                let w = self.walker_mut(i);
                (w.y, w.bout.last) = (y, Some(to));
            }
        }
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.pause_bool || p.hit_pause_time > 0 || p.helper_index > 0 {
                continue;
            }
            let mut w = self.walker(i);
            w.bout.blocked = (w.bout.blocked - 1).max(0);
            w.bout.dazed = (w.bout.dazed - 1).max(0);
            if w.bout.shove != [0.0; 2] {
                let ([x, z], at) = (w.bout.shove, self.free_spot(i));
                w.bout.shove = if x.abs().max(z.abs()) < 0.2 || self.players[i].bind.is_some() {
                    [0.0; 2]
                } else {
                    [x * EASES, z * EASES]
                };
                self.free_put(i, at.x + x, at.z + z);
                w.z = at.z + z;
            }
            let p = &self.players[i];
            let hurt = p.move_type == MoveType::H;
            if !hurt {
                w.bout.bounced = false;
            }
            let fell = std::mem::take(&mut w.bout.fell);
            let want = std::mem::take(&mut w.bout.want);
            // (some throws let go of who they held without giving it back)
            if p.state_no == 0
                && !p.ctrl
                && p.state_time > IDLES
                && p.move_type == MoveType::I
                && p.state_owner == p.data
                && p.bind.is_none()
                && p.alive()
                && self.round.round_state() == 2
                && self.free.scene == 0
            {
                self.players[i].ctrl = true;
            }
            let p = &self.players[i];
            let ends = !p.alive() || self.round.round_state() != 2;
            let [jump, pull] = self.spring(i);
            let s = self.local_scale(i);
            *self.walker_mut(i) = w;
            if fell && !hurt && self.players[i].state_type != StateType::A {
                self.players[i].vel[1] = 0.0;
                self.change_state(i, 50, None, None);
            }
            if w.bout.fly {
                self.fly_step(i, ends, jump * s);
                continue;
            }
            // (a throw may hold its enemy in a state that is no hit)
            let p = &self.players[i];
            let held = !p.ctrl && p.physics == rugen_cns::state::Physics::S;
            if (hurt || held) && self.free.scene <= 0 {
                self.brawl_sinks(i);
            }
            // put on its feet in the middle of a fall (FIGHT does that): nothing
            // would stop it at the floor
            let p = &mut self.players[i];
            if !hurt && p.ctrl && p.state_type != StateType::A && p.bind.is_none() {
                if p.pos[1] > 0.0 {
                    (p.pos[1], p.old_pos[1], p.vel[1]) = (0.0, 0.0, 0.0);
                } else if p.state_no == 0 && p.pos[1] < 0.0 && p.vel[1] > 0.0 {
                    self.change_state(i, 50, None, None);
                }
            }
            let p = &mut self.players[i];
            let jumping = p.state_type == StateType::A
                && !hurt
                && p.physics == rugen_cns::state::Physics::A
                && p.bind.is_none();
            if want && jumping && p.ctrl && !ends {
                // on a floor of air from here
                let up = -p.pos[1] * s;
                p.pos[1] = 0.0;
                p.old_pos[1] = 0.0;
                p.vel = [0.0; 2];
                self.change_state(i, 0, None, None);
                self.players[i].ctrl = true;
                let w = self.walker_mut(i);
                w.y += up;
                w.bout.fly = true;
                w.bout.spent = 0.0;
                // (it goes on as the jump went)
                (w.bout.flown, w.bout.climb) = (0, 0.0);
                w.bout.glide = w.bout.air.take().unwrap_or_default();
            } else if self.free.brawl && jumping && (40..200).contains(&p.state_no) {
                p.vel[1] -= pull * (1.0 - 1.0 / JUMP);
            }
        }
    }

    fn fly_step(&mut self, i: usize, ends: bool, jump: f32) {
        let u = self.depth_unit();
        let p = &self.players[i];
        let hurt = p.move_type == MoveType::H;
        let mut w = self.walker(i);
        let at = self.free_spot(i);
        let floor = self.ground_at([at.x, at.z]);
        let mut down = ends || (hurt && p.state_type == StateType::A);
        if !hurt {
            w.bout.spent += DRAIN;
            let whole = libm::floorf(w.bout.spent);
            w.bout.spent -= whole;
            self.power_add_pub(i, -(whole as i32));
            down |= self.players[self.power_owner(i)].power <= 0;
        }
        let p = &self.players[i];
        w.bout.flown += 1;
        let free = p.move_type == MoveType::I && p.ctrl;
        let to = match w.bout.lift {
            1 if free => jump * RISE,
            -1 if free => -jump * RISE * SINK,
            _ => 0.0,
        };
        w.bout.climb += (to - w.bout.climb) * CLIMBS;
        let was = w.y;
        w.y += w.bout.climb;
        let landed = free && w.bout.lift < 0;
        if free {
        } else if p.move_type == MoveType::A
            && let Some(e) = self.nearest_enemy(i)
            && self.free_dist(i, e) < 160.0 * u
        {
            let to = self.walker(e).y - self.players[e].pos[1].min(0.0) * self.local_scale(e);
            w.y += (to - w.y).clamp(-HOME * u, HOME * u);
        }
        if let Some(f) = floor {
            // (up a cliff before it, to get over it)
            let near = (0..8).filter_map(|k| {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let (x, z) = (libm::cosf(a) * CLIFF * u, libm::sinf(a) * CLIFF * u);
                self.ground_at([at.x + x, at.z + z])
            });
            let top = near.fold(f.max(0.0), f32::max) + CEILING * u;
            w.y = w.y.min(top.max(was - SETTLE * u));
            if w.y <= f {
                w.y = f;
                down |= landed;
            }
        }
        w.bout.fly = !down;
        *self.walker_mut(i) = w;
    }

    /// How much further what `i` does now takes it.
    pub(crate) fn brawl_pace(&self, i: usize) -> f32 {
        if !self.in_brawl() || self.players[i].move_type != MoveType::I {
            return 1.0;
        }
        match self.players[i].state_no {
            20 => WALK,
            100 | 60 => RUN,
            105 | 110 | 115 => DASH,
            _ => 1.0,
        }
    }

    /// A run at the fighter's own speed, never slower than twice its walk
    /// nor as fast as a dash.
    pub(crate) fn brawl_run(&self, own: f32, walk: f32) -> f32 {
        let least = self.brawl_walk(walk) * 2.0;
        let own = own * if self.in_brawl() { RUN } else { 1.0 };
        let most = crate::pad::DASH_SPEED * self.depth_unit() * 0.85;
        own.max(least).min(most)
    }

    /// The walk's speed on the floor.
    pub(crate) fn brawl_walk(&self, speed: f32) -> f32 {
        speed * if self.in_brawl() { WALK } else { 1.0 }
    }

    /// Show picture `t` ticks into `no`, by a clock of its own (the state
    /// it is in would begin its own animation again every tick). False when
    /// the fighter has nothing to show there: many leave a run they do not
    /// use empty.
    pub(crate) fn pose(&mut self, i: usize, no: i32, t: i32) -> bool {
        let data = self.data[self.players[i].data].clone();
        let Some(a) = data.air.get(no) else {
            return false;
        };
        let long = |time: i32| {
            if (0..=BEAT).contains(&time) {
                time
            } else {
                BEAT
            }
        };
        let all: i32 = a.frames.iter().map(|f| long(f.time)).sum();
        let empty = a.frames.iter().filter(|f| f.group < 0).count();
        if all <= 0 || empty * 2 >= a.frames.len() {
            return false;
        }
        let mut t = t.max(0) % all;
        for (k, f) in a.frames.iter().enumerate() {
            if t < long(f.time) {
                self.change_anim(i, no, Some((k as i32 + 1, 0)));
                return true;
            }
            t -= long(f.time);
        }
        false
    }

    /// Flight on the floor's plane: from `from`, `walk` being the fighter's
    /// own speed. It takes up speed and glides to a stop; going only along
    /// it is a dash, and looks where it goes. True when that was the move.
    pub(crate) fn brawl_glide(&mut self, i: usize, from: [f32; 2], walk: f32) -> bool {
        if !self.flies(i) {
            return false;
        }
        let mut w = self.walker(i);
        let p = &self.players[i];
        let free = p.move_type == MoveType::I
            && p.state_type != StateType::A
            && p.bind.is_none()
            && p.helper_index == 0
            && matches!(p.state_no, 0 | 20);
        if !free || !p.acted || p.pause_bool {
            if !free {
                w.bout.glide = w.bout.glide.map(|v| v * (1.0 - GLIDE));
                *self.walker_mut(i) = w;
            }
            return false;
        }
        let along = w.stick != [0.0; 2] && w.bout.lift == 0;
        let speed = walk * FLY * if along { FLY_ALONG } else { 1.0 };
        for (v, to) in w.bout.glide.iter_mut().zip(w.stick) {
            *v += (to * speed - *v) * GLIDE;
        }
        *self.walker_mut(i) = w;
        let [x, z] = w.bout.glide;
        self.free_put(i, from[0] + x, from[1] + z);
        self.brawl_ram(i, [x, z], walk);
        if along {
            self.face(i, libm::atan2f(w.stick[1], w.stick[0]));
        } else if let Some(e) = self.nearest_enemy(i)
            && self.free_dist(i, e) > 1.0
        {
            self.face(i, self.toward(i, e));
        }
        let t = w.bout.flown;
        let _ = (along && self.pose(i, 100, t)) || self.pose(i, 41, t);
        true
    }

    /// Player `i` flies at `go` a tick: fast into an enemy, it knocks it away.
    fn brawl_ram(&mut self, i: usize, go: [f32; 2], walk: f32) {
        let u = self.depth_unit();
        let fast = libm::sqrtf(go[0] * go[0] + go[1] * go[1]);
        let Some(e) = self.nearest_enemy(i) else {
            return;
        };
        let p = &self.players[e];
        if fast < walk * FLY * 1.2
            || self.free_dist(i, e) > RAM[0] * u
            || (self.feet(e) - self.feet(i)).abs() > RAM[1] * u
            || p.move_type == MoveType::H
            || p.bind.is_some()
            || !p.alive()
            || self.walker(e).bout.dazed > 0
        {
            return;
        }
        let a = self.toward(i, e);
        let (dx, dz) = (libm::cosf(a), libm::sinf(a));
        // (into it, not past it)
        if dx * go[0] + dz * go[1] < fast * 0.5 {
            return;
        }
        let w = self.walker_mut(e);
        w.bout.shove = [dx * SHOVE * u, dz * SHOVE * u];
        w.bout.dazed = DAZED;
        self.walker_mut(i).bout.glide = [go[0] * -0.3, go[1] * -0.3];
        let s = self.local_scale(e);
        let p = &self.players[e];
        let (at, f) = ([p.pos[0] * s, p.pos[1] * s - 30.0 * u], p.facing);
        self.spawn_spark(e, false, 3, at, f);
        self.free_spark(e, e);
        self.art_sound(e, 5, 2);
    }

    /// A jump keeps the way it left the ground with, and bends to the stick.
    /// `from` is where the fighter was before its states ran.
    pub(crate) fn brawl_steer(&mut self, i: usize, from: [f32; 2]) {
        let p = &self.players[i];
        if !self.in_brawl() || !p.acted || p.pause_bool || p.helper_index > 0 {
            return;
        }
        let mut w = self.walker(i);
        let up = p.state_type == StateType::A && p.pos[1] < 0.0;
        let own = p.bind.is_none() && p.state_owner == p.data && p.move_type != MoveType::H;
        if !own || w.bout.fly || (!up && !matches!(p.state_no, 40 | 41 | 50)) {
            (w.bout.leap, w.bout.air) = (false, None);
            *self.walker_mut(i) = w;
            return;
        }
        if matches!(p.state_no, 40 | 41) {
            (w.bout.leap, w.bout.air) = (true, None);
            *self.walker_mut(i) = w;
            return;
        }
        let at = self.free_spot(i);
        let moved = [at.x - from[0], at.z - from[1]];
        let s = self.local_scale(i);
        let d = &self.data[p.data];
        let of = |name: &str| d.konst(name).unwrap_or(0.0).abs() * s;
        let speed = [of("velocity.jump.fwd.x"), of("velocity.walk.fwd.x")]
            .into_iter()
            .find(|v| *v >= 0.5 * s)
            .unwrap_or(2.4 * self.depth_unit())
            * LEAP;
        let to = w.stick.map(|v| v * speed);
        let steers = w.stick != [0.0; 2];
        if w.bout.leap {
            w.bout.leap = false;
            w.bout.air = Some(if steers { to } else { moved });
        }
        let dashes = matches!(p.state_no, 60 | 110) || w.pad.dash > 0;
        let blow = p.move_type == MoveType::A;
        // (a blow that carries its fighter goes where it goes)
        let carried = blow && p.vel[0].abs() > 0.1;
        if let Some(v) = &mut w.bout.air {
            if dashes || carried {
                *v = moved;
            } else {
                for k in 0..2 {
                    if blow {
                        v[k] *= BRAKE;
                    } else if steers {
                        v[k] += (to[k] - v[k]) * STEER;
                    }
                }
                let v = *v;
                *self.walker_mut(i) = w;
                self.players[i].vel[0] = 0.0;
                self.free_put(i, from[0] + v[0], from[1] + v[1]);
                return;
            }
        }
        *self.walker_mut(i) = w;
    }

    /// Player `i` moved: walls stop it, a ledge lifts it, and the floor
    /// under it is the one there.
    pub(crate) fn brawl_ground(&mut self, i: usize) {
        if !self.in_free() {
            return;
        }
        let u = self.depth_unit();
        let p = &self.players[i];
        let at = self.free_spot(i);
        let mut now = [at.x, at.z];
        if !p.player_type && p.helper_index > 0 {
            // what stays on its fighter goes up and down with it
            let r = p.root;
            if r != i && self.free_dist(i, r) < 4.0 * u {
                let y = self.walker(r).y;
                self.walker_mut(i).y = y;
            }
            return;
        }
        if self.free.scene > 0 {
            // (a super's scene has a picture of its own, not the ground's)
            self.walker_mut(i).bout.last = Some(now);
            return;
        }
        if let Some(b) = p.bind {
            self.brawl_held(i, b);
            let w = self.walker_mut(i);
            w.bout.last = Some(now);
            w.bout.struck();
            return;
        }
        let mut w = self.walker(i);
        let Some(from) = w.bout.last else {
            w.bout.last = Some(now);
            w.y = self.ground_at(now).unwrap_or(w.y);
            *self.walker_mut(i) = w;
            return;
        };
        now = self.brawl_onward(i, &mut w, from, now);
        let p = &self.players[i];
        let s = self.local_scale(i);
        let hurt = p.move_type == MoveType::H;
        let airborne = p.state_type == StateType::A;
        let mut feet = w.y - p.pos[1] * s;
        let climbs = !airborne && !w.bout.fly;
        let step = if climbs { STEP * u } else { STEP * u / 3.0 };
        let (dx, dz) = (now[0] - from[0], now[1] - from[1]);
        let long = libm::sqrtf(dx * dx + dz * dz);
        let mut to = from;
        // [across, along] a wall's face, and how high it is
        let mut hit = [false; 2];
        let mut over = 0.0f32;
        // (one put inside a wall may leave it)
        if long < 1e-3 || self.ground_at(from).is_none() {
            to = now;
        } else {
            let n = libm::ceilf(long / (4.0 * u)).clamp(1.0, 64.0);
            let (dx, dz) = (dx / n, dz / n);
            let side = |v: f32| if v == 0.0 { 0.0 } else { v.signum() * BODY * u };
            for _ in 0..n as i32 {
                let mut free = |w: &World, x: f32, z: f32, bx: f32, bz: f32| -> Option<f32> {
                    let here = w.ground_at([x, z]);
                    let ahead = w.ground_at([x + bx, z + bz]);
                    let most = feet + step;
                    match (here, ahead) {
                        (Some(h), Some(a)) if h <= most && a <= most + step => Some(h),
                        (h, a) => {
                            let top = h.zip(a).map_or(f32::MAX, |(h, a)| h.max(a));
                            over = over.max(top - feet);
                            None
                        }
                    }
                };
                let l = long / n;
                let (bx, bz) = (dx / l * BODY * u, dz / l * BODY * u);
                let (go, y) = if let Some(y) = free(self, to[0] + dx, to[1] + dz, bx, bz) {
                    ([to[0] + dx, to[1] + dz], y)
                } else if let Some(y) = (dx != 0.0)
                    .then(|| free(self, to[0] + dx, to[1], side(dx), 0.0))
                    .flatten()
                {
                    hit[1] = true;
                    ([to[0] + dx, to[1]], y)
                } else if let Some(y) = (dz != 0.0)
                    .then(|| free(self, to[0], to[1] + dz, 0.0, side(dz)))
                    .flatten()
                {
                    hit[0] = true;
                    ([to[0], to[1] + dz], y)
                } else {
                    hit = [true; 2];
                    break;
                };
                to = go;
                if climbs && (y - feet).abs() <= STEP * u * 2.0 {
                    feet = y;
                }
            }
        }
        if hit != [false; 2] {
            self.free_put(i, to[0], to[1]);
            (w.bout.blocked, w.bout.over) = (12, over);
            let [_, pull] = self.spring(i);
            let edge = self.outside([to[0] + dx, to[1] + dz]);
            let home = self.ground_at(self.brawl_home()).unwrap_or(0.0);
            let low = w.y < home - CLIMB * u;
            let p = &mut self.players[i];
            let ledge = if low { OUT } else { CLIMB };
            if airborne && !hurt && over <= ledge * u && p.move_type == MoveType::I {
                let up = libm::sqrtf(2.0 * pull * (over + 6.0 * u) / s);
                p.vel[1] = p.vel[1].min(-up);
            } else if airborne && hurt && !w.bout.bounced && long >= WALL * u && !edge {
                // it stops there and falls
                w.bout.bounced = true;
                p.vel[0] = 0.0;
                p.hit_pause_time = p.hit_pause_time.max(6);
                let (x, y, f) = (p.pos[0] * s, p.pos[1] * s - 30.0 * u, p.facing);
                self.spawn_spark(i, false, 3, [x, y], f);
                self.free_spark(i, i);
                self.art_sound(i, 5, 2);
                self.art_shake(12, 180.0, 4.0);
            }
            if hurt && long > 0.1 * u {
                w.bout.back = BACK;
                w.bout.flung.get_or_insert([dx / long, dz / long]);
            }
        }
        // left where nobody can be, by a hold or a scene: back
        if self.ground_at(to).is_none() {
            to = w.bout.safe.unwrap_or_else(|| self.brawl_home());
            self.free_put(i, to[0], to[1]);
        }
        (w.bout.last, w.bout.safe) = (Some(to), Some(to));
        // (the push may have moved it along the line: keep what is known)
        w.z = self.walker(i).z;
        let ground = self.ground_at(to);
        if let Some(g) = ground
            && !w.bout.fly
            && g != w.y
        {
            let p = &mut self.players[i];
            let old = w.y - p.pos[1] * s;
            let drop = old - g;
            if airborne {
                let y = (-drop / s).min(p.pos[1].max(0.0));
                p.old_pos[1] += y - p.pos[1];
                p.pos[1] = y;
                w.y = g;
            } else if hurt || drop.abs() <= STEP * u * 2.0 {
                w.y = g;
            } else if drop < 0.0 {
                // the ground is over it: up
                w.y = g;
            } else if p.ctrl || p.state_no < 200 {
                p.pos[1] = -drop / s;
                p.old_pos[1] = p.pos[1];
                w.y = g;
                w.bout.fell = true;
            }
        } else if let Some(g) = ground
            && w.y < g
        {
            w.y = g;
        }
        *self.walker_mut(i) = w;
    }

    /// Held by another: over the floor that one is on.
    fn brawl_held(&mut self, i: usize, b: Bind) {
        if let Some(o) = self.player_by_id(b.to) {
            let y = self.walker(o).y;
            let w = self.walker_mut(i);
            w.y = y;
            w.bout.fly = false;
        }
    }

    /// `c` just hit `g`: a big blow throws it far, one from above down.
    pub(crate) fn brawl_hit(&mut self, c: usize, g: usize) {
        if !self.in_brawl() || self.players[g].helper_index > 0 {
            return;
        }
        let u = self.depth_unit();
        let [jump, _] = self.spring(g);
        let up = |w: &World, i: usize| -w.players[i].pos[1] * w.local_scale(i);
        let feet = |w: &World, i: usize| w.walker(i).y + up(w, i);
        let high = up(self, g) > 15.0 * u && self.players[g].state_type == StateType::A;
        let above = feet(self, c) > feet(self, g) + 10.0 * u && up(self, c) > 0.0;
        let v = &mut self.players[g].ghv;
        if v.guarded || v.groundtype == HitType::None && v.airtype == HitType::None {
            return;
        }
        let strong = libm::sqrtf(v.xvel * v.xvel + v.yvel * v.yvel) / jump;
        if high && strong >= BIG * 0.6 && (v.yvel > 0.0 || above) {
            v.yvel = SPIKE * jump;
            v.xvel *= 0.8;
            v.fallflag = true;
        } else if v.fallflag && strong >= BIG {
            v.xvel *= LAUNCH[0];
            if v.yvel < 0.0 {
                v.yvel *= LAUNCH[1];
            }
        }
    }
}

#[derive(Default)]
struct Robo {
    leg: usize,
    t: i32,
    from: [f32; 2],
    stuck: i32,
    fly: i32,
    side: i32,
    done: bool,
}
#[derive(Default)]
struct Olho {
    last: std::collections::HashMap<(String, usize), u32>,
    at: Vec<[f32; 4]>,
    main: Option<(usize, f32, f32, f32)>,
    sunk: [i32; 8],
    away: i32,
    lost: i32,
    deep: [f32; 8],
    still: [(i32, [f32; 2]); 8],
    told: bool,
    went: [f32; 8],
    back: [f32; 8],
    thrown: [f32; 8],
    past: std::collections::VecDeque<String>,
    dumps: i32,
}
static ROBO: std::sync::Mutex<Option<Robo>> = std::sync::Mutex::new(None);
static OLHO: std::sync::Mutex<Option<Olho>> = std::sync::Mutex::new(None);

impl World {
    fn robo_alvo(&self, deg: f32) -> [f32; 2] {
        let u = self.depth_unit();
        let [hx, hz] = self.brawl_home();
        let (sn, cs) = (libm::sinf(deg.to_radians()), libm::cosf(deg.to_radians()));
        let mut far = 0.0;
        for n in 0..550 {
            let d = n as f32 * 8.0;
            if self.ground_at([hx + cs * d * u, hz + sn * d * u]).is_some() {
                far = d;
            }
        }
        let k = (far - 40.0f32).max(0.0) * u;
        [hx + cs * k, hz + sn * k]
    }

    pub(crate) fn robo(&mut self) -> Option<crate::input::Buttons> {
        let a: f32 = std::env::var("WUGEN_ROBO").ok()?.parse().ok()?;
        if !self.in_free() {
            return None;
        }
        if self.round.round_state() != 2 {
            return Some(Default::default());
        }
        let quiet = std::env::var("WUGEN_QUIETO").is_ok();
        for i in 0..2 {
            let p = &mut self.players[i];
            p.life = p.life_max;
            p.power = p.power_max;
        }
        if quiet {
            self.players[1].ai_level = 0;
        }
        let mut g = ROBO.lock().unwrap();
        let r = g.get_or_insert_with(Robo::default);
        let u = self.depth_unit();
        let at = self.free_spot(0);
        let here = [at.x / u, at.z / u];
        let mut b = crate::input::Buttons::default();
        if r.done {
            return Some(b);
        }
        let to = self.robo_alvo(a + 180.0 * r.leg as f32);
        let (dx, dz) = (to[0] / u - here[0], to[1] / u - here[1]);
        let d = libm::hypotf(dx, dz);
        if r.t == 0 {
            r.from = here;
            eprintln!(
                "ROBO {} perna {} de {:?} ate {:?} dist {d:.0}",
                self.frame,
                r.leg,
                here.map(|v| v as i32),
                [to[0] / u, to[1] / u].map(|v| v as i32)
            );
        }
        r.t += 1;
        if d < 60.0 || r.t > 1900 || r.stuck >= 9 {
            eprintln!(
                "{} {} perna {} faltam {d:.0} em {} ticks, parado {} vezes, em {:?}",
                if d < 60.0 { "CHEGOU" } else { "DESISTIU" },
                self.frame,
                r.leg,
                r.t,
                r.stuck,
                [here[0], here[1], at.y / u].map(|v| v as i32)
            );
            *r = Robo {
                leg: r.leg + 1,
                done: r.leg >= 1,
                ..Default::default()
            };
            return Some(b);
        }
        let hurt = self.players[0].move_type == MoveType::H || !self.players[0].ctrl;
        if r.t % 60 == 0 {
            let gone = libm::hypotf(here[0] - r.from[0], here[1] - r.from[1]);
            if gone < 30.0 && !hurt && r.t > 60 {
                r.stuck += 1;
                let ahead = |k: f32| {
                    self.free
                        .ground
                        .as_ref()
                        .map(|g| g.olha([at.x + dx / d * k * u, at.z + dz / d * k * u]))
                };
                eprintln!(
                    "PRESO {} perna {} vez {} em {:?} st {} y {:.0} voa {} frente {:?}",
                    self.frame,
                    r.leg,
                    r.stuck,
                    [here[0], here[1], at.y / u].map(|v| v as i32),
                    self.players[0].state_no,
                    self.players[0].pos[1],
                    self.walker(0).bout.fly,
                    [10.0, 20.0, 40.0, 80.0, 160.0].map(ahead)
                );
                if r.stuck % 3 == 0 {
                    r.side = 100;
                } else {
                    r.fly = 200;
                }
            }
            r.from = here;
        }
        let yaw = self.free.cam.yaw;
        let (mut x, mut z) = (dx / d, dz / d);
        if r.side > 0 {
            r.side -= 1;
            (x, z) = if r.stuck % 2 == 0 { (z, -x) } else { (-z, x) };
        }
        let across = x * libm::cosf(yaw) + z * libm::sinf(yaw);
        let near = -x * libm::sinf(yaw) + z * libm::cosf(yaw);
        let tap = !(3..6).contains(&(r.t % 240));
        b.r = tap && across > 0.38;
        b.l = tap && across < -0.38;
        b.d = tap && near > 0.38;
        b.u = tap && near < -0.38;
        if r.fly > 0 {
            r.fly -= 1;
            b.t = match 200 - r.fly {
                1..=8 => true,
                9..=16 => false,
                17..=20 => true,
                21..=24 => false,
                25..=110 => true,
                _ => false,
            };
        } else if self.walker(0).bout.fly {
            (b.t, b.d, b.u) = (true, true, false);
        }
        Some(b)
    }

    pub(crate) fn vigia(&mut self) {
        if !self.in_free() || self.round.round_state() != 2 || std::env::var("WUGEN_OLHO").is_err()
        {
            return;
        }
        let u = self.depth_unit();
        let f = self.frame;
        let mut g = OLHO.lock().unwrap();
        let o = g.get_or_insert_with(Olho::default);
        let mut say = |last: &mut std::collections::HashMap<(String, usize), u32>,
                       kind: &str,
                       i: usize,
                       txt: String| {
            let e = last.entry((kind.to_string(), i)).or_insert(0);
            if *e == 0 || f > *e + 120 {
                *e = f;
                eprintln!("OLHO {kind} {f} l{i} {txt}");
            }
        };
        let who: Vec<usize> = (0..self.players.len())
            .filter(|&i| self.players[i].helper_index == 0 && !self.players[i].removed)
            .take(8)
            .collect();
        if !o.told {
            o.told = true;
            if let Some(g) = &self.free.ground {
                eprintln!(
                    "MAPA {} vao {:?} casa {:?}",
                    g.conta(),
                    g.span.map(|v| (v / u) as i32),
                    self.brawl_home().map(|v| (v / u) as i32)
                );
            }
        }
        if f % 5 == 0 {
            let l: Vec<String> = who
                .iter()
                .map(|&i| {
                    let (p, at) = (&self.players[i], self.free_spot(i));
                    format!(
                        "{:.0},{:.0}^{:.0}/{}:{}{:?}",
                        at.x / u,
                        at.z / u,
                        -p.pos[1] * self.local_scale(i) / u,
                        p.state_no,
                        p.state_time,
                        p.move_type
                    )
                })
                .collect();
            let pause = self.pausetime.max(self.supertime);
            o.past.push_back(format!("{f}p{pause} {}", l.join(" ")));
            if o.past.len() > 24 {
                o.past.pop_front();
            }
        }
        let mut now = vec![];
        for &i in &who {
            let at = self.free_spot(i);
            let p = &self.players[i];
            let up = -p.pos[1] * self.local_scale(i) / u;
            let v = [at.x / u, at.z / u, at.y / u, up];
            let tag = format!(
                "em {:?} st {} t {} {:?} voa {}",
                v.map(|v| v as i32),
                p.state_no,
                p.state_time,
                p.move_type,
                self.walker(i).bout.fly
            );
            if v.iter().any(|v| !v.is_finite()) {
                say(&mut o.last, "NAN", i, tag.clone());
            }
            o.sunk[i] = if up < -3.0 { o.sunk[i] + 1 } else { 0 };
            if o.sunk[i] > 0 {
                o.deep[i] = o.deep[i].min(up);
                if o.sunk[i] == 40 {
                    eprintln!("OLHO AFUNDA {f} l{i} fundo {:.0} {tag}", o.deep[i]);
                }
                if o.deep[i] < -25.0 && o.sunk[i] % 20 == 10 {
                    eprintln!("OLHO FUNDO {f} l{i} {:.0} {tag}", o.deep[i]);
                }
            } else {
                o.deep[i] = 0.0;
            }
            if p.ai_level > 0 && who.len() > 1 {
                let gone = libm::hypotf(v[0] - o.still[i].1[0], v[1] - o.still[i].1[1]);
                if gone > 30.0 || self.free_dist(who[0], who[1]) / u < 250.0 {
                    o.still[i] = (0, [v[0], v[1]]);
                }
                o.still[i].0 += 1;
                if o.still[i].0 % 300 == 0 {
                    eprintln!(
                        "OLHO CPUPRESO {f} l{i} ha {} dist {:.0} {tag} ctrl {} bout {:?} pad {:?} stick {:?} keep {}",
                        o.still[i].0,
                        self.free_dist(who[0], who[1]) / u,
                        p.ctrl,
                        self.walker(i).bout,
                        self.walker(1 - i.min(1)).pad,
                        self.walker(i).stick,
                        self.walker(i).keep
                    );
                }
            }
            if self.ground_at([at.x, at.z]).is_none() {
                say(&mut o.last, "FORA", i, tag.clone());
            }
            if up > 260.0 {
                say(&mut o.last, "ALTO", i, tag.clone());
            }
            if let Some(w) = o.at.get(now.len())
                && who.len() > 1
            {
                let e = if i == who[0] { who[1] } else { who[0] };
                let foe = self.free_spot(e);
                let (dx, dz) = (foe.x / u - v[0], foe.z / u - v[1]);
                let d = libm::hypotf(dx, dz).max(1.0);
                let m = libm::hypotf(v[0] - w[0], v[1] - w[1]);
                let near = ((v[0] - w[0]) * dx + (v[1] - w[1]) * dz) / d;
                let free = p.move_type == MoveType::H
                    && p.bind.is_none()
                    && self.free.scene == 0
                    && p.hit_pause_time <= 0
                    && p.ghv.hitshaketime <= 0;
                if free {
                    o.thrown[i] += m;
                    o.back[i] = (o.back[i] + near).max(0.0);
                    if d > 240.0 && o.back[i] > 40.0 && m < 60.0 && o.dumps < 6 {
                        o.dumps += 1;
                        eprintln!("RASTRO {f} l{i} {:?}", o.past);
                        o.back[i] = -1000.0;
                    }
                    if d > 150.0 && o.back[i] > 40.0 && m < 60.0 {
                        say(
                            &mut o.last,
                            "VOLTA",
                            i,
                            format!("{:.0} a {d:.0} {tag}", o.back[i]),
                        );
                    }
                    if o.went[i] > 6.0
                        && self.pausetime.max(self.supertime) <= 0
                        && m < 0.5
                        && (p.vel[0] * self.local_scale(i) / u).abs() > 3.0
                    {
                        let wall = self.walker(i).bout.blocked > 0;
                        let kind = if wall { "BATEU" } else { "PAREDE" };
                        say(
                            &mut o.last,
                            kind,
                            i,
                            format!("vinha a {:.0} a {d:.0} {tag}", o.went[i]),
                        );
                    }
                } else if p.move_type != MoveType::H {
                    if o.thrown[i] > 250.0 {
                        eprintln!("OLHO VOOU {f} l{i} {:.0} a {d:.0} {tag}", o.thrown[i]);
                    }
                    (o.back[i], o.thrown[i]) = (0.0, 0.0);
                }
                o.went[i] = if free { m } else { 0.0 };
            }
            if let Some(w) = o.at.get(now.len()) {
                let m = libm::hypotf(v[0] - w[0], v[1] - w[1]);
                if m > 60.0 {
                    say(&mut o.last, "SALTO", i, format!("{m:.0} {tag}"));
                }
                let h = (v[2] + v[3]) - (w[2] + w[3]);
                if h.abs() > 40.0 {
                    if m < 20.0 {
                        say(
                            &mut o.last,
                            "DEGRAU",
                            i,
                            format!("{h:.0} andou {m:.0} antes {:?} {tag}", w.map(|v| v as i32)),
                        );
                    }
                }
            }
            now.push(v);
        }
        o.at = now;
        if let Some(i) = self.free_main() {
            let at = self.free_spot(i);
            let cam = self.free.cam;
            let up = -self.players[i].pos[1] * self.local_scale(i);
            let q = self.free_point([at.x, at.z, at.y + up]);
            let (x, y) = ((q[0] - cam.x) / u, q[1] / u);
            if let Some((was, wx, wy, yaw)) = o.main
                && was == i
            {
                let m = libm::hypotf(x - wx, y - wy);
                if m > 25.0 {
                    say(
                        &mut o.last,
                        "CAMSALTO",
                        i,
                        format!("{m:.0} de {wx:.0},{wy:.0} a {x:.0},{y:.0}"),
                    );
                }
                let mut dy = (cam.yaw - yaw).to_degrees() % 360.0;
                if dy.abs() > 180.0 {
                    dy -= 360.0 * dy.signum();
                }
                if dy.abs() > 6.0 {
                    say(&mut o.last, "CAMGIRO", i, format!("{dy:.0} graus"));
                }
            }
            o.main = Some((i, x, y, cam.yaw));
            o.lost = if x.abs() > 165.0 { o.lost + 1 } else { 0 };
            if o.lost > 20 {
                say(
                    &mut o.last,
                    "FORATELA",
                    i,
                    format!("x {x:.0} y {y:.0} zoom {:.2}", cam.zoom),
                );
            }
            if f % 200 == 0 {
                eprintln!(
                    "TELA {f} x {x:.0} y {y:.0} zoom {:.2} tilt {:.0} {:?}",
                    cam.zoom,
                    cam.pitch.to_degrees(),
                    o.at.iter().map(|v| v.map(|v| v as i32)).collect::<Vec<_>>()
                );
            }
        }
        if who.len() > 1 {
            let d = self.free_dist(who[0], who[1]) / u;
            o.away = if d > 600.0 { o.away + 1 } else { 0 };
            if o.away > 700 {
                say(
                    &mut o.last,
                    "LONGE",
                    0,
                    format!(
                        "{d:.0} ha {} ticks {:?}",
                        o.away,
                        o.at.iter().map(|v| v.map(|v| v as i32)).collect::<Vec<_>>()
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Buttons;
    use crate::{CharData, Stage};

    /// A wide floor with a hill of 100 to the right from x = 250, a step of
    /// 30 to the left from x = -250, and a wall far off.
    fn hills() -> Ground {
        let flat = |x0: f32, x1: f32, y: f32| {
            let p = |x: f32, z: f32| [x, y, z];
            [
                [p(x0, -600.0), p(x1, 600.0), p(x1, -600.0)],
                [p(x0, -600.0), p(x0, 600.0), p(x1, 600.0)],
            ]
        };
        let face = |x: f32, y0: f32, y1: f32| {
            let p = |y: f32, z: f32| [x, y, z];
            [
                [p(y0, -600.0), p(y0, 600.0), p(y1, 600.0)],
                [p(y0, -600.0), p(y1, 600.0), p(y1, -600.0)],
            ]
        };
        let tris = [
            flat(-250.0, 250.0, 0.0),
            flat(250.0, 700.0, 100.0),
            flat(-700.0, -250.0, 30.0),
            face(250.0, 0.0, 100.0),
            face(-250.0, 0.0, 30.0),
        ];
        Ground::read(tris.into_iter().flatten(), 1.0).expect("a floor")
    }

    fn world() -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free = Free::brawl(Some(Arc::new(hills())));
        w.free.keys = false;
        for _ in 0..600 {
            w.step(&[]);
            if w.round.round_state() == 2 {
                break;
            }
        }
        w.step(&[]);
        assert!(w.in_brawl() && w.round.round_state() == 2);
        Some(w)
    }

    fn run(w: &mut World, n: usize, s: &str) {
        let has = |c| s.contains(c);
        let b = Buttons {
            u: has('U'),
            d: has('D'),
            l: has('L'),
            r: has('R'),
            x: has('x'),
            t: has('t'),
            ..Default::default()
        };
        for _ in 0..n {
            w.step(&[b, Buttons::default()]);
        }
    }

    fn stand(w: &mut World, i: usize, x: f32, z: f32) {
        w.free_put(i, x, z);
        w.walker_mut(i).bout.last = None;
        w.brawl_ground(i);
    }

    #[test]
    fn a_cliff_stops_a_walk_and_an_edge_drops_it() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, 200.0, 0.0);
        stand(&mut w, 1, 0.0, 0.0);
        run(&mut w, 60, "R");
        assert!(w.free_spot(0).x < 250.0, "{:?}", w.free_spot(0));
        assert_eq!(w.free_spot(0).y, 0.0);
        stand(&mut w, 0, 280.0, 0.0);
        assert_eq!(w.free_spot(0).y, 100.0);
        let mut flew = false;
        for _ in 0..90 {
            run(&mut w, 1, "L");
            flew |= w.players[0].pos[1] < -50.0;
        }
        assert!(flew, "it falls, it does not drop at once");
        assert_eq!((w.free_spot(0).y, w.players[0].pos[1]), (0.0, 0.0));
    }

    #[test]
    fn a_jump_gets_up_on_a_ledge() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, -200.0, 0.0);
        stand(&mut w, 1, 100.0, 0.0);
        run(&mut w, 40, "L");
        assert_eq!(w.free_spot(0).y, 0.0, "too high to walk up");
        run(&mut w, 6, "Lt");
        run(&mut w, 80, "L");
        assert_eq!(w.free_spot(0).y, 30.0, "{:?}", w.free_spot(0));
    }

    #[test]
    fn a_second_press_flies_until_the_power_ends() {
        let Some(mut w) = world() else { return };
        w.players[0].power = 100;
        run(&mut w, 3, "t");
        run(&mut w, 12, "");
        run(&mut w, 2, "t");
        assert!(w.flies(0));
        let y = w.free_spot(0).y;
        run(&mut w, 20, "t");
        assert!(w.free_spot(0).y > y + 30.0);
        assert_eq!(w.players[0].state_type, StateType::S);
        run(&mut w, 200, "");
        assert!(!w.flies(0));
        assert_eq!((w.free_spot(0).y, w.players[0].pos[1]), (0.0, 0.0));
        // and none to start with
        run(&mut w, 3, "t");
        w.players[0].power = 0;
        run(&mut w, 12, "");
        w.players[0].power = 0;
        run(&mut w, 3, "t");
        assert!(!w.flies(0));
    }

    /// A fighter whose way back (105) and run have nothing to show must
    /// still be seen, whichever way it flies or dashes.
    #[test]
    fn nobody_vanishes_flying_or_dashing() {
        for (run_away, keys) in [("L", true), ("R", true), ("U", true), ("L", false)] {
            let Some(mut w) = world() else { return };
            let d = w.players[0].data;
            let mut data = (*w.data[d]).clone();
            for no in [100, 105] {
                let mut a = data.air.get(20).expect("a walk").clone();
                a.frames.iter_mut().for_each(|f| f.group = -1);
                data.air.actions.insert(no, a);
            }
            w.data[d] = std::sync::Arc::new(data);
            w.free.keys = keys;
            w.players[0].power = 3000;
            run(&mut w, 3, "t");
            run(&mut w, 12, "");
            run(&mut w, 2, "t");
            assert!(w.flies(0));
            let seen = |w: &mut World, s: &str| {
                for _ in 0..30 {
                    run(w, 1, s);
                    let p = &w.players[0];
                    let a = w.data[p.anim_owner].air.get(p.anim.action).expect("one");
                    assert!(a.frames[p.anim.elem].group >= 0, "{s} {}", p.anim.action);
                }
            };
            seen(&mut w, run_away);
            seen(&mut w, "");
        }
    }

    /// Nothing starts or stops at once in the air.
    #[test]
    fn the_air_has_weight() {
        let Some(mut w) = world() else { return };
        w.players[0].power = 3000;
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 200.0, 0.0);
        // a jump keeps its way without the stick
        run(&mut w, 8, "Ut");
        let mut at = w.free_spot(0).z;
        for _ in 0..12 {
            run(&mut w, 1, "");
            let z = w.free_spot(0).z;
            assert!(
                w.players[0].state_type != StateType::A || z < at - 1.0,
                "{at} {z}"
            );
            at = z;
        }
        // flight takes up speed, and glides to a stop
        run(&mut w, 2, "t");
        assert!(w.flies(0));
        run(&mut w, 40, "");
        let mut steps = Vec::new();
        for k in 0..40 {
            let was = w.free_spot(0);
            run(&mut w, 1, if k < 20 { "D" } else { "" });
            let now = w.free_spot(0);
            steps.push(libm::hypotf(now.x - was.x, now.z - was.z));
        }
        let most = steps.iter().copied().fold(0.0, f32::max);
        assert!(steps[0] < most * 0.5 && steps[19] > most * 0.9, "{steps:?}");
        assert!(steps[21] > most * 0.3 && steps[39] < 0.1, "{steps:?}");
    }

    #[test]
    fn a_fall_cut_short_still_lands() {
        let Some(mut w) = world() else { return };
        for (no, y) in [(0, -200.0), (20, -40.0), (0, 30.0)] {
            w.change_state(0, no, None, Some(true));
            let p = &mut w.players[0];
            (p.pos[1], p.old_pos[1], p.vel[1]) = (y, y, 7.9);
            run(&mut w, 120, "");
            let p = &w.players[0];
            assert_eq!((p.pos[1], p.vel[1]), (0.0, 0.0), "{no} from {y}");
            assert!(p.ctrl, "{no} from {y}");
        }
    }

    /// Hit while it falls, by a blow with a state of its own for the ground.
    #[test]
    fn nobody_sinks_into_the_floor() {
        let Some(mut w) = world() else { return };
        for (kind, most) in [(StateType::S, 9.0), (StateType::A, 90.0)] {
            w.change_state(0, 0, None, Some(false));
            let p = &mut w.players[0];
            (p.pos[1], p.old_pos[1]) = (-5.0, -5.0);
            for _ in 0..100 {
                let p = &mut w.players[0];
                (p.move_type, p.state_type) = (MoveType::H, kind);
                p.vel[1] = 5.0;
                p.pos[1] += 5.0;
                w.brawl_step();
                assert!(w.players[0].pos[1] < most, "{}", w.players[0].pos[1]);
            }
            w.players[0].pos[1] = 0.0;
        }
    }

    /// A wall nobody flies over is between them.
    #[test]
    fn the_computer_goes_round_a_wall() {
        let quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| [[a, b, c], [a, c, d]];
        let flat = |x: f32, z: f32, y: f32| quad([-x, y, -z], [-x, y, z], [x, y, z], [x, y, -z]);
        let mut t = flat(1000.0, 1000.0, 0.0).to_vec();
        t.extend(flat(30.0, 400.0, 700.0));
        for x in [-30.0, 30.0] {
            t.extend(quad(
                [x, 0.0, -400.0],
                [x, 0.0, 400.0],
                [x, 700.0, 400.0],
                [x, 700.0, -400.0],
            ));
        }
        for (brawl, power) in [(true, 0), (true, 3000), (false, 0)] {
            let Some(mut w) = world() else { return };
            w.free.brawl = brawl;
            let g = Ground::read(t.clone().into_iter(), 1.0).expect("a floor");
            // (the start's circle is off the wall)
            w.free.ground = Some(Arc::new(g));
            stand(&mut w, 0, -250.0, 0.0);
            stand(&mut w, 1, 250.0, 0.0);
            let came = (0..1500).any(|_| {
                w.players[0].life = w.players[0].life_max;
                let p = &mut w.players[1];
                (p.ai_level, p.power) = (8, power);
                run(&mut w, 1, "");
                w.free_spot(1).x < -60.0
            });
            assert!(came, "{brawl} {power}: {:?}", w.free_spot(1));
        }
    }

    /// The whole floor is there to go to, however far the enemy is, and to be
    /// thrown over.
    #[test]
    fn one_who_is_free_goes_as_far_as_the_floor_does() {
        let wide = |x: f32, z: f32| [x * 1500.0, 0.0, z * 1500.0];
        let floor = [
            [wide(-1.0, -1.0), wide(1.0, 1.0), wide(1.0, -1.0)],
            [wide(-1.0, -1.0), wide(-1.0, 1.0), wide(1.0, 1.0)],
        ];
        let Some(mut w) = world() else { return };
        let g = Ground::read(floor.into_iter(), 1.0).expect("a floor");
        w.free.ground = Some(Arc::new(g));
        stand(&mut w, 0, 500.0, 0.0);
        stand(&mut w, 1, 0.0, 0.0);
        let mut most = 0.0f32;
        for _ in 0..600 {
            let was = w.free.cam;
            run(&mut w, 1, "R");
            let (cam, at) = (w.free.cam, w.free_spot(0));
            most = most.max(libm::hypotf(cam.x - was.x, cam.z - was.z) * cam.zoom);
            // the player always shows
            let x = w.free_point([at.x, at.z, at.y])[0] - cam.x;
            assert!(x.abs() < 150.0, "{x} at {}", at.x);
        }
        assert!(w.free_spot(0).x > 1300.0, "{:?}", w.free_spot(0));
        assert!(most < 14.0, "it glides: {most}");
        assert_eq!(w.free_shown(), [0]);
        // back, and both show again
        stand(&mut w, 0, 200.0, 0.0);
        run(&mut w, 120, "");
        assert_eq!(w.free_shown(), [0, 1]);
        for i in 0..2 {
            let at = w.free_spot(i);
            let x = w.free_point([at.x, at.z, at.y])[0] - w.free.cam.x;
            assert!(x.abs() < 130.0, "{i}: {x}");
        }
        stand(&mut w, 1, 1000.0, 0.0);
        stand(&mut w, 0, 500.0, 0.0);
        for _ in 0..60 {
            let p = &mut w.players[1];
            (p.move_type, p.state_type) = (MoveType::H, StateType::S);
            w.free_put(1, w.free_spot(1).x + 10.0, 0.0);
            w.brawl_ground(1);
        }
        let x = w.free_spot(1).x;
        assert!((1300.0..1500.0).contains(&x), "{x}");
    }

    /// Blows made for a 2D screen throw their enemy until `BackEdgeBodyDist`
    /// says it is at the edge, and the next state sends it back from there.
    /// On a floor as wide as this it ends too, but nobody comes back.
    #[test]
    fn who_is_thrown_far_does_not_come_back() {
        let wide = |x: f32, z: f32| [x * 1500.0, 0.0, z * 1500.0];
        let floor = [
            [wide(-1.0, -1.0), wide(1.0, 1.0), wide(1.0, -1.0)],
            [wide(-1.0, -1.0), wide(-1.0, 1.0), wide(1.0, 1.0)],
        ];
        let text = "[Statedef 7005]\ntype = A\nmovetype = H\nphysics = N\nvelset = -30, 0\n\n\
            [State 7005, edge]\ntype = ChangeState\ntrigger1 = BackEdgeBodyDist < 5\n\
            value = 7006\n\n\
            [Statedef 7006]\ntype = A\nmovetype = H\nphysics = A\nvelset = 3, -8\n\n\
            [State 7006, fall]\ntype = SelfState\ntrigger1 = Time = 1\nvalue = 5050\n";
        for brawl in [false, true] {
            for way in [0.0f32, 2.0, 4.0] {
                let Some(mut w) = world() else { return };
                w.free.brawl = brawl;
                let g = Ground::read(floor.into_iter(), 1.0).expect("a floor");
                w.free.ground = Some(Arc::new(g));
                stand(&mut w, 0, 0.0, 0.0);
                stand(&mut w, 1, 60.0 * libm::cosf(way), 60.0 * libm::sinf(way));
                w.data[1] = w.data[1].with_states("thrown", text).unwrap();
                w.free_struck(1, way);
                // (it faces who threw it: the line runs away from there)
                w.players[1].set_facing(-1.0);
                w.change_state(1, 7005, None, Some(false));
                let (mut far, mut high, mut sent) = (0.0f32, 0.0f32, false);
                for _ in 0..200 {
                    run(&mut w, 1, "");
                    let now = w.free_dist(0, 1);
                    assert!(now > far - 1.0, "{brawl} {way}: {far} then {now}");
                    far = far.max(now);
                    high = high.min(w.players[1].pos[1]);
                    sent |= w.players[1].state_no != 7005;
                }
                assert!(sent, "it ends: {}", w.players[1].state_no);
                assert!(far > 600.0 && far < 1000.0, "{far}");
                assert!(high > -15.0, "it does not hop up there: {high}");
            }
        }
    }

    /// A step as high as its hips lies all across: it gets up there, out of a
    /// run too (that is over only once the stick is let go).
    #[test]
    fn the_computer_gets_up_a_step() {
        for brawl in [false, true] {
            for runs in [false, true] {
                let Some(mut w) = world() else { return };
                w.free.brawl = brawl;
                // (the hill's other side: 30 up from x = -250 on)
                stand(&mut w, 0, -450.0, 0.0);
                stand(&mut w, 1, 0.0, 0.0);
                let came = (0..900).any(|k| {
                    w.players[0].life = w.players[0].life_max;
                    let p = &mut w.players[1];
                    (p.ai_level, p.power) = (8, 0);
                    if runs && k == 60 {
                        w.change_state(1, 100, None, Some(false));
                    }
                    run(&mut w, 1, "");
                    w.free_spot(1).x < -280.0
                });
                assert!(came, "{brawl} {runs}: {:?}", w.free_spot(1));
            }
        }
    }

    /// A blow that runs on past its enemy does not leave the fight.
    #[test]
    fn a_lunge_slows_down_past_its_enemy() {
        let wide = |x: f32, z: f32| [x * 2500.0, 0.0, z * 2500.0];
        let floor = [
            [wide(-1.0, -1.0), wide(1.0, 1.0), wide(1.0, -1.0)],
            [wide(-1.0, -1.0), wide(-1.0, 1.0), wide(1.0, 1.0)],
        ];
        let text = "[Statedef 1400]\ntype = S\nmovetype = A\nphysics = N\nvelset = 16, 0\n";
        let far = |foe: f32| {
            let mut w = world()?;
            let g = Ground::read(floor.into_iter(), 1.0).expect("a floor");
            w.free.ground = Some(Arc::new(g));
            w.data[0] = w.data[0].with_states("lunge", text).unwrap();
            stand(&mut w, 0, 0.0, 0.0);
            stand(&mut w, 1, foe, 300.0);
            w.walker_mut(0).ang = 0.0;
            w.players[0].set_facing(1.0);
            w.free.feel.soft = true;
            w.change_state(0, 1400, None, Some(false));
            w.walker_mut(0).pad.dash = 0;
            run(&mut w, 90, "");
            let s = w.free_spot(0);
            Some(libm::hypotf(s.x, s.z))
        };
        let Some(past) = far(50.0) else { return };
        assert!((LUNGE..=SLOWS[1]).contains(&past), "{past}");
        // after one far away it goes all the way
        let long = far(1450.0).unwrap();
        assert!(long > 1300.0, "{long}");
    }

    /// Left standing without control by a throw, it is not left so for good.
    #[test]
    fn nobody_stands_without_control_for_long() {
        let Some(mut w) = world() else { return };
        w.change_state(0, 0, None, Some(false));
        run(&mut w, 30, "");
        assert!(!w.players[0].ctrl);
        run(&mut w, 30, "");
        assert!(w.players[0].ctrl);
    }

    /// Caught in the air and put in a state for the ground that is no hit
    /// (Naruto's 375), it does not go on down through the floor.
    #[test]
    fn who_is_held_does_not_sink() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 60.0, 0.0);
        w.change_state(1, 0, None, Some(false));
        for t in 0..30 {
            let p = &mut w.players[1];
            (p.ctrl, p.state_type) = (false, StateType::A);
            (p.move_type, p.physics) = (MoveType::I, rugen_cns::state::Physics::S);
            p.vel[1] = 7.0;
            run(&mut w, 1, "");
            assert!(w.players[1].pos[1] < 20.0, "{t}: {}", w.players[1].pos[1]);
        }
    }

    #[test]
    fn a_plain_arena_has_the_same_ground() {
        let Some(mut w) = world() else { return };
        w.free.brawl = false;
        stand(&mut w, 0, 200.0, 0.0);
        stand(&mut w, 1, 0.0, 200.0);
        run(&mut w, 60, "R");
        assert!(w.free_spot(0).x < 250.0, "{:?}", w.free_spot(0));
        stand(&mut w, 0, 280.0, 0.0);
        assert_eq!(w.free_spot(0).y, 100.0);
        run(&mut w, 120, "L");
        assert_eq!((w.free_spot(0).y, w.players[0].pos[1]), (0.0, 0.0));
        // nobody flies there
        w.players[0].power = 3000;
        run(&mut w, 3, "t");
        run(&mut w, 12, "");
        run(&mut w, 2, "t");
        assert!(!w.flies(0));
    }

    /// Flying fast into somebody knocks it away, once.
    #[test]
    fn a_flight_into_somebody_knocks_it_away() {
        let Some(mut w) = world() else { return };
        w.players[0].power = 3000;
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 170.0, 0.0);
        run(&mut w, 3, "t");
        run(&mut w, 12, "");
        run(&mut w, 2, "t");
        assert!(w.flies(0));
        w.walker_mut(0).y = 10.0;
        let was = w.free_spot(1).x;
        let life = w.players[1].life;
        run(&mut w, 60, "R");
        let gone = w.free_spot(1).x - was;
        assert!(gone > 50.0 && gone < 130.0, "{gone}");
        assert_eq!(w.players[1].life, life);
    }

    /// A computer up there with nobody to fight comes down.
    #[test]
    fn the_computer_does_not_stay_up() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 200.0, 0.0);
        let p = &mut w.players[1];
        (p.ai_level, p.power) = (8, 3000);
        let b = w.walker_mut(1);
        (b.bout.fly, b.y) = (true, 120.0);
        let long = (0..300).take_while(|_| {
            run(&mut w, 1, "");
            w.flies(1)
        });
        let long = long.count();
        assert!((20..200).contains(&long), "{long}");
    }

    #[test]
    fn heights_count_in_a_blow() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, 235.0, 0.0);
        stand(&mut w, 1, 265.0, 0.0);
        assert_eq!(w.rel_pos(0, 1)[1], -100.0);
        let life = w.players[1].life;
        run(&mut w, 3, "x");
        run(&mut w, 20, "");
        assert_eq!(w.players[1].life, life, "it stands on the hill");
    }

    #[test]
    fn thrown_at_a_wall_it_falls_there() {
        let Some(mut w) = world() else { return };
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 200.0, 0.0);
        w.free_struck(1, 0.0);
        let p = &mut w.players[1];
        p.ghv.fallflag = true;
        w.change_state(1, 5050, None, Some(false));
        let p = &mut w.players[1];
        p.move_type = MoveType::H;
        p.pos[1] = -30.0;
        p.vel = [10.0 * p.facing, -2.0];
        let mut far = 0.0f32;
        for _ in 0..60 {
            run(&mut w, 1, "");
            far = far.max(w.free_spot(1).x);
        }
        assert!(far > 220.0 && far < 250.0, "{far}");
        assert!(w.free_spot(1).x > far - 2.0, "{:?}", w.free_spot(1));
    }

    /// States that throw somebody at a wall wait for `BackEdgeBodyDist` to
    /// get small: where it stops, the end of its line is there.
    #[test]
    fn the_end_of_the_line_is_where_it_stops() {
        for way in [0.0f32, 0.7, 2.0, 3.6, 5.1] {
            let Some(mut w) = world() else { return };
            let u = w.depth_unit();
            stand(&mut w, 0, 0.0, 0.0);
            stand(&mut w, 1, 60.0 * libm::cosf(way), 60.0 * libm::sinf(way));
            w.free_struck(1, way);
            w.change_state(1, 5050, None, Some(false));
            for _ in 0..90 {
                let p = &mut w.players[1];
                (p.move_type, p.state_type) = (MoveType::H, StateType::S);
                p.vel = [14.0 * p.facing, 0.0];
                w.step(&[]);
            }
            let (l, r) = w.free_edges(1);
            let x = w.free_spot(1).x;
            assert!((x - l).min(r - x) < 5.0 * u, "{way}: {l} {x} {r}");
        }
    }

    /// The 2D fight's wall hit knows the ends of the picture only: on a 3D
    /// floor there is nothing there to hit.
    #[test]
    fn no_wall_hit_where_no_wall_is() {
        let hit = |on: bool| {
            let mut w = world()?;
            w.combat.wall_hit = true;
            w.free.on = on;
            let end = w.stage.right_bound / w.local_scale(1) + 50.0;
            w.change_state(1, 5050, None, Some(false));
            let p = &mut w.players[1];
            p.move_type = MoveType::H;
            p.state_type = StateType::A;
            p.pos = [end, p.ground - 80.0];
            p.vel = [30.0 * p.facing, -2.0];
            p.ghv.hitshaketime = 0;
            w.wall_step(1);
            Some(w.arts.get(1).walls)
        };
        let Some(flat) = hit(false) else { return };
        assert_eq!((flat, hit(true)), (1, Some(0)));
    }

    #[test]
    fn two_computers_brawl_the_same_way_twice() {
        let play = || {
            let mut w = world()?;
            for p in &mut w.players {
                (p.ai_level, p.power) = (8, 2000);
            }
            let (mut hurt, mut high) = (false, 0.0f32);
            for _ in 0..1500 {
                w.step(&[]);
                hurt |= w.players.iter().any(|p| p.life < p.life_max);
                for i in 0..2 {
                    let s = w.free_spot(i);
                    high = high.max(s.y);
                    let [l, r, far, near] = w.free_walls();
                    assert!(s.x >= l && s.x <= r && s.z >= far && s.z <= near, "{s:?}");
                }
            }
            assert!(hurt);
            Some(w.deep_checksum())
        };
        assert_eq!(play(), play());
    }
}
