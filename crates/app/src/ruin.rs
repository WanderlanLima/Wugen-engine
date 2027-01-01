//! What is left of a 3D stage once it is fought on ([`rugen_sim::ruin`]):
//! the triangles of its model that are gone, and the floor bent into craters,
//! cut finer there, with the stage's own pictures on it.

use rugen_formats::glb::{Model, Part, Vertex};
use rugen_sim::ground::Crater;

/// From the model's own units to the fight's: by how much, then how far.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub by: [f32; 3],
    pub off: [f32; 3],
}

impl Place {
    pub fn of(&self, p: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|k| p[k] * self.by[k] + self.off[k])
    }
}

/// What was done to a model so far.
#[derive(Default)]
pub struct Ruined {
    craters: Vec<Crater>,
    broken: Vec<u32>,
    /// By part of the model, the triangles drawn instead of its own.
    bent: Vec<(usize, Vec<Vertex>)>,
    /// The model's own that are not drawn.
    gone: Vec<bool>,
}

/// What the renderer has to do now.
#[derive(Default, Debug, PartialEq)]
pub struct Change {
    /// Everything as it was first.
    pub again: bool,
    /// These triangles go.
    pub gone: Vec<u32>,
    /// The bent ones are others.
    pub bent: bool,
}

/// No edge in a crater is longer than this (320x240 units).
const FINE: f32 = 7.0;
/// No triangle is cut more often: one as large as the stage is fine by then.
const CUTS: usize = 26;

impl Ruined {
    pub fn bent(&self) -> &[(usize, Vec<Vertex>)] {
        &self.bent
    }

    /// Catch up with the fight's list; `None` when there is nothing to do.
    pub fn follow(
        &mut self,
        m: &Model,
        place: Place,
        u: f32,
        things: &[rugen_sim::ground::Thing],
        (craters, broken): (&[Crater], &[u32]),
    ) -> Option<Change> {
        let mut out = Change::default();
        // (another round of the same list only grows; any other starts anew)
        if !craters.starts_with(&self.craters) || !broken.starts_with(&self.broken) {
            *self = Self::default();
            out.again = true;
        }
        if craters.len() == self.craters.len() && broken.len() == self.broken.len() {
            return out.again.then_some(out);
        }
        if self.gone.is_empty() {
            self.gone = vec![false; m.indices.len() / 3];
        }
        for k in &broken[self.broken.len()..] {
            for t in things.get(*k as usize).iter().flat_map(|t| &t.tris) {
                if let Some(g) = self.gone.get_mut(*t as usize)
                    && !*g
                {
                    *g = true;
                    out.gone.push(*t);
                }
            }
            self.broken.push(*k);
        }
        let mut apart = vec![];
        for c in &craters[self.craters.len()..] {
            if apart.is_empty() {
                apart = vec![false; self.gone.len()];
                for t in things.iter().flat_map(|t| &t.tris) {
                    if let Some(a) = apart.get_mut(*t as usize) {
                        *a = true;
                    }
                }
            }
            self.dent(m, place, u, c, &apart, &mut out.gone);
            self.craters.push(*c);
            out.bent = true;
        }
        Some(out)
    }

    fn dent(
        &mut self,
        m: &Model,
        place: Place,
        u: f32,
        c: &Crater,
        apart: &[bool],
        gone: &mut Vec<u32>,
    ) {
        let bend = Bend { place, u, c };
        for (_, all) in &mut self.bent {
            let mut next = Vec::with_capacity(all.len());
            for t in all.chunks_exact(3) {
                let t = [t[0], t[1], t[2]];
                if bend.meets(&t) {
                    bend.cut(t, CUTS, &mut next);
                } else {
                    next.extend(t);
                }
            }
            *all = next;
        }
        for (n, p) in m.parts.iter().enumerate() {
            let mut new = Vec::new();
            for (k, t) in part_tris(p, m) {
                if apart[k] || self.gone[k] {
                    continue;
                }
                let t = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
                if bend.meets(&t) {
                    self.gone[k] = true;
                    gone.push(k as u32);
                    bend.cut(t, CUTS, &mut new);
                }
            }
            if new.is_empty() {
                continue;
            }
            match self.bent.iter_mut().find(|b| b.0 == n) {
                Some((_, all)) => all.extend(new),
                None => self.bent.push((n, new)),
            }
        }
    }
}

/// A part's triangles with their places in the whole model.
pub fn part_tris<'a>(p: &Part, m: &'a Model) -> impl Iterator<Item = (usize, &'a [u32])> {
    let first = p.start as usize;
    m.indices[first..p.end as usize]
        .chunks_exact(3)
        .enumerate()
        .map(move |(n, t)| (first / 3 + n, t))
}

struct Bend<'a> {
    place: Place,
    u: f32,
    c: &'a Crater,
}

impl Bend<'_> {
    /// Has the crater anything of this triangle?
    fn meets(&self, t: &[Vertex; 3]) -> bool {
        let p = t.map(|v| self.place.of(v.pos));
        let by = self.c.r * Crater::EDGE;
        let high = self.c.r * 0.9;
        let span = |k: usize| {
            let v = p.map(|p| p[k]);
            (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]))
        };
        let (y0, y1) = span(1);
        if y0 > self.c.y + high || y1 < self.c.y - high {
            return false;
        }
        let ((x0, x1), (z0, z1)) = (span(0), span(2));
        let [x, z] = self.c.at;
        let (dx, dz) = (x - x.clamp(x0, x1), z - z.clamp(z0, z1));
        if dx * dx + dz * dz >= by * by {
            return false;
        }
        // (the box may meet it where the triangle does not)
        let [a, b, c] = p.map(|p| [p[0] - x, p[2] - z]);
        let turn = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
        let (q, r, s) = (turn(a, b), turn(b, c), turn(c, a));
        if (q >= 0.0 && r >= 0.0 && s >= 0.0) || (q <= 0.0 && r <= 0.0 && s <= 0.0) {
            return true;
        }
        [(a, b), (b, c), (c, a)].into_iter().any(|(a, b)| {
            let d = [b[0] - a[0], b[1] - a[1]];
            let l = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
            let k = (-(a[0] * d[0] + a[1] * d[1]) / l).clamp(0.0, 1.0);
            let near = [a[0] + d[0] * k, a[1] + d[1] * k];
            near[0] * near[0] + near[1] * near[1] < by * by
        })
    }

    /// Halve it over its longest side until it is fine enough, then bend it.
    /// (Two triangles with a side in common cut it at the same place.)
    fn cut(&self, t: [Vertex; 3], left: usize, out: &mut Vec<Vertex>) {
        if left > 0 && self.meets(&t) {
            let p = t.map(|v| self.place.of(v.pos));
            let long = |k: usize| {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f32>()
            };
            let k = (0..3).max_by(|a, b| long(*a).total_cmp(&long(*b)));
            let k = k.unwrap_or(0);
            let fine = FINE * self.u;
            if long(k) > fine * fine {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let mid = half(&a, &b);
                self.cut([a, mid, c], left - 1, out);
                self.cut([mid, b, c], left - 1, out);
                return;
            }
        }
        out.extend(t.map(|v| self.bend(v)));
    }

    fn bend(&self, mut v: Vertex) -> Vertex {
        let p = self.place.of(v.pos);
        let up = self.c.change(p);
        if up == 0.0 {
            return v;
        }
        v.pos[1] += up / self.place.by[1];
        // bare, darker earth, its far side in the light
        let (x, z) = (p[0] - self.c.at[0], p[2] - self.c.at[1]);
        let t = libm::hypotf(x, z) / self.c.r;
        let deep = (-up / self.c.deep).clamp(0.0, 1.0);
        let slope = if t < 1.0 {
            4.0 * t * (1.0 - t * t)
        } else {
            0.0
        };
        let side = (x * 0.55 - z * 0.83) / (t * self.c.r).max(1e-3);
        let lit = (1.0 - 0.42 * deep) * (1.0 + 0.22 * slope * side);
        let earth = [1.0, 0.86, 0.70];
        for (k, e) in earth.iter().enumerate() {
            let by = lit * (1.0 + (e - 1.0) * (deep * 1.6).min(1.0));
            v.color[k] = (v.color[k] as f32 * by).clamp(0.0, 255.0) as u8;
        }
        v
    }
}

fn half(a: &Vertex, b: &Vertex) -> Vertex {
    // (the same whichever comes first)
    let mid = |a: f32, b: f32| (a + b) * 0.5;
    Vertex {
        pos: [0, 1, 2].map(|k| mid(a.pos[k], b.pos[k])),
        uv: [0, 1].map(|k| mid(a.uv[k], b.uv[k])),
        color: [0, 1, 2, 3].map(|k| ((a.color[k] as u16 + b.color[k] as u16) / 2) as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_formats::glb::Alpha;

    /// A floor of two triangles, 2000 wide.
    fn floor() -> Model {
        let v = |x: f32, z: f32| Vertex {
            pos: [x, 0.0, z],
            uv: [x / 100.0, z / 100.0],
            color: [200, 200, 200, 255],
        };
        Model {
            vertices: vec![
                v(-1000.0, -1000.0),
                v(1000.0, -1000.0),
                v(1000.0, 1000.0),
                v(-1000.0, 1000.0),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            parts: vec![Part {
                start: 0,
                end: 6,
                image: None,
                alpha: Alpha::Opaque,
                no_depth: false,
            }],
            images: Vec::new(),
        }
    }

    const PLACE: Place = Place {
        by: [1.0; 3],
        off: [0.0; 3],
    };

    fn crater(x: f32) -> Crater {
        Crater {
            at: [x, 30.0],
            y: 0.0,
            r: 50.0,
            deep: 12.0,
        }
    }

    fn area(all: &[Vertex]) -> f32 {
        all.chunks_exact(3)
            .map(|t| {
                let [a, b, c] = [t[0].pos, t[1].pos, t[2].pos];
                ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn the_floor_is_bent_without_a_hole() {
        let m = floor();
        let mut r = Ruined::default();
        let list = [crater(0.0), crater(60.0)];
        let c = r.follow(&m, PLACE, 1.0, &[], (&list[..1], &[]));
        let c = c.expect("something to do");
        assert!(c.bent && !c.again);
        assert_eq!(c.gone, [0, 1]);
        let all = &r.bent()[0].1;
        let n = all.len() / 3;
        assert!((400..2500).contains(&n), "{n} triangles");
        // it covers what the floor did
        assert!((area(all) - 4e6).abs() < 400.0, "{}", area(all));
        let low = all.iter().map(|v| v.pos[1]).fold(0.0, f32::min);
        assert!((-12.1..-10.5).contains(&low), "{low}");
        for v in all {
            let d = libm::hypotf(v.pos[0], v.pos[2] - 30.0);
            assert!(d < 66.0 || v.pos[1] == 0.0, "{v:?}");
            // the pictures stay where they were
            assert!((v.uv[0] - v.pos[0] / 100.0).abs() < 1e-3);
        }
        // the same list again: nothing; a longer one goes on from there
        assert_eq!(r.follow(&m, PLACE, 1.0, &[], (&list[..1], &[])), None);
        let c = r.follow(&m, PLACE, 1.0, &[], (&list, &[])).expect("more");
        assert!(c.gone.is_empty() && !c.again);
        assert!((area(&r.bent()[0].1) - 4e6).abs() < 800.0);
        // another match: all as it was
        let c = r.follow(&m, PLACE, 1.0, &[], (&[], &[])).expect("anew");
        assert!(c.again && r.bent().is_empty());
    }
}
