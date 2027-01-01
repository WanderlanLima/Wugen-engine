//! `rugen ui-gen --theme strike`: the Strike theme. A graphite ground under one
//! leaning beam, wide black capitals and a mark of three slashes. Its screens
//! put one thing large on one side and what is chosen from on the other: the
//! fighter as tall as the screen beside cards with names, a row per universe.
//!
//! It draws with what the Clash theme brought ([`crate::clashgen`]). The
//! screens in `crates/app/src/strikescreens/` are its own; the online pages,
//! the cup, KEEP and the debugger are Ink's,
//! dressed by [`crate::clashskin`] and [`crate::riftgen::recolour`].

use std::path::Path;

use ab_glyph::FontRef;
use rugen_formats::sff::{Sff, Version};

use crate::clashgen::{FROM_INK, Mask, Rgb, over, slab};
use crate::fieldfont::{Cutter, Look, Slot};
use crate::fontgen;
use crate::pixelize;
use crate::screenpack::{Canvas, to_sprite};

const CARMINE: Rgb = [0.93, 0.09, 0.25];
const DEEP: Rgb = [0.68, 0.03, 0.17];
const BLUE: Rgb = [0.15, 0.33, 1.0];
const COAL: Rgb = [0.05, 0.05, 0.058];
const SLATE: Rgb = [0.19, 0.19, 0.21];
const PAPER: Rgb = [1.0; 3];

const DISPLAY: &str = "Montserrat-BlackItalic.ttf";
const BODY: &str = "BarlowSemiCondensed-SemiBold.ttf";

const INK: [u8; 4] = [9, 8, 12, 245];

/// The font banks, in the order every smooth theme uses (Clash's README).
const LOOKS: [Look; 24] = [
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
    // 22: the arena's RANKED, light above and violet below
    Look::plain([246, 238, 255])
        .to([176, 104, 255])
        .outlined([44, 12, 92, 255], 2.0),
    // the last one is the white the icons are coloured from
    Look::plain([255, 255, 255]),
];

/// Three slashes, the theme's mark: `h` high from (`x`, `y`).
fn slashes(c: &mut Canvas, x: f32, y: f32, h: f32) {
    for (i, tone) in [CARMINE, PAPER, BLUE].into_iter().enumerate() {
        let w = h * 0.2;
        slab(
            c,
            x + i as f32 * h * 0.34,
            y,
            w,
            h,
            h * 0.36,
            tone,
            tone,
            1.0,
        );
    }
}

/// The wordmark: WUGEN with a hard carmine shadow, the slashes after it.
/// `k` pixels per unit of its 400 x 130 box.
fn wordmark(font: &FontRef<'_>, k: f32) -> Canvas {
    let (w, h) = ((400.0 * k) as usize, (130.0 * k) as usize);
    let text = |dx: f32, dy: f32| {
        Mask::text(
            w,
            h,
            font,
            "WUGEN",
            84.0 * k,
            (16.0 + dx) * k,
            (90.0 + dy) * k,
        )
    };
    let (face, drop) = (text(0.0, 0.0), text(5.0, 5.0));
    let mut c = Canvas::new(w as u32, h as u32);
    drop.blurred((3.0 * k) as usize)
        .paint(&mut c, |_, _| (COAL, 1.8));
    drop.paint(&mut c, |_, _| (CARMINE, 1.0));
    face.paint(&mut c, |_, _| (PAPER, 1.0));
    slashes(&mut c, 20.0 * k, 104.0 * k, 16.0 * k);
    c
}

/// The beam as a still.
fn ground(w: usize, h: usize, at: f32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / h as f32, y as f32 / h as f32);
            let s = u + (v - 0.5) * 0.5 - at * w as f32 / h as f32;
            over(&mut c, x, y, COAL.map(|v0| v0 * (1.35 - 0.8 * v)), 1.0);
            let edge = |d: f32| (d * h as f32 + 0.5).clamp(0.0, 1.0);
            over(
                &mut c,
                x,
                y,
                CARMINE,
                edge(0.085 - s.abs()) * (1.0 - 0.6 * v),
            );
            over(&mut c, x, y, PAPER, edge(0.004 - (s - 0.111).abs()));
            over(&mut c, x, y, BLUE, edge(0.007 - (s - 0.135).abs()));
        }
    }
    c
}

/// The card of OPTIONS > INTERFACE (372 x 206).
fn card(font: &FontRef<'_>) -> Canvas {
    let mut c = ground(372, 206, 0.34);
    c.blit(&wordmark(font, 0.42), 8, 4);
    slab(&mut c, 60.0, 66.0, 70.0, 124.0, 36.0, PAPER, SLATE, 0.9);
    slab(&mut c, 22.0, 166.0, 120.0, 20.0, 6.0, CARMINE, DEEP, 1.0);
    for row in 0..3 {
        for col in 0..3 {
            let lit = (row, col) == (0, 1);
            let (a, b) = if lit { (CARMINE, DEEP) } else { (SLATE, COAL) };
            let (x, y) = (178.0 + col as f32 * 60.0, 60.0 + row as f32 * 44.0);
            slab(&mut c, x, y, 54.0, 38.0, 5.0, a, b, 1.0);
            slab(&mut c, x + 6.0, y + 28.0, 32.0, 4.0, 1.0, PAPER, PAPER, 0.9);
        }
    }
    c
}

/// Two faces cut once each; the slots measure like Clash's, so the screens it
/// shares fit. Montserrat is wide, so it is cut a little smaller.
fn fonts(flat: &Path, dir: &Path) -> anyhow::Result<()> {
    let src = flat.join("font").join("src");
    let display = std::fs::read(src.join(DISPLAY))?;
    let body = std::fs::read(src.join(BODY))?;
    let slot = |name, em, line| Slot { name, em, line };
    Cutter::new(&display)?.write(
        dir,
        "strike-display",
        &[
            slot("strike-small", 12.6, 11.0),
            slot("strike-title", 25.5, 21.0),
        ],
        &LOOKS,
        true,
    )?;
    Cutter::new(&body)?.tracked(1).write(
        dir,
        "strike-body",
        &[slot("strike-menu", 18.0, 23.0)],
        &LOOKS,
        false,
    )?;
    Cutter::new(&body)?.tracked(5).slashed().write(
        dir,
        "strike-code",
        &[slot("strike-code", 46.0, 35.0)],
        &LOOKS,
        false,
    )?;
    fontgen::write_ja(flat, dir, "strike-ja", &LOOKS.map(|l| [l.face[0], l.line]))
}

/// The theme's own screens.
const SCREENS: [(&str, &str); 18] = [
    ("title.toml", include_str!("strikescreens/title.toml")),
    ("select.toml", include_str!("strikescreens/select.toml")),
    ("stages.toml", include_str!("strikescreens/stages.toml")),
    ("vs.toml", include_str!("strikescreens/vs.toml")),
    ("meeting.toml", include_str!("strikescreens/meeting.toml")),
    ("result.toml", include_str!("strikescreens/result.toml")),
    ("pause.toml", include_str!("strikescreens/pause.toml")),
    ("options.toml", include_str!("strikescreens/options.toml")),
    ("controls.toml", include_str!("strikescreens/controls.toml")),
    ("practice.toml", include_str!("strikescreens/practice.toml")),
    (
        "challenge.toml",
        include_str!("strikescreens/challenge.toml"),
    ),
    ("special.toml", include_str!("strikescreens/special.toml")),
    ("teams.toml", include_str!("strikescreens/teams.toml")),
    ("build.toml", include_str!("strikescreens/build.toml")),
    ("hud.toml", include_str!("strikescreens/hud.toml")),
    ("super.toml", include_str!("strikescreens/super.toml")),
    ("admin.toml", include_str!("strikescreens/admin.toml")),
    ("catalog.toml", include_str!("strikescreens/catalog.toml")),
];

/// Ink's pages this theme has none of its own for.
fn from_ink() -> impl Iterator<Item = (&'static str, &'static str)> {
    let own = |name: &str| SCREENS.iter().any(|s| s.0 == name);
    FROM_INK.into_iter().filter(move |s| !own(s.0))
}

/// The online page with the arena's under its toasts and dialogs.
fn with_arena(page: &str) -> anyhow::Result<String> {
    let at = page
        .find("# key hints (data-driven")
        .ok_or_else(|| anyhow::anyhow!("online.toml: where the arena goes"))?;
    let arena = include_str!("strikescreens/arena.toml");
    Ok(format!("{}{arena}\n{}", &page[..at], &page[at..]))
}

/// The arena's pictures (drawn smooth). `plate` and `metal` are grey: a page
/// asks for them in the metal of a division ([`crate::cardframe`]).
const ART: [(&str, &[u8]); 27] = [
    (
        "chev_l@2x.webp",
        include_bytes!("strikescreens/art/chev_l@2x.webp"),
    ),
    (
        "chev_r@2x.webp",
        include_bytes!("strikescreens/art/chev_r@2x.webp"),
    ),
    (
        "ground@2x.webp",
        include_bytes!("strikescreens/art/ground@2x.webp"),
    ),
    (
        "ic_clock@2x.webp",
        include_bytes!("strikescreens/art/ic_clock@2x.webp"),
    ),
    (
        "ic_code@2x.webp",
        include_bytes!("strikescreens/art/ic_code@2x.webp"),
    ),
    (
        "ic_cup@2x.webp",
        include_bytes!("strikescreens/art/ic_cup@2x.webp"),
    ),
    (
        "ic_quick@2x.webp",
        include_bytes!("strikescreens/art/ic_quick@2x.webp"),
    ),
    (
        "ic_room@2x.webp",
        include_bytes!("strikescreens/art/ic_room@2x.webp"),
    ),
    (
        "ic_rooms@2x.webp",
        include_bytes!("strikescreens/art/ic_rooms@2x.webp"),
    ),
    (
        "ic_shield@2x.webp",
        include_bytes!("strikescreens/art/ic_shield@2x.webp"),
    ),
    (
        "ic_watch@2x.webp",
        include_bytes!("strikescreens/art/ic_watch@2x.webp"),
    ),
    (
        "marker@2x.webp",
        include_bytes!("strikescreens/art/marker@2x.webp"),
    ),
    (
        "medal1@2x.webp",
        include_bytes!("strikescreens/art/medal1@2x.webp"),
    ),
    (
        "medal2@2x.webp",
        include_bytes!("strikescreens/art/medal2@2x.webp"),
    ),
    (
        "medal3@2x.webp",
        include_bytes!("strikescreens/art/medal3@2x.webp"),
    ),
    (
        "medal4@2x.webp",
        include_bytes!("strikescreens/art/medal4@2x.webp"),
    ),
    (
        "metal@2x.webp",
        include_bytes!("strikescreens/art/metal@2x.webp"),
    ),
    (
        "plate@2x.webp",
        include_bytes!("strikescreens/art/plate@2x.webp"),
    ),
    (
        "ranked_l@2x.webp",
        include_bytes!("strikescreens/art/ranked_l@2x.webp"),
    ),
    (
        "ranked_r@2x.webp",
        include_bytes!("strikescreens/art/ranked_r@2x.webp"),
    ),
    (
        "rhomb@2x.webp",
        include_bytes!("strikescreens/art/rhomb@2x.webp"),
    ),
    (
        "sparks@2x.webp",
        include_bytes!("strikescreens/art/sparks@2x.webp"),
    ),
    (
        "stars1@2x.webp",
        include_bytes!("strikescreens/art/stars1@2x.webp"),
    ),
    (
        "stars2@2x.webp",
        include_bytes!("strikescreens/art/stars2@2x.webp"),
    ),
    (
        "stars3@2x.webp",
        include_bytes!("strikescreens/art/stars3@2x.webp"),
    ),
    (
        "stars4@2x.webp",
        include_bytes!("strikescreens/art/stars4@2x.webp"),
    ),
    (
        "stars5@2x.webp",
        include_bytes!("strikescreens/art/stars5@2x.webp"),
    ),
];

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

/// Generate the theme into `out` (usually `motif/themes/strike`).
pub fn generate(flat: &Path, out: &Path) -> anyhow::Result<()> {
    let ui = out.join("ui");
    std::fs::create_dir_all(&ui)?;
    fonts(flat, &out.join("font"))?;
    let ttf = std::fs::read(flat.join("font").join("src").join(DISPLAY))?;
    let font = FontRef::try_from_slice(&ttf).map_err(|e| anyhow::anyhow!("font: {e}"))?;
    pixelize::write_webp(&ui.join("logo@2x.webp"), &wordmark(&font, 2.0))?;
    pixelize::write_webp(&ui.join("preview.webp"), &card(&font))?;
    pixelize::write_webp(&ui.join("avatar@2x.webp"), &crate::riftgen::avatar())?;
    std::fs::write(out.join("system.sff"), screenpack(&font).write_v2())?;
    std::fs::write(
        out.join("system.def"),
        include_str!("strikescreens/system.def"),
    )?;
    // the HUD is a screen: its `fight.def` has no sprites to show
    let bare = Sff {
        version: Some(Version::V2 { patch: 1 }),
        ..Default::default()
    };
    std::fs::write(out.join("fight.sff"), bare.write_v2())?;
    std::fs::write(
        out.join("fight.def"),
        include_str!("strikescreens/fight.def"),
    )?;
    std::fs::write(out.join("pad.toml"), include_str!("strikescreens/pad.toml"))?;
    for (name, text) in SCREENS {
        std::fs::write(ui.join(name), text)?;
    }
    for (name, art) in ART {
        std::fs::write(ui.join(name), art)?;
    }
    for (name, ink) in from_ink() {
        let page = crate::clashskin::restyle(ink, "[0.94, 0.34, 0.3, 0.7]");
        let page = crate::riftgen::recolour(&page).replace("fx = \"rift\"", "fx = \"strike\"");
        let page = match name {
            "online.toml" => with_arena(&page)?,
            _ => page,
        };
        std::fs::write(ui.join(name), page)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes/strike")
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
        for (name, _) in SCREENS.into_iter().chain(from_ink()) {
            let text = std::fs::read_to_string(dir().join("ui").join(name)).unwrap();
            rugen_ui::ScreenDef::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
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
            ("title.toml", "tile", 52),
            ("select.toml", "card", 100),
            ("select.toml", "confirm", 60),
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

    /// The theme is laid out its own way: few of a screen's boxes sit where
    /// Clash or Rift have them, at the same size.
    #[test]
    fn the_screens_are_laid_out_their_own_way() {
        fn boxes(theme: &str, name: &str) -> Vec<String> {
            let path = dir().join("..").join(theme).join("ui").join(name);
            let page: toml::Value =
                toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let mut out = Vec::new();
            walk(&page, &mut |t| {
                if t.contains_key("kind") {
                    let of = |k: &str| t.get(k).map(ToString::to_string).unwrap_or_default();
                    out.push(["kind", "x", "y", "w", "h"].map(of).join(" "));
                }
            });
            out
        }
        for name in [
            "title.toml",
            "select.toml",
            "vs.toml",
            "result.toml",
            "stages.toml",
            "teams.toml",
            "practice.toml",
            "challenge.toml",
        ] {
            let mine = boxes("strike", name);
            for other in ["clash", "rift"] {
                let mut theirs = boxes(other, name);
                let same = mine
                    .iter()
                    .filter(|b| {
                        let at = theirs.iter().position(|t| t == *b);
                        at.map(|i| theirs.swap_remove(i)).is_some()
                    })
                    .count();
                let share = same * 100 / mine.len();
                assert!(share < 45, "{name}: {share}% as in {other}");
            }
        }
    }
}
