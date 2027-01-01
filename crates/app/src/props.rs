//! The rocks, crates, barrels and pillars of an Arena Brawl
//! ([`rugen_sim::props`]): small solids made here, turned and lit as the
//! camera sees them, each at its place among the fighters.

use rugen_render::{Blend, Quad, Renderer, Tint};
use rugen_sim::props::{Kind, PIECES, Prop, State};
use rugen_sim::ruin::{FALLS, Fall};
use rugen_sim::world::World;
use std::f32::consts::TAU;

/// A number from 0 to 1 that is always the same for `n`.
fn chance(n: u32) -> f32 {
    let n = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    let n = (n ^ (n >> 15)).wrapping_mul(0x85eb_ca6b);
    ((n ^ (n >> 13)) & 0xffff) as f32 / 65535.0
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] - b[k])
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn mix(a: V3, b: V3, t: f32) -> V3 {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// Where the light comes from: x, near, up.
const LIGHT: V3 = [-0.45, 0.35, 0.82];
const STONE: V3 = [0.60, 0.54, 0.47];
const WOOD: V3 = [0.66, 0.44, 0.24];
const DARK_WOOD: V3 = [0.40, 0.25, 0.13];
const PAINT: V3 = [0.80, 0.16, 0.12];
const IRON: V3 = [0.30, 0.31, 0.34];
const MARBLE: V3 = [0.80, 0.77, 0.70];

pub struct Pen<'a> {
    w: &'a World,
    r: &'a mut Renderer,
    /// Where the floor's 0 is on the screen.
    floor: f32,
    tint: Tint,
    /// To the camera: x, near, up.
    eye: V3,
    u: f32,
}

impl<'a> Pen<'a> {
    pub fn new(w: &'a World, r: &'a mut Renderer, floor: f32, tint: Tint) -> Self {
        let cam = &w.free.cam;
        let (s, c) = (libm::sinf(cam.yaw), libm::cosf(cam.yaw));
        let (up, flat) = (libm::sinf(cam.pitch), libm::cosf(cam.pitch));
        Self {
            w,
            r,
            floor,
            tint,
            eye: [-s * flat, c * flat, up],
            u: w.depth_unit(),
        }
    }

    fn put(&self, p: V3) -> [f32; 2] {
        let [x, lift, ..] = self.w.free_point(p);
        [x, self.floor + lift]
    }

    fn quad(&mut self, corners: [[f32; 2]; 4], color: [f32; 4], glows: bool) {
        self.r.draw_quad(&Quad {
            tex: self.r.white(),
            pal: None,
            corners,
            color,
            tint: self.tint,
            blend: if glows {
                Blend::Add { src: 255, dst: 255 }
            } else {
                Blend::Alpha
            },
            clip: None,
            strips: 1,
        });
    }

    /// A side of a solid whose middle is `mid`: only where the camera sees it.
    fn face(&mut self, c: [V3; 4], mid: V3, color: V3, a: f32) -> bool {
        let center: V3 = [0, 1, 2].map(|k| (c[0][k] + c[1][k] + c[2][k] + c[3][k]) / 4.0);
        // (two corners may be one)
        let mut n = cross(sub(c[2], c[0]), sub(c[3], c[1]));
        let long = libm::sqrtf(dot(n, n));
        if long < 1e-4 {
            return false;
        }
        n = n.map(|v| v / long);
        if dot(n, sub(center, mid)) < 0.0 {
            n = n.map(|v| -v);
        }
        if dot(n, self.eye) <= 0.02 {
            return false;
        }
        let lit = 0.48 + 0.62 * dot(n, LIGHT).max(0.0);
        let [r, g, b] = color.map(|v| (v * lit).min(1.0));
        let corners = c.map(|p| self.put(p));
        self.quad(corners, [r, g, b, a], false);
        true
    }

    /// Something flat on a side: part of it, from the corners' shares.
    fn strip(&mut self, c: [V3; 4], [x0, y0, x1, y1]: [f32; 4], color: [f32; 4]) {
        let at = |x: f32, y: f32| mix(mix(c[0], c[1], x), mix(c[3], c[2], x), y);
        let corners = [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)].map(|p| self.put(p));
        self.quad(corners, color, false);
    }

    /// Rings of `n` corners one over the other: (radius, height) before the
    /// unit, each corner moved by `bend`.
    fn rings(
        &mut self,
        q: &Prop,
        n: usize,
        rings: &[(f32, f32)],
        colors: &[V3],
        bend: impl Fn(usize, usize) -> f32,
    ) {
        let spin = Spin::of(q, self.u);
        let at = |k: usize, i: usize| {
            let a = (i % n) as f32 / n as f32 * TAU;
            let (r, y) = rings[k];
            let r = r * bend(k, i % n);
            spin.place([libm::cosf(a) * r, libm::sinf(a) * r, y])
        };
        let mid = spin.place([0.0, 0.0, q.kind.size()[1] / 2.0]);
        for k in 0..rings.len() - 1 {
            for i in 0..n {
                let c = [at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i)];
                let tone = 0.9 + 0.2 * chance(q.seed ^ (k * 31 + i) as u32);
                let color = colors[k.min(colors.len() - 1)].map(|v| v * tone);
                self.face(c, mid, color, 1.0);
            }
        }
        // the top, and the foot once it has rolled over
        for k in [0, rings.len() - 1] {
            let color = colors[k.min(colors.len() - 1)];
            let hub = spin.place([0.0, 0.0, rings[k].1]);
            for i in (0..n).step_by(2) {
                let c = [hub, at(k, i), at(k, i + 1), at(k, i + 2)];
                self.face(c, mid, color.map(|v| v * 1.05), 1.0);
            }
        }
    }

    fn rock(&mut self, q: &Prop) {
        let [r, h] = q.kind.size();
        let rings = [
            (r * 0.86, 0.0),
            (r * 1.06, h * 0.30),
            (r * 0.90, h * 0.66),
            (r * 0.42, h),
        ];
        let seed = q.seed;
        let stone = [0.94, 1.0, 1.08].map(|k| STONE.map(|v| v * k));
        self.rings(q, 8, &rings, &stone, |k, i| {
            0.80 + 0.34 * chance(seed ^ (k * 8 + i) as u32)
        });
    }

    fn barrel(&mut self, q: &Prop) {
        let [r, h] = q.kind.size();
        let rings = [
            (r * 0.86, 0.0),
            (r * 0.95, h * 0.14),
            (r * 1.0, h * 0.22),
            (r * 1.06, h * 0.5),
            (r * 1.0, h * 0.78),
            (r * 0.95, h * 0.86),
            (r * 0.86, h),
        ];
        // a light band in the middle says what it is
        let warn = [0.95, 0.75, 0.15];
        let colors = [IRON, PAINT, PAINT, warn, IRON, PAINT, IRON];
        self.rings(q, 10, &rings, &colors, |_, _| 1.0);
    }

    fn pillar(&mut self, q: &Prop) {
        let [r, h] = q.kind.size();
        let even = |_: usize, _: usize| 1.0;
        let low = MARBLE.map(|v| v * 0.9);
        self.rings(q, 8, &[(r * 1.25, 0.0), (r * 1.25, h * 0.08)], &[low], even);
        let shaft = [(r * 0.92, h * 0.08), (r * 0.82, h * 0.9)];
        self.rings(q, 8, &shaft, &[MARBLE], even);
        let top = [(r * 1.0, h * 0.9), (r * 1.25, h)];
        self.rings(q, 8, &top, &[low], even);
    }

    fn crate_(&mut self, q: &Prop) {
        let [r, h] = q.kind.size();
        let spin = Spin::of(q, self.u);
        let r = r * 0.9;
        let p = |x: f32, z: f32, y: f32| spin.place([x * r, z * r, y * h]);
        let mid = p(0.0, 0.0, 0.5);
        let side = |a: [f32; 2], b: [f32; 2]| {
            [
                p(a[0], a[1], 0.0),
                p(b[0], b[1], 0.0),
                p(b[0], b[1], 1.0),
                p(a[0], a[1], 1.0),
            ]
        };
        let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let lid = |y: f32| corners.map(|[x, z]| p(x, z, y));
        let sides = [0, 1, 2, 3].map(|k| side(corners[k], corners[(k + 1) % 4]));
        for c in [lid(0.0)].into_iter().chain(sides).chain([lid(1.0)]) {
            if !self.face(c, mid, WOOD, 1.0) {
                continue;
            }
            // boards, a frame, and a board across
            let [dr, dg, db] = DARK_WOOD;
            for k in 1..4 {
                let y = k as f32 / 4.0;
                self.strip(c, [0.0, y - 0.015, 1.0, y + 0.015], [dr, dg, db, 0.8]);
            }
            let frame = [dr, dg, db, 0.62];
            for s in [
                [0.0, 0.0, 1.0, 0.13],
                [0.0, 0.87, 1.0, 1.0],
                [0.0, 0.13, 0.12, 0.87],
                [0.88, 0.13, 1.0, 0.87],
            ] {
                self.strip(c, s, frame);
            }
            let at = |x: f32, y: f32| mix(mix(c[0], c[1], x), mix(c[3], c[2], x), y);
            let across = [
                at(0.12, 0.13),
                at(0.26, 0.13),
                at(0.88, 0.87),
                at(0.74, 0.87),
            ];
            let across = across.map(|p| self.put(p));
            self.quad(across, frame, false);
        }
    }

    /// Cracks, once it was struck.
    fn cracks(&mut self, q: &Prop) {
        let lost = q.kind.tough() - q.life;
        if lost <= 0 || !matches!(q.kind, Kind::Rock | Kind::Pillar) {
            return;
        }
        let [r, h] = q.kind.size().map(|v| v * self.u);
        let side = [self.eye[1], -self.eye[0]];
        let n = lost as u32 * 2;
        for k in 0..n {
            let s = q.seed ^ k.wrapping_mul(77);
            let mut x = (chance(s) - 0.5) * r;
            let mut y = h * (0.25 + 0.6 * chance(s + 1));
            let mut last = None;
            for j in 0..4u32 {
                let front = r * 0.85;
                let p = [
                    q.at[0] + side[0] * x + self.eye[0] * front,
                    q.at[1] + side[1] * x + self.eye[1] * front,
                    q.at[2] + y,
                ];
                let to = self.put(p);
                if let Some(from) = last {
                    self.line(from, to, 0.6 * self.u, [0.12, 0.09, 0.07, 0.85]);
                }
                last = Some(to);
                x += (chance(s + 5 + j) - 0.5) * r * 0.6;
                y -= h * 0.09;
            }
        }
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], wide: f32, color: [f32; 4]) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = libm::hypotf(dx, dy).max(1e-3);
        let (nx, ny) = (-dy / l * wide, dx / l * wide);
        let corners = [
            [a[0] + nx, a[1] + ny],
            [b[0] + nx, b[1] + ny],
            [b[0] - nx, b[1] - ny],
            [a[0] - nx, a[1] - ny],
        ];
        self.quad(corners, color, false);
    }

    /// A disc on the floor, or a ball's outline in the air.
    fn disc(&mut self, at: V3, r: f32, color: [f32; 4], glows: bool) {
        let edge = |k: usize| {
            let a = k as f32 / 12.0 * TAU;
            [at[0] + libm::cosf(a) * r, at[1] + libm::sinf(a) * r, at[2]]
        };
        let mid = self.put(at);
        for k in (0..12).step_by(2) {
            let p = [0, 1, 2].map(|n| self.put(edge(k + n)));
            self.quad([mid, p[0], p[1], p[2]], color, glows);
        }
    }

    /// A round puff facing the camera.
    fn puff(&mut self, at: V3, r: f32, color: [f32; 4], glows: bool) {
        let [x, y] = self.put(at);
        let r = r * self.w.free_point(at)[2];
        let edge = |k: usize| {
            let a = k as f32 / 10.0 * TAU;
            [x + libm::cosf(a) * r, y + libm::sinf(a) * r]
        };
        for k in (0..10).step_by(2) {
            self.quad([[x, y], edge(k), edge(k + 1), edge(k + 2)], color, glows);
        }
    }

    /// What is left of a thing of the stage for a while.
    pub fn fall(&mut self, f: &Fall) {
        let u = self.u;
        let (r, high) = (f.r / u, f.high / u);
        // from its top down, so that it seems to come down
        let n = (r * 0.5 + high * 0.12).clamp(8.0, 34.0) as u32;
        let a = ((FALLS - f.age) as f32 / 25.0).clamp(0.0, 1.0);
        let t = f.age as f32;
        for k in 0..n {
            let s = f.seed.wrapping_add(k * 91);
            let (turn, fast) = (chance(s) * TAU, 0.3 + 1.6 * chance(s + 1));
            let y =
                high.min(150.0) * chance(s + 2) + (1.0 + 2.2 * chance(s + 3)) * t - 0.12 * t * t;
            let size = (r * 0.18).clamp(3.0, 11.0) * (0.5 + chance(s + 4));
            let far = r * chance(s + 5) + fast * t;
            let at = [
                f.at[0] + libm::cosf(turn) * far * u,
                f.at[1] + libm::sinf(turn) * far * u,
            ];
            let floor = self.w.ground_at(at).unwrap_or(f.at[2]);
            let at = [at[0], at[1], (f.at[2] + y * u).max(floor + size * 0.4 * u)];
            self.chip(at, size * u, t * 0.16 + chance(s + 6) * TAU, STONE, a);
        }
        for k in 0..10u32 {
            let s = f.seed.wrapping_add(500 + k);
            let turn = chance(s) * TAU;
            let far = r * (0.4 + 0.9 * chance(s + 1)) + 14.0 * (1.0 - 1.0 / (1.0 + t * 0.1));
            let at = [
                f.at[0] + libm::cosf(turn) * far * u,
                f.at[1] + libm::sinf(turn) * far * u,
                f.at[2] + (high.min(90.0) * chance(s + 2) * 0.7 + 8.0 + t * 0.1) * u,
            ];
            let size = (r * 0.35).clamp(9.0, 30.0) + t * 0.25;
            self.puff(at, size * u, [0.68, 0.62, 0.54, 0.24 * a], false);
        }
    }

    /// A chip of something, turned by `spin`.
    fn chip(&mut self, at: V3, size: f32, spin: f32, color: V3, a: f32) {
        let tall = size * 0.7;
        let (c, z) = (libm::cosf(spin) * size, libm::sinf(spin) * size);
        let tip = [at[0], at[1], at[2] + tall];
        let foot = [at[0], at[1], at[2] - tall];
        let ring = [[c, z], [-z, c], [-c, -z], [z, -c]].map(|[x, z]| [at[0] + x, at[1] + z]);
        for j in 0..4 {
            let (b, d) = (ring[j], ring[(j + 1) % 4]);
            let (b, d) = ([b[0], b[1], at[2]], [d[0], d[1], at[2]]);
            self.face([tip, b, d, d], at, color, a);
            self.face([foot, b, d, d], at, color, a);
        }
    }

    /// What flies off one that broke.
    fn pieces(&mut self, q: &Prop) {
        let t = q.age as f32;
        let a = (1.0 - t / PIECES as f32).clamp(0.0, 1.0);
        let [r, h] = q.kind.size();
        let (color, n) = match q.kind {
            Kind::Rock => (STONE, 12),
            Kind::Crate => (WOOD, 12),
            Kind::Barrel => (PAINT, 10),
            Kind::Pillar => (MARBLE, 18),
        };
        let u = self.u;
        let floor = self.w.ground_at([q.at[0], q.at[1]]).unwrap_or(q.at[2]);
        for k in 0..n {
            let s = q.seed.wrapping_add(k * 53);
            let (turn, fast) = (chance(s) * TAU, 1.2 + 2.6 * chance(s + 1));
            let up = 1.8 + 3.4 * chance(s + 2);
            let high = h * chance(s + 3);
            let y = (high + up * t - 0.11 * t * t).max(1.5);
            let at = [
                q.at[0] + libm::cosf(turn) * (r * 0.4 + fast * t) * u,
                q.at[1] + libm::sinf(turn) * (r * 0.4 + fast * t) * u,
                q.at[2].max(floor) + y * u,
            ];
            let size = (2.2 + 4.2 * chance(s + 4)) * u;
            self.chip(at, size, t * 0.25 + chance(s + 5) * TAU, color, a);
        }
        // dust
        let mid = q.at[2].max(floor) + h * 0.4 * u;
        for k in 0..6u32 {
            let s = q.seed.wrapping_add(900 + k);
            let turn = chance(s) * TAU;
            let far = (4.0 + 15.0 * (1.0 - 1.0 / (1.0 + t * 0.12))) * u;
            let at = [
                q.at[0] + libm::cosf(turn) * far,
                q.at[1] + libm::sinf(turn) * far,
                mid + t * 0.12 * u,
            ];
            let size = (7.0 + 0.35 * t) * u;
            self.puff(at, size, [0.72, 0.66, 0.58, 0.20 * a], false);
        }
        if q.kind != Kind::Barrel || t > 22.0 {
            return;
        }
        // the flash, then balls of fire
        let hot = 1.0 - t / 22.0;
        let at = [q.at[0], q.at[1], mid];
        self.puff(
            at,
            (16.0 + 3.2 * t) * u,
            [0.9 * hot, 0.35 * hot, 0.08 * hot, 1.0],
            true,
        );
        self.puff(
            at,
            (10.0 + 1.6 * t) * u,
            [0.9 * hot, 0.75 * hot, 0.35 * hot, 1.0],
            true,
        );
        for k in 0..8u32 {
            let s = q.seed.wrapping_add(700 + k);
            let turn = chance(s) * TAU;
            let far = (6.0 + 2.6 * t) * u;
            let at = [
                at[0] + libm::cosf(turn) * far,
                at[1] + libm::sinf(turn) * far,
                at[2] + (chance(s + 1) * 1.8 * t) * u,
            ];
            let c = [0.85 * hot, 0.32 * hot, 0.05 * hot, 1.0];
            self.puff(at, (9.0 + 0.5 * t) * u, c, true);
        }
    }

    pub fn draw(&mut self, s: &Seen) {
        match s {
            Seen::Prop(q) => self.prop(q),
            Seen::Fall(f) => self.fall(f),
        }
    }

    fn prop(&mut self, q: &Prop) {
        match (q.state, q.kind) {
            (State::Broken, _) => return self.pieces(q),
            (_, Kind::Rock) => self.rock(q),
            (_, Kind::Crate) => self.crate_(q),
            (_, Kind::Barrel) => self.barrel(q),
            (_, Kind::Pillar) => self.pillar(q),
        }
        if q.state == State::Rest {
            self.cracks(q);
        }
    }

    /// Their shadows, and a ring around the one the player could take.
    pub fn floor(&mut self, near: Option<usize>) {
        for (k, q) in self.w.props().iter().enumerate() {
            if q.state == State::Broken {
                continue;
            }
            let Some(y) = self.w.ground_at([q.at[0], q.at[1]]) else {
                continue;
            };
            let r = q.kind.size()[0] * self.u;
            let high = ((q.at[2] - y) / (120.0 * self.u)).clamp(0.0, 1.0);
            let at = [q.at[0], q.at[1], y];
            let dark = 0.36 * (1.0 - 0.7 * high);
            self.disc(at, r * 1.25, [0.0, 0.0, 0.0, dark * 0.5], false);
            self.disc(at, r, [0.0, 0.0, 0.0, dark], false);
            if near == Some(k) {
                let beat = 1.0 + 0.06 * libm::sinf(self.w.frame as f32 * 0.16);
                let far = r * 1.45 * beat;
                let edge = |k: usize| {
                    let a = k as f32 / 20.0 * TAU;
                    [at[0] + libm::cosf(a) * far, at[1] + libm::sinf(a) * far, y]
                };
                for k in 0..20 {
                    let (a, b) = (self.put(edge(k)), self.put(edge(k + 1)));
                    self.line(a, b, 1.1 * self.u, [1.0, 0.85, 0.2, 0.95]);
                }
            }
        }
    }
}

/// How one stands: turned, and rolled over around its middle.
struct Spin {
    at: V3,
    turn: [f32; 2],
    roll: [f32; 2],
    half: f32,
    u: f32,
}

impl Spin {
    fn of(q: &Prop, u: f32) -> Self {
        Self {
            at: q.at,
            turn: [libm::sinf(q.turn), libm::cosf(q.turn)],
            roll: [libm::sinf(q.roll), libm::cosf(q.roll)],
            half: q.kind.size()[1] / 2.0,
            u,
        }
    }

    fn place(&self, [x, z, y]: V3) -> V3 {
        let y = y - self.half;
        // (over the way it goes)
        let (x, y) = (
            x * self.roll[1] + y * self.roll[0],
            y * self.roll[1] - x * self.roll[0],
        );
        let (x, z) = (
            x * self.turn[1] - z * self.turn[0],
            x * self.turn[0] + z * self.turn[1],
        );
        [
            self.at[0] + x * self.u,
            self.at[1] + z * self.u,
            self.at[2] + (y + self.half) * self.u,
        ]
    }
}

/// Something to draw among the fighters.
pub enum Seen {
    Prop(Prop),
    Fall(Fall),
}

/// Each with how near it is to the camera, the farthest first.
pub fn in_order(w: &World) -> Vec<(f32, Seen)> {
    let u = w.depth_unit();
    let near = |q: &Prop| {
        let near = w.free_point(q.at)[3] / u;
        // (over a head: just in front of it)
        near + if matches!(q.state, State::Held(_)) {
            1.0
        } else {
            0.0
        }
    };
    let props = w.props().iter().map(|q| (near(q), Seen::Prop(*q)));
    let falls = w.falls().iter();
    let falls = falls.map(|f| (w.free_point(f.at)[3] / u, Seen::Fall(*f)));
    let mut all: Vec<_> = props.chain(falls).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}
