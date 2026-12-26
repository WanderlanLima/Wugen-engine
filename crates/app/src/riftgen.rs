//! `rugen ui-gen --theme rift`: the Rift theme. A dark ground torn from top to
//! foot, carmine on P1's side and blue on P2's, square corners and heavy
//! leaning capitals. It is made for a phone first: the home menu is a wall of
//! tiles, and rows, roster cells and buttons are as tall as a thumb needs.
//!
//! It draws with what the Clash theme brought ([`crate::clashgen`]): boxes and
//! effects computed by the GPU, lettering cut as distance fields and a HUD that
//! is a screen. The screens in `crates/app/src/riftscreens/` are its own; the
//! online pages, the cup, the catalogue, KEEP, the admin page and the debugger
//! are Ink's, dressed by [`crate::clashskin`] and then recoloured here.

use std::path::Path;

use ab_glyph::FontRef;
use rugen_formats::sff::{Sff, Version};

use crate::clashgen::{FROM_INK, Mask, Rgb, mix, over, slab, step};
use crate::fieldfont::{Cutter, Look, Slot};
use crate::fontgen;
use crate::pixelize;
use crate::screenpack::{Canvas, to_sprite};

const CARMINE: Rgb = [0.93, 0.09, 0.25];
const DEEP: Rgb = [0.68, 0.03, 0.17];
const BLUE: Rgb = [0.15, 0.33, 1.0];
const COAL: Rgb = [0.036, 0.033, 0.046];
const SLATE: Rgb = [0.17, 0.16, 0.2];
const PAPER: Rgb = [1.0; 3];

const DISPLAY: &str = "BarlowCondensed-BlackItalic.ttf";
const BODY: &str = "BarlowSemiCondensed-SemiBold.ttf";

const INK: [u8; 4] = [9, 8, 12, 245];

/// The font banks, in the order every smooth theme uses (Clash's README).
const LOOKS: [Look; 23] = [
    // 0-7: over the fight: white, warm, carmine, orange, yellow, blue, soft
    Look::plain([255, 255, 255]).outlined(INK, 2.4),
    Look::plain([255, 236, 238]).outlined(INK, 2.4),
    Look::plain([255, 92, 116]).outlined(INK, 2.4),
    Look::plain([255, 160, 74]).outlined(INK, 2.4),
    Look::plain([255, 220, 60]).outlined(INK, 2.4),
    Look::plain([118, 176, 255]).outlined(INK, 2.4),
    Look::plain([206, 202, 216]).outlined(INK, 2.0),
    Look::plain([255, 255, 255]).outlined(INK, 2.0),
    // 8: dim, 9: text, 10: what stands out, 11: on a slab of colour
    Look::plain([150, 145, 164]),
    Look::plain([242, 240, 247]),
    Look::plain([255, 104, 126]),
    Look::plain([255, 255, 255]),
    // 12: second line, 13: blue, 14: yellow, 15: on light, 16: good
    Look::plain([192, 187, 205]),
    Look::plain([132, 184, 255]),
    Look::plain([255, 219, 64]),
    Look::plain([18, 15, 22]),
    Look::plain([92, 226, 160]),
    // 17-20: big words. Flat faces on a hard edge, no blend
    Look::plain([255, 255, 255])
        .outlined([206, 14, 52, 255], 3.0)
        .glowing([237, 23, 64, 120], 6.0),
    Look::plain([255, 255, 255])
        .outlined([28, 66, 230, 255], 3.0)
        .glowing([38, 84, 255, 120], 6.0),
    Look::plain([255, 255, 255]).outlined(INK, 2.6),
    Look::plain([255, 224, 58]).outlined(INK, 3.0),
    // 21: carmine on light
    Look::plain([204, 12, 50]),
    // the last one is the white the icons are coloured from
    Look::plain([255, 255, 255]),
];

/// How far the tear wanders from its line at height `y` (0..1).
fn tooth(y: f32) -> f32 {
    let saw = |v: f32| ((v - libm::floorf(v)) - 0.5).abs() - 0.25;
    saw(y * 1.6 + 0.2) * 0.34 + saw(y * 4.3 + 0.6) * 0.1
}

/// The wordmark: WUGEN torn down the middle, the right part a step lower and
/// carmine. `k` pixels per unit of its 400 x 130 box.
fn wordmark(font: &FontRef<'_>, k: f32) -> Canvas {
    let (w, h) = ((400.0 * k) as usize, (130.0 * k) as usize);
    let tear = |x: f32, y: f32| {
        let v = y / h as f32;
        x / k - 226.0 - (0.5 - v) * 44.0 - tooth(v) * 110.0
    };
    let half = |left: bool| {
        let drop = if left { -3.0 } else { 5.0 };
        let mut m = Mask::text(w, h, font, "WUGEN", 130.0 * k, 18.0 * k, (108.0 + drop) * k);
        for y in 0..h {
            for x in 0..w {
                let d = tear(x as f32, y as f32) * if left { -1.0 } else { 1.0 };
                m.a[y * w + x] *= (0.5 + (d - 2.4) * k).clamp(0.0, 1.0);
            }
        }
        m
    };
    let (left, right) = (half(true), half(false));
    let mut whole = Mask::new(w, h);
    for (a, (l, r)) in whole.a.iter_mut().zip(left.a.iter().zip(&right.a)) {
        *a = l.max(*r);
    }
    let mut c = Canvas::new(w as u32, h as u32);
    let dark = whole.blurred((3.0 * k) as usize);
    dark.paint(&mut c, |_, _| (COAL, 1.8));
    left.paint(&mut c, |_, _| (PAPER, 1.0));
    right.paint(&mut c, |_, _| (CARMINE, 1.0));
    c
}

/// The torn ground as a still.
fn ground(w: usize, h: usize, seam: f32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / h as f32, y as f32 / h as f32);
            let s = u - seam * w as f32 / h as f32 - (0.5 - v) * 0.34 - tooth(v) * 0.4;
            let own = if s < 0.0 { CARMINE } else { BLUE };
            let light = 0.45 * libm::expf(-s.abs() * 3.2);
            let rgb = std::array::from_fn(|i| COAL[i] + own[i] * light);
            over(&mut c, x, y, rgb, 1.0);
            let px = s.abs() * h as f32;
            over(&mut c, x, y, own, (4.0 - px).clamp(0.0, 1.0));
            over(&mut c, x, y, PAPER, (1.8 - px).clamp(0.0, 1.0));
        }
    }
    c
}

/// The player's picture until they have one (64 x 64 units, two pixels each).
pub(crate) fn avatar() -> Canvas {
    let mut c = Canvas::new(128, 128);
    for y in 0..128 {
        for x in 0..128 {
            let (u, v) = ((x as f32 + 0.5) / 64.0 - 1.0, (y as f32 + 0.5) / 64.0 - 1.0);
            let head = libm::hypotf(u, v + 0.26) - 0.36;
            let body = libm::hypotf(u * 0.92, v - 1.06) - 0.78;
            over(&mut c, x, y, mix(SLATE, COAL, step(-1.0, 1.0, v)), 1.0);
            let lit = if u + v * 0.3 < tooth(v * 0.5 + 0.5) {
                PAPER
            } else {
                CARMINE
            };
            over(
                &mut c,
                x,
                y,
                lit,
                (0.5 - head.min(body) * 64.0).clamp(0.0, 1.0),
            );
        }
    }
    c
}

/// The card of OPTIONS > INTERFACE (372 x 206).
fn card(font: &FontRef<'_>) -> Canvas {
    let mut c = ground(372, 206, 0.66);
    c.blit(&wordmark(font, 0.4), 14, 8);
    for row in 0..3 {
        for col in 0..3 {
            let lit = (row, col) == (0, 0);
            let (a, b) = if lit { (CARMINE, DEEP) } else { (SLATE, COAL) };
            let (x, y) = (16.0 + col as f32 * 66.0, 70.0 + row as f32 * 40.0);
            slab(&mut c, x, y, 60.0, 34.0, 5.0, a, b, 1.0);
            slab(&mut c, x + 10.0, y + 9.0, 26.0, 5.0, 1.0, PAPER, PAPER, 0.9);
        }
    }
    slab(&mut c, 272.0, 24.0, 52.0, 130.0, 38.0, CARMINE, DEEP, 1.0);
    slab(&mut c, 262.0, 164.0, 90.0, 22.0, 5.0, PAPER, PAPER, 1.0);
    c
}

/// Two faces cut once each; the slots measure like Clash's, so the screens it
/// shares fit. The condensed capitals leave room for longer words.
fn fonts(flat: &Path, dir: &Path) -> anyhow::Result<()> {
    let src = flat.join("font").join("src");
    let display = std::fs::read(src.join(DISPLAY))?;
    let body = std::fs::read(src.join(BODY))?;
    let slot = |name, em, line| Slot { name, em, line };
    Cutter::new(&display)?.tracked(1).write(
        dir,
        "rift-display",
        &[
            slot("rift-small", 15.0, 11.0),
            slot("rift-title", 30.0, 21.0),
        ],
        &LOOKS,
        true,
    )?;
    Cutter::new(&body)?.tracked(1).write(
        dir,
        "rift-body",
        &[slot("rift-menu", 18.0, 23.0)],
        &LOOKS,
        false,
    )?;
    Cutter::new(&body)?.tracked(5).slashed().write(
        dir,
        "rift-code",
        &[slot("rift-code", 46.0, 35.0)],
        &LOOKS,
        false,
    )?;
    fontgen::write_ja(flat, dir, "rift-ja", &LOOKS.map(|l| [l.face[0], l.line]))
}

/// The theme's own screens.
const SCREENS: [(&str, &str); 13] = [
    ("title.toml", include_str!("riftscreens/title.toml")),
    ("select.toml", include_str!("riftscreens/select.toml")),
    ("stages.toml", include_str!("riftscreens/stages.toml")),
    ("vs.toml", include_str!("riftscreens/vs.toml")),
    ("result.toml", include_str!("riftscreens/result.toml")),
    ("pause.toml", include_str!("riftscreens/pause.toml")),
    ("options.toml", include_str!("riftscreens/options.toml")),
    ("controls.toml", include_str!("riftscreens/controls.toml")),
    ("practice.toml", include_str!("riftscreens/practice.toml")),
    ("challenge.toml", include_str!("riftscreens/challenge.toml")),
    ("teams.toml", include_str!("riftscreens/teams.toml")),
    ("hud.toml", include_str!("riftscreens/hud.toml")),
    ("super.toml", include_str!("riftscreens/super.toml")),
];

/// Clash's colours as [`crate::clashskin`] writes them, and this theme's.
const COLOURS: [(&str, &str); 14] = [
    ("1.0, 0.24, 0.16", "0.93, 0.09, 0.25"),
    ("1.0, 0.52, 0.2", "1.0, 0.31, 0.4"),
    ("0.18, 0.44, 1.0", "0.15, 0.33, 1.0"),
    ("0.22, 0.78, 1.0", "0.38, 0.68, 1.0"),
    ("1.0, 0.79, 0.29", "1.0, 0.84, 0.16"),
    ("0.1, 0.6, 0.42", "0.08, 0.56, 0.38"),
    ("0.031, 0.039, 0.078", "0.036, 0.033, 0.046"),
    ("0.07, 0.09, 0.17", "0.09, 0.084, 0.108"),
    ("0.12, 0.15, 0.27", "0.17, 0.16, 0.2"),
    ("0.27, 0.34, 0.56", "0.37, 0.34, 0.43"),
    ("0.33, 0.07, 0.08", "0.36, 0.03, 0.1"),
    ("0.13, 0.035, 0.075", "0.12, 0.02, 0.05"),
    ("0.32, 0.38, 0.56", "0.42, 0.39, 0.48"),
    ("1.0, 0.88, 0.74", "0.86, 0.85, 0.9"),
];

/// A page in Clash's look turned into this one: its colours, square corners,
/// the torn ground, and a focus that is a carmine slab with white letters.
pub(crate) fn recolour(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    for line in page.lines() {
        let body = line.trim_start();
        let pad = &line[..line.len() - body.len()];
        let new = match body.split_once(" = ") {
            Some(("fx", "\"clash\"")) => "fx = \"rift\"".to_string(),
            Some(("color_focus", v)) if v.starts_with("[1.0, 1.0, 1.0,") => {
                "color_focus = [0.93, 0.09, 0.25, 1.0]".to_string()
            }
            Some(("color_to_focus", v)) if v.starts_with("[1.0, 0.88, 0.74,") => {
                "color_to_focus = [0.68, 0.03, 0.17, 1.0]".to_string()
            }
            Some(("bank_focus", "21")) => "bank_focus = 11".to_string(),
            // (discs keep theirs)
            Some(("radius", v)) if v.parse::<f32>().is_ok_and(|r| r > 2.0 && r < 12.0) => {
                "radius = 2".to_string()
            }
            // (a line may hold two: the curtain's)
            _ => COLOURS
                .iter()
                .fold(body.to_string(), |l, (old, new)| l.replace(old, new)),
        };
        out.push_str(pad);
        out.push_str(&new);
        out.push('\n');
    }
    out
}

/// The sprites of `system.def`: what shows when a screen is missing.
fn screenpack(font: &FontRef<'_>) -> Sff {
    let mut sff = Sff {
        version: Some(Version::V2 { patch: 1 }),
        ..Default::default()
    };
    let mark = wordmark(font, 0.5);
    to_sprite(&mut sff, (0, 0), &mark, [(mark.w / 2) as i16, 0]);
    to_sprite(&mut sff, (1, 0), &ground(426, 240, 0.5), [213, 0]);
    for (group, a, b) in [(310, COAL, COAL), (311, PAPER, PAPER)] {
        let mut c = Canvas::new(154, 14);
        slab(&mut c, 0.0, 0.0, 150.0, 14.0, 4.0, a, b, 1.0);
        to_sprite(&mut sff, (group, 0), &c, [77, 0]);
    }
    let cells = [
        (150, SLATE, 0.7),
        (160, CARMINE, 0.0),
        (161, PAPER, 0.0),
        (170, BLUE, 0.0),
        (171, PAPER, 0.0),
    ];
    for (group, edge, fill) in cells {
        let mut c = Canvas::new(44, 44);
        slab(&mut c, 0.0, 0.0, 44.0, 44.0, 0.0, edge, edge, 1.0);
        for y in 2..42 {
            for x in 2..42 {
                c.px[(y * 44 + x) * 4 + 3] = 0;
                over(&mut c, x, y, COAL, fill);
            }
        }
        to_sprite(&mut sff, (group, 0), &c, [2, 2]);
    }
    sff
}

/// Generate the theme into `out` (usually `motif/themes/rift`).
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
        include_str!("riftscreens/system.def"),
    )?;
    // the HUD is a screen: its `fight.def` has no sprites to show
    let bare = Sff {
        version: Some(Version::V2 { patch: 1 }),
        ..Default::default()
    };
    std::fs::write(out.join("fight.sff"), bare.write_v2())?;
    std::fs::write(out.join("fight.def"), include_str!("riftscreens/fight.def"))?;
    std::fs::write(out.join("pad.toml"), include_str!("riftscreens/pad.toml"))?;
    for (name, text) in SCREENS {
        std::fs::write(ui.join(name), text)?;
    }
    for (name, ink) in FROM_INK {
        let page = crate::clashskin::restyle(ink, "[0.94, 0.34, 0.3, 0.7]");
        std::fs::write(ui.join(name), recolour(&page))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes/rift")
    }

    fn nodes(name: &str) -> toml::Value {
        let text = std::fs::read_to_string(dir().join("ui").join(name)).unwrap();
        toml::from_str(&text).unwrap()
    }

    fn walk(v: &toml::Value, f: &mut impl FnMut(&toml::Table)) {
        match v {
            toml::Value::Table(t) => {
                f(t);
                t.values().for_each(|v| walk(v, f));
            }
            toml::Value::Array(a) => a.iter().for_each(|v| walk(v, f)),
            _ => {}
        }
    }

    /// Every bank, icon and effect the screens name exists, and none of
    /// Clash's colours is left on a borrowed page.
    #[test]
    fn screens_use_what_there_is() {
        for (name, _) in SCREENS.iter().chain(&FROM_INK) {
            let text = std::fs::read_to_string(dir().join("ui").join(name)).unwrap();
            rugen_ui::ScreenDef::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            for (old, _) in COLOURS {
                assert!(!text.contains(&format!("[{old},")), "{name}: {old}");
            }
            walk(&nodes(name), &mut |t| {
                for key in ["bank", "bank_focus", "bank_focus2"] {
                    let bank = t.get(key).and_then(toml::Value::as_integer).unwrap_or(0);
                    assert!((bank as usize) < LOOKS.len(), "{name}: bank {bank}");
                }
                let icon = t.get("kind").and_then(toml::Value::as_str) == Some("icon");
                let glyph = t.get("glyph").and_then(toml::Value::as_str).unwrap_or("{");
                if icon && !glyph.contains('{') {
                    assert!(crate::fieldfont::icon(glyph).is_some(), "{name}: {glyph}");
                }
            });
        }
    }

    /// What a phone's menus are pressed on stays big enough for a thumb.
    #[test]
    fn a_thumb_hits_the_main_controls() {
        for (name, id, least) in [
            ("title.toml", "tile", 96),
            ("options.toml", "tab", 56),
            ("options.toml", "row", 56),
            ("pause.toml", "slab", 50),
            ("result.toml", "slab", 54),
        ] {
            let mut seen = 0;
            walk(&nodes(name), &mut |t| {
                if t.get("id").and_then(toml::Value::as_str) == Some(id) {
                    let h = t.get("h").and_then(toml::Value::as_integer).unwrap();
                    assert!(h >= least, "{name}: {id} is {h} high");
                    seen += 1;
                }
            });
            assert!(seen > 0, "{name}: no {id}");
        }
    }
}
