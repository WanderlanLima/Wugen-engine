//! Distance-field fonts: FNT v2 files whose glyph pixels say how far the
//! letter's edge is instead of naming a colour. One cut of a TTF draws sharp
//! at any size, and its outline, glow and vertical blend come from the bank
//! (see `fs_sdf` in `crates/render/src/shader.wgsl` and the `Distance` /
//! `Density` keys in `crates/formats/src/fnt.rs`).
//!
//! The same machinery cuts the icons of the smooth themes ([`ICONS`]): they
//! are glyphs of the private use area, drawn by [`crate::sprites::FontGpu`].

use std::path::Path;

use ab_glyph::{Font, FontRef, OutlineCurve};
use rugen_formats::sff::{Sff, Version};

use crate::fontgen::{LATIN, SYMBOLS};

type Pt = [f32; 2];

/// Texels of the em of every cut.
const EM: f32 = 44.0;
/// How far the field reaches out of a letter (and the padding around it).
const REACH: i32 = 7;
/// Side of an icon's square inside its padding.
const ICON: f32 = 40.0;
/// First code point of the icons.
const ICON_BASE: u32 = 0xE000;

/// The look of a bank: the face at its top and bottom, the outline and the
/// glow with their widths in texels.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub face: [[u8; 4]; 2],
    pub line: [u8; 4],
    pub line_w: f32,
    pub glow: [u8; 4],
    pub glow_w: f32,
}

impl Look {
    /// One flat colour.
    pub const fn plain(c: [u8; 3]) -> Self {
        let c = [c[0], c[1], c[2], 255];
        Self {
            face: [c, c],
            line: [0; 4],
            line_w: 0.0,
            glow: [0; 4],
            glow_w: 0.0,
        }
    }

    pub const fn outlined(mut self, line: [u8; 4], w: f32) -> Self {
        self.line = line;
        self.line_w = w;
        self
    }

    pub const fn glowing(mut self, glow: [u8; 4], w: f32) -> Self {
        self.glow = glow;
        self.glow_w = w;
        self
    }

    /// Down to this colour at the foot of the letters.
    pub const fn to(mut self, c: [u8; 3]) -> Self {
        self.face[1] = [c[0], c[1], c[2], 255];
        self
    }

    /// The bank's palette, as `fs_sdf` reads it.
    fn palette(&self) -> Vec<[u8; 4]> {
        let sixteenths = |w: f32| (w * 16.0).clamp(0.0, 255.0) as u8;
        vec![
            [0; 4],
            self.face[0],
            self.face[1],
            self.line,
            self.glow,
            [
                sixteenths(self.line_w),
                sixteenths(self.glow_w),
                REACH as u8,
                255,
            ],
        ]
    }
}

/// Closed outlines and strokes a glyph is made of, in texels (y down).
#[derive(Default)]
struct Shape {
    /// Sides of filled outlines, in drawing order (the winding rule fills).
    sides: Vec<[Pt; 2]>,
    /// Strokes: a segment and half its width.
    strokes: Vec<([Pt; 2], f32)>,
    /// Strokes taken out of the rest.
    cuts: Vec<([Pt; 2], f32)>,
}

/// Distance of `p` to the segment `s`.
fn dist(p: Pt, [a, b]: [Pt; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).max(1e-9);
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0);
    libm::hypotf(a[0] + dx * t - p[0], a[1] + dy * t - p[1])
}

impl Shape {
    /// The field over `w x h` texels: 128 on the edge, more inside.
    fn field(&self, w: usize, h: usize) -> Vec<u8> {
        let reach = REACH as f32;
        let mut near = vec![f32::MAX; w * h];
        // a side matters to the texels around it only
        let spread = |s: [Pt; 2], half: f32, near: &mut [f32]| {
            let r = reach + half.abs() + 1.0;
            let lo = |k: usize| (s[0][k].min(s[1][k]) - r).max(0.0) as usize;
            let hi = |k: usize, n: usize| ((s[0][k].max(s[1][k]) + r).max(0.0) as usize).min(n);
            for y in lo(1)..hi(1, h) {
                for x in lo(0)..hi(0, w) {
                    let d = dist([x as f32 + 0.5, y as f32 + 0.5], s) - half;
                    let v = &mut near[y * w + x];
                    *v = v.min(d);
                }
            }
        };
        for s in &self.sides {
            spread(*s, 0.0, &mut near);
        }
        // inside is where the outlines wind around
        for y in 0..h {
            let fy = y as f32 + 0.5;
            let mut cross: Vec<(f32, i32)> = Vec::new();
            for [a, b] in &self.sides {
                let up = a[1] <= fy && b[1] > fy;
                if up || (b[1] <= fy && a[1] > fy) {
                    let x = a[0] + (fy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    cross.push((x, if up { 1 } else { -1 }));
                }
            }
            cross.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut k, mut wind) = (0, 0);
            for x in 0..w {
                while k < cross.len() && cross[k].0 <= x as f32 + 0.5 {
                    wind += cross[k].1;
                    k += 1;
                }
                if wind != 0 {
                    near[y * w + x] = -near[y * w + x];
                }
            }
        }
        for (s, half) in &self.strokes {
            spread(*s, *half, &mut near);
        }
        let mut hole = vec![f32::MAX; w * h];
        for (s, half) in &self.cuts {
            spread(*s, *half, &mut hole);
        }
        near.iter()
            .zip(&hole)
            .map(|(d, cut)| {
                let d = d.max(-cut).clamp(-reach, reach);
                libm::roundf(128.0 - d / reach * 127.0) as u8
            })
            .map(|v| if v <= 1 { 0 } else { v })
            .collect()
    }
}

/// Points along a curve (`n` pieces), the start left out.
fn flatten(c: &OutlineCurve, out: &mut Vec<[Pt; 2]>, map: &dyn Fn(ab_glyph::Point) -> Pt) {
    const N: usize = 6;
    let mut last;
    let mut add = |from: &mut Pt, to: Pt| {
        out.push([*from, to]);
        *from = to;
    };
    match c {
        OutlineCurve::Line(a, b) => {
            last = map(*a);
            add(&mut last, map(*b));
        }
        OutlineCurve::Quad(a, b, c) => {
            let (a, b, c) = (map(*a), map(*b), map(*c));
            last = a;
            for k in 1..=N {
                let t = k as f32 / N as f32;
                let u = 1.0 - t;
                let at = |i: usize| u * u * a[i] + 2.0 * u * t * b[i] + t * t * c[i];
                add(&mut last, [at(0), at(1)]);
            }
        }
        OutlineCurve::Cubic(a, b, c, d) => {
            let (a, b, c, d) = (map(*a), map(*b), map(*c), map(*d));
            last = a;
            for k in 1..=N {
                let t = k as f32 / N as f32;
                let u = 1.0 - t;
                let at = |i: usize| {
                    u * u * u * a[i]
                        + 3.0 * u * u * t * b[i]
                        + 3.0 * u * t * t * c[i]
                        + t * t * t * d[i]
                };
                add(&mut last, [at(0), at(1)]);
            }
        }
    }
}

// ---------------------------------------------------------------- icons

/// A piece of an icon on its 24 x 24 grid.
enum Piece {
    Fill(&'static [(f32, f32)]),
    Line(&'static [(f32, f32)], f32),
    Dot(f32, f32, f32),
    /// Centre, radius, thickness.
    Ring(f32, f32, f32, f32),
    CutLine(&'static [(f32, f32)], f32),
    CutDot(f32, f32, f32),
}

use Piece::{CutDot, CutLine, Dot, Fill, Line, Ring};

/// The icons by name: the engine's own glyphs (`crates/ui/src/widgets.rs`),
/// the entries of the title menu and what the HUD shows. Their place in the
/// list is their code point.
const ICONS: &[(&str, &[Piece])] = &[
    (
        "up",
        &[
            Line(&[(12.0, 20.5), (12.0, 5.0)], 3.4),
            Line(&[(5.2, 11.0), (12.0, 4.0), (18.8, 11.0)], 3.4),
        ],
    ),
    (
        "down",
        &[
            Line(&[(12.0, 3.5), (12.0, 19.0)], 3.4),
            Line(&[(5.2, 13.0), (12.0, 20.0), (18.8, 13.0)], 3.4),
        ],
    ),
    (
        "left",
        &[
            Line(&[(20.5, 12.0), (5.0, 12.0)], 3.4),
            Line(&[(11.0, 5.2), (4.0, 12.0), (11.0, 18.8)], 3.4),
        ],
    ),
    (
        "right",
        &[
            Line(&[(3.5, 12.0), (19.0, 12.0)], 3.4),
            Line(&[(13.0, 5.2), (20.0, 12.0), (13.0, 18.8)], 3.4),
        ],
    ),
    (
        "tri_left",
        &[Fill(&[(17.5, 3.5), (5.0, 12.0), (17.5, 20.5)])],
    ),
    (
        "tri_right",
        &[Fill(&[(6.5, 3.5), (19.0, 12.0), (6.5, 20.5)])],
    ),
    ("tri_up", &[Fill(&[(3.5, 17.5), (12.0, 5.0), (20.5, 17.5)])]),
    (
        "tri_down",
        &[Fill(&[(3.5, 6.5), (12.0, 19.0), (20.5, 6.5)])],
    ),
    (
        "check",
        &[Line(&[(4.2, 12.8), (9.8, 18.4), (20.0, 6.2)], 3.6)],
    ),
    (
        "warn",
        &[
            Fill(&[(12.0, 2.0), (23.0, 21.5), (1.0, 21.5)]),
            CutLine(&[(12.0, 9.2), (12.0, 14.4)], 2.4),
            CutDot(12.0, 18.0, 1.5),
        ],
    ),
    (
        "back",
        &[
            Fill(&[
                (8.0, 4.0),
                (22.5, 4.0),
                (22.5, 20.0),
                (8.0, 20.0),
                (1.5, 12.0),
            ]),
            CutLine(&[(12.0, 9.0), (18.0, 15.0)], 2.2),
            CutLine(&[(18.0, 9.0), (12.0, 15.0)], 2.2),
        ],
    ),
    (
        "ext",
        &[
            Line(
                &[
                    (10.0, 4.5),
                    (4.5, 4.5),
                    (4.5, 19.5),
                    (19.5, 19.5),
                    (19.5, 14.0),
                ],
                2.6,
            ),
            Line(&[(14.0, 3.8), (20.2, 3.8), (20.2, 10.0)], 2.6),
            Line(&[(19.6, 4.4), (11.5, 12.5)], 2.6),
        ],
    ),
    (
        "inf",
        &[Ring(7.0, 12.0, 4.4, 2.8), Ring(17.0, 12.0, 4.4, 2.8)],
    ),
    (
        "kbd",
        &[
            Line(
                &[
                    (3.0, 6.0),
                    (21.0, 6.0),
                    (21.0, 18.0),
                    (3.0, 18.0),
                    (3.0, 6.0),
                ],
                2.2,
            ),
            Dot(7.4, 10.0, 1.3),
            Dot(12.0, 10.0, 1.3),
            Dot(16.6, 10.0, 1.3),
            Line(&[(8.4, 14.2), (15.6, 14.2)], 2.0),
        ],
    ),
    (
        "pad",
        &[
            Line(&[(7.2, 12.5), (16.8, 12.5)], 11.5),
            CutLine(&[(5.0, 12.5), (9.4, 12.5)], 1.9),
            CutLine(&[(7.2, 10.3), (7.2, 14.7)], 1.9),
            CutDot(15.0, 14.0, 1.3),
            CutDot(17.8, 11.2, 1.3),
        ],
    ),
    // ---- the title menu
    (
        "arcade",
        &[
            Dot(12.0, 5.8, 4.2),
            Line(&[(12.0, 9.0), (12.0, 16.0)], 2.8),
            Line(&[(5.0, 18.8), (19.0, 18.8)], 5.0),
        ],
    ),
    (
        "challenge",
        &[
            Line(&[(5.5, 3.0), (5.5, 21.0)], 2.8),
            Fill(&[
                (6.5, 3.6),
                (20.5, 3.6),
                (16.8, 8.8),
                (20.5, 14.0),
                (6.5, 14.0),
            ]),
        ],
    ),
    (
        "tournament",
        &[
            Fill(&[
                (6.5, 3.0),
                (17.5, 3.0),
                (16.6, 10.6),
                (12.0, 14.6),
                (7.4, 10.6),
            ]),
            Line(&[(6.6, 5.0), (3.2, 5.0), (3.8, 8.4), (7.6, 10.4)], 1.9),
            Line(&[(17.4, 5.0), (20.8, 5.0), (20.2, 8.4), (16.4, 10.4)], 1.9),
            Line(&[(12.0, 13.5), (12.0, 18.5)], 2.6),
            Line(&[(7.6, 20.0), (16.4, 20.0)], 2.8),
        ],
    ),
    (
        "versus",
        &[
            Line(&[(3.6, 3.6), (17.2, 17.2)], 2.9),
            Line(&[(20.4, 3.6), (6.8, 17.2)], 2.9),
            Line(&[(3.4, 14.6), (9.4, 20.6)], 2.6),
            Line(&[(20.6, 14.6), (14.6, 20.6)], 2.6),
        ],
    ),
    (
        "arena",
        &[
            Line(&[(3.6, 19.0), (20.4, 19.0)], 3.4),
            Line(&[(3.6, 11.8), (9.6, 11.8)], 3.0),
            Line(&[(14.4, 11.8), (20.4, 11.8)], 3.0),
            Line(&[(8.6, 5.0), (15.4, 5.0)], 3.0),
        ],
    ),
    (
        "practice",
        &[
            Ring(12.0, 12.0, 8.6, 2.6),
            Ring(12.0, 12.0, 4.0, 2.2),
            Dot(12.0, 12.0, 1.4),
        ],
    ),
    (
        "online",
        &[
            Ring(12.0, 12.0, 8.8, 2.3),
            Line(&[(3.4, 12.0), (20.6, 12.0)], 1.8),
            Line(
                &[
                    (12.0, 3.4),
                    (8.2, 7.6),
                    (7.4, 12.0),
                    (8.2, 16.4),
                    (12.0, 20.6),
                ],
                1.8,
            ),
            Line(
                &[
                    (12.0, 3.4),
                    (15.8, 7.6),
                    (16.6, 12.0),
                    (15.8, 16.4),
                    (12.0, 20.6),
                ],
                1.8,
            ),
        ],
    ),
    (
        "catalog",
        &[
            Line(&[(12.0, 3.0), (12.0, 13.0)], 3.0),
            Line(&[(6.8, 9.0), (12.0, 14.2), (17.2, 9.0)], 3.0),
            Line(&[(3.6, 15.4), (3.6, 20.2), (20.4, 20.2), (20.4, 15.4)], 2.8),
        ],
    ),
    (
        "profile",
        &[
            Dot(12.0, 7.4, 4.6),
            Fill(&[
                (3.4, 21.0),
                (4.6, 16.6),
                (8.4, 14.0),
                (15.6, 14.0),
                (19.4, 16.6),
                (20.6, 21.0),
            ]),
        ],
    ),
    (
        "options",
        &[
            Line(&[(3.6, 6.0), (20.4, 6.0)], 2.2),
            Line(&[(3.6, 12.0), (20.4, 12.0)], 2.2),
            Line(&[(3.6, 18.0), (20.4, 18.0)], 2.2),
            Dot(8.4, 6.0, 2.9),
            Dot(15.8, 12.0, 2.9),
            Dot(9.6, 18.0, 2.9),
        ],
    ),
    (
        "exit",
        &[
            Line(&[(13.0, 4.2), (4.4, 4.2), (4.4, 19.8), (13.0, 19.8)], 2.6),
            Line(&[(9.6, 12.0), (19.6, 12.0)], 2.6),
            Line(&[(15.6, 7.6), (20.2, 12.0), (15.6, 16.4)], 2.6),
        ],
    ),
    // ---- the fight and the cards
    (
        "bolt",
        &[Fill(&[
            (14.5, 1.5),
            (4.0, 13.8),
            (11.0, 13.8),
            (9.5, 22.5),
            (20.0, 9.6),
            (13.0, 9.6),
        ])],
    ),
    (
        "star",
        &[Fill(&[
            (12.0, 1.8),
            (15.1, 8.6),
            (22.4, 9.4),
            (16.9, 14.3),
            (18.5, 21.6),
            (12.0, 17.8),
            (5.5, 21.6),
            (7.1, 14.3),
            (1.6, 9.4),
            (8.9, 8.6),
        ])],
    ),
    (
        "crown",
        &[
            Fill(&[
                (2.4, 6.4),
                (7.6, 11.2),
                (12.0, 3.4),
                (16.4, 11.2),
                (21.6, 6.4),
                (19.6, 17.0),
                (4.4, 17.0),
            ]),
            Line(&[(5.4, 20.2), (18.6, 20.2)], 2.4),
        ],
    ),
    (
        "clock",
        &[
            Ring(12.0, 12.0, 8.8, 2.5),
            Line(&[(12.0, 6.8), (12.0, 12.0), (15.6, 14.2)], 2.3),
        ],
    ),
    (
        "plus",
        &[
            Line(&[(12.0, 4.0), (12.0, 20.0)], 3.4),
            Line(&[(4.0, 12.0), (20.0, 12.0)], 3.4),
        ],
    ),
    (
        "cross",
        &[
            Line(&[(5.2, 5.2), (18.8, 18.8)], 3.4),
            Line(&[(18.8, 5.2), (5.2, 18.8)], 3.4),
        ],
    ),
    (
        "chev_left",
        &[Line(&[(15.6, 4.6), (8.2, 12.0), (15.6, 19.4)], 3.6)],
    ),
    (
        "chev_right",
        &[Line(&[(8.4, 4.6), (15.8, 12.0), (8.4, 19.4)], 3.6)],
    ),
    (
        "search",
        &[
            Ring(10.2, 10.2, 6.4, 2.7),
            Line(&[(15.2, 15.2), (20.4, 20.4)], 3.2),
        ],
    ),
    (
        "random",
        &[
            Line(
                &[
                    (6.8, 8.4),
                    (8.2, 5.2),
                    (12.0, 3.8),
                    (15.8, 5.2),
                    (17.0, 8.4),
                    (15.0, 11.4),
                    (12.4, 13.0),
                    (12.0, 15.6),
                ],
                3.2,
            ),
            Dot(12.0, 20.2, 2.0),
        ],
    ),
    (
        "shield",
        &[Fill(&[
            (12.0, 2.0),
            (20.4, 5.0),
            (20.0, 12.4),
            (17.0, 18.0),
            (12.0, 22.0),
            (7.0, 18.0),
            (4.0, 12.4),
            (3.6, 5.0),
        ])],
    ),
    // ---- the pages of the options
    (
        "gameplay",
        &[Fill(&[
            (12.0, 0.8),
            (14.1, 6.8),
            (19.9, 4.1),
            (17.2, 9.9),
            (23.2, 12.0),
            (17.2, 14.1),
            (19.9, 19.9),
            (14.1, 17.2),
            (12.0, 23.2),
            (9.9, 17.2),
            (4.1, 19.9),
            (6.8, 14.1),
            (0.8, 12.0),
            (6.8, 9.9),
            (4.1, 4.1),
            (9.9, 6.8),
        ])],
    ),
    (
        "mechanics",
        &[
            Ring(12.0, 12.0, 5.2, 3.4),
            Line(&[(18.4, 12.0), (21.6, 12.0)], 3.6),
            Line(&[(16.5, 16.5), (18.8, 18.8)], 3.6),
            Line(&[(12.0, 18.4), (12.0, 21.6)], 3.6),
            Line(&[(7.5, 16.5), (5.2, 18.8)], 3.6),
            Line(&[(5.6, 12.0), (2.4, 12.0)], 3.6),
            Line(&[(7.5, 7.5), (5.2, 5.2)], 3.6),
            Line(&[(12.0, 5.6), (12.0, 2.4)], 3.6),
            Line(&[(16.5, 7.5), (18.8, 5.2)], 3.6),
        ],
    ),
    (
        "video",
        &[
            Line(
                &[
                    (3.6, 4.6),
                    (20.4, 4.6),
                    (20.4, 15.8),
                    (3.6, 15.8),
                    (3.6, 4.6),
                ],
                2.4,
            ),
            Line(&[(12.0, 16.0), (12.0, 19.6)], 2.6),
            Line(&[(8.0, 20.4), (16.0, 20.4)], 2.4),
        ],
    ),
    (
        "audio",
        &[
            Fill(&[
                (2.8, 8.8),
                (6.8, 8.8),
                (12.2, 4.0),
                (12.2, 20.0),
                (6.8, 15.2),
                (2.8, 15.2),
            ]),
            Line(&[(15.4, 9.0), (16.6, 12.0), (15.4, 15.0)], 2.1),
            Line(&[(18.4, 6.2), (20.8, 12.0), (18.4, 17.8)], 2.1),
        ],
    ),
    (
        "controls",
        &[
            Line(&[(7.2, 12.5), (16.8, 12.5)], 11.5),
            CutLine(&[(5.0, 12.5), (9.4, 12.5)], 1.9),
            CutLine(&[(7.2, 10.3), (7.2, 14.7)], 1.9),
            CutDot(15.0, 14.0, 1.3),
            CutDot(17.8, 11.2, 1.3),
        ],
    ),
    (
        "interface",
        &[
            Line(
                &[
                    (3.6, 4.2),
                    (20.4, 4.2),
                    (20.4, 19.8),
                    (3.6, 19.8),
                    (3.6, 4.2),
                ],
                2.4,
            ),
            Line(&[(3.6, 9.4), (20.4, 9.4)], 2.2),
            Line(&[(9.8, 9.4), (9.8, 19.8)], 2.2),
        ],
    ),
    (
        "update",
        &[
            Line(
                &[
                    (18.0, 7.0),
                    (15.3, 4.9),
                    (12.0, 4.2),
                    (8.7, 4.9),
                    (6.0, 7.0),
                    (4.5, 10.0),
                    (4.3, 13.4),
                    (5.6, 16.5),
                    (8.1, 18.8),
                    (11.3, 19.8),
                    (14.7, 19.3),
                    (17.5, 17.5),
                    (19.3, 14.7),
                ],
                2.6,
            ),
            Fill(&[(21.6, 3.2), (21.0, 11.4), (13.6, 8.0)]),
        ],
    ),
    // ---- what the practice and challenge pages offer
    (
        "training",
        &[
            Ring(12.0, 12.0, 8.6, 2.6),
            Ring(12.0, 12.0, 4.0, 2.2),
            Dot(12.0, 12.0, 1.4),
        ],
    ),
    (
        "watch",
        &[
            Line(
                &[
                    (2.4, 12.0),
                    (6.4, 7.4),
                    (12.0, 5.6),
                    (17.6, 7.4),
                    (21.6, 12.0),
                    (17.6, 16.6),
                    (12.0, 18.4),
                    (6.4, 16.6),
                    (2.4, 12.0),
                ],
                2.2,
            ),
            Dot(12.0, 12.0, 3.3),
        ],
    ),
    (
        "tutorial",
        &[
            Line(
                &[
                    (12.0, 6.4),
                    (8.0, 4.8),
                    (3.2, 4.8),
                    (3.2, 17.8),
                    (8.0, 17.8),
                    (12.0, 19.4),
                    (16.0, 17.8),
                    (20.8, 17.8),
                    (20.8, 4.8),
                    (16.0, 4.8),
                    (12.0, 6.4),
                ],
                2.2,
            ),
            Line(&[(12.0, 6.4), (12.0, 19.4)], 2.0),
        ],
    ),
    (
        "debugger",
        &[
            Line(&[(5.0, 19.0), (5.0, 12.0)], 3.8),
            Line(&[(12.0, 19.0), (12.0, 5.0)], 3.8),
            Line(&[(19.0, 19.0), (19.0, 9.0)], 3.8),
        ],
    ),
    (
        "survival",
        &[Fill(&[
            (12.0, 21.0),
            (3.2, 12.2),
            (2.4, 8.2),
            (4.4, 4.8),
            (8.0, 4.0),
            (12.0, 7.2),
            (16.0, 4.0),
            (19.6, 4.8),
            (21.6, 8.2),
            (20.8, 12.2),
        ])],
    ),
    (
        "bossrush",
        &[
            Fill(&[
                (2.4, 6.4),
                (7.6, 11.2),
                (12.0, 3.4),
                (16.4, 11.2),
                (21.6, 6.4),
                (19.6, 17.0),
                (4.4, 17.0),
            ]),
            Line(&[(5.4, 20.2), (18.6, 20.2)], 2.4),
        ],
    ),
    (
        "timeattack",
        &[
            Ring(12.0, 13.0, 8.0, 2.4),
            Line(&[(12.0, 8.6), (12.0, 13.0), (15.2, 15.0)], 2.2),
            Line(&[(9.6, 2.6), (14.4, 2.6)], 2.4),
        ],
    ),
];

/// The character that draws the icon `name` in a smooth theme's fonts.
pub fn icon(name: &str) -> Option<char> {
    let i = ICONS.iter().position(|(n, _)| *n == name)?;
    char::from_u32(ICON_BASE + i as u32)
}

/// The icon that stands for a symbol of the text fonts (`fontgen::SYMBOLS`).
fn symbol(c: char) -> Option<(&'static [Piece], f32)> {
    let (name, turn) = match c {
        '▶' => ("tri_right", 0.0),
        '◀' => ("tri_left", 0.0),
        '⚠' => ("warn", 0.0),
        '✓' => ("check", 0.0),
        '←' => ("left", 0.0),
        '→' => ("right", 0.0),
        '↑' => ("up", 0.0),
        '↓' => ("down", 0.0),
        '↗' => ("right", -45.0),
        '↘' => ("right", 45.0),
        '↙' => ("left", -45.0),
        '↖' => ("left", 45.0),
        '·' => return Some((&[Dot(12.0, 12.0, 3.0)], 0.0)),
        '●' => return Some((&[Dot(12.0, 12.0, 8.0)], 0.0)),
        _ => return None,
    };
    let (_, pieces) = ICONS.iter().find(|(n, _)| *n == name)?;
    Some((pieces, turn))
}

/// `pieces` with their 24 x 24 grid over the square at `(x, y)`, turned
/// clockwise around its middle.
fn build(pieces: &[Piece], x: f32, y: f32, side: f32, turn: f32) -> Shape {
    let k = side / 24.0;
    let rad = turn * std::f32::consts::PI / 180.0;
    let (sn, cs) = (libm::sinf(rad), libm::cosf(rad));
    let at = |(px, py): (f32, f32)| -> Pt {
        let (dx, dy) = (px - 12.0, py - 12.0);
        [
            x + (12.0 + dx * cs - dy * sn) * k,
            y + (12.0 + dx * sn + dy * cs) * k,
        ]
    };
    let mut s = Shape::default();
    let segments = |pts: &[(f32, f32)], half: f32, out: &mut Vec<([Pt; 2], f32)>| {
        for w in pts.windows(2) {
            out.push(([at(w[0]), at(w[1])], half * k));
        }
    };
    for p in pieces {
        match p {
            Fill(pts) => {
                for (i, a) in pts.iter().enumerate() {
                    s.sides.push([at(*a), at(pts[(i + 1) % pts.len()])]);
                }
            }
            Line(pts, w) => segments(pts, w / 2.0, &mut s.strokes),
            CutLine(pts, w) => segments(pts, w / 2.0, &mut s.cuts),
            Dot(cx, cy, r) => segments(&[(*cx, *cy), (*cx, *cy)], *r, &mut s.strokes),
            CutDot(cx, cy, r) => segments(&[(*cx, *cy), (*cx, *cy)], *r, &mut s.cuts),
            Ring(cx, cy, r, w) => {
                const N: usize = 40;
                let on = |i: usize| {
                    let a = i as f32 / N as f32 * std::f32::consts::TAU;
                    (cx + libm::cosf(a) * r, cy + libm::sinf(a) * r)
                };
                for i in 0..N {
                    segments(&[on(i), on(i + 1)], w / 2.0, &mut s.strokes);
                }
            }
        }
    }
    s
}

// ---------------------------------------------------------------- the font

/// A TTF cut once for every size.
pub struct Cutter<'a> {
    font: FontRef<'a>,
    /// Texels per font unit.
    k: f32,
    /// Rows above and below the baseline that hold every letter.
    above: i32,
    below: i32,
    /// Extra texels between letters.
    tracking: i32,
    slashed: bool,
}

/// How a cut is used: one `.def` over the shared `.sff`.
pub struct Slot<'a> {
    pub name: &'a str,
    /// Units of the em at scale 1.
    pub em: f32,
    /// Units a line takes at scale 1.
    pub line: f32,
}

impl<'a> Cutter<'a> {
    pub fn new(ttf: &'a [u8]) -> anyhow::Result<Self> {
        let font = FontRef::try_from_slice(ttf).map_err(|e| anyhow::anyhow!("font: {e}"))?;
        let em = font.units_per_em().unwrap_or(1000.0);
        let k = EM / em;
        let (mut top, mut bottom) = (0.0f32, 0.0f32);
        for c in letters() {
            if let Some(o) = Self::glyph_of(&font, c).and_then(|id| font.outline(id)) {
                top = top.max(o.bounds.min.y.max(o.bounds.max.y) * k);
                bottom = bottom.min(o.bounds.min.y.min(o.bounds.max.y) * k);
            }
        }
        Ok(Self {
            font,
            k,
            above: libm::ceilf(top) as i32,
            below: libm::ceilf(-bottom) as i32,
            tracking: 0,
            slashed: false,
        })
    }

    /// Letters `n` texels further apart.
    pub fn tracked(mut self, n: i32) -> Self {
        self.tracking = n;
        self
    }

    /// A slash through the zero, for codes typed by hand.
    pub fn slashed(mut self) -> Self {
        self.slashed = true;
        self
    }

    fn glyph_of(font: &FontRef<'_>, c: char) -> Option<ab_glyph::GlyphId> {
        let id = font.glyph_id(c);
        (id.0 != 0).then_some(id)
    }

    fn cap(&self) -> f32 {
        let o = Self::glyph_of(&self.font, 'H').and_then(|id| self.font.outline(id));
        o.map_or(EM * 0.7, |o| o.bounds.min.y.max(o.bounds.max.y) * self.k)
    }

    /// Width, height and field of `c`; its advance is the width without the
    /// padding.
    fn glyph(&self, c: char) -> Option<(u16, u16, Vec<u8>)> {
        let base = (REACH + self.above) as f32;
        let h = (self.above + self.below + 2 * REACH) as usize;
        let wide = |adv: f32| (libm::roundf(adv).max(1.0) as i32 + 2 * REACH) as usize;
        if let Some((pieces, turn)) = symbol(c) {
            // a square a little taller than the capitals, on their middle
            let side = self.cap() * 1.12;
            let y = base - self.cap() / 2.0 - side / 2.0;
            let w = wide(side + 4.0);
            let shape = build(pieces, REACH as f32 + 2.0, y, side, turn);
            return Some((w as u16, h as u16, shape.field(w, h)));
        }
        let id = Self::glyph_of(&self.font, c)?;
        let outline = self.font.outline(id)?;
        let w = wide(self.font.h_advance_unscaled(id) * self.k);
        let map = |p: ab_glyph::Point| [REACH as f32 + p.x * self.k, base - p.y * self.k];
        let mut s = Shape::default();
        for curve in &outline.curves {
            flatten(curve, &mut s.sides, &map);
        }
        if self.slashed && c == '0' {
            let (mid, cap) = (w as f32 / 2.0, self.cap());
            let reach = (w as f32 - 2.0 * REACH as f32) * 0.2;
            let a = [mid - reach, base - cap * 0.32];
            let b = [mid + reach, base - cap * 0.68];
            s.strokes.push(([a, b], EM * 0.045));
        }
        Some((w as u16, h as u16, s.field(w, h)))
    }

    /// Write `<dir>/<file>.sff` (every letter, plus the icons when `icons`)
    /// and a `.def` per slot over it.
    pub fn write(
        &self,
        dir: &Path,
        file: &str,
        slots: &[Slot<'_>],
        looks: &[Look],
        icons: bool,
    ) -> anyhow::Result<()> {
        let mut sff = Sff {
            version: Some(Version::V2 { patch: 1 }),
            ..Default::default()
        };
        for (b, look) in looks.iter().enumerate() {
            sff.push_palette((0, b as u16), look.palette());
        }
        for c in letters() {
            if let Some((w, h, px)) = self.glyph(c) {
                sff.push_indexed((0, c as u16), w, h, [0, 0], 0, px);
            }
        }
        if icons {
            let n = ICON as usize + 2 * REACH as usize;
            for (i, (_, pieces)) in ICONS.iter().enumerate() {
                let shape = build(pieces, REACH as f32, REACH as f32, ICON, 0.0);
                let key = (0, (ICON_BASE + i as u32) as u16);
                sff.push_indexed(key, n as u16, n as u16, [0, 0], 0, shape.field(n, n));
            }
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(format!("{file}.sff")), sff.write_v2())?;
        let space = Self::glyph_of(&self.font, ' ')
            .map_or(EM * 0.25, |id| self.font.h_advance_unscaled(id) * self.k);
        let spacing = self.tracking - 2 * REACH;
        for s in slots {
            let density = EM / s.em;
            // rows of a line, and where its middle meets the middle of the
            // capitals
            let line = libm::roundf(s.line * density);
            let mid = REACH as f32 + self.above as f32 - self.cap() / 2.0;
            let offset = libm::roundf(line / 2.0 - 1.0 - mid);
            std::fs::write(
                dir.join(format!("{}.def", s.name)),
                format!(
                    "; generated by crates/app/src/fieldfont.rs: distances to the edge of\n\
                     ; the letters, {density:.3} pixels per unit\n\
                     [FNT v2]\nfntversion = 2,00\nname = \"{}\"\n\n\
                     [Def]\nType = bitmap\nBankType = palette\n\
                     Size = {},{line}\nSpacing = {spacing},0\nOffset = {},{offset}\n\
                     Distance = {REACH}\nDensity = {density:.4}\nFile = {file}.sff\n",
                    s.name,
                    libm::roundf(space) as i32 + 2 * REACH,
                    -REACH,
                ),
            )?;
        }
        Ok(())
    }
}

/// Every character a smooth text font carries: ASCII, the symbols and the
/// Latin letters of the translations.
fn letters() -> impl Iterator<Item = char> {
    ('!'..='~').chain(SYMBOLS.chars()).chain(
        LATIN
            .into_iter()
            .flatten()
            .filter(|c| !SYMBOLS.contains(*c)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ttf(name: &str) -> Vec<u8> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/font/src");
        std::fs::read(src.join(name)).expect("TTF in motif/font/src")
    }

    /// The field crosses 128 at the edge of a square and grows inwards.
    #[test]
    fn a_square_has_its_edge_where_it_is() {
        let sq: Vec<[Pt; 2]> = [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]]
            .windows(2)
            .map(|w| [w[0], w[1]])
            .chain([[[10.0, 20.0], [10.0, 10.0]]])
            .collect();
        let s = Shape {
            sides: sq,
            ..Default::default()
        };
        let f = s.field(30, 30);
        let at = |x: usize, y: usize| f[y * 30 + x];
        assert!(at(9, 15) < 128 && at(10, 15) > 128, "the left edge");
        assert!(at(14, 15) > at(11, 15), "deeper is more");
        assert_eq!(at(1, 1), 0, "far away is nothing");
    }

    /// Both faces of the theme carry what the translations need, and a font
    /// written here reads back as a distance field of the size it was asked.
    #[test]
    fn a_cut_reads_back() {
        let dir = std::env::temp_dir().join(format!("rugen-field-{}", std::process::id()));
        for name in ["Kanit-BlackItalic.ttf", "BarlowSemiCondensed-SemiBold.ttf"] {
            let bytes = ttf(name);
            let cut = Cutter::new(&bytes).unwrap();
            for c in "ÀÁÂÃÇÉÊÍÓÔÕÚàáâãçéêíóôõúñßäöüÄÖÜĞğİıŞşĄąĆćĘęŁłŃńŚśŹźŻżŒœ0123▶✓".chars()
            {
                assert!(cut.glyph(c).is_some(), "{name}: no {c:?}");
            }
            let slots = [Slot {
                name: "a",
                em: 22.0,
                line: 30.0,
            }];
            cut.write(&dir, "cut", &slots, &[Look::plain([255; 3])], true)
                .unwrap();
            let f = rugen_formats::fnt::Font::open(dir.join("a.def")).unwrap();
            assert!(f.distance > 0 && (f.density - 2.0).abs() < 1e-3);
            let g = crate::sprites::FontGpu::new(f);
            assert!((g.height() - 30.0).abs() < 0.6);
            // a label centred on the line centres its capitals
            assert!(g.center_dy(1.0).abs() < 1.0, "{}", g.center_dy(1.0));
            assert!(g.font.glyphs.contains_key(&icon("star").unwrap()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every built-in glyph of the UI has a smooth icon.
    #[test]
    fn the_engine_glyphs_have_icons() {
        for n in [
            "up",
            "down",
            "left",
            "right",
            "tri_left",
            "tri_right",
            "tri_up",
            "tri_down",
            "check",
            "warn",
            "back",
            "ext",
            "inf",
            "kbd",
            "pad",
        ] {
            assert!(icon(n).is_some(), "{n}");
        }
        for c in SYMBOLS.chars() {
            assert!(symbol(c).is_some(), "{c}");
        }
    }
}
