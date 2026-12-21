//! Touch screens: the on-screen pad of a fight and the gestures of the menus.
//!
//! * Fights (and every screen only buttons drive) show a pad: an eight-way
//!   stick on the left, `A B C` / `X Y Z` on the right, `S`, `TAG` and
//!   `START`. It is one more device of player 1 ([`PadKind::Touch`]), so the
//!   simulation, replays and netplay see ordinary [`Buttons`] bits.
//! * Menus take a tap as a click and a drag as a wheel turn, through the same
//!   path as the mouse, plus a BACK button (IMPORT on the title).
//!
//! Positions are window pixels, y down. On with Android, or with
//! `RUGEN_TOUCH=1` on a desktop (touch laptops, the harness).
//!
//! [`PadKind::Touch`]: crate::input::PadKind::Touch
//! [`Buttons`]: rugen_sim::Buttons

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use rugen_render::{Camera, Draw, Renderer, TextureId};

use crate::config::TouchCfg;

/// The touch controls are part of this run.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(target_os = "android")
        || *ON.get_or_init(|| std::env::var("RUGEN_TOUCH").is_ok_and(|v| v.trim() == "1"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// One finger's event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    pub id: u64,
    pub phase: Phase,
    pub x: f32,
    pub y: f32,
}

/// A round control on the glass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

impl Disc {
    fn dist(&self, x: f32, y: f32) -> f32 {
        libm::hypotf(x - self.x, y - self.y)
    }
}

/// Buttons of the pad: slot (order u d l r a b c x y z s start tag) and label.
const BUTTONS: [(usize, &str); 9] = [
    (4, "A"),
    (5, "B"),
    (6, "C"),
    (7, "X"),
    (8, "Y"),
    (9, "Z"),
    (10, "S"),
    (11, "START"),
    (12, "TAG"),
];

/// A finger counts for a button up to this many radii from its centre:
/// neighbours overlap, so one thumb between A and B presses both.
const REACH: f32 = 1.25;
/// Stick travel (in radii) before a direction is held.
const STICK_DEAD: f32 = 0.25;

/// Where the pad's controls sit in a `w x h` window.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub stick: Disc,
    pub buttons: [Disc; BUTTONS.len()],
    w: f32,
    h: f32,
}

impl Layout {
    pub fn new(w: f32, h: f32, scale: f32) -> Self {
        // a tall window (a tablet, a folded phone) sizes by its width
        let u = h.min(w * 0.5625) * scale.clamp(0.6, 1.5);
        let at = |x: f32, y: f32, r: f32| Disc {
            x: x * u,
            y: y * u,
            r: r * u,
        };
        // the cluster measures from the bottom right corner, its rows rise
        // towards the thumb's base
        let right = |x: f32, y: f32, r: f32| {
            let d = at(x, y, r);
            Disc {
                x: w - d.x,
                y: h - d.y,
                r: d.r,
            }
        };
        let stick = at(0.29, 0.28, 0.19);
        Self {
            stick: Disc {
                y: h - stick.y,
                ..stick
            },
            buttons: [
                right(0.51, 0.14, 0.078),
                right(0.335, 0.175, 0.078),
                right(0.16, 0.21, 0.078),
                right(0.54, 0.315, 0.078),
                right(0.365, 0.35, 0.078),
                right(0.19, 0.385, 0.078),
                right(0.69, 0.21, 0.058),
                Disc {
                    x: w / 2.0,
                    ..right(0.0, 0.075, 0.055)
                },
                right(0.095, 0.54, 0.058),
            ],
            w,
            h,
        }
    }

    /// The direction bits (up, down, left, right) of a finger on the stick.
    fn stick_bits(&self, x: f32, y: f32) -> u16 {
        let (dx, dy) = (x - self.stick.x, y - self.stick.y);
        if self.stick.dist(x, y) < self.stick.r * STICK_DEAD {
            return 0;
        }
        // eight equal sectors: an axis counts past tan(22.5 deg) of the other
        const T: f32 = 0.414_213_56;
        let mut b = 0;
        if dy.abs() > dx.abs() * T {
            b |= if dy < 0.0 { 1 } else { 2 };
        }
        if dx.abs() > dy.abs() * T {
            b |= if dx < 0.0 { 4 } else { 8 };
        }
        b
    }

    fn button_bits(&self, x: f32, y: f32) -> u16 {
        let mut b = 0;
        for (d, (slot, _)) in self.buttons.iter().zip(BUTTONS) {
            if d.dist(x, y) <= d.r * REACH {
                b |= 1 << slot;
            }
        }
        b
    }

    /// The lower left of the glass belongs to the stick.
    fn stick_area(&self, x: f32, y: f32) -> bool {
        self.button_bits(x, y) == 0 && x < self.w * 0.42 && y > self.h * 0.3
    }
}

#[derive(Clone, Copy, Debug)]
struct Held {
    id: u64,
    stick: bool,
    x: f32,
    y: f32,
}

/// Fingers on the on-screen pad. A finger keeps the half it came down on
/// (stick or buttons) and may slide there: rolls and dashes need no lifting.
#[derive(Clone, Debug, Default)]
pub struct Pad {
    fingers: Vec<Held>,
}

impl Pad {
    pub fn event(&mut self, f: Finger, l: &Layout) {
        match f.phase {
            Phase::Down => {
                self.fingers.retain(|h| h.id != f.id);
                self.fingers.push(Held {
                    id: f.id,
                    stick: l.stick_area(f.x, f.y),
                    x: f.x,
                    y: f.y,
                });
            }
            Phase::Move => {
                if let Some(h) = self.fingers.iter_mut().find(|h| h.id == f.id) {
                    (h.x, h.y) = (f.x, f.y);
                }
            }
            Phase::Up | Phase::Cancel => self.fingers.retain(|h| h.id != f.id),
        }
    }

    /// Raw mask of everything held (bits as in `input::InputState`).
    pub fn mask(&self, l: &Layout) -> u16 {
        self.fingers.iter().fold(0, |b, h| {
            b | if h.stick {
                l.stick_bits(h.x, h.y)
            } else {
                l.button_bits(h.x, h.y)
            }
        })
    }

    /// Where the stick's knob is drawn: under the finger, within its rim.
    fn knob(&self, l: &Layout) -> (f32, f32) {
        let s = l.stick;
        let Some(h) = self.fingers.iter().find(|h| h.stick) else {
            return (s.x, s.y);
        };
        let k = (s.r * 0.6 / s.dist(h.x, h.y).max(1.0)).min(1.0);
        (s.x + (h.x - s.x) * k, s.y + (h.y - s.y) * k)
    }
}

/// What a finger does in a menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuAct {
    Hover(f32, f32),
    Click(f32, f32),
    /// Wheel lines (a drag down scrolls back, as a wheel turned up).
    Wheel(f32),
    Back,
    Import,
}

/// Share of the window height a finger travels before a tap is a drag.
const DRAG: f32 = 0.03;
/// Share of the window height per wheel line (the menus scroll 48 of their
/// 720 units a line, so the list follows the finger).
const LINE: f32 = 48.0 / 720.0;

/// The finger driving a menu.
#[derive(Clone, Copy, Debug)]
struct Drag {
    id: u64,
    /// Where it came down.
    from: (f32, f32),
    /// Where the last wheel line was counted.
    last: (f32, f32),
}

/// One finger drives a menu; the others wait until it lifts.
#[derive(Clone, Debug, Default)]
pub struct Gesture {
    finger: Option<Drag>,
    dragging: bool,
    /// The own button it came down on (drawn pressed, acts on release).
    corner: Option<MenuAct>,
}

/// Which menu shows: their free spots differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Title,
    Select,
    Stages,
    Pause,
    Other,
}

/// The menus' own button in a `w x h` window: BACK, or IMPORT on the title
/// (which has EXIT in its list). It sits where the screens of the bundled
/// themes are empty: between the title's list and its cards, beside the pause
/// menu's heading, else in the header right of the middle.
pub fn corner(w: f32, h: f32, menu: Menu) -> (MenuAct, Disc) {
    let u = h.min(w * 0.5625);
    let (act, x, y) = match menu {
        Menu::Title => (MenuAct::Import, 0.455 * w, h / 2.0 + 0.29 * u),
        // the footer, left of the key hints: under the VS is CONFIRM
        Menu::Select => (MenuAct::Back, 0.328 * w, h / 2.0 + 0.444 * u),
        // the footer, left of the hints
        Menu::Stages => (MenuAct::Back, 0.43 * w, h / 2.0 + 0.43 * u),
        Menu::Pause => (MenuAct::Back, 0.27 * w, 0.085 * u),
        Menu::Other => (MenuAct::Back, w / 2.0 + 0.444 * u, 0.062 * u),
    };
    let r = 0.052 * u;
    (act, Disc { x, y, r })
}

impl Gesture {
    pub fn event(&mut self, f: Finger, w: f32, h: f32, menu: Menu) -> Vec<MenuAct> {
        let (act, d) = corner(w, h, menu);
        let hit = |x: f32, y: f32| (d.dist(x, y) <= d.r * REACH).then_some(act);
        let mut out = Vec::new();
        match f.phase {
            Phase::Down if self.finger.is_none() => {
                self.finger = Some(Drag {
                    id: f.id,
                    from: (f.x, f.y),
                    last: (f.x, f.y),
                });
                self.dragging = false;
                self.corner = hit(f.x, f.y);
                if self.corner.is_none() {
                    out.push(MenuAct::Hover(f.x, f.y));
                }
            }
            Phase::Down => {}
            Phase::Move => {
                let Some(t) = self.finger.as_mut().filter(|t| t.id == f.id) else {
                    return out;
                };
                if self.corner.is_some() {
                    return out;
                }
                let far = libm::hypotf(f.x - t.from.0, f.y - t.from.1) > DRAG * h;
                self.dragging |= far;
                if self.dragging {
                    // the stronger axis scrolls: lists up and down, the
                    // stage strip sideways
                    let (dx, dy) = (f.x - t.last.0, f.y - t.last.1);
                    let d = if dy.abs() >= dx.abs() { dy } else { dx };
                    let lines = (d / (LINE * h)) as i32;
                    if lines != 0 {
                        t.last = (f.x, f.y);
                        out.push(MenuAct::Wheel(lines as f32));
                    }
                }
            }
            Phase::Up | Phase::Cancel => {
                if self.finger.is_none_or(|t| t.id != f.id) {
                    return out;
                }
                self.finger = None;
                let corner = self.corner.take();
                if f.phase == Phase::Cancel {
                    return out;
                }
                match corner {
                    Some(a) => out.extend(hit(f.x, f.y).filter(|b| *b == a)),
                    None if !self.dragging => out.push(MenuAct::Click(f.x, f.y)),
                    None => {}
                }
            }
        }
        out
    }
}

/// Textures of the controls, made on first use.
struct Art {
    disc: TextureId,
    labels: Vec<(&'static str, TextureId, (u32, u32))>,
}

/// Everything the shell keeps about the glass.
#[derive(Default)]
pub struct Touch {
    pub pad: Pad,
    pub gesture: Gesture,
    art: Option<Art>,
}

impl Touch {
    /// Forget the fingers (another kind of screen, the focus went away).
    pub fn release(&mut self) {
        self.pad = Pad::default();
        self.gesture = Gesture::default();
    }

    fn art(&mut self, r: &mut Renderer) -> &Art {
        self.art.get_or_insert_with(|| {
            let disc = r.add_rgba(DISC, DISC, &disc_image());
            let labels = BUTTONS
                .iter()
                .map(|(_, l)| *l)
                .chain(["<", "+"])
                .map(|l| {
                    let (w, h, px) = label_image(l);
                    (l, r.add_rgba(w, h, &px), (w, h))
                })
                .collect();
            Art { disc, labels }
        })
    }

    /// Draw the fight pad over the frame queued for `cam`.
    pub fn draw_pad(&mut self, r: &mut Renderer, cam: &Camera, cfg: &TouchCfg) {
        let (w, h) = r.size();
        let l = Layout::new(w as f32, h as f32, cfg.scale);
        let mask = self.pad.mask(&l);
        let knob = self.pad.knob(&l);
        let a = cfg.opacity.clamp(0.1, 1.0);
        let art = self.art(r);
        disc(r, cam, art, l.stick, a * 0.6, "");
        let on = if mask & 15 != 0 { 1.5 } else { 1.0 };
        let k = Disc {
            x: knob.0,
            y: knob.1,
            r: l.stick.r * 0.45,
        };
        disc(r, cam, art, k, a * on, "");
        for (d, (slot, label)) in l.buttons.iter().zip(BUTTONS) {
            let on = if mask & (1 << slot) != 0 { 1.8 } else { 1.0 };
            disc(r, cam, art, *d, a * on, label);
        }
    }

    /// Draw the menus' own button.
    pub fn draw_corner(&mut self, r: &mut Renderer, cam: &Camera, menu: Menu) {
        let (w, h) = r.size();
        let (act, d) = corner(w as f32, h as f32, menu);
        let a = if self.gesture.corner == Some(act) {
            1.0
        } else {
            0.8
        };
        let art = self.art(r);
        disc(
            r,
            cam,
            art,
            d,
            a,
            if act == MenuAct::Import { "+" } else { "<" },
        );
    }
}

/// One control: a dark disc with a light rim and its label, placed in window
/// pixels whatever view `cam` shows.
fn disc(r: &mut Renderer, cam: &Camera, art: &Art, d: Disc, alpha: f32, label: &str) {
    let alpha = alpha.min(1.0);
    let (w, h) = r.size();
    let view = [cam.screen[0] / cam.zoom, cam.screen[1] / cam.zoom];
    let px = [view[0] / w as f32, view[1] / h as f32];
    let pos = [
        cam.center[0] - view[0] / 2.0 + d.x * px[0],
        cam.center[1] - view[1] / 2.0 + d.y * px[1],
    ];
    let mut put = |tex, (tw, th): (u32, u32), k: f32| {
        let mut q = Draw::new(tex, None, pos, [tw as f32 / 2.0, th as f32 / 2.0]);
        q.scale = [k * px[0], k * px[1]];
        q.color = [1.0, 1.0, 1.0, alpha];
        r.draw(q);
    };
    put(art.disc, (DISC, DISC), d.r * 2.0 / DISC as f32);
    if let Some((_, tex, size)) = art.labels.iter().find(|(l, _, _)| *l == label) {
        // the height of one letter, or whatever fits a word inside the rim
        let k = (d.r * 1.15 / size.1 as f32).min(d.r * 1.5 / size.0 as f32);
        put(*tex, *size, k);
    }
}

/// Side of the disc texture.
const DISC: u32 = 256;

fn disc_image() -> Vec<u8> {
    let c = DISC as f32 / 2.0;
    let mut px = Vec::with_capacity((DISC * DISC * 4) as usize);
    for y in 0..DISC {
        for x in 0..DISC {
            let d = libm::hypotf(x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let edge = (c - 1.0 - d).clamp(0.0, 1.0);
            // 0 in the body, 1 in the rim
            let rim = (d - c * 0.92).clamp(0.0, 1.0);
            let light = (20.0 + 235.0 * rim) as u8;
            let a = (edge * (0.55 + 0.45 * rim) * 255.0) as u8;
            px.extend_from_slice(&[light, light, light, a]);
        }
    }
    px
}

/// `text` in white on transparent, cropped to its ink.
fn label_image(text: &str) -> (u32, u32, Vec<u8>) {
    const FONT: &[u8] = include_bytes!("../../../motif/font/src/PixelifySans-Regular.ttf");
    let font = FontRef::try_from_slice(FONT).expect("the bundled font parses");
    let scale = PxScale::from(160.0);
    let scaled = font.as_scaled(scale);
    let mut x = 0.0;
    let mut glyphs = Vec::new();
    for c in text.chars() {
        let id = font.glyph_id(c);
        let g = id.with_scale_and_position(scale, ab_glyph::point(x, scaled.ascent()));
        x += scaled.h_advance(id);
        glyphs.extend(font.outline_glyph(g));
    }
    let Some(b) = glyphs
        .iter()
        .map(|g| g.px_bounds())
        .reduce(|a, b| ab_glyph::Rect {
            min: ab_glyph::point(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            max: ab_glyph::point(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        })
    else {
        return (1, 1, vec![0; 4]);
    };
    let (w, h) = (b.width() as u32 + 1, b.height() as u32 + 1);
    let mut px = [255, 255, 255, 0].repeat((w * h) as usize);
    for g in &glyphs {
        let o = g.px_bounds().min;
        let (ox, oy) = ((o.x - b.min.x) as u32, (o.y - b.min.y) as u32);
        g.draw(|gx, gy, v| {
            let (px_x, px_y) = (gx + ox, gy + oy);
            if px_x < w && px_y < h {
                let a = &mut px[((px_y * w + px_x) * 4 + 3) as usize];
                *a = (*a).max((v * 255.0) as u8);
            }
        });
    }
    (w, h, px)
}

/// Harness: `RUGEN_HARNESS_TOUCH=90:down:0:640:360,95:up:0:640:360` plays
/// fingers at those ticks (`tick:phase:finger:x:y`, window pixels).
pub fn harness() -> &'static [(u32, Finger)] {
    static V: std::sync::OnceLock<Vec<(u32, Finger)>> = std::sync::OnceLock::new();
    V.get_or_init(|| parse_script(&std::env::var("RUGEN_HARNESS_TOUCH").unwrap_or_default()))
}

fn parse_script(s: &str) -> Vec<(u32, Finger)> {
    s.split(',')
        .filter_map(|e| {
            let mut p = e.trim().split(':');
            let tick = p.next()?.parse().ok()?;
            let phase = match p.next()? {
                "down" => Phase::Down,
                "move" => Phase::Move,
                "up" => Phase::Up,
                _ => return None,
            };
            Some((
                tick,
                Finger {
                    id: p.next()?.parse().ok()?,
                    phase,
                    x: p.next()?.parse().ok()?,
                    y: p.next()?.parse().ok()?,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 2400.0;
    const H: f32 = 1080.0;

    fn f(id: u64, phase: Phase, x: f32, y: f32) -> Finger {
        Finger { id, phase, x, y }
    }

    /// Every control is on the glass and presses exactly its own button, on
    /// phones, tablets and at every size the config allows.
    #[test]
    fn each_button_presses_itself() {
        for (w, h) in [(W, H), (1280.0, 720.0), (2560.0, 1600.0), (2176.0, 1812.0)] {
            for scale in [0.6, 1.0] {
                let l = Layout::new(w, h, scale);
                for (d, (slot, name)) in l.buttons.iter().zip(BUTTONS) {
                    assert!(d.x - d.r >= 0.0 && d.x + d.r <= w, "{name} {w}x{h}");
                    assert!(d.y - d.r >= 0.0 && d.y + d.r <= h, "{name} {w}x{h}");
                    let mut p = Pad::default();
                    p.event(f(1, Phase::Down, d.x, d.y), &l);
                    assert_eq!(p.mask(&l), 1 << slot, "{name} {w}x{h} x{scale}");
                }
                let s = l.stick;
                assert!(s.x - s.r >= 0.0 && s.y + s.r <= h);
            }
        }
    }

    #[test]
    fn the_stick_has_eight_ways() {
        let l = Layout::new(W, H, 1.0);
        let r = l.stick.r * 0.8;
        for (deg, want) in [
            (0.0_f32, 8),
            (45.0, 1 | 8),
            (90.0, 1),
            (135.0, 1 | 4),
            (180.0, 4),
            (225.0, 2 | 4),
            (270.0, 2),
            (315.0, 2 | 8),
        ] {
            let a = deg.to_radians();
            let (x, y) = (l.stick.x + libm::cosf(a) * r, l.stick.y - libm::sinf(a) * r);
            let mut p = Pad::default();
            p.event(f(1, Phase::Down, x, y), &l);
            assert_eq!(p.mask(&l), want, "{deg} degrees");
        }
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, l.stick.x, l.stick.y), &l);
        assert_eq!(p.mask(&l), 0, "the middle is neutral");
    }

    /// Stick and buttons at once, a slide from A over both to B, and a
    /// lifted finger only releases its own part.
    #[test]
    fn fingers_are_independent_and_slide() {
        let l = Layout::new(W, H, 1.0);
        let (a, b) = (l.buttons[0], l.buttons[1]);
        let mut p = Pad::default();
        p.event(f(7, Phase::Down, l.stick.x + l.stick.r, l.stick.y), &l);
        p.event(f(9, Phase::Down, a.x, a.y), &l);
        assert_eq!(p.mask(&l), 8 | 1 << 4);
        p.event(f(9, Phase::Move, (a.x + b.x) / 2.0, (a.y + b.y) / 2.0), &l);
        assert_eq!(p.mask(&l), 8 | 1 << 4 | 1 << 5, "between A and B");
        p.event(f(9, Phase::Move, b.x, b.y), &l);
        assert_eq!(p.mask(&l), 8 | 1 << 5);
        p.event(f(7, Phase::Up, 0.0, 0.0), &l);
        assert_eq!(p.mask(&l), 1 << 5);
        p.event(f(9, Phase::Cancel, 0.0, 0.0), &l);
        assert_eq!(p.mask(&l), 0);
        p.event(f(3, Phase::Move, a.x, a.y), &l);
        assert_eq!(p.mask(&l), 0, "a finger that never came down");
    }

    #[test]
    fn taps_click_and_drags_scroll() {
        let mut g = Gesture::default();
        let at = |phase, x, y| f(0, phase, x, y);
        assert_eq!(
            g.event(at(Phase::Down, 900.0, 500.0), W, H, Menu::Other),
            [MenuAct::Hover(900.0, 500.0)]
        );
        assert!(
            g.event(at(Phase::Move, 905.0, 504.0), W, H, Menu::Other)
                .is_empty()
        );
        assert!(
            g.event(f(1, Phase::Down, 10.0, 900.0), W, H, Menu::Other)
                .is_empty()
        );
        assert_eq!(
            g.event(at(Phase::Up, 905.0, 504.0), W, H, Menu::Other),
            [MenuAct::Click(905.0, 504.0)]
        );
        // two lines up, then no click
        g.event(at(Phase::Down, 900.0, 800.0), W, H, Menu::Other);
        assert_eq!(
            g.event(
                at(Phase::Move, 900.0, 800.0 - 2.5 * LINE * H),
                W,
                H,
                Menu::Other
            ),
            [MenuAct::Wheel(-2.0)]
        );
        assert!(
            g.event(at(Phase::Up, 900.0, 600.0), W, H, Menu::Other)
                .is_empty()
        );
    }

    #[test]
    fn own_buttons_act_on_release() {
        let back = corner(W, H, Menu::Other).1;
        let import = corner(W, H, Menu::Title).1;
        let mut g = Gesture::default();
        assert!(
            g.event(f(0, Phase::Down, back.x, back.y), W, H, Menu::Other)
                .is_empty()
        );
        assert_eq!(
            g.event(f(0, Phase::Up, back.x, back.y), W, H, Menu::Other),
            [MenuAct::Back]
        );
        g.event(f(0, Phase::Down, back.x, back.y), W, H, Menu::Other);
        assert!(
            g.event(f(0, Phase::Up, 10.0, 900.0), W, H, Menu::Other)
                .is_empty(),
            "slid off"
        );
        g.event(f(0, Phase::Down, import.x, import.y), W, H, Menu::Title);
        assert_eq!(
            g.event(f(0, Phase::Up, import.x, import.y), W, H, Menu::Title),
            [MenuAct::Import]
        );
        // no IMPORT outside the title: a plain tap
        g.event(f(0, Phase::Down, import.x, import.y), W, H, Menu::Other);
        assert_eq!(
            g.event(f(0, Phase::Up, import.x, import.y), W, H, Menu::Other),
            [MenuAct::Click(import.x, import.y)]
        );
    }

    #[test]
    fn labels_have_ink_and_scripts_parse() {
        for (_, l) in BUTTONS {
            let (w, h, px) = label_image(l);
            assert_eq!(px.len(), (w * h * 4) as usize);
            assert!(px.chunks_exact(4).any(|p| p[3] > 200), "{l}");
        }
        assert_eq!(
            parse_script("90:down:0:640:360, 95:up:0:640:360,junk"),
            [
                (90, f(0, Phase::Down, 640.0, 360.0)),
                (95, f(0, Phase::Up, 640.0, 360.0))
            ]
        );
    }
}
