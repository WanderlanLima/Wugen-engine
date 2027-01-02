//! An Arena Brawl's burning, frozen, crackling and scorched ground
//! ([`rugen_sim::elements`]), drawn under the fighters.

use rugen_render::{Blend, Quad, Renderer, Tint};
use rugen_sim::elements::{Element, Patch};
use rugen_sim::world::World;
use std::f32::consts::TAU;

/// Corners of a disc's edge.
const SIDES: usize = 12;
/// It comes up and goes away in so many ticks.
const COMES: f32 = 8.0;
const GOES: f32 = 60.0;
/// A laser's mark glows so long.
const HOT: f32 = 90.0;

/// A number from 0 to 1 that is always the same for `n`.
fn chance(n: u32) -> f32 {
    let n = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    let n = (n ^ (n >> 15)).wrapping_mul(0x85eb_ca6b);
    ((n ^ (n >> 13)) & 0xffff) as f32 / 65535.0
}

struct Pen<'a> {
    w: &'a World,
    r: &'a mut Renderer,
    /// Where the floor's 0 is on the screen.
    floor: f32,
}

impl Pen<'_> {
    /// A place on the patch's ground, `up` over it.
    fn at(&self, q: &Patch, [x, z]: [f32; 2], up: f32) -> [f32; 2] {
        let [x, lift, ..] = self
            .w
            .free_point([q.at[0] + x * q.r, q.at[1] + z * q.r, q.at[2] + up]);
        [x, self.floor + lift]
    }

    fn quad(&mut self, corners: [[f32; 2]; 4], color: [f32; 4], glows: bool) {
        self.r.draw_quad(&Quad {
            tex: self.r.white(),
            pal: None,
            corners,
            color,
            tint: Tint::default(),
            blend: if glows {
                Blend::Add { src: 255, dst: 255 }
            } else {
                Blend::Alpha
            },
            clip: None,
            strips: 1,
        });
    }

    /// A disc of `size` (1 = the patch), its edge uneven by the patch's own
    /// chance.
    fn disc(&mut self, q: &Patch, seed: u32, size: f32, color: [f32; 4], glows: bool) {
        let mid = self.at(q, [0.0; 2], 0.0);
        let edge = |k: usize| {
            let k = k % SIDES;
            let a = k as f32 / SIDES as f32 * TAU;
            let far = size * (0.82 + 0.18 * chance(seed + k as u32));
            [libm::cosf(a) * far, libm::sinf(a) * far]
        };
        // (two sides a quad: no fold in the middle)
        for k in (0..SIDES).step_by(2) {
            let p = [0, 1, 2].map(|n| self.at(q, edge(k + n), 0.0));
            self.quad([mid, p[0], p[1], p[2]], color, glows);
        }
    }

    /// A thin line on the ground.
    fn line(&mut self, a: [f32; 2], b: [f32; 2], wide: f32, color: [f32; 4], glows: bool) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = libm::hypotf(dx, dy).max(1e-3);
        let (nx, ny) = (-dy / l * wide, dx / l * wide);
        let corners = [
            [a[0] + nx, a[1] + ny],
            [b[0] + nx, b[1] + ny],
            [b[0] - nx, b[1] - ny],
            [a[0] - nx, a[1] - ny],
        ];
        self.quad(corners, color, glows);
    }
}

/// A ring on the ground about `at`, `far` wide and `wide` thick.
fn ring(
    w: &World,
    r: &mut Renderer,
    floor: f32,
    at: [f32; 3],
    [far, wide]: [f32; 2],
    color: [f32; 4],
) {
    const PARTS: usize = 28;
    let spot = |k: usize, far: f32| {
        let a = (k % PARTS) as f32 / PARTS as f32 * TAU;
        let [x, lift, ..] = w.free_point([
            at[0] + libm::cosf(a) * far,
            at[1] + libm::sinf(a) * far,
            at[2],
        ]);
        [x, floor + lift]
    };
    let tex = r.white();
    for k in 0..PARTS {
        r.draw_quad(&Quad {
            tex,
            pal: None,
            corners: [
                spot(k, far - wide),
                spot(k, far),
                spot(k + 1, far),
                spot(k + 1, far - wide),
            ],
            color,
            tint: Tint::default(),
            blend: Blend::Alpha,
            clip: None,
            strips: 1,
        });
    }
}

/// Two a side: whose feet are whose. The player's ring is the one that fills.
pub fn rings(w: &World, r: &mut Renderer, floor: f32) {
    let Some(main) = w.free_main().filter(|_| w.free_team()) else {
        return;
    };
    let (u, foe, own) = (w.depth_unit(), w.free_foe(main), w.foes_own());
    for (i, p) in w.players.iter().enumerate() {
        if p.removed || p.standby || p.helper_index > 0 || !p.player_type || !p.alive() {
            continue;
        }
        let at = w.free_spot(i);
        let at = [at.x, at.z, at.y];
        let color = if own == Some(i) {
            OWN
        } else if p.team == w.players[main].team {
            [0.35, 0.8, 1.0, 0.8]
        } else if foe == Some(i) {
            [1.0, 0.27, 0.2, 0.9]
        } else {
            continue;
        };
        if own == Some(i) {
            let beat = 0.5 + 0.5 * libm::sinf(w.frame as f32 * 0.12);
            ring(
                w,
                r,
                floor,
                at,
                [34.0 * u, 34.0 * u],
                faded(color, 0.22 + 0.12 * beat),
            );
            ring(w, r, floor, at, [40.0 * u, 7.0 * u], [0.0, 0.0, 0.0, 0.45]);
            ring(w, r, floor, at, [39.0 * u, 5.0 * u], color);
        } else {
            ring(w, r, floor, at, [30.0 * u, 3.0 * u], color);
        }
    }
}

/// The player's own colour, two a side.
pub const OWN: [f32; 4] = [0.25, 1.0, 0.45, 1.0];

fn faded(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// Every patch, the ones that glow after the others.
pub fn draw(w: &World, r: &mut Renderer, floor: f32) {
    if w.patches().is_empty() {
        return;
    }
    let u = w.depth_unit();
    let mut pen = Pen { w, r, floor };
    let seed = |q: &Patch| (q.at[0] as i32 as u32).wrapping_mul(31) ^ (q.at[1] as i32 as u32);
    let shown = |q: &Patch| {
        (q.age as f32 / COMES)
            .min(q.left as f32 / GOES)
            .clamp(0.0, 1.0)
    };
    for q in w.patches() {
        let (s, a) = (seed(q), shown(q));
        match q.kind {
            Element::Fire => {
                pen.disc(q, s, 1.0, [0.10, 0.04, 0.02, 0.60 * a], false);
                pen.disc(q, s + 50, 0.72, [0.06, 0.02, 0.01, 0.60 * a], false);
            }
            Element::Ice => {
                pen.disc(q, s, 1.0, [0.55, 0.82, 0.98, 0.42 * a], false);
                pen.disc(q, s + 50, 0.78, [0.82, 0.95, 1.0, 0.40 * a], false);
                for k in 0..5 {
                    // cracks from the middle
                    let t = (k as f32 + chance(s + 80 + k)) / 5.0 * TAU;
                    let (p, m) = (
                        pen.at(q, [libm::cosf(t) * 0.8, libm::sinf(t) * 0.8], 0.0),
                        pen.at(q, [libm::cosf(t) * 0.15, libm::sinf(t) * 0.15], 0.0),
                    );
                    pen.line(m, p, 0.5 * u, [1.0, 1.0, 1.0, 0.65 * a], false);
                }
            }
            Element::Shock => pen.disc(q, s, 0.95, [0.10, 0.10, 0.28, 0.40 * a], false),
            Element::Volt => pen.disc(q, s, 0.95, [0.20, 0.15, 0.03, 0.40 * a], false),
            Element::Laser => {
                // scorched around, glass in the middle
                pen.disc(q, s, 1.0, [0.08, 0.06, 0.06, 0.55 * a], false);
                pen.disc(q, s + 50, 0.6, [0.30, 0.36, 0.40, 0.55 * a], false);
                let (l, m) = (
                    pen.at(q, [-0.35, -0.12], 0.0),
                    pen.at(q, [0.25, -0.28], 0.0),
                );
                pen.line(l, m, 0.7 * u, [0.85, 0.95, 1.0, 0.45 * a], false);
            }
        }
    }
    for q in w.patches() {
        let (s, a) = (seed(q), shown(q));
        match q.kind {
            Element::Fire => {
                let beat = libm::sinf(q.age as f32 * 0.25) * 0.03;
                pen.disc(
                    q,
                    s + 50,
                    0.75,
                    [0.32 * a, (0.10 + beat) * a, 0.0, 1.0],
                    true,
                );
                pen.disc(q, s + 70, 0.4, [0.22 * a, 0.09 * a, 0.0, 1.0], true);
                let n = (q.r / (4.0 * u)).clamp(6.0, 12.0) as u32;
                for k in 0..n {
                    // a flame rises, thins and begins again somewhere else
                    let clock = q.age as u32 + (chance(s + k) * 26.0) as u32;
                    let (life, t) = (clock / 26, (clock % 26) as f32 / 26.0);
                    let place = s ^ life.wrapping_mul(97).wrapping_add(k * 13);
                    let (turn, far) = (chance(place) * TAU, libm::sqrtf(chance(place + 1)) * 0.8);
                    let on = [libm::cosf(turn) * far, libm::sinf(turn) * far];
                    let tall = (20.0 + 18.0 * chance(place + 2)) * u;
                    let foot = pen.at(q, on, tall * t * 0.35);
                    let tip = pen.at(q, on, tall * (0.55 + 0.6 * t));
                    let wide = 4.2 * u * (1.0 - t * 0.8);
                    let mid = [foot[0], foot[1] + (tip[1] - foot[1]) * 0.22];
                    let c = (1.0 - t) * a;
                    let body = [foot, [mid[0] - wide, mid[1]], tip, [mid[0] + wide, mid[1]]];
                    pen.quad(body, [0.95 * c, 0.42 * c, 0.06 * c, 1.0], true);
                    let core = body.map(|p| [mid[0] + (p[0] - mid[0]) * 0.5, p[1]]);
                    pen.quad(core, [0.5 * c, 0.4 * c, 0.1 * c, 1.0], true);
                }
            }
            Element::Ice => {}
            Element::Laser => {
                // still hot for a while
                let c = (1.0 - q.age as f32 / HOT).max(0.0) * a;
                if c > 0.0 {
                    pen.disc(q, s + 50, 0.62, [0.95 * c, 0.40 * c, 0.10 * c, 1.0], true);
                }
            }
            Element::Shock | Element::Volt => {
                let [glow, edge, core] = if q.kind == Element::Volt {
                    [[0.26, 0.20, 0.03], [0.65, 0.45, 0.05], [0.90, 0.80, 0.45]]
                } else {
                    [[0.05, 0.10, 0.30], [0.10, 0.25, 0.70], [0.80, 0.85, 0.50]]
                }
                .map(|[r, g, b]: [f32; 3]| [r * a, g * a, b * a, 1.0]);
                pen.disc(q, s, 0.8, glow, true);
                for k in 0..4u32 {
                    // a bolt over the ground, another one every few ticks
                    let n = s ^ (q.age as u32 / 4).wrapping_mul(131).wrapping_add(k * 17);
                    if chance(n) < 0.3 {
                        continue;
                    }
                    let turn = chance(n + 1) * TAU;
                    let mut last = pen.at(q, [libm::cosf(turn) * 0.9, libm::sinf(turn) * 0.9], 0.0);
                    for j in 1..5u32 {
                        let t = 0.9 - 0.4 * j as f32;
                        let off = (chance(n + 1 + j) - 0.5) * 0.6;
                        let on = [
                            libm::cosf(turn) * t - libm::sinf(turn) * off,
                            libm::sinf(turn) * t + libm::cosf(turn) * off,
                        ];
                        let next = pen.at(q, on, 3.0 * u * chance(n + 9 + j));
                        pen.line(last, next, 1.3 * u, edge, true);
                        pen.line(last, next, 0.45 * u, core, true);
                        last = next;
                    }
                }
            }
        }
    }
}
