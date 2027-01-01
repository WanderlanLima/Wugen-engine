//! Things standing about in an Arena Brawl, after BEYOND JUMP's
//! (`arenaprops`): rocks, crates, barrels and pillars.
//!
//! A fighter close to one and not to its enemy takes it with A, and A again
//! throws it there; a guard, a blow or being hit lets go of it. Blows break
//! them, or send the light ones flying; who is thrown into one goes through it
//! and pays for that; a barrel goes up in flames. Others fall from the sky for
//! the broken ones.
//!
//! Everything that happens by chance comes from the match's seed and the
//! round's number, never from `World::rng`.

use crate::collision::{clsn_world, proj_clsn};
use crate::elements::{Element, put};
use crate::free::{Spot, wrap};
use crate::input::Buttons;
use crate::projectile::ProjStatus;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rock,
    Crate,
    Barrel,
    Pillar,
}

impl Kind {
    /// Its radius and height, before [`World::depth_unit`].
    pub fn size(self) -> [f32; 2] {
        match self {
            Self::Rock => [17.0, 27.0],
            Self::Crate => [14.0, 25.0],
            Self::Barrel => [11.0, 29.0],
            Self::Pillar => [13.0, 92.0],
        }
    }

    /// Light blows it takes; a move counts as [`HEAVY`].
    pub fn tough(self) -> i32 {
        match self {
            Self::Rock | Self::Crate => 3,
            Self::Barrel => 2,
            Self::Pillar => 5,
        }
    }

    /// Thrown: how fast it goes, and what it does.
    fn thrown(self) -> (f32, i32) {
        match self {
            Self::Rock => (10.0, 110),
            Self::Crate => (12.0, 70),
            Self::Barrel => (11.0, 50),
            Self::Pillar => (0.0, 0),
        }
    }

    fn light(self) -> bool {
        matches!(self, Self::Crate | Self::Barrel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Rest,
    /// Over the head of a fighter.
    Held(usize),
    /// In the air, by whom (nobody: it only falls).
    Flies(Option<usize>),
    /// Its pieces are still to be seen.
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    pub kind: Kind,
    pub state: State,
    /// Its foot (x, z, height) and how fast that goes, stage units.
    pub at: [f32; 3],
    pub vel: [f32; 3],
    /// The way it stands, and how far it has rolled over.
    pub turn: f32,
    pub roll: f32,
    /// Blows it still takes.
    pub life: i32,
    /// Ticks in its state.
    pub age: i32,
    /// Ticks no blow counts.
    cool: i32,
    /// Its looks.
    pub seed: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Props {
    list: Vec<Prop>,
    /// The round they were set up for.
    round: Option<i32>,
    dice: u32,
    /// Ticks one has been missing.
    gone: i32,
    /// Where each fighter was last tick.
    was: Vec<[f32; 2]>,
    /// What broke this tick, where and by whom.
    broke: Vec<(Kind, [f32; 3], Option<usize>)>,
}

impl Props {
    /// A number from 0 to 1.
    fn chance(&mut self) -> f32 {
        let mut n = self.dice.max(1);
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        self.dice = n;
        (n >> 8) as f32 / 16_777_216.0
    }
}

/// In the order they are set up.
const SET: [Kind; 8] = [
    Kind::Rock,
    Kind::Crate,
    Kind::Barrel,
    Kind::Pillar,
    Kind::Rock,
    Kind::Barrel,
    Kind::Crate,
    Kind::Rock,
];
/// How far from the middle they stand, from each other and from the fighters.
const AROUND: [f32; 2] = [65.0, 440.0];
const ROOM: f32 = 70.0;
/// No slope or step under one is more than this.
const EVEN: f32 = 8.0;
/// Another one falls so many ticks after one broke, from so high.
const AGAIN: i32 = 480;
const SKY: f32 = 260.0;
/// How long the pieces last.
pub const PIECES: i32 = 50;
const GRAVITY: f32 = 0.21;
/// A fighter's half width and height, for what touches it.
const BODY: [f32; 2] = [10.0, 58.0];
/// It takes one this near, with its enemy no nearer than that.
const REACH: f32 = 46.0;
const PEACE: f32 = 70.0;
/// A blow sends a light one this fast, along and up.
const KICK: [f32; 2] = [8.0, 3.2];
const HEAVY: i32 = 3;
const COOL: i32 = 14;
/// Who is thrown into one this fast breaks it, and what that costs.
const FAST: [f32; 2] = [2.5, 60.0];
const SMASH: i32 = 60;
/// How far a barrel reaches, what it does, and how long its fire lasts.
const BLAST: f32 = 78.0;
const BLAST_HURTS: i32 = 80;
const BLAST_BURNS: i32 = 240;
/// The computer: how far its enemy is when it takes one or goes for one, how
/// far it goes, and for how long it holds it.
const WANTS: [f32; 2] = [100.0, 700.0];
const GOES: f32 = 240.0;
const HOLDS: [i32; 2] = [25, 150];

impl World {
    /// What stands, flies or lies in pieces in an Arena Brawl.
    pub fn props(&self) -> &[Prop] {
        &self.free.props.list
    }

    pub(crate) fn props_on(&self) -> bool {
        self.in_brawl() && self.free.feel.wild.props
    }

    /// The one `i` holds.
    pub fn prop_held(&self, i: usize) -> Option<usize> {
        let list = &self.free.props.list;
        list.iter().position(|q| q.state == State::Held(i))
    }

    /// The one `i` could take now.
    pub fn prop_near(&self, i: usize) -> Option<usize> {
        if !self.props_on() || self.free.props.list.is_empty() || self.prop_held(i).is_some() {
            return None;
        }
        let p = &self.players[i];
        let stands = p.ctrl
            && p.alive()
            && !p.pause_bool
            && matches!(p.state_type, StateType::S | StateType::C)
            && p.move_type == MoveType::I
            && p.state_owner == p.data
            && p.bind.is_none();
        let u = self.depth_unit();
        if !stands || self.round.round_state() != 2 || self.flies(i) {
            return None;
        }
        if self
            .nearest_enemy(i)
            .is_some_and(|e| self.free_dist(i, e) < PEACE * u)
        {
            return None;
        }
        let (at, feet) = (self.free_spot(i), self.feet(i));
        let far = |q: &Prop| libm::hypotf(q.at[0] - at.x, q.at[1] - at.z) - q.kind.size()[0] * u;
        let list = self.free.props.list.iter().enumerate();
        list.filter(|(_, q)| {
            q.state == State::Rest
                && q.kind != Kind::Pillar
                && (q.at[2] - feet).abs() < 30.0 * u
                && far(q) <= REACH * u
        })
        .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
        .map(|(k, _)| k)
    }

    /// The fighters themselves.
    pub(crate) fn prop_bodies(&self) -> Vec<usize> {
        let there = |i: &usize| {
            let p = &self.players[*i];
            !p.removed && !p.standby && p.helper_index == 0 && p.player_type
        };
        (0..self.players.len()).filter(there).collect()
    }

    /// A place with even ground and some room around it.
    fn prop_place(&mut self, r: f32) -> Option<[f32; 3]> {
        let u = self.depth_unit();
        let home = self.brawl_home();
        for _ in 0..40 {
            let turn = self.free.props.chance() * core::f32::consts::TAU;
            let far = AROUND[0] + (AROUND[1] - AROUND[0]) * self.free.props.chance();
            let at = [
                home[0] + libm::cosf(turn) * far * u,
                home[1] + libm::sinf(turn) * far * u,
            ];
            let Some(y) = self.ground_at(at) else {
                continue;
            };
            let even = (0..8).all(|k| {
                let a = k as f32 * core::f32::consts::FRAC_PI_4;
                let by = (r + BODY[0] * 2.0) * u;
                let to = [at[0] + libm::cosf(a) * by, at[1] + libm::sinf(a) * by];
                self.ground_at(to)
                    .is_some_and(|h| (h - y).abs() <= EVEN * u)
            });
            let apart = |x: f32, z: f32| libm::hypotf(x - at[0], z - at[1]) >= ROOM * u;
            let alone = self.free.props.list.iter().all(|q| apart(q.at[0], q.at[1]))
                && self.prop_bodies().iter().all(|&i| {
                    let s = self.free_spot(i);
                    apart(s.x, s.z)
                });
            if even && alone {
                return Some([at[0], at[1], y]);
            }
        }
        None
    }

    fn prop_new(&mut self, kind: Kind, up: f32) {
        let Some(mut at) = self.prop_place(kind.size()[0]) else {
            return;
        };
        at[2] += up;
        let turn = self.free.props.chance() * core::f32::consts::TAU;
        let seed = self.free.props.dice;
        self.free.props.list.push(Prop {
            kind,
            state: if up > 0.0 {
                State::Flies(None)
            } else {
                State::Rest
            },
            at,
            vel: [0.0; 3],
            turn,
            roll: 0.0,
            life: kind.tough(),
            age: 0,
            cool: 0,
            seed,
        });
    }

    /// After the hits of a tick.
    pub(crate) fn props_step(&mut self) {
        if !self.props_on() {
            if self.free.props.round.is_some() {
                self.free.props = Props::default();
            }
            return;
        }
        let no = self.round.round_no;
        if self.free.props.round != Some(no) {
            let seed = self.items.seed ^ (no as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            self.free.props = Props {
                round: Some(no),
                dice: (seed ^ (seed >> 32)) as u32,
                ..Props::default()
            };
            // (the first numbers of two seeds side by side are alike)
            for _ in 0..8 {
                self.free.props.chance();
            }
            for kind in SET {
                self.prop_new(kind, 0.0);
            }
        }
        if self.pausetime > 0 || self.supertime > 0 {
            return;
        }
        for k in 0..self.free.props.list.len() {
            let mut q = self.free.props.list[k];
            q.age += 1;
            q.cool = (q.cool - 1).max(0);
            match q.state {
                State::Rest if q.life <= 0 => self.prop_break(&mut q, None),
                // (a crater is under it now)
                State::Rest => {
                    let y = self.ground_at([q.at[0], q.at[1]]);
                    q.at[2] = y.unwrap_or(q.at[2]);
                }
                State::Held(i) => self.prop_carried(&mut q, i),
                State::Flies(by) => self.prop_flies(&mut q, by),
                _ => {}
            }
            self.free.props.list[k] = q;
        }
        if self.round.round_state() == 2 {
            self.prop_blows();
            self.prop_computers();
        }
        self.prop_solid();
        for (kind, at, by) in std::mem::take(&mut self.free.props.broke) {
            match kind {
                Kind::Barrel => self.prop_blast(at, by),
                // what is left of it can still be thrown
                Kind::Pillar => {
                    self.prop_left([at[0], at[1]], at[2] + 30.0 * self.depth_unit());
                }
                _ => {}
            }
        }
        let props = &mut self.free.props;
        props
            .list
            .retain(|q| q.state != State::Broken || q.age < PIECES);
        let left = props.list.iter().filter(|q| q.state != State::Broken);
        if left.count() >= SET.len() {
            props.gone = 0;
            return;
        }
        props.gone += 1;
        if props.gone >= AGAIN && self.round.round_state() == 2 {
            self.free.props.gone = 0;
            let n = (self.free.props.chance() * SET.len() as f32) as usize;
            let up = SKY * self.depth_unit();
            self.prop_new(SET[n.min(SET.len() - 1)], up);
        }
    }

    fn prop_break(&mut self, q: &mut Prop, by: Option<usize>) {
        (q.state, q.age) = (State::Broken, 0);
        self.free.props.broke.push((q.kind, q.at, by));
        self.art_sound(by.unwrap_or(0), 5, if q.kind.light() { 1 } else { 2 });
        self.art_shake(10, 170.0, if q.kind.light() { 2.0 } else { 4.0 });
    }

    /// Over the head of `i`, as long as that one only stands or moves.
    fn prop_carried(&mut self, q: &mut Prop, i: usize) {
        let u = self.depth_unit();
        let p = &self.players[i];
        let holds = p.alive()
            && !p.removed
            && p.move_type == MoveType::I
            && p.state_owner == p.data
            && p.bind.is_none()
            && self.round.round_state() == 2;
        if !holds {
            (q.state, q.age) = (State::Flies(None), 0);
            q.vel = [0.0, 0.0, 2.0 * u];
            return;
        }
        let s = self.free_spot(i);
        q.at = [s.x, s.z, self.feet(i) + self.prop_tall(i)];
        q.turn = self.heading(i);
    }

    fn prop_tall(&self, i: usize) -> f32 {
        let tall = self.data_height.get(self.players[i].data).copied();
        tall.filter(|h| *h > 0.0)
            .unwrap_or(BODY[1] * self.depth_unit())
    }

    fn prop_flies(&mut self, q: &mut Prop, by: Option<usize>) {
        let u = self.depth_unit();
        let [r, h] = q.kind.size().map(|v| v * u);
        q.vel[2] -= GRAVITY * u;
        if by.is_some() {
            q.roll += 0.22;
        }
        let long = libm::hypotf(q.vel[0], q.vel[1]).max(q.vel[2].abs());
        let n = libm::ceilf(long / (6.0 * u)).clamp(1.0, 12.0);
        for _ in 0..n as i32 {
            let to = [q.at[0] + q.vel[0] / n, q.at[1] + q.vel[1] / n];
            q.at[2] += q.vel[2] / n;
            let floor = self.ground_at(to);
            match floor.filter(|g| *g <= q.at[2] + 14.0 * u) {
                Some(_) => (q.at[0], q.at[1]) = (to[0], to[1]),
                None if by.is_some() => {
                    self.prop_break(q, by);
                    return;
                }
                None => (q.vel[0], q.vel[1]) = (0.0, 0.0),
            }
            if let Some(b) = by
                && let Some(g) = self.prop_meets(q, b, r, h)
            {
                let way = libm::atan2f(q.vel[1], q.vel[0]);
                self.prop_hurts(b, g, q.kind.thrown().1, way);
                self.prop_break(q, by);
                return;
            }
            let Some(g) = self.ground_at([q.at[0], q.at[1]]) else {
                continue;
            };
            if q.at[2] > g {
                continue;
            }
            q.at[2] = g;
            if by.is_some() {
                if q.kind == Kind::Rock {
                    self.dig([q.at[0], q.at[1]], crate::ruin::STONE);
                }
                q.life -= 1;
                if q.kind.light() || q.life <= 0 {
                    self.prop_break(q, by);
                    return;
                }
            }
            if q.vel[2] < -1.5 * u {
                q.vel = [q.vel[0] * 0.5, q.vel[1] * 0.5, q.vel[2] * -0.3];
                q.state = State::Flies(None);
                self.art_sound(by.unwrap_or(0), 5, 1);
            } else {
                (q.state, q.age, q.vel, q.roll) = (State::Rest, 0, [0.0; 3], 0.0);
            }
            return;
        }
    }

    /// The enemy of `by` a flying one touches.
    fn prop_meets(&self, q: &Prop, by: usize, r: f32, h: f32) -> Option<usize> {
        let u = self.depth_unit();
        let team = self.players[by].team;
        self.prop_bodies().into_iter().find(|&g| {
            let p = &self.players[g];
            let (s, feet) = (self.free_spot(g), self.feet(g));
            p.team != team
                && self.prop_open(g)
                && libm::hypotf(s.x - q.at[0], s.z - q.at[1]) < r + BODY[0] * u
                && q.at[2] < feet + BODY[1] * u
                && q.at[2] + h > feet
        })
    }

    /// Can `g` be hit at all?
    fn prop_open(&self, g: usize) -> bool {
        let p = &self.players[g];
        p.alive()
            && p.unhittable_time <= 0
            && p.state_type != StateType::L
            && self.free.scene <= 0
            && self.round.round_state() == 2
            && !clsn_world(self, g, 2).is_empty()
    }

    /// A hit that knocks `g` down along `way`, from `by`.
    fn prop_hurts(&mut self, by: usize, g: usize, damage: i32, way: f32) {
        let u = self.depth_unit();
        self.free_struck(g, way);
        let s = self.local_scale(g);
        let p = &self.players[g];
        let (pos, f) = ([p.pos[0] * s, p.pos[1] * s - 30.0 * u], p.facing);
        self.thing_hit(by, g, pos, 1.0, damage);
        self.prop_spark(g, pos, f);
    }

    fn prop_spark(&mut self, g: usize, pos: [f32; 2], f: f32) {
        self.spawn_spark(g, false, 3, pos, f);
        self.free_spark(g, g);
        self.art_sound(g, 5, 2);
        self.art_shake(12, 180.0, 4.0);
    }

    fn prop_blast(&mut self, at: [f32; 3], by: Option<usize>) {
        let u = self.depth_unit();
        let team = by.map(|b| self.players[b].team);
        for g in self.prop_bodies() {
            let (s, feet) = (self.free_spot(g), self.feet(g));
            let d = [s.x - at[0], s.z - at[1]];
            if Some(self.players[g].team) == team
                || !self.prop_open(g)
                || libm::hypotf(d[0], d[1]) > BLAST * u
                || (feet - at[2]).abs() > BLAST * u
            {
                continue;
            }
            if let Some(b) = by.or_else(|| self.nearest_enemy(g)) {
                self.prop_hurts(b, g, BLAST_HURTS, libm::atan2f(d[1], d[0]));
            }
        }
        self.ruin_blast(at, BLAST * u * 0.7, by.unwrap_or(0));
        self.dig([at[0], at[1]], crate::ruin::BLAST);
        // (what stands by goes with it)
        for q in &mut self.free.props.list {
            let d = libm::hypotf(q.at[0] - at[0], q.at[1] - at[1]);
            if q.state == State::Rest && q.kind.light() && d < BLAST * u {
                q.life = 0;
            }
        }
        if self.free.feel.wild.elements {
            let y = self.ground_at([at[0], at[1]]).unwrap_or(at[2]);
            // (nobody's fire burns everybody)
            let team = team.map_or(usize::MAX, |t| t as usize);
            let at = [at[0], at[1], y];
            self.lay(Element::Fire, at, 44.0 * u, team, BLAST_BURNS);
        }
        self.art_shake(18, 190.0, 6.0);
    }

    /// The blows of this tick: whose, along which line, and their boxes.
    pub(crate) fn prop_boxes(&self) -> Vec<(usize, Spot, Vec<[f32; 4]>)> {
        let mut blows: Vec<(usize, Spot, Vec<[f32; 4]>)> = Vec::new();
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.standby || p.move_type != MoveType::A || p.anim_none {
                continue;
            }
            let root = if p.helper_index > 0 { p.root } else { i };
            let s = self.local_scale(i);
            let pos = [p.pos[0] * s, p.pos[1] * s];
            let boxes = put(clsn_world(self, i, 1), pos, p.facing);
            blows.push((root, self.free_spot(i), boxes));
        }
        for k in 0..self.projs.len() {
            let p = &self.projs[k];
            if p.status != ProjStatus::Active {
                continue;
            }
            let o = &self.players[p.owner];
            let root = if o.helper_index > 0 { o.root } else { p.owner };
            let boxes = put(proj_clsn(self, k, 1), p.pos, p.facing);
            blows.push((root, self.free_shot(k), boxes));
        }
        blows.retain(|b| !b.2.is_empty());
        blows
    }

    /// The light blows one of `by`'s counts for now.
    pub(crate) fn prop_force(&self, by: usize) -> i32 {
        if self.players[by].state_no >= 1000 {
            HEAVY
        } else {
            1
        }
    }

    /// The blows of this tick on what they reach.
    fn prop_blows(&mut self) {
        let u = self.depth_unit();
        for (by, line, boxes) in self.prop_boxes() {
            for k in 0..self.free.props.list.len() {
                let mut q = self.free.props.list[k];
                let struck = match q.state {
                    State::Rest => true,
                    // (one that is coming can be broken)
                    State::Flies(Some(b)) => self.players[b].team != self.players[by].team,
                    _ => false,
                };
                if !struck || q.cool > 0 {
                    continue;
                }
                let [r, h] = q.kind.size().map(|v| v * u);
                let [ahead, side] = line.sees([q.at[0], q.at[1]]);
                let x = line.x + ahead;
                let meets = boxes.iter().any(|b| {
                    let (l, t) = (b[0].min(b[2]), b[1].min(b[3]));
                    let (e, f) = (b[0].max(b[2]), b[1].max(b[3]));
                    l <= x + r
                        && e >= x - r
                        && side.abs() <= r + self.free_wide(b)
                        && line.y - f <= q.at[2] + h
                        && line.y - t >= q.at[2]
                });
                if !meets {
                    continue;
                }
                q.cool = COOL;
                q.life -= self.prop_force(by);
                if q.life <= 0 || q.state != State::Rest {
                    self.prop_break(&mut q, Some(by));
                } else if q.kind.light() {
                    let s = self.free_spot(by);
                    let mut way = libm::atan2f(q.at[1] - s.z, q.at[0] - s.x);
                    // (to its enemy, if that is about the way it goes)
                    if let Some(e) = self.nearest_enemy(by) {
                        let e = self.free_spot(e);
                        let to = libm::atan2f(e.z - q.at[1], e.x - q.at[0]);
                        if wrap(to - way).abs() < 0.9 {
                            way = to;
                        }
                    }
                    q.vel = [
                        libm::cosf(way) * KICK[0] * u,
                        libm::sinf(way) * KICK[0] * u,
                        KICK[1] * u,
                    ];
                    (q.state, q.age) = (State::Flies(Some(by)), 0);
                    self.art_sound(by, 5, 1);
                } else {
                    self.art_sound(by, 5, 1);
                    self.art_shake(6, 170.0, 2.0);
                }
                self.free.props.list[k] = q;
            }
        }
    }

    /// Nobody stands in one; who is thrown into it goes through it.
    fn prop_solid(&mut self) {
        let u = self.depth_unit();
        let bodies = self.prop_bodies();
        let n = self.players.len();
        let mut was = std::mem::take(&mut self.free.props.was);
        for &i in &bodies {
            let s = self.free_spot(i);
            let before = was.get(i).copied().unwrap_or([s.x, s.z]);
            let moved = libm::hypotf(s.x - before[0], s.z - before[1]) / u;
            let p = &self.players[i];
            if p.bind.is_some() || self.free.scene > 0 {
                continue;
            }
            let feet = self.feet(i);
            let thrown = p.move_type == MoveType::H
                && p.state_type == StateType::A
                && (FAST[0]..FAST[1]).contains(&moved);
            for k in 0..self.free.props.list.len() {
                let mut q = self.free.props.list[k];
                let [r, h] = q.kind.size().map(|v| v * u);
                let least = r + BODY[0] * u;
                let d = [s.x - q.at[0], s.z - q.at[1]];
                let far = libm::hypotf(d[0], d[1]);
                if q.state != State::Rest
                    || far >= least
                    || feet >= q.at[2] + h - 2.0 * u
                    || feet + BODY[1] * u <= q.at[2]
                {
                    continue;
                }
                if thrown {
                    let by = self.nearest_enemy(i);
                    self.prop_break(&mut q, by);
                    self.free.props.list[k] = q;
                    self.prop_smashed(i);
                    break;
                }
                let mut way = if far > 0.01 {
                    libm::atan2f(d[1], d[0])
                } else {
                    0.0
                };
                // (the computer does not walk against it for ever)
                if self.players[i].ai_level > 0 && self.players[i].move_type == MoveType::I {
                    way += 0.12;
                }
                let to = [
                    q.at[0] + libm::cosf(way) * least,
                    q.at[1] + libm::sinf(way) * least,
                ];
                let near = |y: f32| y <= feet + 10.0 * u;
                if self.ground_at(to).is_some_and(near) {
                    self.free_put(i, to[0], to[1]);
                }
                break;
            }
        }
        was.clear();
        was.extend((0..n).map(|i| {
            let s = self.free_spot(i);
            [s.x, s.z]
        }));
        self.free.props.was = was;
    }

    /// `i` went through something.
    pub(crate) fn prop_smashed(&mut self, i: usize) {
        let u = self.depth_unit();
        let s = self.local_scale(i);
        let p = &mut self.players[i];
        if p.alive() {
            // (it never takes the last)
            p.life = (p.life - SMASH).max(1).min(p.life);
        }
        p.vel[0] *= 0.35;
        p.hit_pause_time = p.hit_pause_time.max(6);
        let (pos, f) = ([p.pos[0] * s, p.pos[1] * s - 30.0 * u], p.facing);
        self.prop_spark(i, pos, f);
    }

    /// A rock falls where something large broke.
    pub(crate) fn prop_left(&mut self, at: [f32; 2], y: f32) {
        if self.free.props.list.len() > SET.len() + 4 {
            return;
        }
        let seed = self.free.props.dice ^ at[0].to_bits();
        self.free.props.list.push(Prop {
            kind: Kind::Rock,
            state: State::Flies(None),
            at: [at[0], at[1], y],
            vel: [0.0; 3],
            turn: 0.0,
            roll: 0.0,
            life: Kind::Rock.tough(),
            age: 0,
            cool: COOL,
            seed,
        });
    }

    fn prop_take(&mut self, i: usize, k: usize) {
        let q = &mut self.free.props.list[k];
        (q.state, q.age, q.vel, q.roll) = (State::Held(i), 0, [0.0; 3], 0.0);
        self.art_sound(i, 5, 0);
    }

    /// `i` throws what it holds at its enemy.
    fn prop_throw(&mut self, i: usize) {
        let Some(k) = self.prop_held(i) else {
            return;
        };
        let u = self.depth_unit();
        let s = self.free_spot(i);
        let mut q = self.free.props.list[k];
        let speed = q.kind.thrown().0 * u;
        let (mut way, mut far, mut y) = (self.heading(i), 220.0 * u, self.feet(i));
        if let Some(e) = self.nearest_enemy(i) {
            way = self.toward(i, e);
            (far, y) = (self.free_dist(i, e), self.feet(e) + 22.0 * u);
            self.face(i, way);
        }
        let (c, z) = (libm::cosf(way), libm::sinf(way));
        let t = (far / speed).max(1.0);
        q.at = [s.x + c * 6.0 * u, s.z + z * 6.0 * u, q.at[2]];
        let up = (y - q.at[2]) / t + GRAVITY * u * t / 2.0;
        q.vel = [c * speed, z * speed, up.clamp(-6.0 * u, 9.0 * u)];
        (q.state, q.age, q.turn) = (State::Flies(Some(i)), 0, way);
        self.free.props.list[k] = q;
        self.art_sound(i, 5, 0);
    }

    /// A player's A takes and throws, its guard lets go; what is left in `b`
    /// is for the fighter.
    pub(crate) fn prop_button(&mut self, i: usize, b: &mut Buttons) {
        if !self.props_on() {
            return;
        }
        if self.players[i].ai_level > 0 {
            // (it only walks with it)
            if self.prop_held(i).is_some() {
                *b = Buttons::default();
            }
            return;
        }
        let bout = &mut self.walker_mut(i).bout;
        let fresh = b.a && !b.z && !bout.grip;
        bout.grip = b.a;
        if bout.mute {
            bout.mute = b.a;
            b.a = false;
            return;
        }
        if let Some(k) = self.prop_held(i) {
            if fresh {
                // (the blow that comes with it looks like the throw)
                self.prop_throw(i);
            } else if b.y {
                let up = 1.5 * self.depth_unit();
                let q = &mut self.free.props.list[k];
                (q.state, q.age, q.vel) = (State::Flies(None), 0, [0.0, 0.0, up]);
            }
        } else if fresh && let Some(k) = self.prop_near(i) {
            self.prop_take(i, k);
            self.walker_mut(i).bout.mute = true;
            b.a = false;
        }
    }

    fn prop_computers(&mut self) {
        let u = self.depth_unit();
        for i in self.prop_bodies() {
            if self.players[i].ai_level <= 0 {
                continue;
            }
            let Some(e) = self.nearest_enemy(i) else {
                continue;
            };
            let far = self.free_dist(i, e) / u;
            if let Some(k) = self.prop_held(i) {
                let age = self.free.props.list[k].age;
                let soon = far < WANTS[1] && self.free.props.chance() < 0.04;
                if age > HOLDS[1] || (age > HOLDS[0] && soon) {
                    self.prop_throw(i);
                }
            } else if (WANTS[0]..WANTS[1]).contains(&far)
                && let Some(k) = self.prop_near(i)
                && self.free.props.chance() < 0.05
            {
                self.prop_take(i, k);
            }
        }
    }

    /// The computer's way to one, when its enemy is far: every few seconds it
    /// may feel like it.
    pub(crate) fn prop_goal(&self, i: usize, e: usize) -> Option<[f32; 2]> {
        let u = self.depth_unit();
        if !self.props_on()
            || self.flies(i)
            || self.prop_held(i).is_some()
            || self.free_dist(i, e) < (WANTS[0] + 15.0) * u
        {
            return None;
        }
        let mood = (self.frame / 200)
            .wrapping_add(i as u32 * 7)
            .wrapping_mul(0x9e37_79b9);
        if mood >> 31 != 0 {
            return None;
        }
        let at = self.free_spot(i);
        let to = |q: &Prop| [q.at[0] - at.x, q.at[1] - at.z];
        let far = |q: &Prop| libm::hypotf(to(q)[0], to(q)[1]);
        let list = self.free.props.list.iter();
        let q = list
            .filter(|q| {
                q.state == State::Rest
                    && q.kind != Kind::Pillar
                    && far(q) < GOES * u
                    && (q.at[2] - at.y).abs() < 20.0 * u
            })
            .min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let (d, long) = (to(q), far(q));
        (long > 1.0).then(|| [d[0] / long, d[1] / long])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free::Free;
    use crate::{CharData, Stage};

    /// Two fighters on a flat Arena Brawl with nothing on it yet.
    fn world() -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free = Free::brawl(None);
        w.free.keys = true;
        w.free.feel.wild.props = true;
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

    fn stand(w: &mut World, i: usize, x: f32, z: f32) {
        w.free_put(i, x, z);
        w.walker_mut(i).bout.last = None;
        w.brawl_ground(i);
    }

    /// Only one thing, at `x`.
    fn only(w: &mut World, kind: Kind, x: f32) {
        w.free.props.list = vec![Prop {
            kind,
            state: State::Rest,
            at: [x * w.depth_unit(), 0.0, 0.0],
            vel: [0.0; 3],
            turn: 0.0,
            roll: 0.0,
            life: kind.tough(),
            age: 0,
            cool: 0,
            seed: 1,
        }];
    }

    fn press(w: &mut World, n: usize, a: bool) {
        for _ in 0..n {
            let b = Buttons {
                a,
                ..Default::default()
            };
            w.step(&[b, Buttons::default()]);
        }
    }

    #[test]
    fn they_stand_apart_and_the_same_way_twice() {
        let (Some(w), Some(v)) = (world(), world()) else {
            return;
        };
        assert!(w.props().len() >= 6, "{}", w.props().len());
        assert_eq!(w.props(), v.props());
        let u = w.depth_unit();
        for (k, a) in w.props().iter().enumerate() {
            for b in &w.props()[..k] {
                let d = libm::hypotf(a.at[0] - b.at[0], a.at[1] - b.at[1]);
                assert!(d >= ROOM * u, "{a:?} {b:?}");
            }
        }
        // none without the switch
        let Some(mut w) = world() else { return };
        w.free.feel.wild.props = false;
        w.step(&[]);
        assert!(w.props().is_empty());
    }

    #[test]
    fn a_takes_one_and_throws_it_at_the_enemy() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 200.0 * u, 0.0);
        only(&mut w, Kind::Rock, -40.0);
        let life = w.players[1].life;
        press(&mut w, 2, true);
        assert_eq!(w.prop_held(0), Some(0), "{:?}", w.props());
        assert_ne!(w.players[0].move_type, MoveType::A, "taking is no blow");
        press(&mut w, 20, false);
        assert!(w.props()[0].at[2] > 30.0 * u, "over its head");
        press(&mut w, 2, true);
        assert_eq!(w.prop_held(0), None);
        press(&mut w, 60, false);
        assert!(w.players[1].life < life, "{:?}", w.props());
        assert!(w.props().iter().all(|q| q.state != State::Rest));
    }

    #[test]
    fn beside_the_enemy_a_is_a_blow() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 50.0 * u, 0.0);
        only(&mut w, Kind::Rock, -40.0);
        assert_eq!(w.prop_near(0), None);
        press(&mut w, 2, true);
        assert_eq!(w.prop_held(0), None);
    }

    #[test]
    fn being_hit_lets_go_of_it() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 200.0 * u, 0.0);
        only(&mut w, Kind::Crate, -36.0);
        press(&mut w, 2, true);
        assert_eq!(w.prop_held(0), Some(0));
        let comes = Prop {
            state: State::Flies(Some(1)),
            at: [30.0 * u, 0.0, 30.0 * u],
            vel: [-6.0 * u, 0.0, 0.0],
            ..w.props()[0]
        };
        w.free.props.list.push(comes);
        press(&mut w, 8, false);
        assert_eq!(w.prop_held(0), None);
        press(&mut w, 90, false);
        assert_eq!(w.props()[0].state, State::Rest, "it falls and stays");
    }

    #[test]
    fn nobody_walks_through_one() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        stand(&mut w, 0, 0.0, 0.0);
        stand(&mut w, 1, 300.0 * u, 0.0);
        only(&mut w, Kind::Pillar, 60.0);
        let b = Buttons {
            r: true,
            ..Default::default()
        };
        for _ in 0..200 {
            w.step(&[b, Buttons::default()]);
            let s = w.free_spot(0);
            let d = libm::hypotf(s.x - 60.0 * u, s.z);
            assert!(d > 13.0 * u, "{d} inside it");
        }
    }

    #[test]
    fn who_is_thrown_into_one_breaks_it() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        stand(&mut w, 0, -60.0 * u, 0.0);
        stand(&mut w, 1, 0.0, 0.0);
        only(&mut w, Kind::Pillar, 70.0);
        w.free_struck(1, 0.0);
        w.players[1].ghv.fallflag = true;
        w.change_state(1, 5050, None, Some(false));
        let life = w.players[1].life;
        let p = &mut w.players[1];
        p.move_type = MoveType::H;
        p.pos[1] = -30.0;
        p.vel = [8.0 * p.facing, -2.0];
        press(&mut w, 20, false);
        assert_eq!(w.players[1].life, life - SMASH);
        // a rock is left of it
        press(&mut w, 80, false);
        let kinds: Vec<_> = w.props().iter().map(|q| (q.kind, q.state)).collect();
        assert_eq!(kinds, [(Kind::Rock, State::Rest)]);
    }

    #[test]
    fn a_barrel_takes_its_neighbours_along_and_burns() {
        let Some(mut w) = world() else { return };
        let u = w.depth_unit();
        w.free.feel.wild.elements = true;
        stand(&mut w, 0, -300.0 * u, 0.0);
        stand(&mut w, 1, 40.0 * u, 0.0);
        only(&mut w, Kind::Barrel, 0.0);
        let crate_by = Prop {
            kind: Kind::Crate,
            at: [0.0, 60.0 * u, 0.0],
            ..w.props()[0]
        };
        w.free.props.list.push(crate_by);
        w.free.props.list[0].life = 0;
        let life = w.players[1].life;
        press(&mut w, 3, false);
        assert!(w.players[1].life < life);
        assert!(w.props().iter().all(|q| q.state == State::Broken));
        assert_eq!(w.patches().len(), 1);
    }

    #[test]
    fn computers_use_them_the_same_way_twice() {
        let fight = || {
            let mut w = world()?;
            w.players[0].ai_level = 8;
            w.players[1].ai_level = 8;
            let u = w.depth_unit();
            stand(&mut w, 1, 300.0 * u, 0.0);
            let (mut held, mut broke) = (0, 0);
            for _ in 0..3600 {
                w.step(&[]);
                let had = |s: fn(&State) -> bool| w.props().iter().any(|q| s(&q.state));
                held += i32::from(had(|s| matches!(s, State::Held(_))));
                broke += i32::from(had(|s| *s == State::Broken));
            }
            Some((w.deep_checksum(), held, broke))
        };
        let Some(a) = fight() else { return };
        assert_eq!(Some(a), fight());
        assert!(a.1 > 0 && a.2 > 0, "{a:?}");
    }
}
