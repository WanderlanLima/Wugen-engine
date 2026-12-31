//! A move of a fighter in motion, as one picture of many frames: the page of
//! the elements shows it in a small window ([`crate::adminscreen`]). Drawn by the
//! processor, on the thread that tries the moves, so that the page needs no
//! second fight on screen.

use std::collections::HashMap;

use rugen_content::Sprites;
use rugen_formats::air::{Blend, Frame};
use rugen_formats::sff::{Pixels, Sff};
use rugen_sim::World;
use rugen_sim::explod::{AnimSrc, Trans};
use rugen_sim::fx::{PalFxOut, PalMap};
use rugen_sim::player::assert::INVISIBLE;

use rugen_sim::elements::Element;

use crate::uiscreen::MemImage;

/// What the names of the films begin with: each is big, and only the last is
/// needed.
pub const FILM: &str = "film";
/// Ticks between two looks at one.
pub const EVERY: u64 = 4;

/// A frame, in pixels, where its floor is, and how tall a fighter stands in
/// it (how much closer or further than in a fight that may take it).
pub const SIZE: [usize; 2] = [308, 172];
const FLOOR: f32 = 160.0;
const TALL: f32 = 78.0;
const ZOOM: [f32; 2] = [0.6, 2.2];
/// Frames in a film and in a row of its picture; ticks each is on show at
/// least, and what is shown of a move.
const FRAMES: usize = 36;
const COLUMNS: usize = 6;
const STEP: usize = 4;
const TICKS: usize = 360;
/// Ticks shown after the fighter is done.
const TAIL: usize = 30;
const DARK: [u8; 3] = [14, 14, 18];
const GROUND: [u8; 3] = [34, 34, 44];

/// The frames of a film: which part of the picture is on show when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reel {
    pub frames: usize,
    /// Ticks each is on show.
    pub step: usize,
}

impl Reel {
    fn rows(self) -> usize {
        self.frames.div_ceil(COLUMNS)
    }

    /// The part on show after `ticks`, as a `crop` of the picture.
    pub fn crop(self, ticks: usize) -> String {
        let k = ticks / self.step.max(1) % self.frames.max(1);
        let (w, h) = (1.0 / COLUMNS as f32, 1.0 / self.rows().max(1) as f32);
        let (x, y) = ((k % COLUMNS) as f32 * w, (k / COLUMNS) as f32 * h);
        format!("{x} {y} {w} {h}")
    }
}

/// How a sprite goes on what is behind it, in 256ths.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mix {
    Over,
    Add(u8, u8),
    Sub(u8),
}

fn mix_of(f: &Frame, trans: Trans, alpha: [i32; 2]) -> Mix {
    let a = |v: i32, or: u8| if v < 0 { or } else { v.min(255) as u8 };
    match trans {
        Trans::None => Mix::Over,
        Trans::Add => Mix::Add(255, 255),
        Trans::Add1 => Mix::Add(255, 128),
        Trans::AddAlpha => Mix::Add(a(alpha[0], 255), a(alpha[1], 0)),
        Trans::Sub => Mix::Sub(255),
        Trans::Default => match f.blend {
            Blend::None => Mix::Over,
            Blend::Add => Mix::Add(f.src_alpha, f.dst_alpha),
            Blend::Sub | Blend::SubAdd => Mix::Sub(f.src_alpha),
        },
    }
}

/// One sprite of a frame.
#[derive(Clone, Debug)]
struct Cel {
    key: (u16, u16),
    /// The palette it has instead of its own.
    pal: Option<usize>,
    /// Its axis, and the point it turns about.
    at: [f32; 2],
    about: [f32; 2],
    scale: [f32; 2],
    flip: [bool; 2],
    angle: f32,
    mix: Mix,
    tint: PalFxOut,
    /// Layer, priority and what it is: what is drawn first is behind.
    order: (i32, i32, i32),
}

/// A burning, frozen or crackling place, as wide as it is and its colour.
#[derive(Clone, Copy, Debug)]
struct Mark {
    x: f32,
    r: f32,
    rgb: [u8; 3],
}

/// The colour a mark is shown in.
fn colour_of(e: Element) -> [u8; 3] {
    match e {
        Element::Fire => [255, 110, 20],
        Element::Ice => [150, 225, 255],
        Element::Shock => [70, 120, 255],
        Element::Volt => [255, 225, 40],
        Element::Laser => [255, 60, 150],
    }
}

/// What there is to see, tick by tick.
#[derive(Default)]
pub struct Camera {
    ticks: Vec<Vec<Cel>>,
    marks: Vec<Vec<Mark>>,
    /// Pixels a unit of a 320 wide screen takes.
    zoom: Option<f32>,
    /// The last tick the fighter was at it.
    busy: usize,
}

impl Camera {
    pub fn see(&mut self, w: &World) {
        if self.ticks.len() >= TICKS {
            return;
        }
        let zoom = *self.zoom.get_or_insert_with(|| {
            let tall = tall(w).unwrap_or(TALL);
            (TALL / tall.max(1.0)).clamp(ZOOM[0], ZOOM[1])
        });
        let u = w.depth_unit() / zoom;
        let yaw = w.free_view().yaw;
        let (cs, sn) = (libm::cosf(yaw), libm::sinf(yaw));
        let spots = [w.free_spot(0), w.free_spot(1)];
        let along = |x: f32, z: f32| x * cs + z * sn;
        // between the two, the fighter always in sight
        let me = along(spots[0].x, spots[0].z);
        let half = SIZE[0] as f32 / 2.0;
        let reach = (half - 60.0) * u;
        let mid = (me + along(spots[1].x, spots[1].z)) / 2.0;
        let mid = mid.clamp(me - reach, me + reach);
        let put = |x: f32, z: f32, y: f32| [(along(x, z) - mid) / u + half, y / u + FLOOR];
        let marks = w.patches().iter().map(|q| Mark {
            x: put(q.at[0], q.at[1], 0.0)[0],
            r: q.r / u,
            rgb: colour_of(q.kind),
        });
        self.marks.push(marks.collect());
        let mut cels = Vec::new();
        let mut cel = |f: &Frame,
                       at: [f32; 2],
                       facing: [f32; 2],
                       scale: [f32; 2],
                       angle: f32,
                       mix: Mix,
                       mut tint: PalFxOut,
                       pals: Option<&PalMap>,
                       order: (i32, i32, i32)| {
            let (Ok(g), Ok(n)) = (u16::try_from(f.group), u16::try_from(f.number)) else {
                return;
            };
            let own = w.data[w.players[0].data].sff.get(g, n);
            let own = own.and_then(|s| s.palette);
            let pal = own
                .and_then(|p| Some(pals?.get(p)))
                .filter(|p| Some(*p) != own);
            if matches!(mix, Mix::Sub(_)) {
                tint.mul = crate::play::sub_mul(tint.mul);
            }
            let s = [scale[0] / u, scale[1] / u];
            cels.push(Cel {
                key: (g, n),
                pal,
                at: [
                    at[0] + f.x as f32 * s[0] * facing[0],
                    at[1] + f.y as f32 * s[1] * facing[1],
                ],
                about: at,
                scale: [(s[0] * f.xscale).abs(), (s[1] * f.yscale).abs()],
                flip: [(facing[0] < 0.0) != f.hflip, (facing[1] < 0.0) != f.vflip],
                angle,
                mix,
                tint,
                order,
            });
        };
        for (i, p) in w.players.iter().enumerate() {
            let air = w.data.get(p.anim_owner).map(|d| &d.air);
            let frame = air
                .and_then(|a| a.get(p.anim.action))
                .and_then(|a| p.anim.frame(a));
            let Some(f) = frame.filter(|_| !p.removed && !p.anim_none && !p.asserted(INVISIBLE))
            else {
                continue;
            };
            let s = w.data_scale(p.anim_owner);
            let spot = w.free_spot(i);
            let turn = if p.angle_drawn {
                p.angle * p.facing
            } else {
                0.0
            };
            cel(
                f,
                put(spot.x, spot.z, p.pos[1] * s - w.flight(i)),
                [p.facing, 1.0],
                [
                    s * p.angle_scale[0] * p.size.xscale,
                    s * p.angle_scale[1] * p.size.yscale,
                ],
                turn,
                mix_of(f, p.trans, p.alpha),
                w.drawn_palfx(i).sample(),
                Some(w.drawn_palmap(i)),
                (0, p.spr_priority, 1),
            );
        }
        for (k, e) in w.explods.iter().enumerate() {
            let AnimSrc::Player(d) = e.src else { continue };
            // (what covers the whole screen is no part of the move)
            if e.removed || e.on_screen() {
                continue;
            }
            let frame = e
                .air(w)
                .and_then(|a| a.get(e.anim.action))
                .and_then(|a| e.anim.frame(a));
            let Some(f) = frame else { continue };
            let s = w.data_scale(d);
            let pos = e.draw_pos();
            let [x, z, _] = w.free_fx(k).place(pos[0]);
            let layer = i32::from(e.ontop) - i32::from(e.under && !e.ontop);
            cel(
                f,
                put(x, z, pos[1]),
                [e.facing, e.vfacing],
                [s * e.scale[0], s * e.scale[1]],
                e.angle * e.facing,
                mix_of(f, e.trans, e.alpha),
                if e.ownpal {
                    e.palfx.sample()
                } else if e.owner < w.players.len() {
                    w.drawn_palfx(e.owner).sample()
                } else {
                    PalFxOut::default()
                },
                match w.players.get(e.owner) {
                    _ if e.ownpal => Some(&e.palmap),
                    Some(o) if o.data == d => Some(w.drawn_palmap(e.owner)),
                    _ => None,
                },
                (layer, e.sprpriority, 0),
            );
        }
        for (k, p) in w.projs.iter().enumerate() {
            let Some(d) = w.players.get(p.owner).map(|o| o.data) else {
                continue;
            };
            let frame = w.data[d]
                .air
                .get(p.anim_no)
                .and_then(|a| p.anim.frame(a))
                .filter(|_| !p.removed && p.anim_no >= 0);
            let Some(f) = frame else { continue };
            let s = w.data_scale(d);
            let [x, z, _] = w.free_shot(k).place(p.pos[0]);
            cel(
                f,
                put(x, z, p.pos[1]),
                [p.facing, 1.0],
                [s * p.scale[0], s * p.scale[1]],
                0.0,
                mix_of(f, Trans::Default, [255, 0]),
                w.drawn_palfx(p.owner).sample(),
                Some(&p.palmap),
                (0, p.sprpriority, 2),
            );
        }
        // (of two alike the later one is behind, as in a fight)
        cels.reverse();
        cels.sort_by_key(|c| c.order);
        self.ticks.push(cels);
        let p = &w.players[0];
        if p.state_no >= 200 && !p.ctrl {
            self.busy = self.ticks.len();
        }
    }

    /// The picture, with the sprites of the fighter; `None` when there
    /// was nothing to see.
    pub fn film(self, paint: &Sprites, sff: &Sff) -> Option<(Reel, MemImage)> {
        if self.busy == 0 {
            return None;
        }
        let ticks = (self.busy + TAIL).min(self.ticks.len());
        let step = ticks.div_ceil(FRAMES).max(STEP);
        let reel = Reel {
            frames: ticks.div_ceil(step),
            step,
        };
        let (w, h) = (SIZE[0] * COLUMNS, SIZE[1] * reel.rows());
        let mut px = vec![0u8; w * h * 4];
        let mut sprites = HashMap::new();
        let seen = self.ticks[..ticks].iter().zip(&self.marks);
        for (k, (cels, marks)) in seen.step_by(step).enumerate() {
            let mut page = Page {
                px: &mut px,
                wide: w,
                corner: [k % COLUMNS * SIZE[0], k / COLUMNS * SIZE[1]],
            };
            page.clear();
            marks.iter().for_each(|m| page.stain(m));
            for c in cels {
                let sprite = sprites.entry((c.key, c.pal)).or_insert_with(|| {
                    let axis = sff.get(c.key.0, c.key.1)?.offset;
                    let img = match c.pal {
                        Some(p) => repainted(sff, c.key, p),
                        None => paint.get(c.key),
                    }?;
                    Some((img, [f32::from(axis[0]), f32::from(axis[1])]))
                });
                if let Some((img, axis)) = sprite {
                    page.draw(c, img, *axis);
                }
            }
        }
        Some((reel, (w as u32, h as u32, px)))
    }
}

/// How tall the first fighter is now, in units of a 320 wide screen.
fn tall(w: &World) -> Option<f32> {
    let p = w.players.first()?;
    let d = w.data.get(p.anim_owner)?;
    let f = p.anim.frame(d.air.get(p.anim.action)?)?;
    let s = d
        .sff
        .get(u16::try_from(f.group).ok()?, u16::try_from(f.number).ok()?)?;
    Some(f32::from(s.height) * w.data_scale(p.anim_owner) * p.size.yscale / w.depth_unit())
}

/// Sprite `key` in palette `pal`.
fn repainted(sff: &Sff, key: (u16, u16), pal: usize) -> Option<MemImage> {
    let s = sff.get(key.0, key.1)?;
    let colours = sff.palettes.get(pal)?;
    let Pixels::Indexed(px) = &*s.decoded() else {
        return None;
    };
    let one = |i: &u8| match i {
        0 => [0; 4],
        i => colours.get(usize::from(*i)).copied().unwrap_or_default(),
    };
    let px = px.iter().flat_map(one).collect();
    Some((s.width.into(), s.height.into(), px))
}

/// A colour under a PalFX, as the fight's shader has it.
fn tinted(c: [u8; 4], t: &PalFxOut) -> [u8; 4] {
    let mut v = [0, 1, 2].map(|k| f32::from(c[k]) / 255.0);
    if t.invert {
        v = v.map(|v| 1.0 - v);
    }
    let grey = (v[0] + v[1] + v[2]) / 3.0;
    let one = |k: usize| {
        let v = grey + (v[k] - grey) * t.color;
        (((v + t.add[k]) * t.mul[k]).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    };
    [one(0), one(1), one(2), c[3]]
}

/// One frame's place in the picture.
struct Page<'a> {
    px: &'a mut [u8],
    wide: usize,
    corner: [usize; 2],
}

impl Page<'_> {
    fn at(&mut self, x: usize, y: usize) -> &mut [u8] {
        let k = ((self.corner[1] + y) * self.wide + self.corner[0] + x) * 4;
        &mut self.px[k..k + 4]
    }

    fn clear(&mut self) {
        for y in 0..SIZE[1] {
            let c = if y as f32 >= FLOOR { GROUND } else { DARK };
            for x in 0..SIZE[0] {
                self.at(x, y).copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }

    /// A mark on the ground, seen from the side: brightest in its middle.
    fn stain(&mut self, m: &Mark) {
        if !m.r.is_finite() || !m.x.is_finite() || m.r < 1.0 {
            return;
        }
        let (from, to) = ((m.x - m.r).max(0.0), (m.x + m.r).max(0.0));
        let deep = SIZE[1] as f32 - FLOOR;
        for y in FLOOR as usize..SIZE[1] {
            let v = (y as f32 + 0.5 - FLOOR) / deep * 2.0 - 1.0;
            for x in from as usize..(to as usize).min(SIZE[0]) {
                let h = (x as f32 + 0.5 - m.x) / m.r;
                let far = h * h + v * v;
                if far >= 1.0 {
                    continue;
                }
                let a = 0.55 + 0.45 * (1.0 - far);
                let d = self.at(x, y);
                for (d, c) in d.iter_mut().zip(m.rgb) {
                    *d = (f32::from(*d) * (1.0 - a) + f32::from(c) * a) as u8;
                }
            }
        }
    }

    fn draw(&mut self, c: &Cel, (iw, ih, img): &MemImage, axis: [f32; 2]) {
        let (iw, ih) = (*iw as f32, *ih as f32);
        if c.scale[0] < 0.01 || c.scale[1] < 0.01 {
            return;
        }
        let a = c.angle.to_radians();
        let (sn, cs) = (libm::sinf(a), libm::cosf(a));
        // from the frame back to the sprite
        let back = |x: f32, y: f32| {
            let (dx, dy) = (x - c.about[0], y - c.about[1]);
            let (x, y) = (dx * cs - dy * sn, dx * sn + dy * cs);
            let mut p = [
                (x + c.about[0] - c.at[0]) / c.scale[0],
                (y + c.about[1] - c.at[1]) / c.scale[1],
            ];
            for (v, flip) in p.iter_mut().zip(c.flip) {
                *v = if flip { -*v } else { *v };
            }
            [p[0] + axis[0], p[1] + axis[1]]
        };
        // the box its corners are in
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for (x, y) in [(0.0, 0.0), (iw, 0.0), (0.0, ih), (iw, ih)] {
            let turn = |v: f32, flip: bool| if flip { -v } else { v };
            let dx = turn(x - axis[0], c.flip[0]) * c.scale[0] + c.at[0] - c.about[0];
            let dy = turn(y - axis[1], c.flip[1]) * c.scale[1] + c.at[1] - c.about[1];
            let p = [
                c.about[0] + dx * cs + dy * sn,
                c.about[1] - dx * sn + dy * cs,
            ];
            for k in 0..2 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        // (a float beyond the frame, or none at all, ends at its edge)
        let from = |v: f32, most: usize| (libm::floorf(v).max(0.0) as usize).min(most);
        let to = |v: f32, most: usize| (libm::ceilf(v).max(0.0) as usize).min(most);
        for y in from(lo[1], SIZE[1])..to(hi[1], SIZE[1]) {
            for x in from(lo[0], SIZE[0])..to(hi[0], SIZE[0]) {
                let [u, v] = back(x as f32 + 0.5, y as f32 + 0.5);
                if u < 0.0 || v < 0.0 || u >= iw || v >= ih {
                    continue;
                }
                let k = (v as usize * iw as usize + u as usize) * 4;
                let Some(s) = img.get(k..k + 4).filter(|s| s[3] > 0) else {
                    continue;
                };
                let s = tinted([s[0], s[1], s[2], s[3]], &c.tint);
                let d = self.at(x, y);
                let a = i32::from(s[3]);
                for k in 0..3 {
                    let (s, was) = (i32::from(s[k]) * a / 255, i32::from(d[k]));
                    let v = match c.mix {
                        Mix::Over => s + was * (255 - a) / 255,
                        Mix::Add(f, g) => (s * i32::from(f) + was * i32::from(g)) / 255,
                        Mix::Sub(f) => was - s * i32::from(f) / 255,
                    };
                    d[k] = v.clamp(0, 255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cel(at: [f32; 2]) -> Cel {
        Cel {
            key: (0, 0),
            pal: None,
            at,
            about: at,
            scale: [1.0; 2],
            flip: [false; 2],
            angle: 0.0,
            mix: Mix::Over,
            tint: PalFxOut::default(),
            order: (0, 0, 0),
        }
    }

    /// Where `c` puts a sprite of 4x2 whose left half is red and right blue.
    fn drawn(c: &Cel) -> Vec<(usize, usize, [u8; 3])> {
        let mut px = vec![0; SIZE[0] * SIZE[1] * 4];
        let half = |x: usize| {
            if x < 2 {
                [200, 0, 0, 255]
            } else {
                [0, 0, 200, 255]
            }
        };
        let img = (4, 2, (0..8).flat_map(|k| half(k % 4)).collect());
        let mut page = Page {
            px: &mut px,
            wide: SIZE[0],
            corner: [0, 0],
        };
        page.draw(c, &img, [1.0, 1.0]);
        let mut out = Vec::new();
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let p = page.at(x, y);
                if p[..3] != [0, 0, 0] {
                    out.push((x, y, [p[0], p[1], p[2]]));
                }
            }
        }
        out
    }

    #[test]
    fn a_mark_lies_on_the_ground() {
        let mut px = vec![0; SIZE[0] * SIZE[1] * 4];
        let mut page = Page {
            px: &mut px,
            wide: SIZE[0],
            corner: [0, 0],
        };
        page.clear();
        let mark = |x, r| Mark {
            x,
            r,
            rgb: colour_of(Element::Ice),
        };
        // (half of one is out of the frame; one is nowhere)
        for m in [mark(100.0, 30.0), mark(0.0, 20.0), mark(f32::NAN, 9.0)] {
            page.stain(&m);
        }
        let floor = FLOOR as usize;
        assert_eq!(page.at(100, floor - 1)[..3], DARK);
        assert!(page.at(100, floor + 6)[2] > 200);
        assert_eq!(page.at(140, floor + 6)[..3], GROUND);
    }

    #[test]
    fn a_sprite_stands_on_its_axis() {
        let (red, blue) = ([200, 0, 0], [0, 0, 200]);
        let d = drawn(&cel([10.0, 20.0]));
        assert_eq!(d.len(), 8);
        assert_eq!((d[0], d[7]), ((9, 19, red), (12, 20, blue)));
        // facing the other way
        let mut c = cel([10.0, 20.0]);
        c.flip[0] = true;
        let d = drawn(&c);
        assert_eq!((d[0], d[3]), ((7, 19, blue), (10, 19, red)));
        // a quarter turn against the clock: its right side is up
        c = cel([10.0, 20.0]);
        c.angle = 90.0;
        let d = drawn(&c);
        assert_eq!((d.len(), d[0].1, d[0].2), (8, 17, blue));
        // out of the frame, and a size that is none
        assert!(drawn(&cel([-90.0, 900.0])).is_empty());
        c.scale = [f32::NAN, 1.0];
        drawn(&c);
    }

    #[test]
    fn a_sprite_takes_the_colours_of_its_fighter() {
        let t = PalFxOut {
            mul: [1.0, 0.5, 0.0],
            add: [0.0, 0.0, 1.0],
            color: 0.0,
            invert: false,
        };
        assert_eq!(tinted([90, 0, 0, 7], &t), [30, 15, 0, 7]);
        let same = PalFxOut::default();
        assert_eq!(tinted([90, 1, 255, 9], &same), [90, 1, 255, 9]);
        let invert = PalFxOut {
            invert: true,
            ..same
        };
        assert_eq!(tinted([255, 0, 0, 9], &invert), [0, 255, 255, 9]);
    }

    #[test]
    fn a_reel_goes_round() {
        let r = Reel { frames: 8, step: 5 };
        assert_eq!(r.crop(0), r.crop(4));
        assert_eq!(r.crop(0), r.crop(40));
        assert!(r.crop(5) != r.crop(0) && r.crop(30).starts_with("0 0.5 "));
    }
}
