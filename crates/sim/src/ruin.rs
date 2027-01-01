//! What a fight does to the ground of an Arena Brawl: craters where
//! something heavy came down, and the rocks, trees and pillars of the stage's
//! own model ([`crate::ground::Thing`]) gone to pieces.
//!
//! The list is all there is to know: the ground's heights follow from it, and
//! so does what is drawn. It lasts as long as the match, over its rounds.

use crate::ground::Crater;
use crate::props::Kind;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};
use std::sync::Arc;

/// One that broke: its pieces are to be seen for [`FALLS`] ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    pub at: [f32; 3],
    pub r: f32,
    pub high: f32,
    pub age: i32,
    pub seed: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ruin {
    craters: Vec<Crater>,
    /// Of the ground's things, in the order they broke.
    broken: Vec<u32>,
    /// Those struck: which, the blows it took, ticks no blow counts.
    struck: Vec<(u32, i32, i32)>,
    falls: Vec<Fall>,
    was: Vec<Was>,
    /// Ticks until the next crater by a fall.
    rest: i32,
}

/// A fighter last tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Was {
    at: [f32; 2],
    /// How fast it went along the ground.
    fast: f32,
    feet: f32,
    /// The highest over the ground since it left it.
    peak: f32,
    /// Ticks until its super digs again.
    rest: i32,
}

pub const FALLS: i32 = 70;
/// No more than so many craters.
const MOST: usize = 24;
/// A new one this near (of the old one's radius) changes nothing.
const APART: f32 = 0.6;
/// Who is thrown this high, or falls this fast, leaves one.
const HIGH: f32 = 80.0;
const HARD: f32 = 7.0;
const REST: i32 = 45;
/// Radius and depth: of a fall, of a super, of a barrel, of a thrown rock.
const FALL: [f32; 2] = [38.0, 9.0];
const SUPER: [f32; 2] = [54.0, 13.0];
pub(crate) const BLAST: [f32; 2] = [46.0, 12.0];
pub(crate) const STONE: [f32; 2] = [24.0, 5.0];
/// States from here on are supers.
const SUPERS: i32 = 3000;
const SUPER_RESTS: i32 = 100;
/// The blows one thrown into a thing, or a barrel beside it, counts for.
const THROWN: i32 = 4;
const FAST: f32 = 2.5;
const COOL: i32 = 14;
const BODY: f32 = 10.0;

impl World {
    /// What is left of an Arena Brawl's ground: its craters and its broken
    /// things.
    pub fn ruin(&self) -> (&[Crater], &[u32]) {
        (&self.free.ruin.craters, &self.free.ruin.broken)
    }

    /// The pieces in the air.
    pub fn falls(&self) -> &[Fall] {
        &self.free.ruin.falls
    }

    /// A crater at `at`, if the ground there can have one.
    pub(crate) fn dig(&mut self, at: [f32; 2], [r, deep]: [f32; 2]) -> bool {
        let u = self.depth_unit();
        if self.free.ground.is_none() || self.free.ruin.craters.len() >= MOST {
            return false;
        }
        let Some(y) = self.ground_at(at) else {
            return false;
        };
        let near = |c: &Crater| {
            libm::hypotf(c.at[0] - at[0], c.at[1] - at[1]) < c.r * APART && (c.y - y).abs() < c.r
        };
        if self.free.ruin.craters.iter().any(near) {
            return false;
        }
        // (on a slope or beside a wall a smaller one, or none)
        let even = |k: f32| {
            (0..8).all(|n| {
                let a = n as f32 * core::f32::consts::FRAC_PI_4;
                let to = [
                    at[0] + libm::cosf(a) * r * k * u,
                    at[1] + libm::sinf(a) * r * k * u,
                ];
                self.ground_at(to)
                    .is_some_and(|h| (h - y).abs() <= r * k * 0.45 * u)
            })
        };
        let Some(k) = [1.0, 0.6].into_iter().find(|k| even(*k)) else {
            return false;
        };
        let crater = Crater {
            at,
            y,
            r: r * k * u,
            deep: deep * k * u,
        };
        if let Some(g) = &mut self.free.ground {
            Arc::make_mut(g).dig(&crater);
        }
        self.free.ruin.craters.push(crater);
        self.art_shake(14, 180.0, 5.0 * k);
        true
    }

    /// `blows` on the ground's thing `k`, by `by`: does it break?
    fn ruin_strike(&mut self, k: u32, blows: i32, by: usize) -> bool {
        let Some(g) = &self.free.ground else {
            return false;
        };
        let things = g.things.clone();
        let Some(t) = things.get(k as usize) else {
            return false;
        };
        let ruin = &mut self.free.ruin;
        if ruin.broken.contains(&k) {
            return false;
        }
        let n = match ruin.struck.iter().position(|s| s.0 == k) {
            Some(n) => n,
            None => {
                ruin.struck.push((k, 0, 0));
                ruin.struck.len() - 1
            }
        };
        let s = &mut ruin.struck[n];
        if s.2 > 0 {
            return false;
        }
        (s.1, s.2) = (s.1 + blows, COOL);
        if s.1 < t.tough {
            self.art_sound(by, 5, 1);
            self.art_shake(6, 170.0, 2.0);
            return false;
        }
        ruin.struck.remove(n);
        ruin.broken.push(k);
        ruin.falls.push(Fall {
            at: [t.at[0], t.at[1], t.lo],
            r: t.r,
            high: t.hi - t.lo,
            age: 0,
            seed: (k + 1).wrapping_mul(0x9e37_79b9),
        });
        if let Some(g) = &mut self.free.ground {
            Arc::make_mut(g).clear_thing(k as usize);
        }
        self.art_sound(by, 5, 2);
        self.art_shake(18, 180.0, 6.0);
        // a large one leaves something to throw
        let u = self.depth_unit();
        if t.r > Kind::Rock.size()[0] * u {
            self.prop_left(t.at, t.lo + 40.0 * u);
        }
        true
    }

    /// Everything of the ground a barrel at `at` reaches.
    pub(crate) fn ruin_blast(&mut self, at: [f32; 3], far: f32, by: usize) {
        for k in self.ruin_near([at[0], at[1]], far) {
            self.ruin_strike(k, THROWN, by);
        }
    }

    /// The things no further than `far` from `at`.
    fn ruin_near(&self, at: [f32; 2], far: f32) -> Vec<u32> {
        let Some(g) = &self.free.ground else {
            return Vec::new();
        };
        let near = |(k, t): (usize, &crate::ground::Thing)| {
            let d = libm::hypotf(t.at[0] - at[0], t.at[1] - at[1]);
            (d < t.r + far && !self.free.ruin.broken.contains(&(k as u32))).then_some(k as u32)
        };
        g.things.iter().enumerate().filter_map(near).collect()
    }

    /// After the hits of a tick.
    pub(crate) fn ruin_step(&mut self) {
        if !self.props_on() || self.free.ground.is_none() {
            return;
        }
        if self.pausetime > 0 || self.supertime > 0 {
            return;
        }
        let ruin = &mut self.free.ruin;
        ruin.rest = (ruin.rest - 1).max(0);
        for f in &mut ruin.falls {
            f.age += 1;
        }
        ruin.falls.retain(|f| f.age < FALLS);
        for s in &mut ruin.struck {
            s.2 = (s.2 - 1).max(0);
        }
        if self.round.round_state() == 2 && self.free.scene <= 0 {
            self.ruin_blows();
            self.ruin_bodies();
        } else {
            self.free.ruin.was.clear();
        }
    }

    fn ruin_blows(&mut self) {
        for (by, line, boxes) in self.prop_boxes() {
            let wide = boxes
                .iter()
                .flat_map(|b| [(b[0] - line.x).abs(), (b[2] - line.x).abs()])
                .fold(0.0, f32::max);
            for k in self.ruin_near([line.x, line.z], wide) {
                let Some(t) = self.free.ground.as_ref().map(|g| g.things.clone()) else {
                    return;
                };
                let t = &t[k as usize];
                let r = t.r;
                let [ahead, side] = line.sees(t.at);
                let x = line.x + ahead;
                let meets = boxes.iter().any(|b| {
                    let (l, top) = (b[0].min(b[2]), b[1].min(b[3]));
                    let (e, low) = (b[0].max(b[2]), b[1].max(b[3]));
                    l <= x + r
                        && e >= x - r
                        && side.abs() <= r + self.free_wide(b)
                        && line.y - low <= t.hi
                        && line.y - top >= t.lo
                });
                if meets {
                    self.ruin_strike(k, self.prop_force(by), by);
                }
            }
        }
    }

    fn ruin_bodies(&mut self) {
        let u = self.depth_unit();
        let mut was = std::mem::take(&mut self.free.ruin.was);
        was.resize(self.players.len(), Was::default());
        for i in self.prop_bodies() {
            let (s, feet) = (self.free_spot(i), self.feet(i));
            let at = [s.x, s.z];
            let Some(y) = self.ground_at(at) else {
                continue;
            };
            let old = was[i];
            let fast = libm::hypotf(at[0] - old.at[0], at[1] - old.at[1]) / u;
            let over = (feet - y) / u;
            let p = &self.players[i];
            let (hurt, held) = (p.move_type == MoveType::H, p.bind.is_some());
            let (airborne, hit) = (p.state_type == StateType::A, p.gethit);
            let mut now = Was {
                at,
                fast,
                feet,
                peak: if over > 2.0 { old.peak.max(over) } else { 0.0 },
                rest: (old.rest - 1).max(0),
            };
            // it came down
            let fell = (old.feet - feet) / u;
            if hurt && !held && over <= 2.0 && old.peak > 20.0 {
                let hard = old.peak >= HIGH || (HARD..60.0).contains(&fell);
                if hard && self.free.ruin.rest <= 0 && self.dig(at, FALL) {
                    self.free.ruin.rest = REST;
                }
            }
            // it was thrown into something (which stopped it: the speed is
            // that of the tick before)
            let thrown = fast.max(old.fast);
            if hurt && !held && airborne && (FAST..60.0).contains(&thrown) {
                let by = self.nearest_enemy(i).unwrap_or(i);
                let near = self.ruin_near(at, (BODY + 6.0) * u);
                for k in near {
                    let g = self.free.ground.as_ref().map(|g| g.things.clone());
                    let meets = g.is_some_and(|g| {
                        let t = &g[k as usize];
                        feet < t.hi && feet + 50.0 * u > t.lo
                    });
                    if meets && self.ruin_strike(k, THROWN, by) {
                        self.prop_smashed(i);
                        now.fast = 0.0;
                        break;
                    }
                }
            }
            // a super on one who stands on the ground
            if hit
                && over < 20.0
                && let Some(e) = self.nearest_enemy(i)
                && was[e].rest <= 0
                && (SUPERS..5000).contains(&self.players[e].state_no)
                && self.dig(at, SUPER)
            {
                was[e].rest = SUPER_RESTS;
                if e == i {
                    now.rest = SUPER_RESTS;
                }
            }
            now.rest = now.rest.max((was[i].rest - 1).max(0));
            was[i] = now;
        }
        self.free.ruin.was = was;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free::Free;
    use crate::ground::Ground;
    use crate::{CharData, Stage};

    type Tri = [[f32; 3]; 3];

    fn flat(at: [f32; 2], half: f32, y: f32) -> [Tri; 2] {
        let p = |x: f32, z: f32| [at[0] + x * half, y, at[1] + z * half];
        [
            [p(-1.0, -1.0), p(1.0, 1.0), p(1.0, -1.0)],
            [p(-1.0, -1.0), p(-1.0, 1.0), p(1.0, 1.0)],
        ]
    }

    /// A block standing on the floor.
    fn block(at: [f32; 2], half: f32, high: f32) -> Vec<Tri> {
        let c = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let p = |i: usize, y: f32| [at[0] + c[i % 4][0] * half, y, at[1] + c[i % 4][1] * half];
        let mut t: Vec<Tri> = (0..4)
            .flat_map(|i| {
                [
                    [p(i, -4.0), p(i + 1, -4.0), p(i + 1, high)],
                    [p(i, -4.0), p(i + 1, high), p(i, high)],
                ]
            })
            .collect();
        t.extend(flat(at, half, high));
        t
    }

    /// A floor, a pillar on it 100 to the right, and a hill too large to
    /// break.
    fn ground() -> Ground {
        let mut t = flat([0.0, 0.0], 900.0, 0.0).to_vec();
        t.extend(block([100.0, 0.0], 16.0, 80.0));
        t.extend(block([-500.0, 0.0], 150.0, 90.0));
        let mut g = Ground::read(t.iter().copied(), 1.0).expect("a floor");
        let all: Vec<_> = t.iter().map(|t| (*t, true)).collect();
        g.find_things(&all, 1.0);
        g
    }

    fn world() -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free = Free::brawl(Some(Arc::new(ground())));
        w.free.feel.wild.props = true;
        for _ in 0..600 {
            w.step(&[]);
            if w.round.round_state() == 2 {
                break;
            }
        }
        w.step(&[]);
        assert_eq!(w.depth_unit(), 1.0);
        Some(w)
    }

    #[test]
    fn a_things_cells_are_floor_once_it_is_gone() {
        let mut g = ground();
        assert_eq!(g.things.len(), 1, "{:?}", g.things);
        let t = g.things[0].clone();
        assert_eq!(t.tris, (2..12).collect::<Vec<u32>>());
        assert!((t.at[0] - 100.0).abs() < 2.0 && t.hi == 80.0, "{t:?}");
        assert!(g.at([100.0, 0.0]).is_none_or(|y| y > 50.0));
        g.clear_thing(0);
        assert_eq!(g.at([100.0, 0.0]), Some(0.0));
        assert!(g.open([100.0, 0.0]));
    }

    #[test]
    fn nothing_is_left_inside_a_hollow_trunk() {
        // (out of the start's circle, which is always open)
        // a low one may be jumped into, one that ends too high may not
        for (high, up, way_in) in [(80.0, 0.0, true), (414.0, 8.0, false)] {
            let mut t = flat([0.0, 0.0], 900.0, 0.0).to_vec();
            let mut trunk = block([700.0, 0.0], 40.0, high);
            trunk.truncate(8); // its sides only
            t.extend(trunk.iter().map(|t| t.map(|[x, y, z]| [x, y + up, z])));
            let mut g = Ground::read(t.iter().copied(), 1.0).expect("a floor");
            let all: Vec<_> = t.iter().map(|t| (*t, true)).collect();
            g.find_things(&all, 1.0);
            assert_eq!(g.things.len(), 1, "{:?}", g.things);
            assert_eq!(g.open([700.0, 0.0]), way_in, "{high}");
            g.clear_thing(0);
            for x in 650..750 {
                let at = [x as f32, 0.0];
                assert!(g.open(at) && g.at(at) == Some(0.0), "{high}: {at:?}");
            }
        }
    }

    #[test]
    fn one_over_nothing_stays() {
        // a floor with a hole in it, and a block that hides that
        let mut t = Vec::new();
        for x in -8..8 {
            for z in -8..8 {
                if !(x == 2 && z == 0) {
                    let at = [x as f32 * 40.0 + 20.0, z as f32 * 40.0 + 20.0];
                    t.extend(flat(at, 20.0, 0.0));
                }
            }
        }
        t.extend(block([100.0, 20.0], 22.0, 80.0));
        let mut g = Ground::read(t.iter().copied(), 1.0).expect("a floor");
        let all: Vec<_> = t.iter().map(|t| (*t, true)).collect();
        g.find_things(&all, 1.0);
        assert!(g.things.is_empty(), "{:?}", g.things);
    }

    #[test]
    fn a_crater_is_walked_through() {
        let Some(mut w) = world() else { return };
        let first = w.free.ground.clone().expect("one");
        assert!(w.dig([0.0, 60.0], SUPER));
        assert!(!w.dig([5.0, 60.0], FALL), "there is one");
        let deep = w.ground_at([0.0, 60.0]).expect("open");
        assert!((-14.0..-11.0).contains(&deep), "{deep}");
        assert_eq!(first.at([0.0, 60.0]), Some(0.0), "another's is its own");
        let y = |x: f32| w.ground_at([x, 60.0]).expect("open");
        for x in -80..80 {
            let up = (y(x as f32 + 1.0) - y(x as f32)).abs();
            assert!(up < 1.0, "{x}: {up}");
        }
        // beside the pillar there is no room for a whole one
        assert!(!w.dig([100.0, 0.0], SUPER));
    }

    #[test]
    fn a_hard_fall_leaves_a_crater_and_a_soft_one_does_not() {
        for (up, craters) in [(-9.0, 1), (-3.0, 0)] {
            let Some(mut w) = world() else { return };
            w.free.props = Default::default();
            w.free.feel.wild.props = true;
            w.free_put(1, 0.0, 200.0);
            w.step(&[]);
            w.free_struck(1, 0.0);
            w.players[1].ghv.fallflag = true;
            w.change_state(1, 5050, None, Some(false));
            let p = &mut w.players[1];
            (p.move_type, p.state_type) = (MoveType::H, StateType::A);
            p.vel = [0.0, up];
            p.pos[1] = -1.0;
            for _ in 0..90 {
                w.step(&[]);
            }
            assert_eq!(w.ruin().0.len(), craters, "{up}: {:?}", w.ruin());
        }
    }

    #[test]
    fn blows_bring_a_pillar_down_once() {
        let Some(mut w) = world() else { return };
        let tough = w.free.ground.as_ref().map_or(0, |g| g.things[0].tough);
        let n = (1..40)
            .find(|_| {
                let broke = w.ruin_strike(0, 1, 0);
                for _ in 0..COOL {
                    w.step(&[]);
                }
                broke
            })
            .expect("it breaks");
        assert_eq!(n, tough);
        assert_eq!(w.ruin().1, [0]);
        assert_eq!(w.ground_at([100.0, 0.0]), Some(0.0));
        assert!(!w.ruin_strike(0, 99, 0), "it is gone");
        for _ in 0..FALLS {
            w.step(&[]);
        }
        assert!(w.falls().is_empty());
    }
}
