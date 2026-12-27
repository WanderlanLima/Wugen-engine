//! Arena Brawl: a Free Arena ([`crate::free`]) with hills and wilder
//! physics, after BEYOND JUMP's `arena-brawl`.
//!
//! The ground has a height ([`crate::ground`]). A fighter's own y stays what
//! its states know, counted from the floor under it; the floor's height is
//! kept beside it, so its feet are at `y - pos.y`. Flying is standing on a
//! floor that is up in the air: every move for the ground works there.
//!
//! On top: faster walks and runs, longer jumps that steer, big hits that
//! throw twice as far, a blow from above that spikes, walls that bounce
//! back who was thrown at them, and attacks that clash.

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
/// How fast a jump steers (320x240 units a tick).
const STEER: f32 = 1.6;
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
/// The highest anybody flies over the ground.
const CEILING: f32 = 170.0;
/// So far off the floor a second press flies.
const OFF: f32 = 8.0;
/// A fall is a big hit from this share of the jump's speed: thrown so much
/// further and higher.
const BIG: f32 = 0.6;
const LAUNCH: [f32; 2] = [2.0, 1.2];
const SPIKE: f32 = 1.3;
/// Into a wall: from this speed (320x240 units a tick), what is left of it,
/// and up again (of the jump's).
const WALL: f32 = 3.6;
const BOUNCE: f32 = 0.6;
const POP: f32 = 0.5;
/// A jump against a ledge this much over the feet gets up on it.
const CLIMB: f32 = 45.0;
/// Fighters keep this far from a wall.
const BODY: f32 = 8.0;
/// Without a 3D ground: left, right, far, near.
const FLAT: [f32; 4] = [-700.0, 700.0, -500.0, 400.0];
/// No further from the enemy than the camera can show.
const LEASH: f32 = 480.0;
/// The fight stays this near the place it starts at: past it a stage has
/// holes, edges and nothing to see.
const ROUND: f32 = 420.0;
/// The fighters start this much further apart.
const APART: f32 = 1.7;

/// What a fighter does in an Arena Brawl.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bout {
    /// Where it was last seen, and the last place there with ground.
    last: Option<[f32; 2]>,
    safe: Option<[f32; 2]>,
    pub fly: bool,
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
    /// Thrown off a wall since it was hit.
    bounced: bool,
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

    pub(crate) fn brawl_walls(&self) -> [f32; 4] {
        let u = self.depth_unit();
        let [l, r, far, near] = match &self.free.ground {
            Some(g) => g.walls,
            None => FLAT.map(|v| v * u),
        };
        let ([x, z], by) = (self.brawl_home(), ROUND * u);
        [
            l.max(x - by),
            r.min(x + by),
            far.max(z - by),
            near.min(z + by),
        ]
    }

    /// The middle of the fight's ground.
    fn brawl_home(&self) -> [f32; 2] {
        self.free.ground.as_ref().map_or([0.0; 2], |g| g.home)
    }

    /// The ground's height at a place; `None` in a wall.
    pub fn ground_at(&self, at: [f32; 2]) -> Option<f32> {
        if !self.in_brawl() {
            return Some(0.0);
        }
        let [l, r, far, near] = self.brawl_walls();
        if at[0] < l || at[0] > r || at[1] < far || at[1] > near {
            return None;
        }
        let [x, z] = self.brawl_home();
        let (x, z, by) = (at[0] - x, at[1] - z, ROUND * self.depth_unit());
        if x * x + z * z > by * by {
            return None;
        }
        self.free.ground.as_ref().map_or(Some(0.0), |g| g.at(at))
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

    /// The computer: over a wall, or after an enemy that is up there.
    /// Returns whether it jumps.
    pub(crate) fn brawl_cpu(&mut self, i: usize, w: &mut Walker) -> bool {
        let Some(e) = self.nearest_enemy(i) else {
            return false;
        };
        let u = self.depth_unit();
        let feet =
            |j: usize| self.walker(j).y - self.players[j].pos[1].min(0.0) * self.local_scale(j);
        let higher = (feet(e) - feet(i)) / u;
        let p = &self.players[i];
        let airborne = p.state_type == StateType::A;
        let wall = w.bout.blocked > 0;
        w.bout.lift = 0;
        if w.bout.fly {
            w.bout.lift = if wall || higher > 12.0 {
                1
            } else if higher < -12.0 || !self.walker(e).bout.fly {
                -1
            } else {
                0
            };
            return false;
        }
        if !p.ctrl {
            return false;
        }
        let power = self.players[self.power_owner(i)].power;
        let far_up = higher > 50.0 || (wall && w.bout.over > CLIMB * u);
        if airborne {
            // near the top of the jump
            w.bout.want = far_up && power > 200 && p.vel[1] > -1.0;
            return false;
        }
        if wall && w.bout.over > CLIMB * u && power <= 200 && w.keep <= 0 {
            // no power to fly: along the wall for a while
            let side = if self.rng.below(2) == 0 { 1.0 } else { -1.0 };
            let [x, z] = w.stick;
            w.goal = [-z * side, x * side];
            w.keep = 40;
            return false;
        }
        (wall || (higher > 50.0 && self.rng.below(40) == 0)) && p.state_type == StateType::S
    }

    /// Before the states run.
    pub(crate) fn brawl_step(&mut self) {
        if !self.in_brawl() {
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
            let hurt = p.move_type == MoveType::H;
            if !hurt {
                w.bout.bounced = false;
            }
            let fell = std::mem::take(&mut w.bout.fell);
            let want = std::mem::take(&mut w.bout.want);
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
            } else if jumping && (40..200).contains(&p.state_no) {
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
        let mut landed = false;
        if p.move_type == MoveType::I && p.ctrl {
            w.y += match w.bout.lift {
                1 => jump * RISE,
                -1 => -jump * RISE * SINK,
                _ => 0.0,
            };
            landed = w.bout.lift < 0;
        } else if p.move_type == MoveType::A
            && let Some(e) = self.nearest_enemy(i)
            && self.free_dist(i, e) < 160.0 * u
        {
            let to = self.walker(e).y - self.players[e].pos[1].min(0.0) * self.local_scale(e);
            w.y += (to - w.y).clamp(-HOME * u, HOME * u);
        }
        if let Some(f) = floor {
            w.y = w.y.min(f.max(0.0) + CEILING * u);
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

    /// The walk's speed on the floor, or through the air: with it whether
    /// to look like running.
    pub(crate) fn brawl_walk(&self, i: usize, speed: f32) -> (f32, bool) {
        if !self.in_brawl() {
            return (speed, false);
        }
        let b = self.walker(i).bout;
        if !b.fly {
            return (speed * WALK, false);
        }
        let along = b.lift == 0;
        (speed * FLY * if along { FLY_ALONG } else { 1.0 }, along)
    }

    /// A jump goes where the stick points, all the way.
    pub(crate) fn brawl_steer(&mut self, i: usize) {
        let p = &self.players[i];
        if !self.in_brawl()
            || !p.acted
            || !p.ctrl
            || p.state_type != StateType::A
            || p.move_type != MoveType::I
            || p.bind.is_some()
        {
            return;
        }
        let (at, w) = (self.free_spot(i), self.walker(i));
        let by = STEER * self.depth_unit();
        if w.stick != [0.0; 2] {
            self.free_put(i, at.x + w.stick[0] * by, at.z + w.stick[1] * by);
        }
    }

    /// Player `i` moved: walls stop it, a ledge lifts it, and the floor
    /// under it is the one there.
    pub(crate) fn brawl_ground(&mut self, i: usize) {
        if !self.in_brawl() {
            return;
        }
        let u = self.depth_unit();
        let p = &self.players[i];
        let at = self.free_spot(i);
        let now = [at.x, at.z];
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
            self.walker_mut(i).bout.last = Some(now);
            return;
        }
        let mut w = self.walker(i);
        let Some(from) = w.bout.last else {
            w.bout.last = Some(now);
            w.y = self.ground_at(now).unwrap_or(w.y);
            *self.walker_mut(i) = w;
            return;
        };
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
            let [jump, pull] = self.spring(i);
            let p = &mut self.players[i];
            if airborne && !hurt && over <= CLIMB * u && p.move_type == MoveType::I {
                let up = libm::sqrtf(2.0 * pull * (over + 6.0 * u) / s);
                p.vel[1] = p.vel[1].min(-up);
            } else if airborne && hurt && !w.bout.bounced && long >= WALL * u {
                w.bout.bounced = true;
                // off the wall's face
                let (sn, cs) = (libm::sinf(w.ang), libm::cosf(w.ang));
                let flip = |v: f32, on: bool| if on { -v } else { v };
                w.ang = libm::atan2f(flip(sn, hit[1]), flip(cs, hit[0]));
                p.vel[0] *= BOUNCE;
                p.vel[1] = p.vel[1].min(-jump * POP);
                p.hit_pause_time = p.hit_pause_time.max(6);
                let (x, y, f) = (p.pos[0] * s, p.pos[1] * s - 30.0 * u, p.facing);
                *self.walker_mut(i) = w;
                self.spawn_spark(i, false, 3, [x, y], f);
                self.free_spark(i, i);
                self.art_sound(i, 5, 2);
                self.art_shake(12, 180.0, 4.0);
            }
        }
        if let Some(e) = self.nearest_enemy(i) {
            let foe = self.free_spot(e);
            let far = |p: [f32; 2]| {
                let (x, z) = (p[0] - foe.x, p[1] - foe.z);
                libm::sqrtf(x * x + z * z)
            };
            if far(to) > LEASH * u && far(to) > far(from) && self.ground_at(from).is_some() {
                to = from;
                self.free_put(i, to[0], to[1]);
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
    fn thrown_at_a_wall_it_comes_back() {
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
        assert!(w.free_spot(1).x < far - 15.0, "{:?}", w.free_spot(1));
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
