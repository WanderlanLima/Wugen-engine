//! The ground of an Arena Brawl: how high a 3D stage's floor is at each
//! place, read off its model. A grid of cells; a fighter walks up a small
//! step, is stopped by a high one and falls off an edge.
//!
//! A model says what is drawn, not what is solid, so the floor is found by
//! walking it: from the middle of the stage, cell by cell, wherever there is
//! room for a body. What cannot be walked to (a roof, a cliff's top) is as
//! high as its highest surface, and one too high, or with none, is a wall.

/// All in 320x240 units; a stage's own are these times its `u`.
const CELL: f32 = 8.0;
/// As far as it is read, each way from the middle, and no further than there
/// is any floor.
const REACH: f32 = 4000.0;
/// The highest ground there is; more is a wall.
const TOP: f32 = 420.0;
/// What is wholly over this is the sky.
const SKY: f32 = 640.0;
/// The lowest: down to here a valley or a crater is part of the floor.
const BOTTOM: f32 = -240.0;
/// The step walked up without a jump.
pub const STEP: f32 = 12.0;
/// The room a body takes over the floor.
const BODY: f32 = 50.0;
/// The circle about the start that is all open, this wide at least and at
/// most. Past it the floor is looked at place by place ([`Ground::fence`]).
const ROUND: [f32; 2] = [240.0, 560.0];
const UNEVEN: f32 = 420.0;
/// Kept free along its edge.
const LYING: f32 = 32.0;
/// And this much toward the camera, if the floor goes on for `VAST`: it looks
/// at what is in front of the fighters too.
const SEEN: f32 = 300.0;
const VAST: f32 = 1200.0;
/// A hole of fewer cells is a crack in the floor, not the end of it.
const CRACK: usize = 100;
/// The start's circle has nothing this far under it.
const PIT: f32 = 60.0;
/// The computer looks for its way from place to place this many cells apart,
/// and gives up after so many of them.
const PACE: usize = 4;
const PLACES: usize = 20_000;
/// A surface steeper than this (its normal's y) is a wall's side.
const STEEP: f32 = 0.35;

#[derive(Clone, PartialEq)]
pub struct Ground {
    /// Stage units a cell, and where the first one starts.
    cell: f32,
    from: [f32; 2],
    size: [usize; 2],
    /// Up from the floor at 0, stage units; NaN where nobody can be.
    h: Vec<f32>,
    /// The first and last places anybody can be: left, right, far, near.
    pub walls: [f32; 4],
    /// Where the fight starts: open floor.
    pub home: [f32; 2],
    /// How far from there the floor goes on all round (stage units).
    pub round: f32,
    /// Where an Arena Brawl does not go, cell by cell, and the first and
    /// last places it does.
    shut: Vec<Shut>,
    pub span: [f32; 4],
    /// What stands on it and can break ([`Self::find_things`]).
    pub things: std::sync::Arc<Vec<Thing>>,
}

/// A rock, a tree or a pillar of the stage's model, apart from the ground it
/// stands on.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// Its middle, how wide it is from there, its foot and its top.
    pub at: [f32; 2],
    pub r: f32,
    pub lo: f32,
    pub hi: f32,
    /// The light blows it takes.
    pub tough: i32,
    /// Its triangles, as they were given.
    pub tris: Vec<u32>,
    /// Its cells, and the floor under it there.
    cells: Vec<(u32, f32)>,
}

/// A hole in the floor: its middle, the floor's height there before, how
/// wide and how deep it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crater {
    pub at: [f32; 2],
    pub y: f32,
    pub r: f32,
    pub deep: f32,
}

impl Crater {
    /// Its edge is a little higher than the floor was, out to this many of
    /// its radius.
    pub const EDGE: f32 = 1.3;

    /// How much higher the floor at `x`, `z`, `y` high, is for it.
    pub fn change(&self, [x, y, z]: [f32; 3]) -> f32 {
        let t = libm::hypotf(x - self.at[0], z - self.at[1]) / self.r;
        if t >= Self::EDGE {
            return 0.0;
        }
        // (not what is over or under this floor)
        let off = ((y - self.y).abs() - self.r * 0.6) / (self.r * 0.3);
        let part = 1.0 - off.clamp(0.0, 1.0);
        let hole = (1.0 - t * t).max(0.0);
        let edge = libm::sinf(((t - 0.7) / 0.6).clamp(0.0, 1.0) * std::f32::consts::PI);
        self.deep * part * (0.16 * edge * edge - hole * hole)
    }
}

/// The cells (of a map `w` wide) that `own` goes all around: a trunk is often
/// a pipe with nothing in it.
fn enclosed(own: &[u32], w: usize) -> Vec<u32> {
    let at = |c: u32| (c as usize % w, c as usize / w);
    let (mut lo, mut hi) = ((usize::MAX, usize::MAX), (0, 0));
    for (x, z) in own.iter().map(|c| at(*c)) {
        lo = (lo.0.min(x), lo.1.min(z));
        hi = (hi.0.max(x), hi.1.max(z));
    }
    if own.is_empty() {
        return Vec::new();
    }
    // with a margin all around, from whose corner the outside is filled
    let (wide, deep) = (hi.0 - lo.0 + 3, hi.1 - lo.1 + 3);
    let mut seen = vec![false; wide * deep];
    for (x, z) in own.iter().map(|c| at(*c)) {
        seen[(z - lo.1 + 1) * wide + x - lo.0 + 1] = true;
    }
    let mut next = vec![(0, 0)];
    while let Some((x, z)) = next.pop() {
        if x >= wide || z >= deep || std::mem::replace(&mut seen[z * wide + x], true) {
            continue;
        }
        next.extend([(x + 1, z), (x, z + 1)]);
        next.extend((x > 0).then(|| (x - 1, z)));
        next.extend((z > 0).then(|| (x, z - 1)));
    }
    (0..seen.len())
        .filter(|k| !seen[*k])
        .map(|k| ((k / wide + lo.1 - 1) * w + k % wide + lo.0 - 1) as u32)
        .collect()
}

/// What can break is no wider and no higher than this, with all that hangs
/// together with it; and no lower than that.
const THING: [f32; 2] = [210.0, 420.0];
const LOW: f32 = 16.0;
/// The floor under it is no further than this from the floor around it, and
/// missing in no more than so much of it.
const UNDER: f32 = 26.0;
const BARE: f32 = 0.12;
/// A model of more triangles is not looked through.
const LOOKED: usize = 400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shut {
    Open,
    /// Something is there to be seen.
    Wall,
    /// The floor ends, or is about to.
    End,
}

impl std::fmt::Debug for Ground {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ground{:?}{:?}", self.size, self.home)
    }
}

/// What a triangle has in a cell: a surface at `lo == hi`, or a wall's side
/// from `lo` to `hi`.
#[derive(Clone, Copy)]
struct Bit {
    cell: u32,
    lo: f32,
    hi: f32,
    side: bool,
    /// Seen from above (a floor, a roof), not from below (a ceiling).
    up: bool,
}

impl Ground {
    /// Read the floor off `tris` (stage units, y up from the fighters'
    /// floor), `u` stage units being one of a 320x240 screen's.
    pub fn read(tris: impl Iterator<Item = [[f32; 3]; 3]> + Clone, u: f32) -> Option<Self> {
        let cell = CELL * u;
        let [x0, x1, z0, z1] = extent(tris.clone(), u)?;
        let size = [x1 - x0, z1 - z0];
        let from = [x0, z0].map(|c| c as f32 * cell - REACH * u);
        let mut bits: Vec<Bit> = Vec::new();
        for t in tris {
            // in cells across, and 320x240 units up
            let t = t.map(|[x, y, z]| [(x - from[0]) / cell, y / u, (z - from[1]) / cell]);
            if t.iter().flatten().all(|v| v.is_finite()) && t.iter().any(|p| p[1] < SKY) {
                cover(t, size, &mut bits);
            }
        }
        bits.sort_by(|a, b| (a.cell, a.lo).partial_cmp(&(b.cell, b.lo)).expect("finite"));
        let n = size[0] * size[1];
        // each cell's own bits
        let mut start = vec![0usize; n + 1];
        for b in &bits {
            start[b.cell as usize + 1] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let of = |c: usize| &bits[start[c]..start[c + 1]];
        // the floor in cell `c` next to one at `y`: the highest that is no
        // more than a step up and has room for a body
        let floor = |c: usize, y: f32| {
            let l = of(c);
            l.iter()
                .rev()
                .filter(|b| !b.side && b.lo <= y + STEP && b.lo >= BOTTOM)
                .map(|b| b.lo)
                .find(|&s| {
                    let room = l
                        .iter()
                        .all(|b| b.hi <= s + STEP || b.lo >= s + BODY || (!b.side && b.lo <= s));
                    // (the back of a rock's skin is over it: inside the rock)
                    let over = l.iter().find(|b| !b.side && b.lo > s + STEP);
                    room && over.is_none_or(|b| !b.up)
                })
        };
        let mut h = vec![f32::NAN; n];
        let around = |c: usize| {
            let (x, z) = (c % size[0], c / size[0]);
            [
                (x > 0).then(|| c - 1),
                (x + 1 < size[0]).then(|| c + 1),
                (z > 0).then(|| c - size[0]),
                (z + 1 < size[1]).then(|| c + size[0]),
            ]
            .into_iter()
            .flatten()
        };
        let index = |x: usize, z: usize| z * size[0] + x;
        // where to start: the nearest place to the middle with floor near 0
        let mid = [-from[0] / cell, -from[1] / cell];
        let far = |c: usize| {
            let (x, z) = ((c % size[0]) as f32 - mid[0], (c / size[0]) as f32 - mid[1]);
            x * x + z * z
        };
        let first = (0..n)
            .filter(|&c| floor(c, 0.0).is_some_and(|y| y > -STEP * 2.0))
            .min_by(|&a, &b| far(a).total_cmp(&far(b)))?;
        h[first] = floor(first, 0.0)?;
        let mut walked = vec![false; n];
        walked[first] = true;
        let mut next = std::collections::VecDeque::from([first]);
        while let Some(c) = next.pop_front() {
            for d in around(c) {
                if !walked[d]
                    && let Some(y) = floor(d, h[c])
                {
                    (h[d], walked[d]) = (y, true);
                    next.push_back(d);
                }
            }
        }
        for c in (0..n).filter(|&c| !walked[c]) {
            let top = of(c).iter().map(|b| b.hi).fold(f32::NAN, f32::max);
            if (BOTTOM..=TOP).contains(&top) {
                h[c] = top;
            }
        }
        // the seam between two triangles may miss a cell
        let holes: Vec<(usize, f32)> = (0..n)
            .filter(|&c| h[c].is_nan() && of(c).is_empty())
            .filter_map(|c| {
                let (x, z) = (c % size[0], c / size[0]);
                if x == 0 || z == 0 || x + 1 == size[0] || z + 1 == size[1] {
                    return None;
                }
                let pair = |a: usize, b: usize| {
                    let (a, b) = (h[a], h[b]);
                    ((a - b).abs() <= STEP).then_some((a + b) / 2.0)
                };
                pair(c - 1, c + 1)
                    .or_else(|| pair(c - size[0], c + size[0]))
                    .map(|y| (c, y))
            })
            .collect();
        for (c, y) in holes {
            h[c] = y;
        }
        // as far as anybody gets, over the cliffs too
        let mut got = vec![false; n];
        got[first] = true;
        next.push_back(first);
        while let Some(c) = next.pop_front() {
            for d in around(c) {
                if !got[d] && !h[d].is_nan() {
                    got[d] = true;
                    next.push_back(d);
                }
            }
        }
        let mut span = [usize::MAX, 0, usize::MAX, 0];
        for c in (0..n).filter(|&c| got[c]) {
            let (x, z) = (c % size[0], c / size[0]);
            span = [
                span[0].min(x),
                span[1].max(x + 1),
                span[2].min(z),
                span[3].max(z + 1),
            ];
        }
        let walls = [
            from[0] + span[0] as f32 * cell,
            from[0] + span[1] as f32 * cell,
            from[1] + span[2] as f32 * cell,
            from[1] + span[3] as f32 * cell,
        ];
        // home: level all round, as near the middle as there is
        let open = |c: usize, r: usize| {
            let (x, z) = (c % size[0], c / size[0]);
            if x < r * 2 || z < r || x + r * 2 >= size[0] || z + r >= size[1] {
                return false;
            }
            (z - r..=z + r).step_by(2).all(|k| {
                (x - r * 2..=x + r * 2)
                    .step_by(2)
                    .all(|i| walked[index(i, k)] && (h[index(i, k)] - h[c]).abs() <= STEP * 1.5)
            })
        };
        let home = [12, 7, 3]
            .into_iter()
            .find_map(|r| {
                let mut best: Option<usize> = None;
                for c in (0..n).filter(|&c| walked[c]) {
                    if best.is_none_or(|b| far(c) < far(b)) && open(c, r) {
                        best = Some(c);
                    }
                }
                best
            })
            .unwrap_or(first);
        let place = |c: usize| {
            [
                from[0] + ((c % size[0]) as f32 + 0.5) * cell,
                from[1] + ((c / size[0]) as f32 + 0.5) * cell,
            ]
        };
        // the widest ring about it that is nearly all ground (hills too)
        let ring = |r: usize| {
            let (x, z) = ((home % size[0]) as f32, (home / size[0]) as f32);
            let on = (0..64).filter(|&k| {
                let a = k as f32 * std::f32::consts::PI / 32.0;
                let (x, z) = (x + r as f32 * libm::cosf(a), z + r as f32 * libm::sinf(a));
                x >= 0.0
                    && z >= 0.0
                    && (x as usize) < size[0]
                    && (z as usize) < size[1]
                    && h[index(x as usize, z as usize)] >= h[home] - PIT
            });
            on.count() >= 54
        };
        let [least, most] = ROUND.map(|v| (v / CELL) as usize);
        let round = (least..=most).take_while(|&r| ring(r)).last();
        // (broken ground all over: its walls and holes do)
        let round = round.unwrap_or((UNEVEN / CELL) as usize) as f32 * cell;
        // (a body lying down stays on it whole)
        let round = round - LYING * u;
        let front = from[1] + size[1] as f32 * cell;
        let seen = if front > VAST * u { SEEN } else { LYING };
        let mut shut = fence(&h, size, home, [round / cell, seen / CELL], |c| {
            of(c).is_empty()
        });
        // (the drop beside a roof: no wall, but nothing is kept off its edge)
        for (c, s) in shut.iter_mut().enumerate() {
            if *s == Shut::Wall && h[c].is_nan() && of(c).iter().all(|b| b.hi < BOTTOM) {
                *s = Shut::End;
            }
        }
        let mut span = [usize::MAX, 0, usize::MAX, 0];
        for c in (0..n).filter(|&c| shut[c] == Shut::Open) {
            let (x, z) = (c % size[0], c / size[0]);
            span = [
                span[0].min(x),
                span[1].max(x + 1),
                span[2].min(z),
                span[3].max(z + 1),
            ];
        }
        let span = [0, 1, 2, 3].map(|k| from[k / 2] + span[k] as f32 * cell);
        for v in &mut h {
            *v *= u;
        }
        Some(Self {
            cell,
            from,
            size,
            h,
            walls,
            home: place(home),
            round,
            shut,
            span,
            things: Default::default(),
        })
    }

    /// Look for what can break among all the triangles of the model, each
    /// with whether it is solid: pieces that share no corner with the rest,
    /// small enough, standing in somebody's way, with floor under them.
    pub fn find_things(&mut self, tris: &[([[f32; 3]; 3], bool)], u: f32) {
        if tris.len() > LOOKED {
            return;
        }
        fn top(up: &mut [u32], mut a: u32) -> u32 {
            while up[a as usize] != a {
                up[a as usize] = up[up[a as usize] as usize];
                a = up[a as usize];
            }
            a
        }
        // triangles that share a corner are one piece
        let mut up: Vec<u32> = (0..tris.len() as u32).collect();
        let mut corner = std::collections::HashMap::with_capacity(tris.len());
        for (k, (t, _)) in tris.iter().enumerate() {
            for p in t {
                let p = p.map(|v| libm::roundf(v / u * 8.0) as i32);
                let o = *corner.entry(p).or_insert(k as u32);
                let (a, b) = (top(&mut up, k as u32), top(&mut up, o));
                up[a.max(b) as usize] = a.min(b);
            }
        }
        drop(corner);
        struct Piece {
            lo: [f32; 3],
            hi: [f32; 3],
            tris: Vec<u32>,
            solid: bool,
        }
        let fits = |lo: [f32; 3], hi: [f32; 3]| {
            hi[0] - lo[0] <= THING[0] * u
                && hi[2] - lo[2] <= THING[0] * u
                && hi[1] - lo[1] <= THING[1] * u
        };
        let mut which = vec![u32::MAX; tris.len()];
        let mut pieces: Vec<Piece> = Vec::new();
        for (k, (t, solid)) in tris.iter().enumerate() {
            let a = top(&mut up, k as u32) as usize;
            if which[a] == u32::MAX {
                which[a] = pieces.len() as u32;
                pieces.push(Piece {
                    lo: [f32::MAX; 3],
                    hi: [f32::MIN; 3],
                    tris: Vec::new(),
                    solid: false,
                });
            }
            let q = &mut pieces[which[a] as usize];
            for p in t {
                for (i, v) in p.iter().enumerate() {
                    (q.lo[i], q.hi[i]) = (q.lo[i].min(*v), q.hi[i].max(*v));
                }
            }
            q.tris.push(k as u32);
            q.solid |= solid;
        }
        let [l, r, far, near] = self.walls;
        pieces.retain(|q| {
            fits(q.lo, q.hi)
                && q.hi[0] > l
                && q.lo[0] < r
                && q.hi[2] > far
                && q.lo[2] < near
                // (what lies flat on the floor is part of it)
                && q.hi[1] - q.lo[1] > 3.0 * u
        });
        // what is in the same place is one: a trunk and its leaves
        for _ in 0..3 {
            let before = pieces.len();
            let mut all: Vec<Piece> = Vec::new();
            for q in pieces {
                let meets = |o: &&mut Piece| {
                    let over = (0..3).all(|i| o.lo[i] <= q.hi[i] && q.lo[i] <= o.hi[i]);
                    let lo = [0, 1, 2].map(|i| o.lo[i].min(q.lo[i]));
                    let hi = [0, 1, 2].map(|i| o.hi[i].max(q.hi[i]));
                    over && fits(lo, hi)
                };
                if let Some(o) = all.iter_mut().find(meets) {
                    for i in 0..3 {
                        (o.lo[i], o.hi[i]) = (o.lo[i].min(q.lo[i]), o.hi[i].max(q.hi[i]));
                    }
                    o.tris.extend(q.tris);
                    o.solid |= q.solid;
                } else {
                    all.push(q);
                }
            }
            pieces = all;
            if pieces.len() == before {
                break;
            }
        }
        pieces.retain(|q| q.solid && q.hi[1] - q.lo[1] >= LOW * u);
        which.fill(u32::MAX);
        for (n, q) in pieces.iter().enumerate() {
            for k in &q.tris {
                which[*k as usize] = n as u32;
            }
        }
        // the cells each one has something in, low enough to be in the way
        let (size, cell, from) = (self.size, self.cell, self.from);
        let cells = |t: &[[f32; 3]; 3]| {
            let t = t.map(|[x, y, z]| [(x - from[0]) / cell, y / u, (z - from[1]) / cell]);
            let mut bits = Vec::new();
            if t.iter().flatten().all(|v| v.is_finite()) {
                cover(t, size, &mut bits);
            }
            bits
        };
        let mut own: Vec<Vec<u32>> = vec![Vec::new(); pieces.len()];
        let mut wanted = vec![false; self.h.len()];
        for (n, q) in pieces.iter().enumerate() {
            let low = q.lo[1] / u + BODY + STEP;
            for k in &q.tris {
                let (t, solid) = &tris[*k as usize];
                if *solid {
                    // (or its top is what was taken for the ground there)
                    let top = |b: &Bit| (self.h[b.cell as usize] - b.hi * u).abs() < 0.5 * u;
                    let low = cells(t).into_iter().filter(|b| b.lo < low || top(b));
                    own[n].extend(low.map(|b| b.cell));
                }
            }
            let inside = enclosed(&own[n], size[0]);
            own[n].extend(inside);
            own[n].sort_unstable();
            own[n].dedup();
            for c in &own[n] {
                wanted[*c as usize] = true;
            }
        }
        // and the floors there: (cell, whose, how high)
        let mut floors: Vec<(u32, u32, f32)> = Vec::new();
        for (k, (t, solid)) in tris.iter().enumerate() {
            if *solid {
                let here = cells(t)
                    .into_iter()
                    .filter(|b| !b.side && wanted[b.cell as usize]);
                floors.extend(here.map(|b| (b.cell, which[k], b.lo * u)));
            }
        }
        floors.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        let [w, _] = size;
        let mut things = Vec::new();
        for (n, q) in pieces.iter().enumerate() {
            // the floor around it
            let mut ring: Vec<f32> = Vec::new();
            for &c in &own[n] {
                let (x, z) = (c as usize % w, c as usize / w);
                if x == 0 || z == 0 || x + 1 >= w || z + 1 >= size[1] {
                    continue;
                }
                let c = c as usize;
                for o in [c - 1, c + 1, c - w, c + w] {
                    if own[n].binary_search(&(o as u32)).is_err()
                        && self.shut[o] == Shut::Open
                        && !self.h[o].is_nan()
                    {
                        ring.push(self.h[o]);
                    }
                }
            }
            if ring.is_empty() {
                continue;
            }
            ring.sort_by(f32::total_cmp);
            let level = ring[ring.len() / 2];
            let mut bare = 0;
            let ground: Vec<(u32, f32)> = own[n]
                .iter()
                .map(|&c| {
                    let at = floors.partition_point(|f| f.0 < c);
                    let under = floors[at..]
                        .iter()
                        .take_while(|f| f.0 == c)
                        .filter(|f| f.1 != n as u32 && (f.2 - level).abs() <= UNDER * u)
                        .map(|f| f.2)
                        .max_by(f32::total_cmp);
                    bare += usize::from(under.is_none());
                    (c, under.unwrap_or(level))
                })
                .collect();
            let stops = |&(c, y): &(u32, f32)| {
                let h = self.h[c as usize];
                h.is_nan() || h > y + STEP * 0.5 * u
            };
            if bare as f32 > ground.len() as f32 * BARE
                || q.lo[1] > level + LOW * u
                || q.hi[1] < level + LOW * u
                || !ground.iter().any(stops)
            {
                continue;
            }
            // (what stands in the way: not how far a tree's leaves go)
            let mid = |c: u32| {
                [
                    from[0] + ((c as usize % w) as f32 + 0.5) * cell,
                    from[1] + ((c as usize / w) as f32 + 0.5) * cell,
                ]
            };
            let mut at = [0.0; 2];
            for c in &own[n] {
                let p = mid(*c);
                at = [at[0] + p[0], at[1] + p[1]];
            }
            let at = at.map(|v| v / own[n].len() as f32);
            let wide = own[n]
                .iter()
                .map(|c| mid(*c))
                .map(|p| libm::hypotf(p[0] - at[0], p[1] - at[1]))
                .fold(0.0, f32::max)
                + cell / 2.0;
            let large = wide / u + (q.hi[1] - level) / u * 0.3;
            let mut tris = q.tris.clone();
            tris.sort_unstable();
            things.push(Thing {
                at,
                r: wide,
                lo: level,
                hi: q.hi[1],
                tough: 2 + (large / 22.0) as i32,
                tris,
                cells: ground,
            });
        }
        self.things = std::sync::Arc::new(things);
    }

    /// A thing is gone: what it stood on is floor.
    pub(crate) fn clear_thing(&mut self, k: usize) {
        let things = self.things.clone();
        let Some(t) = things.get(k) else {
            return;
        };
        for &(c, y) in &t.cells {
            let c = c as usize;
            self.h[c] = y;
            if self.shut[c] == Shut::Wall {
                self.shut[c] = Shut::Open;
            }
        }
    }

    pub(crate) fn dig(&mut self, crater: &Crater) {
        let by = crater.r * Crater::EDGE;
        let [w, d] = self.size;
        let span = |k: usize, most: usize| {
            let at = |v: f32| libm::floorf((v - self.from[k]) / self.cell);
            let lo = at(crater.at[k] - by).clamp(0.0, most as f32) as usize;
            let hi = (at(crater.at[k] + by) + 1.0).clamp(0.0, most as f32) as usize;
            lo..hi
        };
        let (across, along) = (span(0, w), span(1, d));
        for z in along {
            for x in across.clone() {
                let c = z * w + x;
                let h = self.h[c];
                if !h.is_nan() {
                    let x = self.from[0] + (x as f32 + 0.5) * self.cell;
                    let z = self.from[1] + (z as f32 + 0.5) * self.cell;
                    self.h[c] = h + crater.change([x, h, z]);
                }
            }
        }
    }

    fn shut(&self, [x, z]: [f32; 2]) -> Shut {
        let x = libm::floorf((x - self.from[0]) / self.cell);
        let z = libm::floorf((z - self.from[1]) / self.cell);
        let [w, d] = self.size;
        if x < 0.0 || z < 0.0 || x >= w as f32 || z >= d as f32 {
            return Shut::End;
        }
        self.shut[z as usize * w + x as usize]
    }

    /// Does an Arena Brawl go there?
    pub fn open(&self, at: [f32; 2]) -> bool {
        self.shut(at) == Shut::Open
    }

    /// Does the floor end there, with no wall to be seen?
    pub fn ends(&self, at: [f32; 2]) -> bool {
        self.shut(at) == Shut::End
    }

    fn cell(&self, x: i32, z: i32) -> Option<f32> {
        let [w, d] = self.size.map(|v| v as i32);
        ((0..w).contains(&x) && (0..d).contains(&z))
            .then(|| self.h[(z * w + x) as usize])
            .filter(|h| !h.is_nan())
    }

    /// How high the ground is at `x`, `z`; `None` inside a wall.
    pub fn at(&self, [x, z]: [f32; 2]) -> Option<f32> {
        let fx = (x - self.from[0]) / self.cell;
        let fz = (z - self.from[1]) / self.cell;
        let own = self.cell(libm::floorf(fx) as i32, libm::floorf(fz) as i32)?;
        // a slope is smooth between the cells' middles, an edge is not
        let (gx, gz) = (fx - 0.5, fz - 0.5);
        let (ix, iz) = (libm::floorf(gx), libm::floorf(gz));
        let (tx, tz) = (gx - ix, gz - iz);
        let near = |dx: i32, dz: i32| {
            self.cell(ix as i32 + dx, iz as i32 + dz)
                .filter(|h| (h - own).abs() <= STEP / CELL * self.cell)
                .unwrap_or(own)
        };
        let a = near(0, 0) * (1.0 - tx) + near(1, 0) * tx;
        let b = near(0, 1) * (1.0 - tx) + near(1, 1) * tx;
        Some(a * (1.0 - tz) + b * tz)
    }

    fn index(&self, [x, z]: [f32; 2]) -> Option<usize> {
        let x = libm::floorf((x - self.from[0]) / self.cell);
        let z = libm::floorf((z - self.from[1]) / self.cell);
        let [w, d] = self.size;
        (x >= 0.0 && z >= 0.0 && x < w as f32 && z < d as f32).then(|| z as usize * w + x as usize)
    }

    /// Is there room for a body in cell `c`?
    fn roomy(&self, c: usize) -> bool {
        let [w, d] = self.size;
        let (x, z) = (c % w, c / w);
        let on = |c: usize| self.shut[c] == Shut::Open && !self.h[c].is_nan();
        x > 0
            && z > 0
            && x + 1 < w
            && z + 1 < d
            && [c, c - 1, c + 1, c - w, c + w].into_iter().all(on)
    }

    /// Straight from cell `a` to cell `b`, up no more than `climb` at once?
    /// (Where it starts it may be close to a wall.)
    fn straight(&self, a: usize, b: usize, climb: f32) -> bool {
        let w = self.size[0];
        let at = |c: usize| ((c % w) as f32, (c / w) as f32);
        let ((x0, z0), (x1, z1)) = (at(a), at(b));
        let n = (x1 - x0).abs().max((z1 - z0).abs());
        let mut y = self.h[a];
        (1..=n as i32).all(|k| {
            let t = k as f32 / n;
            let x = libm::roundf(x0 + (x1 - x0) * t) as usize;
            let z = libm::roundf(z0 + (z1 - z0) * t) as usize;
            let c = z * w + x;
            let up = self.h[c] - y;
            y = self.h[c];
            // (up is not a number out of a wall)
            (k < 3 && self.shut[c] == Shut::Open && !y.is_nan() || self.roomy(c))
                && (up.is_nan() || up <= climb)
        })
    }

    /// Can one go straight from `from` to `to`?
    pub(crate) fn clear(&self, from: [f32; 2], to: [f32; 2], climb: f32) -> bool {
        let ends = self.index(from).zip(self.index(to));
        // (close to a wall itself, it is still there to be seen)
        ends.is_some_and(|(a, b)| self.straight(a, b, climb))
    }

    /// Where to go first from `from` to get to `to` round what is between
    /// them, or as near it as there is a way.
    pub(crate) fn way(&self, from: [f32; 2], to: [f32; 2], climb: f32) -> Option<[f32; 2]> {
        use std::cmp::Reverse;
        let (a, b) = (self.index(from)?, self.index(to)?);
        let [w, d] = self.size;
        let [nw, nd] = [w / PACE, d / PACE];
        let node = |c: usize| {
            let (x, z) = (c % w / PACE, c / w / PACE);
            z.min(nd.saturating_sub(1)) * nw + x.min(nw.saturating_sub(1))
        };
        let mid = |k: usize| (k / nw * PACE + PACE / 2) * w + k % nw * PACE + PACE / 2;
        let goal = node(b);
        let left = |k: usize| {
            let x = (k % nw).abs_diff(goal % nw);
            let z = (k / nw).abs_diff(goal / nw);
            (x.max(z) * 10 + x.min(z) * 4) as u32
        };
        let around = |k: usize| {
            let (x, z) = ((k % nw) as i32, (k / nw) as i32);
            (-1..=1)
                .flat_map(move |j| (-1..=1).map(move |i| (i, j)))
                .filter(move |&(i, j)| {
                    (0..nw as i32).contains(&(x + i)) && (0..nd as i32).contains(&(z + j))
                })
                .map(move |(i, j)| {
                    let far = if i != 0 && j != 0 { 14 } else { 10 };
                    ((z + j) as usize * nw + (x + i) as usize, far)
                })
        };
        const NONE: u32 = u32::MAX;
        let mut cost = vec![NONE; nw * nd];
        let mut back = vec![NONE; nw * nd];
        let mut next = std::collections::BinaryHeap::new();
        if nw == 0 || nd == 0 {
            return None;
        }
        for (k, far) in around(node(a)) {
            if self.straight(a, mid(k), climb) {
                cost[k] = far;
                next.push(Reverse((far + left(k), k as u32)));
            }
        }
        let mut best: Option<(u32, usize)> = None;
        let mut done = 0;
        while let Some(Reverse((sum, k))) = next.pop() {
            let k = k as usize;
            if sum > cost[k] + left(k) {
                continue;
            }
            if best.is_none_or(|(l, _)| left(k) < l) {
                best = Some((left(k), k));
            }
            done += 1;
            // (next to it will do: it may stand by a wall)
            if left(k) <= 14 || done > PLACES {
                break;
            }
            for (o, far) in around(k).filter(|&(o, _)| o != k) {
                // over a hill it is longer than round it
                let up = (self.h[mid(o)] - self.h[mid(k)]).max(0.0) / self.cell;
                let sum = cost[k] + far + (up * 5.0) as u32;
                if sum < cost[o] && self.straight(mid(k), mid(o), climb) {
                    (cost[o], back[o]) = (sum, k as u32);
                    next.push(Reverse((sum + left(o), o as u32)));
                }
            }
        }
        let mut path = vec![best?.1];
        while let Some(&k) = path.last()
            && back[k] != NONE
        {
            path.push(back[k] as usize);
        }
        path.reverse();
        let k = path[1..]
            .iter()
            .take(24)
            .rev()
            .find(|&&k| self.straight(a, mid(k), climb))
            .unwrap_or(&path[0]);
        let c = mid(*k);
        Some([
            self.from[0] + ((c % w) as f32 + 0.5) * self.cell,
            self.from[1] + ((c / w) as f32 + 0.5) * self.cell,
        ])
    }
}

/// The cells of the whole [`REACH`] with any floor in them: first and past the
/// last across, then away from and toward the camera.
fn extent(tris: impl Iterator<Item = [[f32; 3]; 3]>, u: f32) -> Option<[usize; 4]> {
    let mut b = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for t in tris {
        let n = {
            let [p, q] = [1, 2].map(|k| [0, 1, 2].map(|i| t[k][i] - t[0][i]));
            [
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ]
        };
        let long = libm::sqrtf(n.iter().map(|v| v * v).sum());
        let low = t.iter().map(|p| p[1] / u).fold(f32::MAX, f32::min);
        if long.is_finite() && n[1].abs() > STEEP * long && (BOTTOM..=TOP).contains(&low) {
            for [x, _, z] in t {
                b = [b[0].min(x), b[1].max(x), b[2].min(z), b[3].max(z)];
            }
        }
    }
    let most = REACH * 2.0 / CELL;
    let at = |v: f32| (v / u + REACH) / CELL;
    let first = |v: f32| libm::floorf(at(v)).clamp(0.0, most) as usize;
    let last = |v: f32| libm::ceilf(at(v)).clamp(0.0, most) as usize;
    let b = [first(b[0]), last(b[1]), first(b[2]), last(b[3])];
    (b[0] < b[1] && b[2] < b[3]).then_some(b)
}

/// Where a fight that began at `home` may go: all of the circle `round`
/// cells about it, and past that wherever the floor goes on, over its hills
/// and into its valleys, up to its walls, its big holes and its end (`front`
/// cells before it toward the camera). `bare`: nothing at all is drawn in
/// a cell.
fn fence(
    h: &[f32],
    [w, d]: [usize; 2],
    home: usize,
    [round, front]: [f32; 2],
    bare: impl Fn(usize) -> bool,
) -> Vec<Shut> {
    let n = w * d;
    let place = |c: usize| (c % w, c / w);
    let around = |c: usize| {
        let (x, z) = place(c);
        [
            (x > 0).then(|| c - 1),
            (x + 1 < w).then(|| c + 1),
            (z > 0).then(|| c - w),
            (z + 1 < d).then(|| c + w),
        ]
        .into_iter()
        .flatten()
    };
    let hole = |c: usize| h[c].is_nan() && bare(c);
    // the big holes, and all along them as far as a body lies
    let mut end = vec![false; n];
    let mut seen = vec![false; n];
    for c in 0..n {
        if seen[c] || !hole(c) {
            continue;
        }
        let (mut all, mut k) = (vec![c], 0);
        seen[c] = true;
        while k < all.len() {
            for o in around(all[k]) {
                if !seen[o] && hole(o) {
                    seen[o] = true;
                    all.push(o);
                }
            }
            k += 1;
        }
        if all.len() >= CRACK {
            for c in all {
                end[c] = true;
            }
        }
    }
    let by = (LYING / CELL) as usize;
    let front = front as usize;
    let near = |c: usize| {
        let (x, z) = place(c);
        x < by || z < by || x + by >= w || z + front >= d
    };
    let mut edge: Vec<usize> = (0..n).filter(|&c| end[c]).collect();
    for _ in 0..by {
        let mut next = Vec::new();
        for c in edge {
            for o in around(c) {
                if !end[o] {
                    end[o] = true;
                    next.push(o);
                }
            }
        }
        edge = next;
    }
    let (hx, hz) = place(home);
    let inner = |c: usize| {
        let (x, z) = place(c);
        let (x, z) = (x as f32 - hx as f32, z as f32 - hz as f32);
        x * x + z * z <= round * round
    };
    let mut shut: Vec<Shut> = (0..n)
        .map(|c| {
            if inner(c) {
                Shut::Open
            } else if end[c] || near(c) {
                Shut::End
            } else if h[c].is_nan() {
                Shut::Wall
            } else {
                Shut::Open
            }
        })
        .collect();
    // what is left over behind a mountain is not part of it
    let mut got = vec![false; n];
    got[home] = true;
    let (mut all, mut k) = (vec![home], 0);
    while k < all.len() {
        for o in around(all[k]) {
            if !got[o] && shut[o] == Shut::Open && !h[o].is_nan() {
                got[o] = true;
                all.push(o);
            }
        }
        k += 1;
    }
    for c in 0..n {
        if shut[c] == Shut::Open && !got[c] && !inner(c) {
            shut[c] = Shut::Wall;
        }
    }
    shut
}

/// The cells triangle `t` covers and what it has there.
fn cover(t: [[f32; 3]; 3], [w, d]: [usize; 2], out: &mut Vec<Bit>) {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let (p, q) = (sub(t[1], t[0]), sub(t[2], t[0]));
    // (across is in cells: back to units, for the slope)
    let n = [
        (p[1] * q[2] - p[2] * q[1]) * CELL,
        (p[2] * q[0] - p[0] * q[2]) * CELL * CELL,
        (p[0] * q[1] - p[1] * q[0]) * CELL,
    ];
    let long = libm::sqrtf(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
    if long < 1e-6 {
        return;
    }
    let side = n[1].abs() < STEEP * long;
    let span = |k: usize, most: usize| {
        let lo = t.iter().map(|v| v[k]).fold(f32::MAX, f32::min);
        let hi = t.iter().map(|v| v[k]).fold(f32::MIN, f32::max);
        (hi >= 0.0 && lo < most as f32).then(|| (lo.max(0.0) as usize, (hi as usize).min(most - 1)))
    };
    let (Some((x0, x1)), Some((z0, z1))) = (span(0, w), span(2, d)) else {
        return;
    };
    let lowest = t.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
    let highest = t.iter().map(|v| v[1]).fold(f32::MIN, f32::max);
    if side {
        // cut by the cell's columns, then by its rows
        for x in x0..=x1 {
            let strip = clip(&t, 0, x as f32);
            for z in z0..=z1 {
                let bit = clip(&strip, 2, z as f32);
                if let Some(first) = bit.first() {
                    let (lo, hi) = bit
                        .iter()
                        .fold((first[1], first[1]), |(l, h), v| (l.min(v[1]), h.max(v[1])));
                    out.push(Bit {
                        cell: (z * w + x) as u32,
                        lo,
                        hi,
                        side: true,
                        up: false,
                    });
                }
            }
        }
        return;
    }
    // the plane's height at a cell's middle
    let (gx, gz) = (-n[0] / n[1] * CELL, -n[2] / n[1] * CELL);
    let edge = |a: [f32; 3], b: [f32; 3], x: f32, z: f32| {
        (b[0] - a[0]) * (z - a[2]) - (b[2] - a[2]) * (x - a[0])
    };
    for z in z0..=z1 {
        for x in x0..=x1 {
            let (cx, cz) = (x as f32 + 0.5, z as f32 + 0.5);
            let e = [0, 1, 2].map(|i| edge(t[i], t[(i + 1) % 3], cx, cz));
            if e.iter().any(|v| *v < 0.0) && e.iter().any(|v| *v > 0.0) {
                continue;
            }
            let y = t[0][1] + (cx - t[0][0]) * gx + (cz - t[0][2]) * gz;
            let y = y.clamp(lowest, highest);
            out.push(Bit {
                cell: (z * w + x) as u32,
                lo: y,
                hi: y,
                side: false,
                up: n[1] > 0.0,
            });
        }
    }
}

/// What of the flat shape `s` is from `at` to `at + 1` along axis `k`.
fn clip(s: &[[f32; 3]], k: usize, at: f32) -> Vec<[f32; 3]> {
    let half = |s: &[[f32; 3]], keep: &dyn Fn(f32) -> f32| {
        let mut out = Vec::with_capacity(s.len() + 1);
        for (i, a) in s.iter().enumerate() {
            let b = s[(i + 1) % s.len()];
            let (da, db) = (keep(a[k]), keep(b[k]));
            if da >= 0.0 {
                out.push(*a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out.push([0, 1, 2].map(|j| a[j] + (b[j] - a[j]) * t));
            }
        }
        out
    };
    let s = half(s, &|v| v - at);
    half(&s, &|v| at + 1.0 - v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square around `at`, `half` wide, at height `y`.
    fn square(at: [f32; 2], half: f32, y: f32) -> [[[f32; 3]; 3]; 2] {
        let p = |x: f32, z: f32| [at[0] + x * half, y, at[1] + z * half];
        [
            [p(-1.0, -1.0), p(1.0, 1.0), p(1.0, -1.0)],
            [p(-1.0, -1.0), p(-1.0, 1.0), p(1.0, 1.0)],
        ]
    }

    fn turned(t: [[[f32; 3]; 3]; 2]) -> [[[f32; 3]; 3]; 2] {
        t.map(|[a, b, c]| [a, c, b])
    }

    /// The four sides of a block from `lo` to `hi`.
    fn sides(at: [f32; 2], half: f32, lo: f32, hi: f32) -> Vec<[[f32; 3]; 3]> {
        let c = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let p = |i: usize, y: f32| [at[0] + c[i % 4][0] * half, y, at[1] + c[i % 4][1] * half];
        (0..4)
            .flat_map(|i| {
                [
                    [p(i, lo), p(i + 1, lo), p(i + 1, hi)],
                    [p(i, lo), p(i + 1, hi), p(i, hi)],
                ]
            })
            .collect()
    }

    fn stage(u: f32) -> Ground {
        let mut t = Vec::new();
        t.extend(square([0.0, 0.0], 800.0, 0.0));
        // a house on the floor, a step, a roof with room under it, a peak
        t.extend(square([400.0, 0.0], 60.0, 200.0));
        t.extend(sides([400.0, 0.0], 60.0, 0.0, 200.0));
        t.extend(square([-300.0, 0.0], 60.0, 10.0));
        t.extend(square([0.0, -400.0], 100.0, 150.0));
        t.extend(turned(square([0.0, -400.0], 100.0, 140.0)));
        // a rock open below, its skin over the floor
        t.extend(square([-300.0, 400.0], 60.0, 90.0));
        t.extend(square([0.0, 500.0], 60.0, 600.0));
        t.extend(square([0.0, 0.0], 3000.0, 1500.0));
        t.extend(sides([0.0, 500.0], 60.0, 0.0, 600.0));
        Ground::read(t.into_iter().map(|t| t.map(|p| p.map(|v| v * u))), u).expect("a floor")
    }

    #[test]
    fn the_floor_is_read_off_the_model() {
        for u in [1.0, 4.0] {
            let g = stage(u);
            let at = |x: f32, z: f32| g.at([x * u, z * u]).map(|h| h / u);
            assert_eq!(at(0.0, 0.0), Some(0.0));
            assert_eq!(at(400.0, 0.0), Some(200.0), "a house's roof");
            assert_eq!(at(-300.0, 0.0), Some(10.0), "a step");
            assert_eq!(at(0.0, -400.0), Some(0.0), "under a roof");
            assert_eq!(at(-300.0, 400.0), Some(90.0), "on the rock");
            assert_eq!(at(0.0, 500.0), None, "too high");
            assert_eq!(at(900.0, 0.0), None, "off the edge");
            assert!(g.walls[0] >= -808.0 * u && g.walls[1] <= 808.0 * u);
            assert!(g.home[0].abs() < 20.0 * u && g.home[1].abs() < 20.0 * u);
        }
    }

    #[test]
    fn a_fight_goes_as_far_as_the_floor_does() {
        // a long floor with a crack, a big hole, a low wall, a mountain and
        // a meadow behind it
        let mut t = Vec::new();
        let strip = |x0: f32, x1: f32, z0: f32, z1: f32, y: f32| {
            let p = |x: f32, z: f32| [x, y, z];
            [
                [p(x0, z0), p(x1, z1), p(x1, z0)],
                [p(x0, z0), p(x0, z1), p(x1, z1)],
            ]
        };
        t.extend(strip(-1600.0, 900.0, -700.0, 700.0, 0.0));
        t.extend(strip(900.0, 916.0, 0.0, 700.0, 0.0));
        t.extend(strip(900.0, 916.0, -700.0, -16.0, 0.0));
        t.extend(strip(916.0, 1200.0, -700.0, 700.0, 0.0));
        t.extend(strip(1200.0, 1400.0, -700.0, 700.0, 500.0));
        t.extend(strip(1400.0, 1800.0, -700.0, 700.0, 0.0));
        t.extend(sides([-1000.0, 0.0], 60.0, 0.0, 100.0));
        t.extend(square([-1000.0, 0.0], 60.0, 100.0));
        for u in [1.0, 4.0] {
            let tris = t.iter().map(|t| t.map(|p| p.map(|v| v * u)));
            let g = Ground::read(tris, u).expect("a floor");
            let at = |x: f32, z: f32| [x * u, z * u];
            assert!(g.round < 600.0 * u, "the open circle: {}", g.round);
            assert!(g.open(at(-1500.0, 600.0)) && g.open(at(1100.0, 0.0)));
            assert!(g.open(at(890.0, -8.0)), "a crack is no edge");
            assert!(g.open(at(-1000.0, 0.0)), "a house may be landed on");
            assert!(!g.open(at(1300.0, 0.0)) && !g.ends(at(1300.0, 0.0)));
            assert!(!g.open(at(1600.0, 0.0)), "behind the mountain");
            // room to lie down at the end
            assert!(g.ends(at(-1590.0, 0.0)) && g.ends(at(0.0, 690.0)));
            assert!(g.ends(at(-3000.0, 0.0)));
            assert!(g.span[0] >= -1580.0 * u && g.span[0] < -1540.0 * u);
            assert!(g.span[1] <= 1208.0 * u && g.span[3] <= 676.0 * u);
        }
    }

    /// A crater is gone into, a pit without a floor is not.
    #[test]
    fn a_valley_is_part_of_the_floor() {
        let mut t = Vec::new();
        let strip = |x0: f32, x1: f32, y: f32| {
            let p = |x: f32, z: f32| [x, y, z];
            [
                [p(x0, -900.0), p(x1, 900.0), p(x1, -900.0)],
                [p(x0, -900.0), p(x0, 900.0), p(x1, 900.0)],
            ]
        };
        t.extend(strip(-900.0, 900.0, 0.0));
        t.extend(strip(900.0, 1300.0, -150.0));
        t.extend(strip(1300.0, 1800.0, 0.0));
        t.extend(strip(-1400.0, -900.0, -500.0));
        // (so that the drop is not the end of the model)
        t.extend(strip(-1800.0, -1400.0, 0.0));
        for u in [1.0, 4.0] {
            let tris = t.iter().map(|t| t.map(|p| p.map(|v| v * u)));
            let g = Ground::read(tris, u).expect("a floor");
            for x in [880.0, 910.0, 1100.0, 1290.0, 1310.0, 1700.0] {
                assert!(g.open([x * u, 0.0]), "{x}");
            }
            assert_eq!(g.at([1100.0 * u, 0.0]), Some(-150.0 * u));
            assert!(g.open([-890.0 * u, 0.0]) && g.ends([-1100.0 * u, 0.0]));
        }
    }

    #[test]
    fn there_is_a_way_round_a_wall() {
        // a yard too high to fly over, open away from who looks for it
        let mut t = square([0.0, 0.0], 1000.0, 0.0).to_vec();
        for (x, z) in (-5..=5).flat_map(|k| {
            let k = k as f32 * 40.0;
            [
                (300.0, k),
                (300.0 + k + 200.0, 200.0),
                (300.0 + k + 200.0, -200.0),
            ]
        }) {
            t.extend(square([x, z], 24.0, 700.0));
            t.extend(sides([x, z], 24.0, 0.0, 700.0));
        }
        for u in [1.0, 4.0] {
            let tris = t.iter().map(|t| t.map(|p| p.map(|v| v * u)));
            let g = Ground::read(tris, u).expect("a floor");
            let (mut at, to) = ([600.0 * u, 0.0], [0.0, 10.0 * u]);
            // from a corner of the yard, out of it and round
            at[0] = 400.0 * u;
            assert!(!g.clear(at, to, f32::MAX) && g.clear(at, [600.0 * u, 0.0], f32::MAX));
            let mut n = 0;
            while !g.clear(at, to, f32::MAX) {
                let next = g.way(at, to, f32::MAX).expect("a way");
                assert!(next != at && g.open(next), "{next:?}");
                at = next;
                n += 1;
                assert!(n < 30, "{at:?}");
            }
            assert!(n >= 2);
        }
    }

    #[test]
    fn there_is_floor_to_see_in_front_of_the_fight() {
        let g = Ground::read(square([0.0, 0.0], 3000.0, 0.0).into_iter(), 1.0).expect("a floor");
        assert!(g.open([0.0, 2650.0]) && g.ends([0.0, 2750.0]));
        assert!(g.open([0.0, -2950.0]) && g.open([2950.0, 0.0]));
        // a small one is all used
        let g = Ground::read(square([0.0, 0.0], 800.0, 0.0).into_iter(), 1.0).expect("a floor");
        assert!(g.open([0.0, 750.0]) && g.ends([0.0, 780.0]));
    }

    #[test]
    fn nothing_to_stand_on_is_no_ground() {
        assert!(Ground::read(std::iter::empty(), 1.0).is_none());
        let high = square([0.0, 0.0], 500.0, 300.0);
        assert!(Ground::read(high.into_iter(), 1.0).is_none());
    }
}
