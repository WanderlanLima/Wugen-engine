//! `rugen ui-gen --theme clash`: the Clash theme. The screen belongs to two
//! energies, P1's (hot) from the left and P2's (cold) from the right, and the
//! place where they meet burns: the colour of a thing says whose side it is on.
//!
//! Unlike the other themes nothing here is pixel art. Boxes, glows and moving
//! backdrops are computed by the GPU (`crates/render/src/shader.wgsl`), the
//! type is cut as distance fields ([`crate::fieldfont`]) and the only pictures
//! are the wordmark and the theme's card, both drawn below. The fight HUD is a
//! screen too (`ui/hud.toml`, see [`crate::hud`]).
//!
//! The screens players see most are written for the theme
//! (`crates/app/src/clashscreens/`); the others are the Ink theme's, their
//! paper and ink turned into this look by [`crate::clashskin`].

use std::path::Path;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use rugen_formats::sff::{Sff, Version};

use crate::fieldfont::{Cutter, Look, Slot};
use crate::fontgen;
use crate::pixelize;
use crate::screenpack::{Canvas, to_sprite};

pub(crate) type Rgb = [f32; 3];

const HOT: Rgb = [1.0, 0.24, 0.16];
const EMBER: Rgb = [1.0, 0.52, 0.2];
const COLD: Rgb = [0.18, 0.44, 1.0];
const ICE: Rgb = [0.22, 0.78, 1.0];
const LIGHT: Rgb = [1.0, 0.965, 0.91];
const NIGHT: Rgb = [0.031, 0.039, 0.078];

const DISPLAY: &str = "Kanit-BlackItalic.ttf";
const BODY: &str = "BarlowSemiCondensed-SemiBold.ttf";

/// The font banks. 0-8 are what the engine itself writes with over a fight,
/// 9-11 what Ink's screens write with (paper is a dark panel here), the rest
/// are this theme's own.
const LOOKS: [Look; 23] = [
    // 0: over the fight
    Look::plain([255, 255, 255])
        .to([222, 230, 255])
        .outlined([6, 9, 20, 235], 2.4),
    // 1: the same, warm
    Look::plain([255, 255, 255])
        .to([255, 226, 200])
        .outlined([28, 8, 8, 240], 2.4),
    // 2-5: hot, orange, gold, cold over the fight
    Look::plain([255, 128, 98])
        .to([255, 72, 44])
        .outlined([34, 6, 8, 240], 2.4),
    Look::plain([255, 194, 122])
        .to([255, 140, 52])
        .outlined([34, 14, 4, 240], 2.4),
    Look::plain([255, 240, 184])
        .to([255, 200, 74])
        .outlined([34, 22, 4, 240], 2.4),
    Look::plain([176, 226, 255])
        .to([84, 178, 255])
        .outlined([4, 14, 40, 240], 2.4),
    // 6: soft, over the fight
    Look::plain([198, 208, 234]).outlined([6, 9, 20, 220], 2.0),
    Look::plain([255, 255, 255]).outlined([6, 9, 20, 235], 2.0),
    // 8: dim on a panel
    Look::plain([134, 147, 188]),
    // 9: text on a panel, 10: what stands out, 11: text on a slab of colour
    Look::plain([236, 241, 255]),
    Look::plain([255, 132, 98]),
    Look::plain([255, 255, 255]),
    // 12: second line, 13: cold, 14: gold, 15: on light, 16: good
    Look::plain([178, 190, 224]),
    Look::plain([106, 204, 255]),
    Look::plain([255, 208, 98]),
    Look::plain([20, 16, 34]),
    Look::plain([98, 232, 168]),
    // 17-20: big words: hot, cold, white, gold
    Look::plain([255, 244, 226])
        .to([255, 118, 58])
        .outlined([44, 4, 8, 255], 2.6)
        .glowing([255, 60, 30, 150], 7.0),
    Look::plain([242, 251, 255])
        .to([74, 172, 255])
        .outlined([4, 14, 46, 255], 2.6)
        .glowing([44, 118, 255, 150], 7.0),
    Look::plain([255, 255, 255])
        .to([196, 210, 255])
        .outlined([8, 11, 26, 255], 2.6)
        .glowing([88, 104, 255, 90], 7.0),
    Look::plain([255, 250, 224])
        .to([255, 178, 40])
        .outlined([44, 20, 2, 255], 2.6)
        .glowing([255, 150, 30, 130], 7.0),
    // 21: hot on light
    Look::plain([206, 20, 38]),
    // the last one is the white the icons are coloured from
    Look::plain([255, 255, 255]),
];

// ---------------------------------------------------------------- pictures

/// Coverage of a drawing, 0..1.
pub(crate) struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<f32>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            a: vec![0.0; w * h],
        }
    }

    /// `text` at `px` pixels, its baseline at `(x, y)`.
    pub fn text(
        w: usize,
        h: usize,
        font: &FontRef<'_>,
        text: &str,
        px: f32,
        x: f32,
        y: f32,
    ) -> Self {
        let mut m = Self::new(w, h);
        // (PxScale is the height of the line: `px` names the em)
        let line = font.height_unscaled() / font.units_per_em().unwrap_or(1000.0);
        let scale = PxScale::from(px * line);
        let mut pen = x;
        for c in text.chars() {
            let id = font.glyph_id(c);
            let g = id.with_scale_and_position(scale, ab_glyph::point(pen, y));
            pen += font.as_scaled(scale).h_advance(id);
            let Some(o) = font.outline_glyph(g) else {
                continue;
            };
            let at = o.px_bounds().min;
            o.draw(|gx, gy, v| {
                let (px, py) = (at.x + gx as f32, at.y + gy as f32);
                if px >= 0.0 && py >= 0.0 && (px as usize) < w && (py as usize) < h {
                    let a = &mut m.a[py as usize * w + px as usize];
                    *a = (*a + v).min(1.0);
                }
            });
        }
        m
    }

    /// Three box blurs of radius `r`: a soft glow.
    pub fn blurred(&self, r: usize) -> Self {
        let mut a = self.a.clone();
        let run = |src: &[f32], n: usize, step: usize, at: usize, out: &mut [f32]| {
            let get = |i: isize| {
                if i < 0 || i >= n as isize {
                    0.0
                } else {
                    src[at + i as usize * step]
                }
            };
            let r = r as isize;
            let mut sum: f32 = (-r..=r).map(get).sum();
            for i in 0..n as isize {
                out[at + i as usize * step] = sum / (2 * r + 1) as f32;
                sum += get(i + r + 1) - get(i - r);
            }
        };
        for _ in 0..3 {
            let mut b = vec![0.0; a.len()];
            for y in 0..self.h {
                run(&a, self.w, 1, y * self.w, &mut b);
            }
            for x in 0..self.w {
                run(&b, self.h, self.w, x, &mut a);
            }
        }
        Self {
            w: self.w,
            h: self.h,
            a,
        }
    }

    /// Paint it over `c`: the colour and the strength of every pixel.
    pub fn paint(&self, c: &mut Canvas, look: impl Fn(f32, f32) -> (Rgb, f32)) {
        for y in 0..self.h {
            for x in 0..self.w {
                let a = self.a[y * self.w + x];
                if a > 0.002 {
                    let (rgb, k) = look(x as f32, y as f32);
                    over(c, x, y, rgb, a * k);
                }
            }
        }
    }
}

/// `rgb` at strength `a` over a pixel (straight alpha, rounded).
pub(crate) fn over(c: &mut Canvas, x: usize, y: usize, rgb: Rgb, a: f32) {
    let o = (y * c.w as usize + x) * 4;
    let a = a.clamp(0.0, 1.0);
    let d = &mut c.px[o..o + 4];
    let under = d[3] as f32 / 255.0;
    let all = a + under * (1.0 - a);
    if all <= 0.0 {
        return;
    }
    for i in 0..3 {
        let v = (rgb[i] * a + d[i] as f32 / 255.0 * under * (1.0 - a)) / all;
        d[i] = libm::roundf(v * 255.0) as u8;
    }
    d[3] = libm::roundf(all * 255.0) as u8;
}

pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub(crate) fn step(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The wordmark: WUGEN cut in two by a hit, the halves knocked apart, hot on
/// one side and cold on the other. `k` pixels per unit of its 460 x 150 box.
fn wordmark(font: &FontRef<'_>, k: f32) -> Canvas {
    let (w, h) = ((460.0 * k) as usize, (150.0 * k) as usize);
    let (px, base) = (117.0 * k, 112.0 * k);
    // the cut runs up to the right, through the middle of the letters
    let cut = |x: f32, y: f32| (y / k - 77.0) + (x / k - 230.0) * 0.1;
    let half = |top: bool| {
        let push = if top { 7.0 } else { -3.0 } * k;
        let mut m = Mask::text(w, h, font, "WUGEN", px, 26.0 * k + push, base);
        for y in 0..h {
            for x in 0..w {
                let d = cut(x as f32, y as f32) * if top { -1.0 } else { 1.0 };
                m.a[y * w + x] *= (0.5 + (d - 1.7) * k).clamp(0.0, 1.0);
            }
        }
        m
    };
    let (top, bottom) = (half(true), half(false));
    let mut whole = Mask::new(w, h);
    for (a, (t, b)) in whole.a.iter_mut().zip(top.a.iter().zip(&bottom.a)) {
        *a = t.max(*b);
    }
    let side = |x: f32| x / w as f32;
    let mut c = Canvas::new(w as u32, h as u32);
    let dark = whole.blurred((5.0 * k) as usize);
    dark.paint(&mut c, |_, _| (NIGHT, 1.5));
    whole.blurred((2.0 * k) as usize).paint(&mut c, |x, _| {
        (mix(HOT, COLD, step(0.25, 0.75, side(x))), 0.55)
    });
    bottom.paint(&mut c, |x, y| {
        let own = mix(EMBER, ICE, step(0.3, 0.72, side(x)));
        let deep = mix(HOT, COLD, step(0.3, 0.72, side(x)));
        let down = step(74.0, 118.0, y / k);
        (mix(mix(LIGHT, own, 0.45), deep, down), 1.0)
    });
    top.paint(&mut c, |_, y| {
        (
            mix([1.0; 3], [0.86, 0.9, 1.0], step(30.0, 80.0, y / k)),
            1.0,
        )
    });
    // the light of the cut, longer than the word
    for y in 0..h {
        for x in 0..w {
            let d = cut(x as f32, y as f32).abs();
            let s = side(x as f32);
            let ends = step(0.0, 0.16, s) * step(0.0, 0.16, 1.0 - s);
            let own = mix(EMBER, ICE, step(0.3, 0.72, s));
            let core = (1.0 - (d - 0.5).max(0.0) * k.min(1.6)).clamp(0.0, 1.0);
            let halo = (1.0 - d / 9.0).clamp(0.0, 1.0);
            over(&mut c, x, y, own, halo * halo * 0.45 * ends);
            over(&mut c, x, y, LIGHT, core * ends);
        }
    }
    c
}

/// The two energies as a still: `bright` 0..1 is how much colour they carry.
fn energies(w: usize, h: usize, seam: f32, bright: f32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / h as f32, y as f32 / h as f32);
            let s = u - seam * w as f32 / h as f32 - (0.5 - v) * 0.3;
            let own = if s < 0.0 { HOT } else { COLD };
            let far = s.abs();
            let near = libm::expf(-far * 1.7);
            let band = u * 1.15 + v * 0.35;
            let plane = if band - libm::floorf(band) > 0.5 {
                0.05
            } else {
                0.0
            };
            let glow = libm::expf(-far * 8.0) * 0.5;
            let core = libm::expf(-far * 46.0);
            let k = 0.06 + bright * (0.2 + 0.5 * near) + plane;
            let rgb = std::array::from_fn(|i| {
                own[i] * k + mix(own, [1.0; 3], 0.35)[i] * glow + LIGHT[i] * core
            });
            over(&mut c, x, y, rgb, 1.0);
        }
    }
    c
}

/// A leaning bar: `lean` pixels between its top and bottom ends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn slab(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    lean: f32,
    a: Rgb,
    b: Rgb,
    k: f32,
) {
    for py in (y as usize)..((y + h) as usize).min(c.h as usize) {
        let off = x + lean * (1.0 - (py as f32 + 0.5 - y) / h);
        for px in 0..c.w as usize {
            let at = px as f32 + 0.5 - off;
            let cover = (at + 0.5).clamp(0.0, 1.0) * (w - at + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                over(c, px, py, mix(a, b, at / w), cover * k);
            }
        }
    }
}

/// The player's picture until they have one: a head and shoulders, half in
/// each light (64 x 64 units at two pixels each).
fn avatar() -> Canvas {
    let n = 128;
    let mut c = Canvas::new(n, n);
    for y in 0..n as usize {
        for x in 0..n as usize {
            let (u, v) = ((x as f32 + 0.5) / 64.0 - 1.0, (y as f32 + 0.5) / 64.0 - 1.0);
            let head = libm::hypotf(u, v + 0.26) - 0.36;
            let body = libm::hypotf(u * 0.92, v - 1.06) - 0.78;
            let d = head.min(body);
            let own = mix(HOT, COLD, step(-0.08, 0.08, u + v * 0.3));
            let back = mix(NIGHT, own, 0.34 + 0.3 * (1.0 - (v + 1.0) / 2.0));
            over(&mut c, x, y, back, 1.0);
            let lit = mix(mix(own, LIGHT, 0.72), own, step(-0.7, 1.0, v));
            over(&mut c, x, y, lit, (0.5 - d * 64.0).clamp(0.0, 1.0));
        }
    }
    c
}

/// The card of OPTIONS > INTERFACE (372 x 206).
fn card(font: &FontRef<'_>) -> Canvas {
    let mut c = energies(372, 206, 0.52, 0.75);
    let mark = wordmark(font, 0.4);
    c.blit(&mark, 12, 12);
    slab(
        &mut c,
        0.0,
        86.0,
        172.0,
        24.0,
        7.0,
        LIGHT,
        [1.0, 0.86, 0.74],
        1.0,
    );
    for i in 0..3 {
        let y = 116.0 + i as f32 * 21.0;
        slab(&mut c, -8.0, y, 150.0, 16.0, 5.0, NIGHT, NIGHT, 0.72);
        slab(
            &mut c,
            24.0,
            y + 6.0,
            62.0 - i as f32 * 9.0,
            4.0,
            1.0,
            LIGHT,
            LIGHT,
            0.8,
        );
    }
    slab(&mut c, 24.0, 95.0, 70.0, 6.0, 2.0, HOT, HOT, 1.0);
    slab(&mut c, 236.0, 40.0, 104.0, 116.0, 32.0, NIGHT, NIGHT, 0.62);
    slab(&mut c, 232.0, 150.0, 118.0, 26.0, 7.0, COLD, ICE, 1.0);
    slab(&mut c, 248.0, 160.0, 74.0, 6.0, 2.0, LIGHT, LIGHT, 1.0);
    c
}

// ---------------------------------------------------------------- fonts

/// Two faces cut once each; every slot of `system.def` and `fight.def` is a
/// size of one of them. The first five slots measure like Ink's (small,
/// caption, title, numbers, codes), so its screens fit.
fn fonts(flat: &Path, dir: &Path) -> anyhow::Result<()> {
    let src = flat.join("font").join("src");
    let display = std::fs::read(src.join(DISPLAY))?;
    let body = std::fs::read(src.join(BODY))?;
    let slot = |name, em, line| Slot { name, em, line };
    Cutter::new(&display)?.write(
        dir,
        "clash-display",
        &[
            slot("clash-small", 13.5, 11.0),
            slot("clash-title", 27.0, 21.0),
        ],
        &LOOKS,
        true,
    )?;
    Cutter::new(&body)?.tracked(1).write(
        dir,
        "clash-body",
        &[slot("clash-menu", 18.0, 23.0)],
        &LOOKS,
        false,
    )?;
    Cutter::new(&body)?.tracked(5).slashed().write(
        dir,
        "clash-code",
        &[slot("clash-code", 46.0, 35.0)],
        &LOOKS,
        false,
    )?;
    // kana and kanji keep the pixel face, in this theme's colours
    fontgen::write_ja(flat, dir, "clash-ja", &LOOKS.map(|l| [l.face[0], l.line]))
}

// ---------------------------------------------------------------- the theme

/// The theme's own screens.
const SCREENS: [(&str, &str); 13] = [
    ("title.toml", include_str!("clashscreens/title.toml")),
    ("select.toml", include_str!("clashscreens/select.toml")),
    ("stages.toml", include_str!("clashscreens/stages.toml")),
    ("vs.toml", include_str!("clashscreens/vs.toml")),
    ("result.toml", include_str!("clashscreens/result.toml")),
    ("pause.toml", include_str!("clashscreens/pause.toml")),
    ("options.toml", include_str!("clashscreens/options.toml")),
    ("controls.toml", include_str!("clashscreens/controls.toml")),
    ("practice.toml", include_str!("clashscreens/practice.toml")),
    (
        "challenge.toml",
        include_str!("clashscreens/challenge.toml"),
    ),
    ("teams.toml", include_str!("clashscreens/teams.toml")),
    ("hud.toml", include_str!("clashscreens/hud.toml")),
    ("super.toml", include_str!("clashscreens/super.toml")),
];

/// Ink's screens this theme shows in its own look ([`crate::clashskin`]).
pub const FROM_INK: [(&str, &str); 6] = [
    ("online.toml", include_str!("inkscreens/online.toml")),
    ("cup.toml", include_str!("inkscreens/cup.toml")),
    ("catalog.toml", include_str!("inkscreens/catalog.toml")),
    ("keep.toml", include_str!("inkscreens/keep.toml")),
    ("admin.toml", include_str!("inkscreens/admin.toml")),
    ("debug.toml", include_str!("inkscreens/debug.toml")),
];

/// The sprites of `system.def`: what shows when a screen is missing.
fn screenpack(font: &FontRef<'_>) -> Sff {
    let mut sff = Sff {
        version: Some(Version::V2 { patch: 1 }),
        ..Default::default()
    };
    let mark = wordmark(font, 0.45);
    to_sprite(&mut sff, (0, 0), &mark, [(mark.w / 2) as i16, 0]);
    to_sprite(&mut sff, (1, 0), &energies(426, 240, 0.5, 0.45), [213, 0]);
    let bar = |a: Rgb, b: Rgb, k: f32| {
        let mut c = Canvas::new(154, 14);
        slab(&mut c, 0.0, 0.0, 150.0, 14.0, 4.0, a, b, k);
        c
    };
    to_sprite(&mut sff, (310, 0), &bar(NIGHT, NIGHT, 0.7), [77, 0]);
    to_sprite(
        &mut sff,
        (311, 0),
        &bar(LIGHT, [1.0, 0.8, 0.62], 1.0),
        [77, 0],
    );
    let frame = |edge: Rgb, fill: f32| {
        let mut c = Canvas::new(44, 44);
        slab(&mut c, 0.0, 0.0, 44.0, 44.0, 0.0, edge, edge, 1.0);
        for y in 2..42 {
            for x in 2..42 {
                c.px[(y * 44 + x) * 4 + 3] = 0;
                over(&mut c, x, y, NIGHT, fill);
            }
        }
        c
    };
    to_sprite(&mut sff, (150, 0), &frame([0.2, 0.26, 0.4], 0.7), [2, 2]);
    for (group, edge) in [(160, HOT), (161, EMBER), (170, COLD), (171, ICE)] {
        to_sprite(&mut sff, (group, 0), &frame(edge, 0.0), [2, 2]);
    }
    sff
}

/// Generate the theme into `out` (usually `motif/themes/clash`).
pub fn generate(flat: &Path, out: &Path) -> anyhow::Result<()> {
    let ui = out.join("ui");
    std::fs::create_dir_all(&ui)?;
    fonts(flat, &out.join("font"))?;
    let ttf = std::fs::read(flat.join("font").join("src").join(DISPLAY))?;
    let font = FontRef::try_from_slice(&ttf).map_err(|e| anyhow::anyhow!("font: {e}"))?;
    pixelize::write_webp(&ui.join("logo@2x.webp"), &wordmark(&font, 2.0))?;
    pixelize::write_webp(&ui.join("preview.webp"), &card(&font))?;
    pixelize::write_webp(&ui.join("avatar@2x.webp"), &avatar())?;
    std::fs::write(out.join("system.sff"), screenpack(&font).write_v2())?;
    std::fs::write(
        out.join("system.def"),
        include_str!("clashscreens/system.def"),
    )?;
    // the HUD is a screen: its `fight.def` has no sprites to show
    let bare = Sff {
        version: Some(Version::V2 { patch: 1 }),
        ..Default::default()
    };
    std::fs::write(out.join("fight.sff"), bare.write_v2())?;
    std::fs::write(
        out.join("fight.def"),
        include_str!("clashscreens/fight.def"),
    )?;
    std::fs::write(out.join("pad.toml"), include_str!("clashscreens/pad.toml"))?;
    for (name, text) in SCREENS {
        std::fs::write(ui.join(name), text)?;
    }
    for (name, ink) in FROM_INK {
        let page = crate::clashskin::restyle(ink, "[0.5, 0.3, 0.2, 0.42]");
        std::fs::write(ui.join(name), page)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn themes() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes")
    }

    /// The timings of `fight.def` are part of the simulation: a player on
    /// this theme and one on another must run the same match.
    #[test]
    fn rounds_last_as_long_as_in_every_theme() {
        let rounds = |theme: &str| {
            let path = themes().join(theme).join("fight.def");
            let def = rugen_formats::def::Def::open(&path).unwrap();
            rugen_sim::round::RoundConfig::from_fight_def(&def)
        };
        for theme in ["dojo", "beyond", "clash", "rift", "strike"] {
            assert_eq!(rounds(theme), rounds("ink"), "{theme}");
        }
    }

    /// Every screen parses, asks for effects and fonts that exist, and a
    /// `sff:` picture or an icon it names is there.
    #[test]
    fn screens_use_what_there_is() {
        let slots = |def: &str| -> Vec<i64> {
            let key = |l: &str| {
                l.split_once('=')?
                    .0
                    .trim()
                    .strip_prefix("font")?
                    .parse()
                    .ok()
            };
            def.lines().filter_map(key).collect()
        };
        let read = |f: &str| std::fs::read_to_string(themes().join("clash").join(f)).unwrap();
        let (menu, fight) = (slots(&read("system.def")), slots(&read("fight.def")));
        for (name, _) in SCREENS.iter().chain(&FROM_INK) {
            let text = read(&format!("ui/{name}"));
            rugen_ui::ScreenDef::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            let have = match *name {
                "hud.toml" | "super.toml" => &fight,
                _ => &menu,
            };
            for line in text.lines().map(str::trim) {
                let Some((key, value)) = line.split_once(" = ") else {
                    continue;
                };
                let value = value.trim_matches('"');
                match key {
                    "font" => {
                        let slot = value.parse().unwrap();
                        assert!(have.contains(&slot), "{name}: no font {slot}");
                    }
                    "glyph" if !value.contains('{') => {
                        let known = crate::fieldfont::icon(value).is_some();
                        assert!(known, "{name}: no icon {value}");
                    }
                    "bank" | "bank_focus" | "bank_focus2" => {
                        let bank: usize = value.parse().unwrap();
                        assert!(bank < LOOKS.len(), "{name}: no bank {bank}");
                    }
                    _ => {}
                }
            }
        }
    }
}
