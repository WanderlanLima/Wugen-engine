//! `rugen ui-gen --theme beyond`: the Beyond theme, after the menus of
//! BEYOND JUMP: a wall of manga panels running behind everything, halftone,
//! black and red banners, the player's own fighters crossing the title, a
//! purple select with sun-yellow sides, and a star-shaped curtain between
//! screens.
//!
//! It is the Ink theme ([`crate::inkgen`]) with other backdrops, art and
//! motion: the screens are Ink's, rewritten by [`restyle`]. All art is drawn
//! here (nothing comes from the original game).

use std::path::Path;

use crate::fontgen::{self, Generator, Style};
use crate::inkgen::{INK, RED, WHITE, star_points};
use crate::inkscreens::{fill_poly, kana, text, thick_outline, x2};
use crate::pixelize;
use crate::screenpack::{Canvas, Rgba};

const YELLOW: Rgba = [255, 220, 20, 255];
const ORANGE: Rgba = [240, 104, 0, 255];
const PURPLE: Rgba = [118, 8, 240, 255];
const INDIGO: Rgba = [52, 0, 176, 255];

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) as u8)
}

/// How strongly halftone dots `pitch` apart cover a pixel when they fill
/// `t` (0..1) of the surface.
fn dotted(x: i32, y: i32, pitch: i32, t: f32) -> bool {
    let row = y.div_euclid(pitch);
    let dx = (x + if row % 2 == 0 { 0 } else { pitch / 2 }).rem_euclid(pitch) as f32;
    let dy = y.rem_euclid(pitch) as f32;
    let c = pitch as f32 / 2.0 - 0.5;
    libm::hypotf(dx - c, dy - c) < t * pitch as f32 * 0.72
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = (self.0 * 16807) % 2_147_483_647;
        self.0 as f32 / 2_147_483_647.0
    }
    fn range(&mut self, a: i32, b: i32) -> i32 {
        a + (self.next() * (b - a + 1) as f32) as i32
    }
}

/// Speed lines closing in on `(cx, cy)`, thick enough for a small panel.
fn fan(c: &mut Canvas, cx: f32, cy: f32, r0: f32, opacity: f32, col: Rgba, seed: u32) {
    let mut r = Rng(seed as u64);
    let far = (c.w + c.h) as f32;
    let col = [col[0], col[1], col[2], (opacity * 255.0) as u8];
    let n = 44;
    for i in 0..n {
        let a = (i as f32 + r.next()) / n as f32 * std::f32::consts::TAU;
        let (da, near) = (0.012 + 0.04 * r.next(), r0 * (1.0 + 0.5 * r.next()));
        let at = |a: f32, d: f32| (cx + libm::cosf(a) * d, cy + libm::sinf(a) * d);
        fill_poly(c, &[at(a, near), at(a - da, far), at(a + da, far)], col);
    }
}

/// A spiky-haired fighter from the chest up, in shadow.
fn silhouette(c: &mut Canvas, cx: f32, base: f32, s: f32, r: &mut Rng) {
    let body = [
        (cx - 1.5 * s, base),
        (cx - 1.1 * s, base - 0.75 * s),
        (cx - 0.3 * s, base - 1.05 * s),
        (cx + 0.3 * s, base - 1.05 * s),
        (cx + 1.1 * s, base - 0.75 * s),
        (cx + 1.5 * s, base),
    ];
    let hy = base - 1.6 * s;
    let mut hair = Vec::new();
    for i in 0..=14 {
        let a = std::f32::consts::PI * (0.92 + 1.16 * i as f32 / 14.0);
        let out = if i % 2 == 0 {
            0.62
        } else {
            1.0 + 0.45 * r.next()
        };
        hair.push((cx + libm::cosf(a) * s * out, hy + libm::sinf(a) * s * out));
    }
    hair.push((cx + 0.42 * s, hy + 0.55 * s));
    hair.push((cx, hy + 0.8 * s));
    hair.push((cx - 0.42 * s, hy + 0.55 * s));
    for pts in [&body[..], &hair[..]] {
        let rim: Vec<_> = pts.iter().map(|p| (p.0 + 2.0, p.1 - 1.0)).collect();
        fill_poly(c, &rim, WHITE);
        fill_poly(c, pts, INK);
    }
    for d in [-1.0, 1.0] {
        let eye = [
            (cx + d * 0.12 * s, hy + 0.2 * s),
            (cx + d * 0.42 * s, hy + 0.02 * s),
            (cx + d * 0.36 * s, hy + 0.22 * s),
        ];
        fill_poly(c, &eye, WHITE);
    }
}

/// A glare: two sharp eyes under heavy brows.
fn glare(c: &mut Canvas) {
    let (w, h) = (c.w as f32, c.h as f32);
    let (cx, cy, s) = (w / 2.0, h * 0.52, (w / 5.0).min(h * 0.7));
    for d in [-1.0f32, 1.0] {
        let p = |x: f32, y: f32| (cx + d * x * s, cy + y * s);
        fill_poly(
            c,
            &[p(0.3, -0.35), p(1.9, -1.0), p(2.0, -0.7), p(0.4, -0.1)],
            INK,
        );
        fill_poly(
            c,
            &[p(0.4, 0.0), p(1.8, -0.5), p(1.6, 0.25), p(0.8, 0.35)],
            INK,
        );
        fill_poly(
            c,
            &[p(0.6, 0.05), p(1.6, -0.25), p(1.45, 0.15), p(0.85, 0.22)],
            WHITE,
        );
        fill_poly(
            c,
            &[p(1.0, -0.08), p(1.3, -0.17), p(1.3, 0.18), p(1.02, 0.21)],
            INK,
        );
    }
}

/// One panel of the wall.
fn manga_panel(w: i32, h: i32, kind: i32, r: &mut Rng) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    let (fw, fh) = (w as f32, h as f32);
    let dark = matches!(kind, 1 | 6);
    c.rect(0, 0, w, h, if dark { INK } else { WHITE });
    let seed = r.range(1, 9000) as u32;
    let line = if dark { WHITE } else { INK };
    match kind {
        // impact: a burst in a fan of speed lines
        0 | 1 => {
            let (cx, cy) = (fw * (0.3 + 0.4 * r.next()), fh * 0.5);
            fan(&mut c, cx, cy, fh * 0.3, 0.9, line, seed);
            let star: Vec<_> = star_points(cx, cy, fh * 0.42, fh * 0.17)
                .into_iter()
                .map(|p| (p[0], p[1]))
                .collect();
            fill_poly(&mut c, &star, line);
        }
        // a halftone sky
        2 => {
            for y in 0..h {
                for x in 0..w {
                    if dotted(x, y, 5, 0.15 + 0.85 * y as f32 / fh) {
                        c.put(x, y, INK);
                    }
                }
            }
            let peak = fw * (0.3 + 0.4 * r.next());
            let hill = [(0.0, fh), (peak, fh * 0.45), (fw, fh * 0.9), (fw, fh)];
            fill_poly(&mut c, &hill, INK);
        }
        // a dash: slanted streaks
        3 => {
            for _ in 0..(w / 3) {
                let (x, y) = (r.next() * fw * 1.4 - fw * 0.2, r.next() * fh);
                let (l, t) = (fh * (0.4 + r.next()), 0.6 + 1.6 * r.next());
                fill_poly(&mut c, &[(x, y), (x + l, y - l * 0.4), (x + t, y + t)], INK);
            }
        }
        // a sound
        4 => {
            fan(&mut c, fw * 0.5, fh * 0.5, fh * 0.6, 0.5, INK, seed);
            let words = ["ゴゴゴ", "ドドド", "ゴゴ", "ドン", "ゴ"];
            let fit = |word: &str| (w / (word.chars().count() as i32 * 10)).min(h / 11);
            let mut at = r.range(0, 3) as usize;
            while fit(words[at]) < 3 && at < 4 {
                at += 1;
            }
            let (word, k) = (words[at], fit(words[at]).max(1));
            let s = thick_outline(&kana(word, k, INK), 2, WHITE);
            c.blit(&s, (w - s.w as i32) / 2, (h - s.h as i32) / 2);
        }
        // a glare
        7 => {
            fan(&mut c, fw * 0.5, fh * 0.5, fw * 0.45, 0.5, INK, seed);
            glare(&mut c);
        }
        // a fighter
        _ => {
            if dark {
                fan(&mut c, fw * 0.5, fh * 0.4, fh * 0.5, 0.8, WHITE, seed);
            } else {
                for y in 0..h {
                    for x in 0..w {
                        if dotted(x, y, 4, 0.75 - 0.6 * y as f32 / fh) {
                            c.put(x, y, [17, 17, 17, 150]);
                        }
                    }
                }
            }
            silhouette(&mut c, fw * 0.5, fh + 1.0, fh * 0.36, r);
        }
    }
    c
}

/// The wall of panels; it tiles in both directions.
fn wall() -> Canvas {
    let mut c = Canvas::new(640, 360);
    c.rect(0, 0, 640, 360, INK);
    let mut r = Rng(77);
    let (mut y, mut last) = (0, -1);
    for h in [62, 78, 56, 88, 76] {
        let mut x = 0;
        while x < 640 {
            let mut w = r.range(h * 3 / 4, h * 2);
            if 640 - x - w < 48 {
                w = 640 - x;
            }
            let mut kind = r.range(0, 8);
            if kind == last {
                kind = (kind + 3) % 9;
            }
            last = kind;
            let p = manga_panel(w - 4, h - 4, kind, &mut r);
            c.blit(&p, x + 2, y + 2);
            x += w;
        }
        y += h;
    }
    c
}

/// A black bar whose red end breaks up into dots.
fn banner(w: i32, h: i32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    c.rect(0, 0, w, h, INK);
    for y in 0..h {
        for x in 0..w {
            let t = 1.25 - (x as f32 + y as f32 * 0.8) / (w as f32 * 0.52);
            if t > 0.98 || (t > 0.0 && dotted(x, y, 6, t)) {
                c.put(x, y, RED);
            }
        }
    }
    c
}

/// Vertical blend with halftone growing towards the bottom.
fn halftone(w: i32, h: i32, top: Rgba, bottom: Rgba, dot: Rgba) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let on = t > 0.35 && dotted(x, y, 10, (t - 0.35) * 1.3);
            c.put(x, y, if on { dot } else { mix(top, bottom, t) });
        }
    }
    c
}

/// `src` where the polygon is, clear elsewhere.
fn cut(src: &Canvas, pts: &[(f32, f32)]) -> Canvas {
    let mut mask = Canvas::new(src.w, src.h);
    fill_poly(&mut mask, pts, WHITE);
    for y in 0..src.h as i32 {
        for x in 0..src.w as i32 {
            if mask.get(x, y)[3] > 0 {
                mask.put_raw(x, y, src.get(x, y));
            }
        }
    }
    mask
}

/// The curtain: black with a star-shaped hole, rimmed white and red.
fn curtain() -> Canvas {
    let n = 256;
    let mut c = Canvas::new(n, n);
    c.rect(0, 0, n as i32, n as i32, [0, 0, 0, 255]);
    let mid = n as f32 / 2.0;
    let star = |ro: f32| -> Vec<(f32, f32)> {
        let pts = star_points(mid, mid, ro, ro * 0.62);
        pts.into_iter().map(|p| (p[0], p[1])).collect()
    };
    fill_poly(&mut c, &star(126.0), RED);
    fill_poly(&mut c, &star(120.0), WHITE);
    let mut hole = Canvas::new(n, n);
    fill_poly(&mut hole, &star(115.0), WHITE);
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            if hole.get(x, y)[3] > 0 {
                c.put_raw(x, y, [0; 4]);
            }
        }
    }
    c
}

/// A slanted slab running from red to yellow, dotted.
fn slab_lit(w: i32, h: i32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 / w as f32 - 0.45) * 1.8;
            let on = t > 0.0 && dotted(x, y, 6, t);
            c.put(x, y, if on { ORANGE } else { RED });
        }
    }
    let (fw, fh) = (w as f32, h as f32);
    cut(&c, &[(9.0, 0.0), (fw, 0.0), (fw - 9.0, fh), (0.0, fh)])
}

/// WUGEN in white over red over ink.
fn logo(g: &Generator) -> Canvas {
    let word = text(g, "WUGEN", fontgen::BANK_PAPER);
    let red = thick_outline(&thick_outline(&word, 2, RED), 3, INK);
    let kana = thick_outline(&kana("ウゲン", 2, YELLOW), 2, INK);
    let mut c = Canvas::new(red.w + 16, red.h + 18);
    c.blit(&red, 0, 16);
    c.blit(&kana, red.w as i32 - kana.w as i32 + 10, 0);
    c
}

/// Draw the art that is not Ink's.
fn assets(ui: &Path, ttf: &[u8]) -> anyhow::Result<()> {
    let style = Style {
        size: 48,
        italic: 0,
        condense: 1.0,
        rim: false,
        highlight: false,
    };
    let big = Generator::new(ttf, style)?;
    let small = Generator::new(ttf, Style { size: 24, ..style })?;
    let w2 = |name: &str, c: &Canvas| pixelize::write_webp(&ui.join(name), &x2(c));
    let wall = wall();
    w2("wall.webp", &wall)?;
    let mut dots = Canvas::new(24, 24);
    for y in 0..24 {
        for x in 0..24 {
            if dotted(x, y, 12, 0.42) {
                dots.put(x, y, [0, 0, 0, 34]);
            }
        }
    }
    w2("halftone.webp", &dots)?;
    let bar = banner(640, 30);
    w2("banner.webp", &bar)?;
    w2("curtain.webp", &curtain())?;
    w2("logo_home.webp", &logo(&big))?;
    w2("slab_home_lit.webp", &slab_lit(250, 29))?;
    // on the dark side of the wall a slab needs an edge
    let mut slab = Canvas::new(220, 22);
    let lean = |x0: f32, x1: f32| [(x0 + 9.0, 0.0), (x1 + 9.0, 0.0), (x1, 22.0), (x0, 22.0)];
    fill_poly(&mut slab, &lean(0.0, 211.0), [92, 88, 96, 255]);
    fill_poly(
        &mut slab,
        &lean(1.0, 210.0).map(|p| (p.0, p.1.clamp(1.0, 21.0))),
        INK,
    );
    fill_poly(&mut slab, &lean(0.0, 7.0), RED);
    fill_poly(&mut slab, &lean(9.0, 11.0), YELLOW);
    w2("slab_home.webp", &slab)?;
    // the featured fighter's panel: the sun behind them
    let pts = [(1.0, 1.0), (322.0, 1.0), (322.0, 198.0), (18.0, 198.0)];
    let mut sun = halftone(324, 204, YELLOW, ORANGE, [232, 70, 0, 255]);
    fan(&mut sun, 230.0, 100.0, 70.0, 0.55, WHITE, 5);
    w2("feat_back.webp", &cut(&sun, &pts))?;
    w2("slab_home_shadow.webp", &{
        let mut c = Canvas::new(250, 29);
        fill_poly(
            &mut c,
            &[(9.0, 0.0), (250.0, 0.0), (241.0, 29.0), (0.0, 29.0)],
            INK,
        );
        c
    })?;

    // select: purple, two sun-yellow sides
    let mut night = Canvas::new(640, 360);
    night.vgrad(0, 0, 640, 360, PURPLE, INDIGO);
    w2("night.webp", &night)?;
    let sun = halftone(230, 360, YELLOW, ORANGE, [232, 70, 0, 255]);
    let left = cut(
        &sun,
        &[
            (0.0, 0.0),
            (60.0, 0.0),
            (226.0, 40.0),
            (150.0, 344.0),
            (0.0, 360.0),
        ],
    );
    w2("side_left.webp", &left)?;
    w2("side_right.webp", &left.flip_h())?;

    // the shade the title menu is read on
    let mut shade = Canvas::new(320, 8);
    for x in 0..320 {
        let t = 1.0 - x as f32 / 320.0;
        shade.rect(x, 0, 1, 8, [10, 8, 12, (215.0 * t.min(0.72) / 0.72) as u8]);
    }
    w2("shade.webp", &shade)?;

    // the INTERFACE card
    let mut p = Canvas::new(186, 103);
    p.blit(&wall, -30, -60);
    p.rect(0, 0, 186, 10, INK);
    p.rect(0, 93, 186, 10, INK);
    for y in 0..10 {
        for x in 0..186 {
            let t = 1.2 - x as f32 / 90.0;
            if t > 0.98 || (t > 0.0 && dotted(x, y, 5, t)) {
                p.put(x, y, RED);
                p.put(185 - x, 93 + y, RED);
            }
        }
    }
    let word = text(&small, "WUGEN", fontgen::BANK_PAPER);
    let word = thick_outline(&thick_outline(&word, 1, RED), 2, INK);
    p.blit(&word, 6, 14);
    for i in 0..3 {
        let s = if i == 0 {
            slab_lit(84, 12)
        } else {
            let mut s = Canvas::new(76, 11);
            fill_poly(
                &mut s,
                &[(4.0, 0.0), (76.0, 0.0), (72.0, 11.0), (0.0, 11.0)],
                INK,
            );
            s
        };
        p.blit(&s, 8, 46 + i * 15);
    }
    let sun = halftone(60, 74, YELLOW, ORANGE, [232, 70, 0, 255]);
    p.rect(114, 15, 66, 74, INK);
    p.rect(115, 16, 64, 72, WHITE);
    p.blit(
        &cut(&sun, &[(0.0, 0.0), (60.0, 0.0), (60.0, 68.0), (0.0, 68.0)]),
        117,
        18,
    );
    w2("preview.webp", &p)?;
    Ok(())
}

// ---------------------------------------------------------------- screens

/// The wall and the halftone, both running.
const WALL: &str = r#"[[node]]
kind = "image"
image = "ui/wall.webp"
w = "100%"
h = "100%"
tile = true
drift = [-0.9, 0.5]
"#;

const DOTS: &str = r#"
[[node]]
kind = "image"
image = "ui/halftone.webp"
w = "100%"
h = "100%"
tile = true
drift = [0.0, -0.5]
"#;

/// A flat colour over what is behind.
fn veil(c: [f32; 4]) -> String {
    format!("\n[[node]]\nkind = \"panel\"\nw = \"100%\"\nh = \"100%\"\ncolor = {c:?}\n")
}

/// Black and red bars sliding in at the top (`dock`) or the bottom.
fn bar(top: bool, h: i32) -> String {
    let (dock, y, flip, enter) = if top {
        ("top", 0, false, "up")
    } else {
        ("bottom", 720 - h, true, "down")
    };
    format!(
        "\n[[node]]\nkind = \"image\"\nimage = \"ui/banner.webp\"\ndock = \"{dock}\"\n\
         y = {y}\nw = \"100%\"\nh = {h}\nflip = {flip}\nenter = \"{enter}\"\nenter_time = 20\n"
    )
}

/// Backdrop of each screen in place of Ink's paper (`image` names it).
fn backdrop(image: &str) -> String {
    let pale = veil([0.95, 0.94, 0.9, 0.9]);
    match image {
        "home_bg" => format!(
            "{WALL}{DOTS}{}{}{}",
            r#"
# the featured fighter crosses the wall (one crossing per fighter)
[[node]]
kind = "image"
image = "{featured.art}"
y = 60
w = 470
h = 584
fit = "cover"
fit_y = 0.2
grey = true
outline = [1.0, 1.0, 1.0, 1.0]
outline_w = 10
pass = 300
visible = "featured.present"

[[node]]
kind = "image"
dock = "left"
image = "ui/shade.webp"
w = 860
h = "100%"
"#,
            bar(true, 44),
            r#"
[[node]]
kind = "particles"
w = "100%"
h = "100%"
count = 46
speed = 1.6
size = 7
color = [1.0, 0.86, 0.08, 0.9]
color2 = [0.88, 0.13, 0.13, 0.9]
"#
        ),
        "sel_bg" => format!(
            r#"[[node]]
kind = "image"
image = "ui/night.webp"
w = "100%"
h = "100%"

[[node]]
kind = "image"
image = "ui/wall.webp"
w = "100%"
h = "100%"
tile = true
drift = [-0.6, 0.35]
alpha = 0.13
{DOTS}
[[node]]
kind = "image"
dock = "left"
image = "ui/side_left.webp"
w = 460
h = 720
enter = "left"
enter_time = 16

[[node]]
kind = "image"
dock = "right"
image = "ui/side_right.webp"
x = 820
w = 460
h = 720
enter = "right"
enter_time = 16
"#
        ),
        "vs_bg" => format!(
            "{}{}\n{}",
            WALL.replace("-0.9, 0.5", "-3.0, 1.6"),
            veil([0.05, 0.03, 0.07, 0.62]),
            r#"[[node]]
kind = "image"
fit = "cover"
image = "ui/vs_bg.webp"
w = "100%"
h = "100%"
alpha = 0.55
"#
        ),
        "result_bg" => format!("{WALL}{}{DOTS}", veil([1.0, 0.86, 0.08, 0.8])),
        _ => format!("{WALL}{DOTS}{pale}"),
    }
}

/// An Ink screen in this theme's look.
fn restyle(name: &str, ink: &str) -> String {
    let mut s = ink.replace("Shonen Ink theme", "Beyond theme");
    for image in ["home_bg", "sel_bg", "vs_bg", "result_bg", "paper"] {
        let old = format!(
            "[[node]]\nkind = \"image\"\nfit = \"cover\"\nimage = \"ui/{image}.webp\"\n\
             w = \"100%\"\nh = \"100%\"\n"
        );
        s = s.replacen(&old, &backdrop(image), 1);
    }
    // the pause menu opens over the fight: no curtain
    if !matches!(name, "pause.toml" | "debug.toml") {
        s = s.replacen("exit_time = 8\n", "", 1);
        let first = "\n[[node]]\n";
        let curtain = "exit_time = 14\nwipe = \"ui/curtain.webp\"\n";
        s = s.replacen(first, &format!("{curtain}{first}"), 1);
    }
    match name {
        "title.toml" => {
            // the logo breathes; what Ink prints on paper is read on the shade
            s = s.replacen(
                "angle = -3\nenter = \"down\"",
                "angle = -3\npulse = [0.018, 150]\nenter = \"down\"",
                1,
            );
            for text in ["{arenas.counts}", "{item.desc}"] {
                s = rebank(&s, text, 9, "bank = 11");
            }
            s = rebank(&s, "@title.press_to_try", 10, "bank = 9");
        }
        // dark type on the purple gets a black label
        "select.toml" | "stages.toml" => {
            const LABEL: &str = "bank = 11\ncolor = [0.07, 0.07, 0.07, 1.0]\npad = 6";
            for text in [
                "{roster_line}",
                "@select.page_page_count",
                "@select.sides_may_use_different_modes",
                "@select.pick  ",
                "@common.back",
                "{pos}",
                "@stages.stage  ",
                "{go}  ",
                "@stages.back_to_fighters",
            ] {
                s = rebank(&s, text, 9, LABEL);
            }
        }
        "vs.toml" => {
            let burst = "image = \"ui/vs_burst.webp\"\n";
            s = s.replacen(burst, &format!("{burst}pulse = [0.07, 26]\n"), 1);
            for sfx in ["sfx_dododo", "sfx_gogogo"] {
                let i = format!("image = \"ui/{sfx}.webp\"\n");
                s = s.replacen(&i, &format!("{i}pulse = [0.05, 18]\n"), 1);
            }
        }
        _ => {}
    }
    s
}

/// The text node showing `text`, with `new` in place of its `bank = <old>`.
fn rebank(s: &str, text: &str, old: i32, new: &str) -> String {
    let Some(at) = s.find(&format!("text = \"{text}\"\n")) else {
        return s.to_string();
    };
    let (head, tail) = s.split_at(at);
    // (not past the node's own keys)
    let end = tail.find("[[").unwrap_or(tail.len());
    let (node, rest) = tail.split_at(end);
    let node = node.replacen(&format!("bank = {old}\n"), &format!("{new}\n"), 1);
    format!("{head}{node}{rest}")
}

const README: &str = "# Beyond theme\n\n\
Generated by `rugen ui-gen --theme beyond` (`crates/app/src/beyondgen.rs`): do not edit by\n\
hand. The Ink theme with a running wall of manga panels, halftone, banners, the player's\n\
fighters crossing the title and a star-shaped curtain. Select it in OPTIONS > INTERFACE or\n\
with `[video] theme = \"beyond\"` in rugen.toml.\n";

/// Generate the theme into `out` (usually `motif/themes/beyond`).
pub fn generate(flat: &Path, out: &Path, fallback_ttf: Option<&[u8]>) -> anyhow::Result<()> {
    crate::inkgen::generate(flat, out, fallback_ttf)?;
    let ui = out.join("ui");
    let ttf = fontgen::role_ttf(flat, &fontgen::roles()[0], fallback_ttf)?;
    assets(&ui, &ttf)?;
    for e in std::fs::read_dir(&ui)? {
        let path = e?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if name.ends_with(".toml") {
            let ink = std::fs::read_to_string(&path)?;
            std::fs::write(&path, restyle(&name, &ink))?;
        }
    }
    std::fs::write(out.join("README.md"), README)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every screen parses, has lost Ink's paper and moves.
    #[test]
    fn every_screen_takes_the_look() {
        let ink = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes/ink/ui");
        for e in std::fs::read_dir(ink).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_none_or(|e| e != "toml") {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let s = restyle(&name, &std::fs::read_to_string(&path).unwrap());
            rugen_ui::ScreenDef::parse(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
            if !matches!(name.as_str(), "pause.toml" | "debug.toml") {
                assert!(s.contains("wipe = "), "{name}: no curtain");
                assert!(s.contains("drift = "), "{name}: nothing moves");
            }
        }
    }
}
