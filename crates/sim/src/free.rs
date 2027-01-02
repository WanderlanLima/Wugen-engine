//! Free Arena: a fight that walks anywhere on a floor. BEYOND JUMP's
//! `arena-free` rules, on Wugen's own footing.
//!
//! The moves stay the 2D ones. Each fighter has a *line*, a direction on the
//! floor it lives along: its x is measured on that line, its moves carry it
//! along that line, and a blow reaches who is ahead on it and not too far to
//! the side. BEYOND turns the whole world about a fighter while its states
//! run; here the distances are measured along the line instead
//! ([`World::rel_pos`]) and what the states moved is turned afterwards
//! ([`World::free_settle`]), which comes to the same.
//!
//! The stick walks on the floor as the camera sees it, so up and down no
//! longer jump and crouch: TAG's button jumps, and with down it crouches.
//! The camera turns slowly to keep the two sides across the screen. What
//! the other buttons do is [`crate::pad`]'s.
//!
//! All of it lives beside the players: off (the default) nothing here runs.
//! A place on the floor is `x` and `z` (toward the camera at yaw 0) in stage
//! units; angles are radians.

use crate::explod::PosType;
use crate::input::Buttons;
use crate::player::{Bind, Player, assert};
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};
use std::f32::consts::PI;
use std::sync::Arc;

/// A blow lands this far to the side of its line, and frightens this far.
/// One that is drawn bigger (an explosion) is as deep as it is wide or high,
/// whichever is less, up to so much.
const HIT_SIDE: f32 = 20.0;
const GUARD_SIDE: f32 = 40.0;
const WIDEST: f32 = 120.0;
/// An attack out of a run or a jump bends toward the enemy by up to this.
const BEND: f32 = PI / 4.0;
/// Under this cosine a fighter keeps the side of the screen it faces.
const SIDE_ON: f32 = 0.17;
/// Two taps up or down this close together step aside, this long and fast.
const TAP: i32 = 14;
const STEP: i32 = 12;
const STEP_SPEED: f32 = 5.0;
/// Walking speed of a fighter without one.
const WALK: f32 = 2.4;
/// The computer: fights closer than this and walks up beyond it; the chance
/// (of 1000 at full level, a tick) of leaving an attack's line; how close to
/// the edge it turns back.
const STANCE: f32 = 110.0;
const DODGE: f32 = 250.0;
const DODGE_NEAR: f32 = 150.0;
const EDGE: f32 = 60.0;
/// The camera at first: tilt down, distance. (BEYOND
/// looks from higher and further; on a phone's low screen that showed
/// nothing but floor.)
const PITCH: f32 = 14.0 * PI / 180.0;
const FAR: f32 = 660.0;
/// BEYOND's own camera ([`Feel::still`]), in a Free Arena and in an Arena
/// Brawl: tilt down, turn, how far and near (it pulls back as far as ours:
/// a phone's buttons take a part of the picture), how fast it pulls back.
const STILL_PITCH: [f32; 2] = [24.0 * PI / 180.0, 35.0 * PI / 180.0];
const STILL_YAW: [f32; 2] = [0.0, PI / 4.0];
const STILL_ZOOM: (f32, f32) = (0.24, 0.38);
const STILL_BACK: f32 = 0.12;
/// The least and the most the player may tilt it to, and the share of the
/// way it turns there a tick.
const TILT: (f32, f32) = (8.0 * PI / 180.0, 60.0 * PI / 180.0);
const STILL_TURN: f32 = 0.35;
/// How far and how near somebody who watches may go.
const WATCH: (f32, f32) = (0.16, 1.1);
/// The most an attack turns to the enemy with [`Feel::soft`].
const SOFT: f32 = PI / 9.0;
/// Ours: steeper to look over a hill, and as far.
const HIGH: [f32; 4] = [22.0, 30.0, 40.0, 55.0];
const WIDE: (f32, f32) = (0.24, 0.4);
/// Who is too far for one picture there is left out of it until it would take
/// only this share of it; the one who is alone is seen from this far, and the
/// camera goes from the one view to the other in so many ticks, slower.
const BACK_IN: f32 = 0.8;
const ALONE: f32 = 0.32;
const PARTS: i32 = 40;
const PART_GLIDE: f32 = 0.5;
/// Two a side: the furthest the camera goes to show the player's enemy, and
/// how much nearer than the middle of the two it stays to the player.
const CLOSE: f32 = 0.32;
const OWN: f32 = 0.4;
/// The computer runs after an enemy further than this, until so near.
const CHASE: [f32; 2] = [280.0, 150.0];
/// How far down the feet may show there: less than elsewhere, a phone has
/// its buttons at the bottom.
const ROOM: f32 = 22.0;
/// Half of what it may show across, and the least a fighter keeps from the
/// edge once the camera is late.
const SIDE: f32 = 106.0;
const LATE: f32 = 124.0;
/// Half a body's width.
const HALF: f32 = 18.0;
/// A super that places its fighters by the screen's middle is a picture made
/// for a camera that stands still (what is drawn may be far from where its
/// fighter is, so nobody is followed): so it does, this many ticks after the
/// last sign of it, this near and with the floor this low.
const SCENE: i32 = 15;
const SCENE_ZOOM: f32 = 0.72;
const SCENE_FLOOR: f32 = 10.0;
/// It turns when the fighters' line leaves the screen's by more than this,
/// a share of the excess a tick, at most so much.
const SLACK: f32 = 22.0 * PI / 180.0;
const TURN_SHARE: f32 = 0.05;
const TURN_MOST: f32 = 1.6 * PI / 180.0;
/// Where the floor under the camera's aim shows, over the ground line.
const LIFT: f32 = -24.0;
/// What the lowest screen shows over and under it, the bars left out.
const ABOVE: f32 = 76.0;
const BELOW: f32 = 34.0;
/// What it still lets by before it moves at once.
const SPARE: f32 = 8.0;
/// However late, it never jumps: this far up or down and across the screen
/// a tick, and this share nearer or further. (A jump and a dash are slower;
/// one who is elsewhere at once is caught up with in a few ticks.)
const GLIDE: [f32; 2] = [4.0, 9.0];
const GLIDE_ZOOM: f32 = 0.06;
/// Who is late past the edge is hurried to, up or down so far a tick. Too
/// much for one picture, and the feet may show this much lower.
const DEEP: f32 = 34.0;
const HURRY: f32 = 8.0;
/// A fighter's height, and how much of the floor under one in the air the
/// view keeps.
const TALL: f32 = 66.0;
const UNDER: f32 = 50.0;

/// A place on the floor and the line through it: what is `d` ahead along it
/// is at `x + d cos, z + d sin`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub z: f32,
    pub ang: f32,
    /// How high the floor under it is.
    pub y: f32,
}

impl Spot {
    /// The floor under `x`, a coordinate along the line.
    pub fn at(&self, x: f32) -> [f32; 2] {
        let d = x - self.x;
        [
            self.x + d * libm::cosf(self.ang),
            self.z + d * libm::sinf(self.ang),
        ]
    }

    /// The same, and the floor's height there.
    pub fn place(&self, x: f32) -> [f32; 3] {
        let [x, z] = self.at(x);
        [x, z, self.y]
    }

    /// A place seen from the line: ahead along it, and to its side.
    pub(crate) fn sees(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        let (dx, dz) = (x - self.x, z - self.z);
        let (s, c) = (libm::sinf(self.ang), libm::cosf(self.ang));
        [dx * c + dz * s, dz * c - dx * s]
    }
}

/// How the player likes an arena to be. It may change in the middle of a
/// fight: a replay keeps each change with its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Feel {
    /// The camera never turns by itself (BEYOND's): the player turns and
    /// tilts it, by so much (radians).
    pub still: bool,
    pub turn: f32,
    pub tilt: f32,
    /// An attack turns to the enemy only a little, and one out of a run, a
    /// dash or flight goes on the way it went.
    pub soft: bool,
    /// What an Arena Brawl allows.
    pub wild: Wild,
}

/// The switches of an Arena Brawl (BEYOND's `toggles`). The default is what
/// it was before there were any: recordings of then play on.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wild {
    pub fly: bool,
    /// Attacks that meet cancel each other.
    pub clash: bool,
    /// Big blows throw far, spike, and walls stop who is thrown.
    pub launch: bool,
    /// Faster walks and runs, higher jumps.
    pub fast: bool,
    /// Blows set the ground on fire, freeze or electrify it
    /// ([`crate::elements`]).
    pub elements: bool,
    /// Things to throw and to break stand about ([`crate::props`]).
    pub props: bool,
}

impl Default for Wild {
    fn default() -> Self {
        Self {
            fly: true,
            clash: true,
            launch: true,
            fast: true,
            elements: false,
            props: false,
        }
    }
}

impl Feel {
    /// The player's finger went so far over the picture (shares of its
    /// height, right and down).
    pub fn drag(&mut self, [x, y]: [f32; 2]) {
        self.turn = wrap(self.turn + x * PI);
        self.tilt = (self.tilt + y * PI / 3.0).clamp(-PI / 3.0, PI / 3.0);
    }

    /// The camera as it was at first.
    pub fn reset(&mut self) {
        (self.turn, self.tilt) = (0.0, 0.0);
    }
}

/// The match's floor, camera included (the stick is read as it sees it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Free {
    pub on: bool,
    /// An Arena Brawl ([`crate::brawl`]), its ground, and whether the
    /// fighters were set on it this round.
    pub brawl: bool,
    pub ground: Option<Arc<crate::ground::Ground>>,
    pub(crate) placed: bool,
    /// The players' buttons are an arena's ([`crate::pad`]), and what the
    /// special ones do, by data slot.
    pub keys: bool,
    pub(crate) skills: Vec<(usize, Arc<crate::skills::Skills>)>,
    /// The ki its files ask for its blows ([`crate::skills::blows`]).
    pub(crate) blows: Vec<(usize, [i32; 3])>,
    /// What the players take along; `None`: [`crate::skills::Build::auto`].
    pub builds: [Option<crate::skills::Build>; 4],
    /// Devices that play it ([`crate::seat`]; 0: this one alone), and what is
    /// known of their players.
    pub(crate) net: usize,
    pub(crate) seats: [crate::seat::Seat; crate::seat::SEATS],
    /// Whose picture this device shows. Nothing of the fight goes by it.
    pub seat: Option<usize>,
    /// Training: used items come back.
    pub again: bool,
    /// The controllers that begin them, and whether one is being asked: power
    /// is no question then.
    pub(crate) doors: Vec<(usize, Arc<crate::skills::Doors>)>,
    pub(crate) rich: bool,
    /// And those that change its form.
    pub(crate) forms: Vec<(usize, Arc<crate::skills::Doors>)>,
    /// The controller at work is one of them.
    pub(crate) at_door: bool,
    /// It waits for a button.
    pub(crate) at_link: bool,
    /// A super's scene: ticks it still counts, and whose it is.
    pub(crate) scene: i32,
    scene_by: usize,
    /// Whose states run now, and its x when they began (stage units).
    base: Option<(usize, f32)>,
    walkers: Vec<Walker>,
    /// By explod and by projectile index.
    fx: Vec<Spot>,
    shots: Vec<Spot>,
    pub cam: Cam,
    pub feel: Feel,
    pub(crate) elements: crate::elements::Elements,
    pub(crate) props: crate::props::Props,
    pub(crate) ruin: crate::ruin::Ruin,
    /// What was said of the fighters' moves, by data slot.
    pub paint: Vec<crate::elements::Paint>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cam {
    pub x: f32,
    pub z: f32,
    pub yaw: f32,
    pub zoom: f32,
    /// How far down the picture is slid to keep everybody in it (stage
    /// units).
    pub up: f32,
    /// The height of the floor it aims at, and how far down it tilts.
    pub y: f32,
    pub pitch: f32,
    placed: bool,
    /// How many are left out of the picture, and ticks since that changed.
    lost: usize,
    parts: i32,
}

impl Default for Cam {
    fn default() -> Self {
        Self {
            x: 0.0,
            z: 0.0,
            yaw: 0.0,
            zoom: 1.0,
            up: 0.0,
            y: 0.0,
            pitch: PITCH,
            placed: false,
            lost: 0,
            parts: 0,
        }
    }
}

impl Cam {
    /// A step of a watcher's camera from here to `to`, `k` of the way.
    pub fn eased(&self, to: &Self, k: f32) -> Self {
        let go = |a: f32, b: f32| a + (b - a) * k;
        Self {
            x: go(self.x, to.x),
            z: go(self.z, to.z),
            yaw: wrap(self.yaw + wrap(to.yaw - self.yaw) * k),
            zoom: go(self.zoom, to.zoom),
            up: go(self.up, to.up),
            y: go(self.y, to.y),
            pitch: go(self.pitch, to.pitch),
            ..*to
        }
    }

    /// See [`World::free_point`].
    fn point(&self, [x, z, y]: [f32; 3], u: f32) -> [f32; 4] {
        let (dx, dz) = (x - self.x, z - self.z);
        let (s, c) = (libm::sinf(self.yaw), libm::cosf(self.yaw));
        let (across, near) = (dx * c + dz * s, dz * c - dx * s);
        let w = 1.0 - near * libm::cosf(self.pitch) / (FAR * u / self.zoom);
        let k = self.zoom / w.max(0.2);
        [
            self.x + across * k,
            LIFT * u + self.up + (near * libm::sinf(self.pitch) - (y - self.y)) * k,
            k,
            near,
        ]
    }

    /// The box those take on screen around the aim: left, right, top, foot
    /// (320x240 units).
    fn frame(&self, who: &[([f32; 3], f32)], u: f32) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for (at, tall) in who {
            let [x, y, k, _] = self.point(*at, u);
            let (x, y) = ((x - self.x) / u, y / u - LIFT);
            b[0] = b[0].min(x - HALF * k);
            b[1] = b[1].max(x + HALF * k);
            b[2] = b[2].min(y - tall / u * k);
            b[3] = b[3].max(y);
        }
        b
    }

    /// Pull back until everybody fits, and slide up or down to them.
    fn fit(
        &mut self,
        who: &[([f32; 3], f32)],
        u: f32,
        [side, over, under]: [f32; 3],
        least: f32,
        by: f32,
    ) {
        while self.zoom > least {
            let [l, r, top, foot] = self.frame(who, u);
            if r - l <= side * 2.0 && foot - top <= over + under {
                break;
            }
            self.zoom = (self.zoom * by).max(least);
        }
        self.slide(who, u, [side, over, under]);
    }

    /// Slide up or down so that they show (the feet before the head).
    fn slide(&mut self, who: &[([f32; 3], f32)], u: f32, [_, over, under]: [f32; 3]) {
        let [.., top, foot] = self.frame(who, u);
        self.up += (0.0f32.max(-over - top)).min(under - foot) * u;
    }

    /// No further from where it `was` than it may go in a tick.
    fn glide(&mut self, was: &Self, u: f32) {
        let up = GLIDE[0] * u;
        self.up = self.up.clamp(was.up - up, was.up + up);
        let y = up / 2.0 / was.zoom;
        self.y = self.y.clamp(was.y - y, was.y + y);
        let most = 1.0 + GLIDE_ZOOM;
        self.zoom = self.zoom.clamp(was.zoom / most, was.zoom * most);
        let (dx, dz) = (self.x - was.x, self.z - was.z);
        let k = if self.parts > 0 { PART_GLIDE } else { 1.0 };
        let (d, most) = (libm::sqrtf(dx * dx + dz * dz), GLIDE[1] * k * u / was.zoom);
        if d > most {
            (self.x, self.z) = (was.x + dx / d * most, was.z + dz / d * most);
        }
    }

    /// Hurry to who is about to be left behind, `main` before the others.
    fn hurry(&mut self, who: &[([f32; 3], f32)], main: usize, u: f32) {
        let up = self.up;
        let deep = [LATE, ABOVE + SPARE, BELOW + DEEP];
        self.slide(who, u, [LATE, ABOVE + SPARE, BELOW + SPARE]);
        self.slide(who, u, deep);
        self.slide(&who[main..][..1], u, deep);
        self.up = self.up.clamp(up - HURRY * u, up + HURRY * u);
    }

    /// Follow at once who is past `side` left or right.
    fn chase(&mut self, who: &[([f32; 3], f32)], u: f32, side: f32) {
        for _ in 0..2 {
            let [l, r, ..] = self.frame(who, u);
            let (l, r) = ((-side - l).max(0.0), (r - side).max(0.0));
            let d = (r - l) * u / self.zoom;
            self.x += d * libm::cosf(self.yaw);
            self.z += d * libm::sinf(self.yaw);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Walker {
    id: i32,
    pub z: f32,
    pub ang: f32,
    /// How high its floor is (stage units), and the rest of a brawl.
    pub y: f32,
    pub bout: crate::brawl::Bout,
    pub pad: crate::pad::Pad,
    pub aim: crate::foes::Aim,
    /// Where the stick points on the floor (length 1, or 0).
    pub stick: [f32; 2],
    crouch: bool,
    /// The attack last looked at and its time then.
    attack: Option<(i32, i32)>,
    /// The last tap up / down (-1, 1), ticks it still counts, the stick's
    /// side now, and the step aside: ticks left and where to.
    tap: i8,
    tap_time: i32,
    side: i8,
    step: i32,
    to: [f32; 2],
    /// The computer: ticks it keeps to `goal`, until the edge matters
    /// again, and until its swerve changes.
    pub keep: i32,
    pub goal: [f32; 2],
    edge: i32,
    swerve: f32,
    swerve_time: i32,
}

impl Free {
    /// The rule on or off.
    pub fn new(on: bool) -> Self {
        Self {
            on,
            keys: on,
            ..Default::default()
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            brawl: self.brawl,
            keys: self.keys,
            ground: self.ground.take(),
            skills: std::mem::take(&mut self.skills),
            blows: std::mem::take(&mut self.blows),
            doors: std::mem::take(&mut self.doors),
            builds: self.builds,
            net: self.net,
            seats: self.seats,
            seat: self.seat,
            again: self.again,
            feel: self.feel,
            paint: std::mem::take(&mut self.paint),
            ..Self::new(self.on)
        };
    }

    pub(crate) fn hash(&self) -> u64 {
        let mut h: u64 = 1;
        let mut mix = |v: f32| {
            h = (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3);
        };
        for w in &self.walkers {
            mix(w.z);
            mix(w.ang);
            mix(w.y);
        }
        for s in &self.shots {
            mix(s.z);
            mix(s.ang);
        }
        mix(self.cam.yaw);
        for k in 0..self.net {
            mix(self.seats[k].yaw());
        }
        h
    }
}

/// `a` within half a turn of 0.
pub(crate) fn wrap(a: f32) -> f32 {
    let t = libm::fmodf(a, 2.0 * PI);
    if t > PI {
        t - 2.0 * PI
    } else if t <= -PI {
        t + 2.0 * PI
    } else {
        t
    }
}

fn unit([x, z]: [f32; 2]) -> [f32; 2] {
    let n = libm::sqrtf(x * x + z * z);
    if n < 1e-4 { [0.0, 0.0] } else { [x / n, z / n] }
}

/// Everybody's x before some states ran.
pub(crate) struct Before {
    xs: Vec<(i32, f32)>,
    fx: usize,
    shots: usize,
}

impl World {
    /// Is this fight on a free floor? (Never on an `[Arena]` stage.)
    pub fn in_free(&self) -> bool {
        let a = &self.stage.arena;
        self.free.on && a.walls && a.stocks == 0 && a.blastzone.is_none()
    }

    pub(crate) fn walker(&self, i: usize) -> Walker {
        let of = |i: usize| {
            let l = self.free.walkers.get(i)?;
            (l.id == self.players.get(i)?.id).then_some(*l)
        };
        let Some(p) = self.players.get(i) else {
            return Walker::default();
        };
        of(i).unwrap_or_else(|| {
            // born this tick: beside its root
            let root = of(p.root).unwrap_or_default();
            Walker {
                id: p.id,
                z: root.z,
                ang: root.ang,
                y: root.y,
                ..Default::default()
            }
        })
    }

    pub(crate) fn walker_mut(&mut self, i: usize) -> &mut Walker {
        let w = self.walker(i);
        let n = self.players.len();
        self.free.walkers.resize(n, Walker::default());
        self.free.walkers[i] = w;
        &mut self.free.walkers[i]
    }

    /// Where player `i` stands and the line it is on (stage units).
    pub fn free_spot(&self, i: usize) -> Spot {
        let w = self.walker(i);
        Spot {
            x: self.players[i].pos[0] * self.local_scale(i),
            z: w.z,
            ang: w.ang,
            y: w.y,
        }
    }

    /// The line of explod `k`, of projectile `k`.
    pub fn free_fx(&self, k: usize) -> Spot {
        self.free.fx.get(k).copied().unwrap_or_default()
    }
    pub fn free_shot(&self, k: usize) -> Spot {
        self.free.shots.get(k).copied().unwrap_or_default()
    }

    /// The way `i` looks, as an angle on the floor.
    pub(crate) fn heading(&self, i: usize) -> f32 {
        let back = self.players[i].facing < 0.0;
        self.walker(i).ang + if back { PI } else { 0.0 }
    }

    /// `j` from `i`: ahead along `i`'s line, and to its side.
    pub(crate) fn free_rel(&self, i: usize, j: usize) -> [f32; 2] {
        let b = self.free_spot(j);
        self.free_spot(i).sees([b.x, b.z])
    }

    /// How far `j` is from `i` (stage units).
    pub fn free_dist(&self, i: usize, j: usize) -> f32 {
        let [a, s] = self.free_rel(i, j);
        libm::sqrtf(a * a + s * s)
    }

    /// The side `i` faces, as seen from a line at angle `ang`.
    fn facing_on(&self, i: usize, ang: f32) -> f32 {
        let f = self.players[i].facing;
        if libm::cosf(self.walker(i).ang - ang) < 0.0 {
            -f
        } else {
            f
        }
    }

    /// How far to its side the attack box `r` (stage units) lands.
    pub(crate) fn free_wide(&self, r: &[f32; 4]) -> f32 {
        let u = self.depth_unit();
        let least = (r[2] - r[0]).abs().min((r[3] - r[1]).abs());
        (least / 2.0).clamp(HIT_SIDE * u, WIDEST * u)
    }

    /// The same for the widest box `a` attacks with now.
    fn free_widest(&self, a: usize) -> f32 {
        let boxes = crate::collision::clsn_world(self, a, 1);
        let widest = boxes.iter().map(|r| self.free_wide(r));
        widest.fold(HIT_SIDE * self.depth_unit(), f32::max)
    }

    /// Do `a`'s blows reach as far to the side as `b` is?
    pub(crate) fn free_meet(&self, a: usize, b: usize) -> bool {
        self.free_rel(a, b)[1].abs() <= self.free_widest(a)
    }
    pub(crate) fn free_threaten(&self, a: usize, b: usize) -> bool {
        let more = (GUARD_SIDE - HIT_SIDE) * self.depth_unit();
        self.free_rel(a, b)[1].abs() <= self.free_widest(a) + more
    }

    /// How much lower `b`'s floor is than `a`'s: what its y grows by, seen
    /// from there.
    pub(crate) fn free_down_to(&self, a: usize, b: usize) -> f32 {
        self.walker(a).y - self.walker(b).y
    }

    /// Where `b` is for the boxes of `a`: its x on `a`'s line, how much
    /// lower its floor is, its side.
    pub(crate) fn free_seen(&self, a: usize, b: usize) -> ([f32; 2], f32) {
        let s = self.free_spot(a);
        (
            [s.x + self.free_rel(a, b)[0], self.free_down_to(a, b)],
            self.facing_on(b, s.ang),
        )
    }

    /// How far to the side of projectile `k`'s way `b` is.
    pub(crate) fn free_shot_side(&self, k: usize, b: usize) -> f32 {
        let at = self.free_spot(b);
        self.free_shot(k).sees([at.x, at.z])[1].abs()
    }

    /// The same for projectile `k`; `None` when `b` is too far to its side.
    pub(crate) fn free_shot_sees(&self, k: usize, b: usize) -> Option<([f32; 2], f32)> {
        let (s, at) = (self.free_shot(k), self.free_spot(b));
        let [ahead, side] = s.sees([at.x, at.z]);
        let boxes = crate::collision::proj_clsn(self, k, 1);
        let widest = boxes.iter().map(|r| self.free_wide(r));
        let widest = widest.fold(HIT_SIDE * self.depth_unit(), f32::max);
        (side.abs() <= widest).then(|| ([s.x + ahead, s.y - at.y], self.facing_on(b, s.ang)))
    }

    /// `g` is about to be hit along a line at `ang`: it takes that line, so
    /// the blow throws it the way it came.
    pub(crate) fn free_struck(&mut self, g: usize, ang: f32) {
        let f = self.facing_on(g, ang);
        let w = self.walker_mut(g);
        w.ang = ang;
        w.bout.struck();
        self.players[g].set_facing(f);
    }
    pub(crate) fn free_line(&self, i: usize) -> f32 {
        self.walker(i).ang
    }

    /// Look along `to`, on the side of the screen that way is on.
    pub(crate) fn face(&mut self, i: usize, to: f32) {
        let k = libm::cosf(to - self.free.cam.yaw);
        let was = self.players[i].facing;
        let f = if k > SIDE_ON {
            1.0
        } else if k < -SIDE_ON {
            -1.0
        } else {
            was
        };
        self.walker_mut(i).ang = wrap(to - if f < 0.0 { PI } else { 0.0 });
        if f != was {
            self.players[i].set_facing(f);
        }
    }

    /// The angle from `i` to `j`.
    pub(crate) fn toward(&self, i: usize, j: usize) -> f32 {
        let (a, b) = (self.free_spot(i), self.free_spot(j));
        libm::atan2f(b.z - a.z, b.x - a.x)
    }

    /// In place of the 2D auto-turn: at rest a fighter looks at its enemy.
    pub(crate) fn free_look(&mut self, i: usize) {
        let Some(e) = self.nearest_enemy(i) else {
            return;
        };
        if self.players[i].asserted(assert::NOAUTOTURN) || self.free_dist(i, e) < 1.0 {
            return;
        }
        let was = self.players[i].facing;
        self.face(i, self.toward(i, e));
        let p = &self.players[i];
        let turn = match p.state_type {
            StateType::S => 5,
            StateType::C => 6,
            _ => return,
        };
        if p.facing != was && p.anim.action != turn {
            self.change_anim(i, turn, None);
        }
    }

    /// Read the stick as the camera sees it and TAG as the jump; what is
    /// left in the buttons is what the fighter's commands get.
    pub(crate) fn free_input(&mut self, i: usize, mut b: Buttons) -> Buttons {
        if !self.in_free() {
            return b;
        }
        if self.cpu_waits(i) {
            b = Buttons::default();
        }
        let ai = self.players[i].ai_level > 0;
        if !ai && self.round.round_state() == 2 {
            self.foes_input(i, &mut b);
        }
        if (self.free.keys || ai) && self.round.round_state() == 2 {
            self.prop_button(i, &mut b);
        }
        let mut w = self.walker(i);
        w.stick = [0.0; 2];
        w.crouch = false;
        if self.round.round_state() != 2 {
            (w.step, w.tap_time) = (0, 0);
            *self.walker_mut(i) = w;
            (b.t, b.f) = (false, false);
            return b;
        }
        let keys = self.free.keys && !ai;
        if keys {
            self.pad_read(i, &mut w, &mut b);
        }
        let yaw = self.free.cam.yaw;
        let axes = |yaw: f32| {
            (
                [libm::cosf(yaw), libm::sinf(yaw)],
                [-libm::sinf(yaw), libm::cosf(yaw)],
            )
        };
        let (right, near) = axes(yaw);
        // (the computer keeps the 2D buttons it knows)
        let (jump, crouch) = if ai {
            (b.u && !b.d, b.d)
        } else if keys {
            (b.t, false)
        } else {
            (b.t && !b.d, b.t && b.d)
        };
        let (jump, crouch) = if !self.in_brawl() {
            (jump || (ai && self.brawl_hops(i, &mut w)), crouch)
        } else if ai {
            let up = self.brawl_cpu(i, &mut w);
            let jump = self.brawl_leaps(i, &mut w, jump);
            (up || (jump && !w.bout.fly), crouch && !w.bout.fly)
        } else if self.brawl_button(i, &mut w, b.t, b.d) {
            // (going down is not walking near)
            b.d &= !b.t || !w.bout.fly;
            (false, false)
        } else {
            (jump, crouch)
        };
        let axis = |plus: bool, minus: bool| f32::from(i8::from(plus) - i8::from(minus));
        let mut across = axis(b.r, b.l);
        let mut along = if ai { 0.0 } else { axis(b.d, b.u) };
        if ai && let Some(to) = self.free_cpu(i, &mut w) {
            across = to[0] * right[0] + to[1] * right[1];
            along = to[0] * near[0] + to[1] * near[1];
            let far = self.nearest_enemy(i).map_or(0.0, |e| self.free_dist(i, e));
            let far = far / self.depth_unit();
            let runs = far > CHASE[0] || (w.pad.run > 0 && far > CHASE[1]);
            w.pad.run = if runs { w.pad.run + 1 } else { 0 };
        } else if ai {
            w.pad.run = 0;
        } else if self.free.is_net() {
            // (as its own camera sees it, turned to the fight's)
            let (r, n) = axes(self.seat_yaw(i));
            let to = [0, 1].map(|k| r[k] * across + n[k] * along);
            across = to[0] * right[0] + to[1] * right[1];
            along = to[0] * near[0] + to[1] * near[1];
        }
        if !crouch && !(keys && w.pad.guard) {
            w.stick = unit([
                right[0] * across + near[0] * along,
                right[1] * across + near[1] * along,
            ]);
        }
        // two taps up or down: a step aside
        let side = if across.abs() > 0.5 || ai || keys || b.t {
            0
        } else {
            along as i8
        };
        w.tap_time = (w.tap_time - 1).max(0);
        if side != 0 && side != w.side {
            let p = &self.players[i];
            let free = p.ctrl && p.state_type == StateType::S;
            if w.tap_time > 0 && w.tap == side && free {
                (w.step, w.to, w.tap_time) = (STEP, w.stick, 0);
            } else {
                (w.tap, w.tap_time) = (side, TAP);
            }
        }
        w.side = side;
        if w.step > 0 {
            w.step -= 1;
            w.stick = w.to;
        }
        if w.pad.dash > 0 {
            w.stick = w.pad.to;
        }
        w.crouch = crouch;
        *self.walker_mut(i) = w;
        b.u = jump;
        // (down stays in the commands: a fireball still needs it)
        // (but no motion is drawn by accident where none is asked for)
        b.d = crouch || (along > 0.5 && !keys);
        // (one that runs is not asked for its own two-tap run as well)
        let across = if keys && w.pad.run > 0 { 0.0 } else { across };
        (b.r, b.l) = (across > 0.3, across < -0.3);
        b.t = false;
        if (keys && w.pad.guard) || w.pad.dash > 0 {
            return b;
        }
        // a run or a jump goes where the stick points
        let p = &self.players[i];
        let runs = (100..=106).contains(&p.state_no) && p.move_type == MoveType::I;
        // (the computer lets go of a run into a wall: it cannot jump out of one)
        if ai && runs && w.bout.stopped() {
            (b.r, b.l) = (false, false);
            return b;
        }
        // (41 is BEYOND JUMP's jump out of a blow)
        let leaps =
            matches!(p.state_no, 40 | 41) || (jump && p.ctrl && p.state_type == StateType::S);
        if w.stick != [0.0; 2] && (runs || leaps) {
            let to = libm::atan2f(w.stick[1], w.stick[0]);
            let ahead = libm::cosf(to - yaw) * p.facing >= -1e-3;
            if ahead || leaps {
                let back = ahead == (p.facing < 0.0);
                self.walker_mut(i).ang = wrap(to - if back { PI } else { 0.0 });
                (b.r, b.l) = (!back, back);
            }
        }
        b
    }

    /// The down key as the hardcoded crouch reads it: only with the jump
    /// button.
    pub(crate) fn free_down(&self, i: usize, db: i32) -> i32 {
        if self.in_free() && !self.walker(i).crouch {
            db.min(0)
        } else {
            db
        }
    }

    /// Is `i` walking on the floor, whatever its forward and back say?
    pub(crate) fn free_walks(&self, i: usize) -> bool {
        self.in_free() && self.walker(i).stick != [0.0; 2]
    }

    /// Before the states run: attacks aim, walking up or down starts.
    pub(crate) fn free_step(&mut self) {
        if !self.in_free() {
            return;
        }
        self.brawl_step();
        self.foes_step();
        self.elements_step();
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.pause_bool || p.hit_pause_time > 0 || p.helper_index > 0 {
                continue;
            }
            self.pad_step(i);
            self.pad_follow(i);
            let p = &self.players[i];
            let (no, time) = (p.state_no, p.state_time);
            let mut w = self.walker(i);
            if p.move_type == MoveType::A {
                let fresh = w.attack.is_none_or(|(n, t)| n != no || time < t);
                w.attack = Some((no, time));
                *self.walker_mut(i) = w;
                let held = self.players[i].bind.is_some();
                if fresh
                    && !held
                    && self.free.scene == 0
                    && let Some(e) = self.nearest_enemy(i)
                    && self.free_dist(i, e) > 1.0
                {
                    // a super finds its enemy; the rest bend that way
                    let (to, now) = (self.toward(i, e), self.heading(i));
                    let turns =
                        (3000..4000).contains(&no) || w.bout.fly || w.pad.dash > 0 || w.pad.run > 0;
                    // (as the player asked: see [`Feel::soft`])
                    let soft = self.soft(i);
                    let most = match (soft, turns) {
                        (true, true) if !(3000..4000).contains(&no) => 0.0,
                        (true, _) => SOFT,
                        (false, true) => PI,
                        (false, false) => BEND,
                    };
                    let d = wrap(to - now);
                    if d.abs() <= most {
                        self.face(i, to);
                    } else if d.abs() < PI / 2.0 {
                        self.face(i, now + d.signum() * most);
                    }
                    if soft {
                        self.walker_mut(i).pad.lunge_time = 0;
                    } else {
                        self.pad_lunge(i, e);
                    }
                }
                continue;
            }
            w.attack = None;
            *self.walker_mut(i) = w;
            let p = &self.players[i];
            if p.ctrl
                && p.alive()
                && no == 0
                && p.state_type == StateType::S
                && w.stick != [0.0; 2]
                && !p.asserted(assert::NOWALK)
            {
                self.change_state(i, 20, None, None);
            }
        }
    }

    pub(crate) fn free_before(&mut self, i: usize) -> Before {
        self.free.base = Some((i, self.free_spot(i).x));
        Before {
            xs: self.players.iter().map(|p| (p.id, p.pos[0])).collect(),
            fx: self.explods.len(),
            shots: self.projs.len(),
        }
    }

    /// Player `i`'s states ran as if its line were the x axis: turn what
    /// they moved, and what they made, onto the line.
    pub(crate) fn free_settle(&mut self, i: usize, was: &Before) {
        let base = self.free.base.take();
        let k = self.local_scale(i);
        let (id, mut x0) = was.xs.get(i).copied().unwrap_or((0, 0.0));
        // (a scene may have put it on another line)
        if let Some((_, x)) = base.filter(|b| b.0 == i)
            && (x - x0 * k).abs() > 1e-3
        {
            x0 = x / k;
        }
        let me = self.walker(i);
        let line = Spot {
            x: if id == self.players[i].id {
                x0 * k
            } else {
                self.players[i].pos[0] * k
            },
            z: me.z,
            ang: me.ang,
            y: me.y,
        };
        let pace = self.brawl_pace(i);
        if pace != 1.0 && id == self.players[i].id && self.players[i].bind.is_none() {
            let p = &mut self.players[i];
            p.pos[0] = x0 + (p.pos[0] - x0) * pace;
        }
        for j in 0..self.players.len().min(was.xs.len()) {
            let p = &self.players[j];
            if p.removed || was.xs[j].0 != p.id || (p.pos[0] == was.xs[j].1 && p.bind.is_none()) {
                continue;
            }
            if let Some(b) = p.bind {
                if j == i {
                    self.free_bound(j, b);
                }
                continue;
            }
            let s = self.local_scale(j);
            let [x, z] = line.at(self.players[j].pos[0] * s);
            self.free_put(j, x, z);
        }
        // walking: straight where the stick points, at the walk's own speed
        let walk = |w: &World, name: &str| {
            let speed = w.data[w.players[i].data].konst(name).unwrap_or(0.0).abs() * k;
            if speed > 0.0 {
                speed
            } else {
                WALK * w.depth_unit()
            }
        };
        let fast = walk(self, "velocity.walk.fwd.x");
        let flew = self.brawl_glide(i, [line.x, line.z], fast);
        let p = &self.players[i];
        if !flew
            && p.state_no == 20
            && p.helper_index == 0
            && p.acted
            && p.bind.is_none()
            && me.stick != [0.0; 2]
            && !p.pause_bool
        {
            let ahead =
                libm::cosf(libm::atan2f(me.stick[1], me.stick[0]) - self.heading(i)) > -0.35;
            let data = self.data[p.data].clone();
            let mut speed = if ahead {
                fast
            } else {
                walk(self, "velocity.walk.back.x")
            };
            if me.step > 0 {
                speed = speed.max(STEP_SPEED * self.depth_unit());
            }
            let runs = me.pad.dash > 0 || me.pad.run > 0;
            let speed = if me.pad.dash > 0 {
                crate::pad::DASH_SPEED * self.depth_unit()
            } else if runs {
                self.brawl_run(walk(self, "velocity.run.fwd.x"), fast)
            } else {
                self.brawl_walk(speed)
            };
            let (x, z) = (line.x + me.stick[0] * speed, line.z + me.stick[1] * speed);
            self.free_put(i, x, z);
            let anim = if ahead || runs { 20 } else { 21 };
            if runs {
                // it looks where it goes
                self.face(i, libm::atan2f(me.stick[1], me.stick[0]));
            }
            let t = if me.pad.dash > 0 {
                crate::pad::DASH - me.pad.dash
            } else {
                me.pad.run
            };
            if runs && self.pose(i, 100, t) {
            } else if self.players[i].anim.action != anim && data.air.get(anim).is_some() {
                self.change_anim(i, anim, None);
            }
        }
        self.brawl_steer(i, [line.x, line.z]);
        self.pad_carry(i);
        self.elements_slip(i, [line.x, line.z]);
        // what it made starts on its line, or on its enemy's place
        let enemy = self.nearest_enemy(i).map(|e| Spot {
            ang: line.ang,
            ..self.free_spot(e)
        });
        self.free.fx.resize(was.fx.min(self.explods.len()), line);
        for e in self.explods.iter().skip(self.free.fx.len()) {
            let there = e.postype == PosType::P2;
            self.free.fx.push(enemy.filter(|_| there).unwrap_or(line));
        }
        self.free.shots.resize(was.shots, line);
        self.free.shots.resize(self.projs.len(), line);
    }

    /// Stand `j` at a place on the floor.
    pub(crate) fn free_put(&mut self, j: usize, x: f32, z: f32) {
        self.walker_mut(j).z = z;
        let s = self.local_scale(j);
        let p = &mut self.players[j];
        let d = x / s - p.pos[0];
        p.pos[0] += d;
        p.old_pos[0] += d;
    }

    /// Held by another: at its place on the other's line.
    pub(crate) fn free_bound(&mut self, j: usize, b: Bind) {
        let Some(o) = self.player_by_id(b.to) else {
            return;
        };
        let at = self.free_spot(o);
        let ahead = b.pos[0] * self.local_scale(j) * self.players[o].facing;
        let [x, z] = at.at(at.x + ahead);
        self.walker_mut(j).ang = at.ang;
        self.free_put(j, x, z);
    }

    /// Helper `h` was just made by `i` at a place on `i`'s line, or its
    /// enemy's.
    pub(crate) fn free_born(&mut self, h: usize, i: usize, pt: PosType) {
        if !self.in_free() {
            return;
        }
        let mut line = self.free_spot(i);
        if pt == PosType::P2
            && let Some(e) = self.nearest_enemy(i)
        {
            line = Spot {
                ang: line.ang,
                ..self.free_spot(e)
            };
        }
        let [x, z] = line.at(self.players[h].pos[0] * self.local_scale(h));
        *self.walker_mut(h) = Walker {
            id: self.players[h].id,
            ang: line.ang,
            y: line.y,
            ..Default::default()
        };
        self.free_put(h, x, z);
    }

    /// The spark just made by `c` shows on `g`, whom it hit.
    pub(crate) fn free_spark(&mut self, c: usize, g: usize) {
        if self.in_free() {
            // (its y is counted from the floor of who hit)
            let Spot { ang, y, .. } = self.free_spot(c);
            let at = self.free_spot(g);
            self.free
                .fx
                .resize(self.explods.len(), Spot { ang, y, ..at });
        }
    }

    /// Explods that follow somebody are on its line; any made outside the
    /// states are on their owner's.
    pub(crate) fn free_follow(&mut self) {
        if !self.in_free() {
            return;
        }
        for k in 0..self.explods.len() {
            let e = &self.explods[k];
            let on = if k >= self.free.fx.len() {
                Some(e.owner)
            } else if e.bindtime != 0 {
                self.player_by_id(e.bind_id)
            } else {
                None
            };
            if let Some(s) = on
                .filter(|&i| i < self.players.len())
                .map(|i| self.free_spot(i))
            {
                if k >= self.free.fx.len() {
                    self.free.fx.push(s);
                } else {
                    self.free.fx[k] = s;
                }
            }
        }
    }

    /// Explods and projectiles that ended leave the lists.
    pub(crate) fn free_drop_fx(&mut self) {
        let mut gone = self.explods.iter().map(|e| e.removed);
        self.free.fx.retain(|_| !gone.next().unwrap_or(false));
    }
    pub(crate) fn free_drop_shots(&mut self) {
        let mut gone = self.projs.iter().map(|p| p.removed);
        self.free.shots.retain(|_| !gone.next().unwrap_or(false));
    }

    /// The first and last places there are: left and right (stage units),
    /// then far and near ([`World::ground_at`] knows which of them are open).
    pub fn free_walls(&self) -> [f32; 4] {
        self.brawl_walls()
    }

    pub(crate) fn free_bounds(&mut self, i: usize) {
        let [.., far, near] = self.free_walls();
        let z = self.walker(i).z;
        if self.players[i].player_type {
            self.walker_mut(i).z = z.clamp(far, near);
        }
        self.brawl_ground(i);
    }

    /// Bodies are round on the floor and share the push.
    pub(crate) fn free_push(&mut self) {
        let n = self.players.len();
        let solid = |p: &Player| !p.removed && p.player_type && p.player_push && !p.standby;
        for a in 0..n {
            for b in (a + 1)..n {
                let (p, q) = (&self.players[a], &self.players[b]);
                if !solid(p)
                    || !solid(q)
                    || p.team == q.team
                    || p.bind.is_some()
                    || q.bind.is_some()
                {
                    continue;
                }
                let (sa, sb) = (self.local_scale(a), self.local_scale(b));
                // one over the other's head passes
                let (ya, yb) = (p.pos[1] * sa, q.pos[1] * sb + self.free_down_to(a, b));
                let tall = |i: usize, s: f32| {
                    let d = &self.data[self.players[i].data];
                    d.konst("size.height").unwrap_or(60.0).abs() * s
                };
                if ya - tall(a, sa) > yb || yb - tall(b, sb) > ya {
                    continue;
                }
                let round = |i: usize, s: f32| {
                    let (f, b) = self.player_width(i);
                    (f + b) / 2.0 * s
                };
                let near = round(a, sa) + round(b, sb);
                let (at, to) = (self.free_spot(a), self.free_spot(b));
                let d = self.free_dist(a, b);
                if d >= near {
                    continue;
                }
                // (one inside the other: apart along the first one's line)
                let way = if d > 0.01 {
                    unit([to.x - at.x, to.z - at.z])
                } else {
                    let h = self.heading(a);
                    [libm::cosf(h), libm::sinf(h)]
                };
                let over = near - d;
                let half = over / 2.0;
                (self.players[a].pushed, self.players[b].pushed) = (true, true);
                self.free_put(b, to.x + way[0] * half, to.z + way[1] * half);
                self.screen_bound(b);
                // what a wall gave back goes to the other
                let left = near - self.free_dist(a, b);
                self.free_put(a, at.x - way[0] * left, at.z - way[1] * left);
                self.screen_bound(a);
                let left = near - self.free_dist(a, b);
                if left > 0.01 {
                    let to = self.free_spot(b);
                    self.free_put(b, to.x + way[0] * left, to.z + way[1] * left);
                    self.screen_bound(b);
                }
            }
        }
    }

    /// Where the computer walks (`None`: it fights, with its own buttons).
    fn free_cpu(&mut self, i: usize, w: &mut Walker) -> Option<[f32; 2]> {
        let e = self.nearest_enemy(i)?;
        let u = self.depth_unit();
        let (at, to) = (self.free_spot(i), self.free_spot(e));
        let d = [to.x - at.x, to.z - at.z];
        let far = self.free_dist(i, e) / u;
        let p = &self.players[i];
        let level = p.ai_level as f32 / 8.0;
        let free = p.ctrl && p.move_type != MoveType::A;
        let attacked = self.players[e].move_type == MoveType::A && self.free_threaten(e, i);
        w.edge = (w.edge - 1).max(0);
        if free && attacked && w.keep <= 0 && far < DODGE_NEAR {
            // (the same odds whatever the tick the attack is seen on)
            if (self.rng.below(1000) as f32) < DODGE * level / 4.0 {
                let [x, z] = unit(d);
                let s = if self.free_rel(e, i)[1] < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                // away from the attack's own line
                let h = self.walker(e).ang;
                let side = [-libm::sinf(h) * s, libm::cosf(h) * s];
                w.goal = unit([side[0] - x * 0.2, side[1] - z * 0.2]);
                w.keep = 12 + self.rng.below(11) as i32;
            }
        }
        let [left, right, back, front] = self.free_walls();
        let wall = (at.x - left)
            .min(right - at.x)
            .min(at.z - back)
            .min(front - at.z);
        if free
            && w.keep <= 0
            && w.edge == 0
            && wall < EDGE * u
            && (self.rng.below(1000) as f32) < 120.0 * level
        {
            let mid = unit([(left + right) / 2.0 - at.x, (back + front) / 2.0 - at.z]);
            let [x, z] = unit(d);
            w.goal = unit([mid[0] * 0.75 + x * 0.25, mid[1] * 0.75 + z * 0.25]);
            w.keep = 14 + self.rng.below(11) as i32;
            w.edge = 60;
        }
        if w.keep > 0 {
            w.keep -= 1;
            return Some(w.goal);
        }
        if self.cpu_waits(i) {
            let [x, z] = unit(d);
            return Some(if far < STANCE * 1.2 {
                [-x, -z]
            } else {
                [0.0; 2]
            });
        }
        if far <= STANCE {
            return None;
        }
        if self.brawl_stuck(i, w) {
            return Some(w.goal);
        }
        if let Some(to) = self.prop_goal(i, e) {
            return Some(to);
        }
        if let Some(to) = self.brawl_way(i, e, w) {
            return Some(to);
        }
        w.swerve_time -= 1;
        if w.swerve_time <= 0 {
            w.swerve = (self.rng.below(111) as f32 - 55.0) * PI / 180.0;
            w.swerve_time = 40 + self.rng.below(53) as i32;
        }
        let mut to = libm::atan2f(d[1], d[0]);
        if far > STANCE * 1.8 {
            to += w.swerve;
        }
        Some([libm::cosf(to), libm::sinf(to)])
    }

    /// The camera's middle as `i` sees it: an x on its own line. A super
    /// puts its fighter at so much from the middle of the screen, and the
    /// line may run any way across it.
    pub fn eye_x(&self, i: usize) -> f32 {
        if !self.in_free() {
            return self.cam_x;
        }
        let mut s = self.free_spot(i);
        if let Some((_, x)) = self.free.base.filter(|b| b.0 == i) {
            s.x = x;
        }
        s.x + s.sees([self.free.cam.x, self.free.cam.z])[0]
    }

    /// How far `i` can go along its line (stage units), as
    /// [`World::play_bounds`].
    pub(crate) fn line_bounds(&self, i: usize) -> (f32, f32) {
        if !self.in_free() {
            return self.play_bounds();
        }
        let [l, r, far, near] = self.free_walls();
        let s = self.free_spot(i);
        let (sn, cs) = (libm::sinf(s.ang), libm::cosf(s.ang));
        let (mut lo, mut hi) = (-1e5f32, 1e5f32);
        for (at, by, a, b) in [(s.x, cs, l, r), (s.z, sn, far, near)] {
            if by.abs() > 1e-3 {
                let (p, q) = ((a - at) / by, (b - at) / by);
                (lo, hi) = (lo.max(p.min(q)), hi.min(p.max(q)));
            }
        }
        (s.x + lo.min(0.0), s.x + hi.max(0.0))
    }

    /// `i` places itself by the middle of the screen, or asks the camera not
    /// to follow: a scene of its own
    /// making, which the camera watches from where it is.
    pub(crate) fn free_scene(&mut self, i: usize) {
        if !self.in_free() || self.round.round_state() != 2 || !self.foes_near(i) {
            return;
        }
        let p = &self.players[i];
        let acts = p.move_type == MoveType::A || p.state_owner != p.data;
        if p.helper_index > 0 || !acts {
            return;
        }
        if p.move_type == MoveType::A || self.free.scene == 0 {
            self.free.scene_by = i;
        }
        self.free.scene = SCENE;
    }

    /// How far it is to the edges, along `i`'s line. A fighter is held by
    /// the floor's walls; what it throws is over once out of the picture
    /// (many a move waits for that, its fighter hidden meanwhile), and so is
    /// a fighter that lets go of the screen (`ScreenBound` off) to run out of
    /// it.
    pub(crate) fn free_edges(&self, i: usize) -> (f32, f32) {
        let (l, r) = self.brawl_edges(i, self.line_bounds(i));
        let p = &self.players[i];
        if !self.in_free() || (p.helper_index == 0 && p.screen_bound) {
            return (l, r);
        }
        // (a fighter that leaves would take the camera along and never be out
        // of its picture: a 2D camera stays with the opponent)
        let foe = (p.helper_index == 0)
            .then(|| self.nearest_enemy(i))
            .flatten();
        let (mid, half) = if let Some(e) = foe {
            let (s, at) = (self.free_spot(i), self.free_spot(e));
            (s.x + s.sees([at.x, at.z])[0], self.stage.width / 2.0)
        } else {
            let half = self.stage.width / 2.0 / self.free.cam.zoom.max(0.05);
            (self.eye_x(i), half)
        };
        (l.max(mid - half), r.min(mid + half))
    }

    /// `i` is about to place itself by the middle of the screen while it
    /// holds its enemy in a scene (or is held in one): both then stand on
    /// the picture's own plane, as the scene was drawn, whichever way their
    /// lines ran before.
    pub(crate) fn free_onto_screen(&mut self, i: usize) {
        if !self.in_free() || self.free.scene == 0 {
            return;
        }
        let p = &self.players[i];
        let (own, team) = (p.data, p.team);
        let holds = self
            .players
            .iter()
            .any(|o| !o.removed && o.helper_index == 0 && o.team != team && o.state_owner == own);
        if !holds && p.state_owner == own {
            return;
        }
        let cam = self.free.cam;
        let y = self.walker(self.free.scene_by).y;
        let w = self.walker_mut(i);
        let turned = libm::cosf(w.ang - cam.yaw) < 0.0;
        w.ang = wrap(cam.yaw + if turned { PI } else { 0.0 });
        w.z = cam.z;
        w.y = y;
        if let Some(b) = self.free.base.as_mut().filter(|b| b.0 == i) {
            b.1 = cam.x;
        } else {
            self.free_put(i, cam.x, cam.z);
        }
    }

    /// The camera frames the fighters and turns to keep them side by side.
    /// It takes its time, but nobody leaves the picture: what the eased
    /// view would cut off, it follows at once.
    pub(crate) fn free_camera(&mut self) {
        // (`ScreenBound` with `movecamera = 0, 0`: nor does that ask to be
        // followed)
        for i in 0..self.players.len() {
            let p = &self.players[i];
            let there = !p.removed && !p.standby && p.helper_index == 0 && p.player_type;
            if there && self.foes_shown(i) && !p.move_camera[0] && !p.screen_bound {
                self.free_scene(i);
            }
        }
        let scene = self.free.scene > 0;
        self.free.scene = (self.free.scene - 1).max(0);
        let cam = self.camera_next(self.free.cam, None, &self.free.feel, scene);
        self.free.cam = cam;
        (self.cam_x, self.cam_y, self.cam_zoom) = (cam.x, 0.0, 1.0);
    }

    /// The next place of a camera: the fight's own, or that of who plays `me`.
    pub(crate) fn camera_next(
        &self,
        start: Cam,
        me: Option<usize>,
        feel: &Feel,
        scene: bool,
    ) -> Cam {
        let u = self.depth_unit();
        let all = |w: &World, hidden: bool| -> Vec<usize> {
            (0..w.players.len())
                .filter(|&i| {
                    let p = &w.players[i];
                    !p.removed
                        && !p.standby
                        && p.helper_index == 0
                        && p.player_type
                        && w.foes_shown(i)
                        && (hidden || !p.asserted(assert::INVISIBLE))
                })
                .collect()
        };
        let mut who = all(self, false);
        if who.is_empty() {
            who = all(self, true);
        }
        // (two a side: the player and the enemy it is at, no more)
        let main = self.followed(&who, me);
        let duo = self.foes_picture(&mut who, main);
        let mut cam = start;
        // (a super or a pause is watched from where it began)
        let still =
            scene || ((self.supertime > 0 || self.pausetime > 0) && (!duo || self.pause_near(me)));
        let kind = usize::from(self.in_brawl());
        let first = if self.free_team() || me.is_some() {
            self.followed(&who, me)
        } else {
            0
        };
        if feel.still {
            let off = wrap(STILL_YAW[kind] + feel.turn - cam.yaw);
            let k = if cam.placed { STILL_TURN } else { 1.0 };
            cam.yaw = wrap(cam.yaw + off * k);
        } else if let (Some(&a), false) = (who.get(first), still || cam.lost > 0)
            && let Some(b) = self.nearest_enemy(a)
            && self.free_dist(a, b) > 40.0 * u
        {
            // the line between them, folded onto the screen's
            let mut off = wrap(self.toward(a, b) - cam.yaw);
            if off.abs() > PI / 2.0 {
                off = wrap(off - PI);
            }
            // (two a side the enemy changes: it turns later, and calmly)
            let (slack, most) = if duo {
                (SLACK * 1.8, TURN_MOST * 0.5)
            } else {
                (SLACK, TURN_MOST)
            };
            let over = off.abs() - slack;
            if over > 0.0 {
                cam.yaw = wrap(cam.yaw + off.signum() * (over * TURN_SHARE).min(most));
            }
        }
        let (s, c) = (libm::sinf(cam.yaw), libm::cosf(cam.yaw));
        // everybody's feet and height
        let mut seen: Vec<([f32; 3], f32)> = who
            .iter()
            .map(|&i| {
                let (at, k) = (self.free_spot(i), self.local_scale(i));
                let own = self.data[self.players[i].data].konst("size.height");
                let tall = (own.unwrap_or(60.0).abs() * k * 1.1).clamp(TALL * u, TALL * 2.0 * u);
                (
                    [
                        at.x,
                        at.z,
                        self.walker(i).y - self.players[i].pos[1].min(0.0) * k,
                    ],
                    tall,
                )
            })
            .collect();
        cam.parts = (cam.parts - 1).max(0);
        let whole = who.len();
        let least = if duo {
            CLOSE
        } else if feel.still {
            STILL_ZOOM.0
        } else {
            WIDE.0
        };
        let shows = self.fit_in(&who, &seen, &cam, least, me);
        let mut k = shows.iter();
        who.retain(|_| *k.next().unwrap_or(&true));
        let mut k = shows.iter();
        seen.retain(|_| *k.next().unwrap_or(&true));
        if cam.lost != whole - who.len() {
            (cam.lost, cam.parts) = (whole - who.len(), PARTS);
        }
        if scene {
            let was = cam;
            let floor = self.walker(self.free.scene_by).y;
            cam.zoom += (SCENE_ZOOM - cam.zoom) * 0.2;
            cam.up += (SCENE_FLOOR * u - cam.up) * 0.2;
            cam.y += (floor - cam.y) * 0.2;
            // (who is no part of it and goes about still shows)
            let own = self.players[self.free.scene_by].data;
            for (&i, one) in who.iter().zip(&seen) {
                let p = &self.players[i];
                let apart = i != self.free.scene_by && p.state_owner == p.data && p.data != own;
                // (one in a jump has no control and is as free)
                if apart && (p.ctrl || p.move_type == MoveType::I) {
                    let one = std::slice::from_ref(one);
                    let eased = (cam.up - was.up).abs().max(GLIDE[0] * u);
                    cam.chase(one, u, LATE);
                    let (dx, dz) = (cam.x - was.x, cam.z - was.z);
                    let most = HURRY * u / cam.zoom / libm::sqrtf(dx * dx + dz * dz).max(0.001);
                    if most < 1.0 {
                        (cam.x, cam.z) = (was.x + dx * most, was.z + dz * most);
                    }
                    cam.slide(one, u, [LATE, ABOVE + SPARE, BELOW + SPARE]);
                    cam.up = cam.up.clamp(was.up - eased, was.up + eased);
                    cam.hurry(one, 0, u);
                }
            }
        } else if !seen.is_empty() {
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            let mut low = f32::MAX;
            for (&i, ([x, z, feet], _)) in who.iter().zip(&seen) {
                for (k, v) in [x * c + z * s, z * c - x * s].into_iter().enumerate() {
                    (lo[k], hi[k]) = (lo[k].min(v), hi[k].max(v));
                }
                // (of the floor under one in the air a bit is enough)
                let floor = self.walker(i).y - self.flight(i);
                low = low.min(floor.max(feet - UNDER * u));
            }
            let mut mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            if duo && let Some(([x, z, _], _)) = seen.get(self.followed(&who, me)) {
                // (nearer to the player than to its enemy)
                let own = [x * c + z * s, z * c - x * s];
                mid = [0, 1].map(|k| mid[k] + (own[k] - mid[k]) * OWN);
            }
            let to = [mid[0] * c - mid[1] * s, mid[0] * s + mid[1] * c];
            let (pitch, range) = if feel.still {
                let tilt = (STILL_PITCH[kind] + feel.tilt).clamp(TILT.0, TILT.1);
                (tilt, STILL_ZOOM)
            } else {
                (self.over_hills(&who, [s, c], cam.zoom), WIDE)
            };
            let range = if duo { (least, range.1) } else { range };
            let near = if who.len() == 1 && whole > 1 && !duo {
                range.1.min(ALONE)
            } else {
                range.1
            };
            let mut best = Cam {
                x: to[0],
                z: to[1],
                pitch,
                y: low,
                zoom: near,
                up: 0.0,
                ..cam
            };
            best.fit(&seen, u, [SIDE, ABOVE, ROOM], range.0, 0.96);
            if cam.placed {
                cam.x += (best.x - cam.x) * 0.2;
                cam.z += (best.z - cam.z) * 0.12;
                let back = if feel.still { STILL_BACK } else { 0.18 };
                let k = if best.zoom > cam.zoom { 0.05 } else { back };
                cam.zoom += (best.zoom - cam.zoom) * k;
                cam.up += (best.up - cam.up) * 0.2;
                cam.y += (best.y - cam.y) * 0.1;
                let k = if feel.still { STILL_TURN } else { 0.05 };
                cam.pitch += (best.pitch - cam.pitch) * k;
            } else {
                (cam, cam.placed) = (best, true);
            }
            let late = [LATE, ABOVE + SPARE, ROOM + SPARE];
            cam.fit(&seen, u, late, range.0, 0.985);
            cam.chase(&seen, u, LATE);
            // too much for one picture: the player first
            let main = self.followed(&who, me);
            cam.slide(&seen[main..][..1], u, late);
            let was = start;
            if was.placed {
                cam.glide(&was, u);
                // (nobody is left behind for it, the player least of all)
                cam.hurry(&seen, main, u);
            }
        }
        cam
    }

    /// Whom the camera follows: the player, else the first there is.
    fn followed(&self, who: &[usize], me: Option<usize>) -> usize {
        let own = who
            .iter()
            .position(|&i| me.map_or(self.players[i].ai_level == 0, |me| i == me));
        // (or its partner, once it is down)
        own.or_else(|| {
            let side = match me.and_then(|me| self.players.get(me)) {
                Some(p) => p.team,
                None => self.foes_side()?,
            };
            who.iter().position(|&i| self.players[i].team == side)
        })
        .unwrap_or(0)
    }

    /// Who of `who` (`seen`: their feet and height) shows in one picture with
    /// the one that is followed, the nearest first, from as far as `least`.
    fn fit_in(
        &self,
        who: &[usize],
        seen: &[([f32; 3], f32)],
        cam: &Cam,
        least: f32,
        me: Option<usize>,
    ) -> Vec<bool> {
        let u = self.depth_unit();
        let main = self.followed(who, me);
        let mut shows = vec![false; who.len()];
        if who.is_empty() {
            return shows;
        }
        shows[main] = true;
        let mut rest: Vec<usize> = (0..who.len()).filter(|&k| k != main).collect();
        // (the one it fights comes before all others)
        let foe = self.free_foe(who[main]);
        let far = |k: usize| {
            if foe == Some(who[k]) {
                -1.0
            } else {
                self.free_dist(who[main], who[k])
            }
        };
        rest.sort_by(|&a, &b| far(a).total_cmp(&far(b)));
        let share = if cam.lost > 0 { BACK_IN } else { 1.0 };
        for k in rest {
            shows[k] = true;
            let all: Vec<_> = (0..who.len())
                .filter(|&k| shows[k])
                .map(|k| seen[k])
                .collect();
            let mid = |f: fn(&[f32; 3]) -> f32| {
                let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(lo, hi), (at, _)| {
                    (lo.min(f(at)), hi.max(f(at)))
                });
                (lo + hi) / 2.0
            };
            let from = Cam {
                x: mid(|p| p[0]),
                z: mid(|p| p[1]),
                zoom: least,
                ..*cam
            };
            let [l, r, top, foot] = from.frame(&all, u);
            if r - l > SIDE * 2.0 * share || foot - top > (ABOVE + ROOM) * share {
                shows[k] = false;
                break;
            }
        }
        shows
    }

    /// The fighter an arena's camera stays with; the others may be out of the
    /// picture.
    pub fn free_main(&self) -> Option<usize> {
        self.main_of(self.free.seat)
    }

    /// The same by the fight's own camera (`None`), or the one of who plays
    /// `me`.
    pub(crate) fn main_of(&self, me: Option<usize>) -> Option<usize> {
        let who: Vec<usize> = (0..self.players.len())
            .filter(|&i| {
                let p = &self.players[i];
                !p.removed
                    && !p.standby
                    && p.helper_index == 0
                    && p.player_type
                    && self.foes_shown(i)
            })
            .collect();
        who.get(self.followed(&who, me)).copied()
    }

    #[cfg(test)]
    pub(crate) fn free_shown(&self) -> Vec<usize> {
        (0..self.players.len() - self.free.cam.lost).collect()
    }

    /// How steep the camera looks so that no hill hides the fighters.
    fn over_hills(&self, who: &[usize], [s, c]: [f32; 2], zoom: f32) -> f32 {
        let u = self.depth_unit();
        let far = FAR * u / zoom;
        let clear = |tilt: f32| {
            who.iter().all(|&i| {
                let at = self.free_spot(i);
                (1..=16).all(|k| {
                    let d = far * k as f32 / 16.0;
                    let y = self.ground_at([at.x - s * d, at.z + c * d]);
                    y.is_none_or(|y| y <= at.y + 30.0 * u + d * libm::tanf(tilt))
                })
            })
        };
        let tilts = HIGH.map(|d| d * PI / 180.0);
        tilts.into_iter().find(|t| clear(*t)).unwrap_or(tilts[3])
    }

    /// Where the floor at `x`, `z`, `y` high, is drawn: its x around the
    /// camera's, how far under the ground line, the size of what stands
    /// there, and how near it is (stage units, for the order of drawing).
    /// Heights are drawn as they are, however steep the camera looks, so
    /// the flat fighters and the scenery always agree.
    pub fn free_point(&self, [x, z, y]: [f32; 3]) -> [f32; 4] {
        self.free.cam.point([x, z, y], self.depth_unit())
    }

    /// A super made for the screen's middle is on (see [`SCENE`]).
    pub fn free_scene_on(&self) -> bool {
        self.free.scene > 0
    }

    /// The camera of somebody who only watches, turned to `yaw`, tilted by
    /// `pitch` and `near` times as near as it would be: everybody is in it
    /// until `near` takes it closer. `None` while a super shows a picture made
    /// for the fight's own camera. The fight knows nothing of this one.
    pub fn free_watch(&self, yaw: f32, pitch: f32, near: f32) -> Option<Cam> {
        if !self.in_free() || self.free.scene > 0 {
            return None;
        }
        let u = self.depth_unit();
        let who = (0..self.players.len()).filter(|&i| {
            let p = &self.players[i];
            !p.removed && !p.standby && p.helper_index == 0 && p.player_type
        });
        let seen: Vec<([f32; 3], f32)> = who
            .map(|i| {
                let (at, up) = (self.free_spot(i), self.players[i].pos[1].min(0.0));
                let feet = self.walker(i).y - up * self.local_scale(i);
                ([at.x, at.z, feet], TALL * u)
            })
            .collect();
        let n = seen.len().max(1) as f32;
        let mid = |k: usize| seen.iter().map(|s| s.0[k]).sum::<f32>() / n;
        let mut cam = Cam {
            x: mid(0),
            z: mid(1),
            y: seen.iter().map(|s| s.0[2]).fold(f32::MAX, f32::min),
            yaw: wrap(yaw),
            pitch: pitch.clamp(TILT.0, TILT.1),
            zoom: WIDE.1,
            up: 0.0,
            placed: true,
            ..self.free.cam
        };
        if seen.is_empty() {
            return None;
        }
        cam.fit(&seen, u, [SIDE, ABOVE, ROOM], WATCH.0, 0.99);
        cam.zoom = (cam.zoom * near).clamp(WATCH.0, WATCH.1);
        cam.up = 0.0;
        cam.slide(&seen, u, [SIDE, ABOVE, ROOM]);
        Some(cam)
    }

    /// Draw from `cam` what the fight sees from its own: everything that
    /// looks the other way from there is turned round. Called again with what
    /// it gives back, all is as it was.
    pub fn free_lend(&mut self, cam: Cam) -> Cam {
        let was = std::mem::replace(&mut self.free.cam, cam);
        self.cam_x = cam.x;
        let side = |ang: f32, c: &Cam| libm::cosf(ang - c.yaw) >= 0.0;
        let turned = |ang: f32| side(ang, &was) != side(ang, &cam);
        for i in 0..self.players.len() {
            if turned(self.walker(i).ang) {
                let p = &mut self.players[i];
                p.facing = -p.facing;
                let after = p.afterimage.iter_mut().flat_map(|a| &mut a.imgs);
                after.flatten().for_each(|a| a.facing = -a.facing);
            }
        }
        for (e, at) in self.explods.iter_mut().zip(&self.free.fx) {
            if turned(at.ang) {
                e.facing = -e.facing;
            }
        }
        for (p, at) in self.projs.iter_mut().zip(&self.free.shots) {
            if turned(at.ang) {
                p.facing = -p.facing;
            }
        }
        was
    }

    /// The camera for a 3D scene: yaw, tilt, distance and zoom, and how far
    /// over the ground line it aims.
    pub fn free_view(&self) -> FreeView {
        let u = self.depth_unit();
        let cam = &self.free.cam;
        let away = FAR * u / cam.zoom;
        // the fighter nearest to the camera, and the floor under it
        let (s, c) = (libm::sinf(cam.yaw), libm::cosf(cam.yaw));
        let first = (0..self.players.len())
            .filter(|&i| {
                let p = &self.players[i];
                !p.removed && !p.standby && p.helper_index == 0 && p.player_type
            })
            .map(|i| {
                let at = self.free_spot(i);
                let near = (at.z - cam.z) * c - (at.x - cam.x) * s;
                let far = away - near * libm::cosf(cam.pitch);
                [far, self.walker(i).y - self.flight(i)]
            })
            // (nobody behind the camera)
            .filter(|[far, _]| *far > away * 0.2)
            .min_by(|a, b| a[0].total_cmp(&b[0]));
        let mut who = [None; 4];
        let shown = (0..self.players.len()).filter(|&i| {
            let p = &self.players[i];
            !p.removed && !p.standby && p.helper_index == 0 && p.player_type
        });
        for (one, i) in who.iter_mut().zip(shown) {
            let (at, floor) = (self.free_spot(i), self.walker(i).y);
            let up = -self.players[i].pos[1].min(0.0) * self.local_scale(i);
            let body = floor + up + TALL / 2.0 * u;
            *one = Some([at.x, at.z, body, floor - self.flight(i)]);
        }
        FreeView {
            at: [cam.x, cam.z],
            y: cam.y,
            yaw: cam.yaw,
            pitch: cam.pitch,
            away,
            zoom: cam.zoom,
            lift: LIFT * u + cam.up,
            first,
            who,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreeView {
    pub at: [f32; 2],
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub away: f32,
    pub zoom: f32,
    pub lift: f32,
    /// How far from the camera the nearest fighter is, and its floor.
    pub first: Option<[f32; 2]>,
    /// Where the fighters are: across, near, the height of their middle and
    /// of the floor under them.
    pub who: [Option<[f32; 4]>; 4],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharData, Stage};

    #[test]
    fn a_late_camera_glides_and_hurries_but_never_jumps() {
        let was = Cam {
            zoom: 0.5,
            ..Cam::default()
        };
        let mut cam = Cam {
            x: 300.0,
            y: 90.0,
            up: -80.0,
            zoom: 0.9,
            ..was
        };
        cam.glide(&was, 1.0);
        assert_eq!(cam.up, -GLIDE[0]);
        assert!((cam.x - GLIDE[1] / 0.5).abs() < 0.001 && cam.z == 0.0);
        assert!((cam.y - GLIDE[0]).abs() < 0.001);
        assert!((cam.zoom - 0.5 * (1.0 + GLIDE_ZOOM)).abs() < 0.001);
        // one far under the picture is caught up with in a few ticks
        let low = [([0.0, 0.0, -400.0], TALL)];
        let mut cam = was;
        let mut ticks = 0;
        loop {
            let up = cam.up;
            cam.hurry(&low, 0, 1.0);
            let went = (cam.up - up).abs();
            assert!(went <= HURRY + 0.001);
            if went < 0.001 {
                break;
            }
            ticks += 1;
        }
        assert!((5..30).contains(&ticks), "{ticks}");
        let [.., foot] = cam.frame(&low, 1.0);
        assert!(foot <= BELOW + SPARE + 0.01, "{foot}");
    }

    /// A punch lands near its line, an explosion as wide as it is drawn.
    #[test]
    fn a_big_blow_is_wide() {
        let w = World::new(Stage::default(), 1);
        let u = w.depth_unit();
        let wide = |x: f32, y: f32| w.free_wide(&[0.0, -y * u, x * u, 0.0]) / u;
        assert_eq!(wide(36.0, 30.0), HIT_SIDE);
        assert_eq!(wide(120.0, 120.0), 60.0);
        // (a long beam is no wider than it is high)
        assert_eq!(wide(400.0, 60.0), 30.0);
        assert_eq!(wide(900.0, 900.0), WIDEST);
    }

    fn world(on: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free.on = on;
        w.step(&[]);
        for _ in 0..600 {
            if w.round.round_state() == 2 {
                break;
            }
            w.step(&[]);
        }
        w.step(&[]);
        assert_eq!(w.round.round_state(), 2);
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

    #[test]
    fn a_stage_with_a_floor_carries_the_fight() {
        let Some(mut w) = world(true) else { return };
        place(&mut w, 60.0, 0.0);
        let u = w.depth_unit();
        let flat = w.free_point([0.0, 0.0, 0.0]);
        // a floor 10 up, longer than the camera can show and not as deep as
        // the arena is without one
        let [l, r, far, near] = [-900.0, 900.0, -150.0, 90.0].map(|v| v * u);
        let y = 10.0 * u;
        let tris = [
            [[l, y, far], [l, y, near], [r, y, near]],
            [[l, y, far], [r, y, near], [r, y, far]],
        ];
        let g = crate::ground::Ground::read(tris.into_iter(), u).expect("a floor");
        w.free.ground = Some(Arc::new(g));
        // they stand up there
        run(&mut w, 1, "");
        let up = w.free_point([0.0, 0.0, y]);
        assert!(up[1] < flat[1] - 1.0, "{up:?} {flat:?}");
        assert_eq!(w.ground_at([0.0, 0.0]), Some(y));
        assert_eq!(w.free_spot(0).y, y);
        let walls = w.free_walls();
        // (to the nearest square of the floor)
        let edge = 8.0 * u;
        assert!(
            walls[0] >= l - edge && walls[1] <= r + edge,
            "{walls:?} {u}"
        );
        assert!(
            walls[2] >= far - edge && walls[3] <= near + edge,
            "{walls:?} {u}"
        );
        // the camera comes along: the feet are back where they were
        run(&mut w, 120, "");
        let s = w.free_spot(0);
        let now = w.free_point([s.x, s.z, s.y]);
        assert!((w.free_view().y - y).abs() < 0.5 * u, "{now:?}");
    }

    /// Put P2 `ahead` and `side` of P1 on the floor.
    fn place(w: &mut World, ahead: f32, side: f32) {
        let u = w.depth_unit();
        w.free_put(0, 0.0, 0.0);
        w.free_put(1, ahead * u, side * u);
    }

    /// Who watches may look from anywhere: both are in the picture, one from
    /// behind sees them the other way round, and the fight never knows.
    #[test]
    fn a_watchers_camera_leaves_the_fight_alone() {
        let Some(mut w) = world(true) else { return };
        place(&mut w, 120.0, 20.0);
        run(&mut w, 30, "");
        let before = w.deep_checksum();
        let own = w.free.cam;
        let facing = |w: &World| [0, 1].map(|i| w.players[i].facing);
        let was = facing(&w);
        for k in 0..8 {
            let yaw = own.yaw + k as f32 * PI / 4.0;
            let cam = w.free_watch(yaw, 0.5, 1.0).expect("a camera");
            assert_eq!(w.free_lend(cam), own);
            for i in 0..2 {
                let s = w.free_spot(i);
                let [x, ..] = w.free_point([s.x, s.z, s.y]);
                let x = (x - w.free.cam.x) / w.depth_unit();
                assert!(x.abs() < 150.0, "{k}: P{} at {x}", i + 1);
            }
            let back = k == 4;
            assert!(!back || facing(&w) == was.map(|f| -f), "from behind");
            w.free_lend(own);
            assert_eq!((facing(&w), w.deep_checksum()), (was, before), "{k}");
        }
        let near = w.free_watch(own.yaw, 0.5, 2.0).unwrap();
        assert!(near.zoom > w.free_watch(own.yaw, 0.5, 1.0).unwrap().zoom * 1.5);
    }

    /// Minato's super 1 with the camera turned: whoever is held in the air goes
    /// along on the holder's line, not on the screen's.
    #[test]
    fn a_held_opponent_goes_along_on_the_holders_line() {
        let Some(mut w) = world(true) else { return };
        place(&mut w, 60.0, 60.0);
        run(&mut w, 30, "");
        w.self_state(1, 5050, None, Some(false));
        w.players[1].pos[1] = -60.0;
        run(&mut w, 1, "");
        let id = w.players[1].id;
        w.players[0].targets = vec![id];
        let mine = w.players[0].id;
        w.players[1].ghv.targeted_by.push((mine, 15));
        let text = "[Statedef 7600]\ntype = A\nmovetype = I\nphysics = N\nanim = 0\nctrl = 0\n\n\
            [State 7600, go]\ntype = VelSet\ntrigger1 = 1\nx = 3\ny = -4\n\n\
            [State 7600, hold]\ntype = TargetBind\ntrigger1 = time = 0\ntime = 6\npos = 90, -30\n";
        w.data[0] = w.data[0].with_states("free", text).unwrap();
        w.change_state(0, 7600, None, None);
        for _ in 0..4 {
            run(&mut w, 1, "");
            assert!(w.players[1].bind.is_some(), "held");
            let (a, b) = (w.free_spot(0), w.free_spot(1));
            assert!(
                libm::sinf(a.ang).abs() > 0.3,
                "the line is turned: {}",
                a.ang
            );
            let to = a.at(a.x + 90.0 * w.local_scale(1) * w.players[0].facing);
            let off = (b.x - to[0]).hypot(b.z - to[1]);
            assert!(off < 8.0, "{off} off the line");
        }
        assert!(w.players[1].vel[1] < -3.0, "it rises too");
    }

    #[test]
    fn off_a_fight_is_the_one_it_was() {
        let (Some(mut a), Some(mut b)) = (world(false), world(false)) else {
            return;
        };
        b.free = Free::new(false);
        for s in ["R", "U", "x", "D", "L", "xR"] {
            run(&mut a, 30, s);
            run(&mut b, 30, s);
            assert_eq!(a.deep_checksum(), b.deep_checksum());
        }
        assert_eq!(a.free, Free::new(false));
    }

    #[test]
    fn up_walks_away_and_tag_jumps() {
        let Some(mut w) = world(true) else { return };
        run(&mut w, 30, "U");
        assert_eq!(w.players[0].state_no, 20);
        assert_eq!(w.players[0].pos[1], 0.0, "up is no jump");
        assert!(w.free_spot(0).z < -30.0, "{:?}", w.free_spot(0));
        run(&mut w, 5, "");
        assert_eq!(w.players[0].state_no, 0);
        run(&mut w, 12, "t");
        assert!(w.players[0].pos[1] < 0.0, "TAG's button jumps");
        run(&mut w, 60, "");
        run(&mut w, 10, "tD");
        assert_eq!(w.players[0].state_type, StateType::C);
    }

    #[test]
    fn a_jump_goes_where_the_stick_points() {
        let Some(mut w) = world(true) else { return };
        let z = w.free_spot(0).z;
        run(&mut w, 6, "tD");
        run(&mut w, 20, "");
        run(&mut w, 2, "tU");
        run(&mut w, 60, "U");
        assert!(w.free_spot(0).z < z - 40.0);
    }

    #[test]
    fn a_blow_reaches_who_it_was_aimed_at_and_throws_it_that_way() {
        let Some(mut w) = world(true) else { return };
        // P2 is right behind P1 on the screen: 2D could never reach it
        place(&mut w, 0.0, -45.0);
        run(&mut w, 2, "");
        let (life, z) = (w.players[1].life, w.free_spot(1).z);
        run(&mut w, 1, "x");
        run(&mut w, 25, "");
        assert!(w.players[1].life < life, "the punch turned to it");
        assert!(w.free_spot(1).z < z, "pushed away from P1");
        assert!(w.free_spot(1).x.abs() < 8.0);
    }

    #[test]
    fn a_step_aside_slips_past_a_blow() {
        let Some(mut w) = world(true) else { return };
        place(&mut w, 45.0, 0.0);
        run(&mut w, 2, "");
        let life = w.players[1].life;
        run(&mut w, 1, "x");
        // (it aims as it begins, not after)
        run(&mut w, 1, "");
        let u = w.depth_unit();
        w.free_put(1, 45.0 * u, 40.0 * u);
        run(&mut w, 25, "");
        assert_eq!(w.players[1].life, life);
    }

    /// A super that holds its enemy puts both by the middle of the screen:
    /// they show there, whichever way the camera has turned.
    #[test]
    fn a_scene_stands_on_the_screens_own_plane() {
        let Some(mut w) = world(true) else { return };
        w.free_put(0, -90.0, 130.0);
        w.free_put(1, 60.0, -70.0);
        w.free.cam.yaw = 0.7;
        (w.free.cam.x, w.free.cam.z) = (40.0, 25.0);
        let own = w.players[0].data;
        let p = &mut w.players[1];
        (p.state_owner, p.move_type) = (own, MoveType::H);
        for i in [0, 1] {
            w.players[0].move_type = MoveType::A;
            let was = w.free_before(i);
            w.free_scene(i);
            w.free_onto_screen(i);
            let v = if i == 0 { -80.0 } else { 80.0 };
            w.players[i].pos[0] = w.eye_x(i) / w.local_scale(i) + v;
            w.free_settle(i, &was);
            let s = w.free_spot(i);
            let [x, _, k, _] = w.free_point([s.x, s.z, s.y]);
            let x = (x - w.free.cam.x) / k;
            assert!((x.abs() - 80.0).abs() < 1.0, "{i}: {x}");
        }
        let [a, b] = [0, 1].map(|i| w.free_spot(i));
        let far = libm::hypotf(a.x - b.x, a.z - b.z);
        assert!((far - 160.0).abs() < 1.0, "{far}");
    }

    /// What a fighter throws is over once out of the picture, not at the
    /// far end of the floor.
    #[test]
    fn a_thrown_things_edge_is_the_pictures() {
        let Some(mut w) = world(true) else { return };
        let all = w.free_edges(0);
        assert_eq!(all, w.line_bounds(0));
        w.players[0].helper_index = 1;
        let (l, r) = w.free_edges(0);
        assert!(r - l <= w.stage.width / w.free.cam.zoom + 1.0, "{l} {r}");
        w.players[0].helper_index = 0;
        w.players[0].screen_bound = false;
        // (a fighter's own goes by its enemy, whatever the camera does)
        let (l, r) = w.free_edges(0);
        assert!((r - l - w.stage.width).abs() < 1.0, "{l} {r}");
        w.free.cam.x += 500.0;
        assert_eq!(w.free_edges(0), (l, r));
    }

    #[test]
    fn a_still_camera_turns_only_for_the_player() {
        let Some(mut w) = world(true) else { return };
        w.free.feel.still = true;
        place(&mut w, 0.0, -90.0);
        run(&mut w, 240, "");
        assert!(w.free.cam.yaw.abs() < 0.001, "{}", w.free.cam.yaw);
        assert!((w.free.cam.pitch - STILL_PITCH[0]).abs() < 0.001);
        // a quarter of a turn, and it stays so in the next round
        w.free.feel.drag([0.5, 0.0]);
        run(&mut w, 60, "");
        assert!((w.free.cam.yaw - PI / 2.0).abs() < 0.001);
        w.free.clear();
        assert!(w.free.feel.still && w.free.feel.turn > 1.0);
        // however far it is dragged, it never lies down nor looks from under
        for y in [9.0, -9.0] {
            w.free.feel.drag([0.0, y]);
            run(&mut w, 60, "");
            let p = w.free.cam.pitch;
            assert!((TILT.0 - 0.001..=TILT.1 + 0.001).contains(&p), "{p}");
        }
        w.free.feel.reset();
        run(&mut w, 60, "");
        assert!(w.free.cam.yaw.abs() < 0.001);
    }

    #[test]
    fn a_soft_aim_turns_a_blow_only_a_little() {
        let off = |soft: bool, dash: i32, ai: i32| {
            let mut w = world(true)?;
            w.free.feel.soft = soft;
            place(&mut w, 50.0, 0.0);
            run(&mut w, 2, "");
            // the enemy is 40 degrees to the side as the blow begins
            let u = w.depth_unit();
            let a = 40.0 * PI / 180.0;
            w.free_put(1, 50.0 * u * libm::cosf(a), 50.0 * u * libm::sinf(a));
            w.walker_mut(0).ang = 0.0;
            w.walker_mut(0).attack = None;
            w.walker_mut(0).pad.dash = dash;
            w.players[0].ai_level = ai;
            w.players[0].move_type = MoveType::A;
            w.players[0].state_no = 200;
            w.free_step();
            Some(w.walker(0).ang.abs() * 180.0 / PI)
        };
        let Some(strong) = off(false, 0, 0) else {
            return;
        };
        assert!((strong - 40.0).abs() < 0.1, "{strong}");
        assert!((off(true, 0, 0).unwrap() - 20.0).abs() < 0.1);
        assert!((off(false, 5, 0).unwrap() - 40.0).abs() < 0.1);
        assert!(off(true, 5, 0).unwrap() < 0.1);
        // the computer aims as it always did
        assert!((off(true, 0, 5).unwrap() - 40.0).abs() < 0.1);
    }

    #[test]
    fn the_camera_comes_round_to_the_side() {
        let Some(mut w) = world(true) else { return };
        place(&mut w, 0.0, -90.0);
        run(&mut w, 240, "");
        let off = wrap(w.toward(0, 1) - w.free.cam.yaw);
        assert!(libm::cosf(off).abs() > 0.85, "{off}");
        // the stick's right is the screen's right whatever the yaw
        let at = |w: &World| {
            let s = w.free_spot(0);
            w.free_point([s.x, s.z, s.y])[0]
        };
        let mut still = w.clone();
        run(&mut w, 10, "L");
        run(&mut still, 10, "");
        assert!(at(&w) < at(&still));
    }

    #[test]
    fn nobody_leaves_the_floor_or_stands_inside_another() {
        let Some(mut w) = world(true) else { return };
        run(&mut w, 400, "UL");
        let ([l, _, far, _], s) = (w.free_walls(), w.free_spot(0));
        assert!(s.z >= far && s.x >= l - 1.0, "{s:?}");
        place(&mut w, 3.0, 2.0);
        run(&mut w, 3, "");
        assert!(w.free_dist(0, 1) > 20.0 * w.depth_unit());
    }

    #[test]
    fn two_computers_fight_it_out_the_same_way_twice() {
        let Some(mut w) = world(true) else { return };
        for p in &mut w.players {
            p.ai_level = 8;
        }
        let (life, mut deep) = (w.players[0].life + w.players[1].life, 0.0f32);
        let mut hurt = false;
        for _ in 0..1500 {
            w.step(&[]);
            for i in 0..2 {
                let s = w.free_spot(i);
                assert!(s.x.is_finite() && s.z.is_finite() && s.ang.is_finite());
                deep = deep.max(s.z.abs());
            }
            hurt |= w.players[0].life + w.players[1].life < life;
        }
        assert!(hurt, "they never met");
        assert!(deep > 10.0, "they never left the line");
        let mut again = w.clone();
        for _ in 0..300 {
            w.step(&[]);
            again.step(&[]);
        }
        assert_eq!(w.deep_checksum(), again.deep_checksum());
    }
}
