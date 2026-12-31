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
/// The lowest.
const BOTTOM: f32 = -160.0;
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
/// So far under the start it is a hole.
const PIT: f32 = 60.0;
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
}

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
        let shut = fence(&h, size, home, [round / cell, seen / CELL], |c| {
            of(c).is_empty()
        });
        if std::env::var("WUGEN_DIAG").is_ok() {
            let k = (size[0].max(size[1]) / 110).max(1);
            eprintln!(
                "DIAG u {u} size {size:?} home {:.0} round {:.0} seen {seen} passo {k}",
                h[home],
                round / u
            );
            for z in (0..size[1]).step_by(k * 2) {
                let l: String = (0..size[0])
                    .step_by(k)
                    .map(|x| {
                        let c = z * size[0] + x;
                        let low = of(c)
                            .iter()
                            .filter(|b| !b.side && b.up)
                            .map(|b| b.lo)
                            .fold(f32::NAN, f32::max);
                        if c == home {
                            return '@';
                        }
                        if h[c].is_nan() {
                            return if of(c).is_empty() {
                                ' '
                            } else if low < BOTTOM {
                                'V'
                            } else if shut[c] == Shut::Open {
                                '?'
                            } else {
                                '#'
                            };
                        }
                        let d = h[c] - h[home];
                        match shut[c] {
                            Shut::Open => {
                                if d < -PIT {
                                    'o'
                                } else if d > 60.0 {
                                    '^'
                                } else {
                                    '.'
                                }
                            }
                            Shut::Wall => 'w',
                            Shut::End => {
                                if d < -PIT {
                                    char::from(b'0' + (-d / 60.0).min(9.0) as u8)
                                } else {
                                    '='
                                }
                            }
                        }
                    })
                    .collect();
                eprintln!("DIAG {l}|");
            }
            let mut hist = std::collections::BTreeMap::new();
            for c in 0..n {
                let low = of(c)
                    .iter()
                    .filter(|b| !b.side && b.up)
                    .map(|b| b.lo)
                    .fold(f32::NAN, f32::max);
                if low < h[home] - PIT {
                    *hist.entry((low / 40.0) as i32 * 40).or_insert(0) += 1;
                }
            }
            eprintln!("DIAG fundo {hist:?}");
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
        })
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

    pub fn olha(&self, at: [f32; 2]) -> String {
        format!("{:?}/{:?}", self.shut(at), self.at(at).map(|v| v as i32))
    }
    pub fn conta(&self) -> String {
        let mut n = [0usize; 6];
        let [w, _] = self.size;
        for (c, s) in self.shut.iter().enumerate() {
            let x = self.from[0] + (c % w) as f32 * self.cell;
            let z = self.from[1] + (c / w) as f32 * self.cell;
            if x < self.span[0] || x > self.span[1] || z < self.span[2] || z > self.span[3] {
                continue;
            }
            n[match s {
                Shut::Open => 0,
                Shut::Wall => 1,
                Shut::End => 2,
            }] += 1;
            if *s == Shut::End && !self.h[c].is_nan() {
                n[3] += 1;
            }
            if *s == Shut::Open && self.h[c].is_nan() {
                n[4] += 1;
            }
        }
        let t = (n[0] + n[1] + n[2]).max(1);
        format!(
            "aberto {}% parede {}% buraco {}% (com fundo {}%) aberto-sem-chao {}%",
            n[0] * 100 / t,
            n[1] * 100 / t,
            n[2] * 100 / t,
            n[3] * 100 / t,
            n[4] * 100 / t
        )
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
/// up to its walls, its big holes and its end (`front` cells before it toward
/// the camera). `h` in 320x240 units; `bare`: nothing at all is drawn in a
/// cell.
fn fence(
    h: &[f32],
    [w, d]: [usize; 2],
    home: usize,
    [round, front]: [f32; 2],
    bare: impl Fn(usize) -> bool,
) -> Vec<Shut> {
    let n = w * d;
    let floor = h[home];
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
    let hole = |c: usize| {
        if h[c].is_nan() {
            bare(c)
        } else {
            h[c] < floor - PIT
        }
    };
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
