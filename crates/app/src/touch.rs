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
//! The controls are grey discs with pixel letters. A theme gives them its own
//! look with a `pad.toml` ([`Skin`]); where they are and how strongly they
//! show stays the player's choice.
//!
//! [`PadKind::Touch`]: crate::input::PadKind::Touch
//! [`Buttons`]: rugen_sim::Buttons

use std::path::Path;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use rugen_render::{Camera, Draw, Effect, Frame, Fx, Light, Renderer, Shape, TextureId};

use crate::config::{TouchCfg, TouchMacro, TouchPlace};
use crate::lang::t;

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
pub(crate) const BUTTONS: [(usize, &str); 9] = [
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
/// An arena's: two taps run, and a thumb that never lifts seldom comes all
/// the way back between them.
const ARENA_DEAD: f32 = 0.36;

/// Radius of a macro's button at size 1 (of the pad's unit).
const MACRO_R: f32 = 0.07;
/// Macros a pad holds.
pub const MAX_MACROS: usize = 12;
/// Steps a macro holds.
pub const MAX_STEPS: usize = 8;

/// The buttons of a Free Arena and an Arena Brawl ([`rugen_sim::pad`]):
/// what they press (bits as `Buttons`), their words, and where they sit from
/// the bottom right corner (of the pad's unit).
const ARENA: [(u16, &str, [f32; 3]); 9] = [
    (1 << 4, "special.hit", [0.17, 0.19, 0.125]),
    (1 << 7, "special.dash", [0.44, 0.105, 0.08]),
    (1 << 8, "special.guard", [0.63, 0.105, 0.075]),
    (1 << 12, "special.jump", [0.095, 0.415, 0.085]),
    (1 << 5, "1", [0.565, 0.29, 0.082]),
    (1 << 6, "2", [0.385, 0.315, 0.082]),
    (1 << 9, "3", [0.285, 0.485, 0.082]),
    (1 << 10, "ULT", [0.485, 0.5, 0.095]),
    // (guard and ultimate; far enough from the others that a finger left on
    // it presses none of them once it is gone)
    (1 << 8 | 1 << 10, "special.form", [0.13, 0.68, 0.1]),
];
/// Where its moves begin, the ultimate, and the other form, which is there
/// only while the fighter is ready for it.
const ARENA_SKILLS: usize = 4;
const ARENA_ULT: usize = 7;
const ARENA_FORM: usize = 8;
/// How much of itself a button gives up over a fighter.
const GIVE: f32 = 0.7;

/// The signs on an arena's buttons, by place in [`ARENA`]: shapes in a box
/// from -1 to 1, y down; one inside another is a hole.
type Sign = &'static [&'static [[f32; 2]]];
const FIST: Sign = &[
    &[[-0.86, -0.6], [-0.48, -0.6], [-0.48, 0.0], [-0.86, 0.0]],
    &[[-0.43, -0.74], [-0.05, -0.74], [-0.05, 0.0], [-0.43, 0.0]],
    &[[0.0, -0.74], [0.38, -0.74], [0.38, 0.0], [0.0, 0.0]],
    &[[0.43, -0.6], [0.8, -0.6], [0.8, 0.0], [0.43, 0.0]],
    &[[-0.86, 0.07], [0.42, 0.07], [0.42, 0.4], [-0.78, 0.4]],
    &[
        [0.49, 0.07],
        [0.8, 0.07],
        [0.8, 0.45],
        [0.55, 0.85],
        [-0.45, 0.85],
        [-0.68, 0.48],
        [0.49, 0.48],
    ],
];
const RUSH: Sign = &[
    &[
        [0.0, -0.7],
        [0.36, -0.7],
        [0.95, 0.0],
        [0.36, 0.7],
        [0.0, 0.7],
        [0.56, 0.0],
    ],
    &[
        [-0.75, -0.7],
        [-0.39, -0.7],
        [0.2, 0.0],
        [-0.39, 0.7],
        [-0.75, 0.7],
        [-0.19, 0.0],
    ],
];
const SHIELD: Sign = &[
    &[
        [0.0, -0.92],
        [0.76, -0.62],
        [0.76, 0.05],
        [0.46, 0.56],
        [0.0, 0.92],
        [-0.46, 0.56],
        [-0.76, 0.05],
        [-0.76, -0.62],
    ],
    &[
        [0.0, -0.64],
        [0.0, 0.62],
        [-0.29, 0.38],
        [-0.52, 0.0],
        [-0.52, -0.44],
    ],
];
const LEAP: Sign = &[
    &[
        [0.0, -0.9],
        [0.74, -0.16],
        [0.74, 0.24],
        [0.0, -0.46],
        [-0.74, 0.24],
        [-0.74, -0.16],
    ],
    &[
        [0.0, -0.22],
        [0.74, 0.52],
        [0.74, 0.92],
        [0.0, 0.22],
        [-0.74, 0.92],
        [-0.74, 0.52],
    ],
];
const BOLT: Sign = &[&[
    [0.3, -0.96],
    [-0.62, 0.14],
    [-0.08, 0.14],
    [-0.3, 0.96],
    [0.62, -0.22],
    [0.08, -0.22],
]];
const SIGNS: [Option<Sign>; ARENA.len()] = [
    Some(FIST),
    Some(RUSH),
    Some(SHIELD),
    Some(LEAP),
    None,
    None,
    None,
    None,
    Some(BOLT),
];

/// The names of a macro's buttons, by slot. Directions are relative (slot 2
/// is back, 3 forward); START only pauses, so no macro has it.
const NAMES: [(usize, &str, &str); 12] = [
    (0, "up", "\u{2191}"),
    (1, "down", "\u{2193}"),
    (2, "back", "\u{2190}"),
    (3, "forward", "\u{2192}"),
    (4, "a", "A"),
    (5, "b", "B"),
    (6, "c", "C"),
    (7, "x", "X"),
    (8, "y", "Y"),
    (9, "z", "Z"),
    (10, "s", "S"),
    (12, "tag", "TAG"),
];

/// `"forward+s"` as relative button bits; unknown names are skipped.
pub fn parse_step(s: &str) -> u16 {
    s.split('+').fold(0, |b, n| {
        let n = n.trim();
        b | NAMES
            .iter()
            .find(|(_, name, _)| name.eq_ignore_ascii_case(n))
            .map_or(0, |(slot, _, _)| 1 << slot)
    })
}

pub fn step_name(bits: u16) -> String {
    names(bits, |(_, name, _)| name).join("+")
}

/// A step as the glass shows it: `\u{2193}\u{2192}A`, `B+Z`.
pub fn step_label(bits: u16) -> String {
    let arrows = names(bits & 15, |(_, _, l)| l).concat();
    arrows + &names(bits & !15, |(_, _, l)| l).join("+")
}

fn names(
    bits: u16,
    f: impl Fn(&(usize, &'static str, &'static str)) -> &'static str,
) -> Vec<&'static str> {
    NAMES
        .iter()
        .filter(|(slot, _, _)| bits & (1 << slot) != 0)
        .map(f)
        .collect()
}

/// The steps of a macro that press something.
pub fn macro_steps(m: &TouchMacro) -> Vec<u16> {
    let steps = m.steps.iter().map(|s| parse_step(s));
    steps.filter(|b| *b != 0).take(MAX_STEPS).collect()
}

/// What a macro's button says, over two lines when it is long.
pub fn macro_label(m: &TouchMacro) -> String {
    let steps: Vec<String> = macro_steps(m).into_iter().map(step_label).collect();
    let one = steps.join(" ");
    if one.chars().count() <= 5 || steps.len() < 2 {
        return one;
    }
    let half = steps.len().div_ceil(2);
    format!("{}\n{}", steps[..half].join(" "), steps[half..].join(" "))
}

/// Ticks a step is held, and let go of where the next one presses again
/// something it holds.
const STEP_TICKS: usize = 3;
const GAP_TICKS: usize = 2;

/// A macro tick by tick (relative bits).
fn timeline(steps: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for (i, &s) in steps.iter().enumerate() {
        out.extend([s; STEP_TICKS]);
        let Some(&next) = steps.get(i + 1) else {
            break;
        };
        if next == s {
            out.extend([0; GAP_TICKS]);
        } else if next & s & !15 != 0 {
            out.extend([s & !next | s & 15; GAP_TICKS]);
        }
    }
    out
}

/// Relative bits as the fighter's buttons.
fn absolute(bits: u16, right: bool) -> u16 {
    if right {
        return bits;
    }
    bits & !0b1100 | (bits & 0b0100) << 1 | (bits & 0b1000) >> 1
}

/// A macro being played: it runs to its end after a short tap, and its last
/// step stays down as long as the finger does.
#[derive(Clone, Copy, Debug)]
struct Run {
    at: usize,
    tick: usize,
    /// Pressed again meanwhile: once more, after a tick of nothing.
    again: bool,
}

/// The macros under the fingers and the ones being played.
#[derive(Clone, Debug, Default)]
pub struct Macros {
    held: u32,
    runs: Vec<Run>,
}

impl Macros {
    /// The fingers hold these macros now (bit per macro).
    pub fn hold(&mut self, held: u32) {
        let new = held & !self.held;
        self.held = held;
        for at in (0..MAX_MACROS).filter(|i| new & (1 << i) != 0) {
            match self.runs.iter_mut().find(|r| r.at == at) {
                Some(r) => r.again = true,
                None => self.runs.push(Run {
                    at,
                    tick: 0,
                    again: false,
                }),
            }
        }
    }

    /// The buttons they press this tick. `sequences`: macros of more than
    /// one step work (not in online matches, for the opponent's sake).
    pub fn tick(&mut self, macros: &[TouchMacro], right: bool, sequences: bool) -> u16 {
        let held = self.held;
        let mut out = 0;
        self.runs.retain_mut(|r| {
            let steps = macros.get(r.at).map(macro_steps).unwrap_or_default();
            if steps.is_empty() || (steps.len() > 1 && !sequences) {
                return false;
            }
            let line = timeline(&steps);
            if let Some(b) = line.get(r.tick) {
                out |= absolute(*b, right);
                r.tick += 1;
                return true;
            }
            if r.again {
                (r.tick, r.again) = (0, false);
                return true;
            }
            if held & (1 << r.at) != 0 {
                out |= absolute(steps[steps.len() - 1], right);
                return true;
            }
            false
        });
        out
    }
}

/// Where the pad's controls sit in a `w x h` window.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub stick: Disc,
    pub buttons: [Disc; BUTTONS.len()],
    pub hidden: [bool; BUTTONS.len()],
    pub macros: Vec<Disc>,
    /// An arena's buttons in place of the fighter's own (START stays).
    arena: Option<[Option<Disc>; ARENA.len()]>,
    /// A finger on the picture turns the camera.
    look: bool,
    /// The player moved the stick: it answers around itself, not in the
    /// whole lower left.
    stick_moved: bool,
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
            hidden: [false; BUTTONS.len()],
            macros: Vec::new(),
            arena: None,
            look: false,
            stick_moved: false,
            w,
            h,
        }
    }

    /// The pad as the player arranged it.
    pub fn of(w: f32, h: f32, cfg: &TouchCfg) -> Self {
        let mut l = Self::new(w, h, cfg.scale);
        let put = |x: f32, y: f32, r: f32| {
            let r = r.min(h * 0.4);
            Disc {
                x: (x * w).clamp(r, w - r),
                y: (y * h).clamp(r, h - r),
                r,
            }
        };
        let place = |p: &TouchPlace, d: Disc| put(p.x, p.y, d.r * p.size.clamp(0.5, 2.0));
        if let Some(p) = cfg.places.get("stick") {
            l.stick = place(p, l.stick);
            l.stick_moved = true;
        }
        for (i, (_, name)) in BUTTONS.iter().enumerate() {
            if let Some(p) = cfg.places.get(&name.to_lowercase()) {
                l.buttons[i] = place(p, l.buttons[i]);
                // START is the way to the pause menu
                l.hidden[i] = p.hidden && *name != "START";
            }
        }
        let u = h.min(w * 0.5625) * cfg.scale.clamp(0.6, 1.5);
        l.macros = cfg
            .macros
            .iter()
            .take(MAX_MACROS)
            .map(|m| put(m.x, m.y, MACRO_R * u * m.size.clamp(0.5, 2.0)))
            .collect();
        l
    }

    /// Depth Versus and Free Arena jump with TAG's button, so one the
    /// player hid comes back.
    pub fn with_depth(mut self, depth: bool) -> Self {
        if let (true, Some(i)) = (depth, BUTTONS.iter().position(|b| b.1 == "TAG")) {
            self.hidden[i] = false;
        }
        self
    }

    pub fn with_look(mut self, look: bool) -> Self {
        self.look = look;
        self
    }

    /// An arena's pad: a button for each of the fighter's moves.
    pub fn with_arena(mut self, view: Option<&rugen_sim::pad::PadView>, scale: f32) -> Self {
        let Some(view) = view else {
            return self;
        };
        let u = self.h.min(self.w * 0.5625) * scale.clamp(0.6, 1.5);
        self.macros.clear();
        self.arena = Some(std::array::from_fn(|i| {
            let [x, y, r] = ARENA[i].2.map(|v| v * u);
            let has = match i {
                ARENA_FORM => view.form,
                _ => i < ARENA_SKILLS || ready(view, i).is_some(),
            };
            has.then_some(Disc {
                x: self.w - x,
                y: self.h - y,
                r,
            })
        }));
        self
    }

    /// The macro under a finger. It is pressed alone: a button beside it
    /// does not join in, as two neighbouring buttons do.
    fn macro_at(&self, x: f32, y: f32) -> Option<usize> {
        self.macros
            .iter()
            .enumerate()
            .map(|(i, d)| (i, d.dist(x, y) / d.r))
            .filter(|(_, k)| *k <= 1.1)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The direction bits (up, down, left, right) of a finger on the stick.
    fn stick_bits(&self, x: f32, y: f32) -> u16 {
        let (dx, dy) = (x - self.stick.x, y - self.stick.y);
        let dead = if self.arena.is_some() {
            ARENA_DEAD
        } else {
            STICK_DEAD
        };
        if self.stick.dist(x, y) < self.stick.r * dead {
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
        if self.macro_at(x, y).is_some() {
            return 0;
        }
        if let Some(arena) = &self.arena {
            let start = BUTTONS.iter().position(|b| b.1 == "START");
            let start = start.map(|i| (self.buttons[i], 1u16 << BUTTONS[i].0));
            // one finger, one button: the nearest
            return arena
                .iter()
                .zip(ARENA)
                .filter_map(|(d, (bits, ..))| Some(((*d)?, bits)))
                .chain(start)
                .map(|(d, bits)| (d.dist(x, y) / d.r, bits))
                .filter(|(k, _)| *k <= REACH)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map_or(0, |(_, bits)| bits);
        }
        let mut b = 0;
        for (i, (d, (slot, _))) in self.buttons.iter().zip(BUTTONS).enumerate() {
            if !self.hidden[i] && d.dist(x, y) <= d.r * REACH {
                b |= 1 << slot;
            }
        }
        b
    }

    /// The lower left of the glass belongs to the stick (what is around it,
    /// once the player moved it).
    fn stick_area(&self, x: f32, y: f32) -> bool {
        if self.button_bits(x, y) != 0 || self.macro_at(x, y).is_some() {
            return false;
        }
        if self.stick_moved {
            return self.stick.dist(x, y) <= self.stick.r * 1.8;
        }
        x < self.w * 0.42 && y > self.h * 0.3
    }

    /// Nothing else is there: a finger turns the camera. (Beside a button it
    /// is a press that missed.)
    fn look_area(&self, x: f32, y: f32) -> bool {
        let Some(arena) = self.arena.as_ref().filter(|_| self.look) else {
            return false;
        };
        let clear = |d: &Disc| d.dist(x, y) > d.r * 1.6;
        !self.stick_area(x, y)
            && clear(&self.stick)
            && self.macros.iter().all(clear)
            && arena.iter().flatten().all(clear)
            && self.button_bits(x, y) == 0
    }
}

#[derive(Clone, Copy, Debug)]
struct Held {
    id: u64,
    stick: bool,
    /// Turning an arena's camera: how far it has gone.
    look: Option<f32>,
    x: f32,
    y: f32,
}

/// Fingers on the on-screen pad. A finger keeps the half it came down on
/// (stick or buttons) and may slide there: rolls and dashes need no lifting.
#[derive(Clone, Debug, Default)]
pub struct Pad {
    fingers: Vec<Held>,
    /// How far the camera was turned and not yet told (pixels), when the
    /// picture was last tapped, and whether that was twice.
    turned: [f32; 2],
    tapped: Option<std::time::Instant>,
    twice: bool,
}

/// Two taps on the picture this close together put the camera back.
const TWICE: std::time::Duration = std::time::Duration::from_millis(350);

impl Pad {
    pub fn event(&mut self, f: Finger, l: &Layout) {
        match f.phase {
            Phase::Down => {
                self.fingers.retain(|h| h.id != f.id);
                self.fingers.push(Held {
                    id: f.id,
                    stick: l.stick_area(f.x, f.y),
                    look: l.look_area(f.x, f.y).then_some(0.0),
                    x: f.x,
                    y: f.y,
                });
            }
            Phase::Move => {
                if let Some(h) = self.fingers.iter_mut().find(|h| h.id == f.id) {
                    if let Some(far) = &mut h.look {
                        let (dx, dy) = (f.x - h.x, f.y - h.y);
                        *far += dx.abs() + dy.abs();
                        self.turned[0] += dx;
                        self.turned[1] += dy;
                    }
                    (h.x, h.y) = (f.x, f.y);
                }
            }
            Phase::Up | Phase::Cancel => {
                let was = self.fingers.iter().find(|h| h.id == f.id);
                let still = was.and_then(|h| h.look).is_some_and(|d| d < l.h * DRAG);
                if still && f.phase == Phase::Up {
                    let now = std::time::Instant::now();
                    let again = self.tapped.is_some_and(|t| now - t < TWICE);
                    self.twice |= again;
                    self.tapped = (!again).then_some(now);
                }
                self.fingers.retain(|h| h.id != f.id);
            }
        }
    }

    /// What the fingers did to an arena's camera since last asked: how far
    /// they dragged it (pixels), and whether it goes back.
    pub fn look(&mut self) -> ([f32; 2], bool) {
        (
            std::mem::take(&mut self.turned),
            std::mem::take(&mut self.twice),
        )
    }

    /// Raw mask of everything held (bits as in `input::InputState`).
    pub fn mask(&self, l: &Layout) -> u16 {
        self.fingers.iter().fold(0, |b, h| {
            b | if h.look.is_some() {
                0
            } else if h.stick {
                l.stick_bits(h.x, h.y)
            } else {
                l.button_bits(h.x, h.y)
            }
        })
    }

    /// The macros held (bit per macro).
    pub fn macros(&self, l: &Layout) -> u32 {
        self.fingers
            .iter()
            .filter(|h| !h.stick && h.look.is_none())
            .filter_map(|h| l.macro_at(h.x, h.y))
            .fold(0, |b, i| b | 1 << i)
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
    /// Over a scroller that follows the finger ([`Gesture::down`]): it came
    /// down there, moved that far, lifted.
    Grab(f32, f32),
    Pull(f32, f32),
    Release,
    Back,
    Import,
}

/// Share of the window height a finger travels before a tap is a drag.
const DRAG: f32 = 0.03;
/// The same where a scroller follows the finger: it answers sooner.
const PULL: f32 = 0.018;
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
    /// What is under the finger follows it (set before it comes down).
    free: bool,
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
    /// The online rooms: CREATE and JOIN fill the header's right side.
    Lobby,
    /// An online bracket: its status is a long line at the right.
    Bracket,
    /// The online matchup: both fighters' names fill the header.
    Matchup,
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
        // left of CREATE
        Menu::Lobby => (MenuAct::Back, w / 2.0 + 0.02 * u, 0.062 * u),
        // between the room's name and the status
        Menu::Bracket => (MenuAct::Back, w / 2.0 + 0.18 * u, 0.062 * u),
        // the foot, under the buttons
        Menu::Matchup => (MenuAct::Back, w / 2.0, h / 2.0 + 0.448 * u),
        Menu::Other => (MenuAct::Back, w / 2.0 + 0.444 * u, 0.062 * u),
    };
    let r = 0.052 * u;
    (act, Disc { x, y, r })
}

impl Gesture {
    /// A finger is coming down; what is under it follows it, or does not.
    pub fn down(&mut self, free: bool) {
        if self.finger.is_none() {
            self.free = free;
        }
    }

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
                self.free &= self.corner.is_none();
                if self.free {
                    // (no hover: a swipe must not mark what it starts on)
                    out.push(MenuAct::Grab(f.x, f.y));
                } else if self.corner.is_none() {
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
                let slack = if self.free { PULL } else { DRAG };
                let far = libm::hypotf(f.x - t.from.0, f.y - t.from.1) > slack * h;
                self.dragging |= far;
                if self.free {
                    if self.dragging {
                        out.push(MenuAct::Pull(f.x - t.last.0, f.y - t.last.1));
                        t.last = (f.x, f.y);
                    }
                    return out;
                }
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
                if self.free {
                    out.push(MenuAct::Release);
                }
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

/// The colours of one kind of control in a [`Skin`].
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tone {
    /// The rim, and the light around it while it is held.
    pub rim: [f32; 4],
    /// The body while it is held, at its top and foot.
    pub lit: [[f32; 4]; 2],
    pub ink: [f32; 4],
}

/// How a theme draws the controls: its `pad.toml`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    /// The body of a control nobody holds, at its top and foot.
    pub face: [[f32; 4]; 2],
    pub stick: Tone,
    /// X Y Z.
    pub punches: Tone,
    /// A B C.
    pub kicks: Tone,
    /// S, START, TAG, the macros and the menus' own button.
    pub others: Tone,
}

impl Skin {
    /// The skin of the theme `motif`, if it (or what it builds on) has one.
    pub fn load(motif: &Path) -> Option<Self> {
        let path = crate::uiscreen::motif_file(motif, "pad.toml")?;
        let read = std::fs::read_to_string(&path).map_err(anyhow::Error::from);
        match read.and_then(|text| toml::from_str(&text).map_err(anyhow::Error::from)) {
            Ok(skin) => Some(skin),
            Err(e) => {
                log::warn!("{}: {e:#}", path.display());
                None
            }
        }
    }

    /// The colours of the control that says `label`.
    fn tone(&self, label: &str) -> &Tone {
        match label {
            "" => &self.stick,
            "X" | "Y" | "Z" => &self.punches,
            "A" | "B" | "C" => &self.kicks,
            _ => &self.others,
        }
    }
}

/// Textures of the controls, made on first use.
struct Art {
    disc: TextureId,
    labels: std::collections::HashMap<String, (TextureId, (u32, u32))>,
    signs: [Option<TextureId>; ARENA.len()],
}

/// Since when an arena's buttons are as they are, for what moves on them.
#[derive(Clone, Copy, Debug, Default)]
struct Since {
    /// What was on show last.
    view: rugen_sim::pad::PadView,
    /// When each came to be ready (seconds of [`Touch::clock`]).
    ready: [Option<f32>; ARENA.len()],
}

impl Since {
    fn see(&mut self, view: &rugen_sim::pad::PadView, now: f32) {
        let is = |v: &rugen_sim::pad::PadView, i: usize| match i {
            ARENA_FORM => v.form,
            _ => ready(v, i).is_some_and(|p| p >= 1.0),
        };
        for i in 0..ARENA.len() {
            match (is(&self.view, i), is(view, i)) {
                (false, true) => self.ready[i] = Some(now),
                (_, false) => self.ready[i] = None,
                _ => {}
            }
        }
        self.view = *view;
    }
}

impl Art {
    /// The texture of `text` (lines apart by `\n`), made on first use.
    fn label(
        &mut self,
        r: &mut Renderer,
        text: &str,
        px: f32,
        smooth: bool,
    ) -> (TextureId, (u32, u32)) {
        // the same words small in the editor and large on a button
        let key = format!("{px}:{smooth}:{text}");
        *self.labels.entry(key).or_insert_with(|| {
            let (w, h, rgba) = label_image(text, px, smooth);
            (r.add_rgba(w, h, &rgba), (w, h))
        })
    }
}

/// Pixels a letter of a control's label, and of the editor's words, is
/// rasterized at.
const LABEL_PX: f32 = 160.0;
const WORD_PX: f32 = 56.0;

/// Everything the shell keeps about the glass.
#[derive(Default)]
pub struct Touch {
    pub pad: Pad,
    pub gesture: Gesture,
    pub macros: Macros,
    /// What TAG is called in a fight that needs it (Depth Versus, Free
    /// Arena).
    pub depth: Option<&'static str>,
    /// The buttons of a Free Arena or an Arena Brawl.
    pub arena: Option<rugen_sim::pad::PadView>,
    /// A finger on the picture turns its camera.
    pub look: bool,
    /// Where the fighters are (window pixels: left, top, right, bottom): an
    /// arena's buttons over one let it show.
    pub under: Vec<[f32; 4]>,
    /// How far each has given way, the stick last (0..=1), and when that was last seen to.
    given: [f32; ARENA.len() + 1],
    given_at: f32,
    since: Since,
    began: Option<std::time::Instant>,
    art: Option<Art>,
    skin: Option<Skin>,
}

impl Touch {
    /// Forget the fingers (another kind of screen, the focus went away).
    pub fn release(&mut self) {
        self.pad = Pad::default();
        self.gesture = Gesture::default();
        self.macros = Macros::default();
    }

    /// Take on the look of the theme `motif`.
    pub fn dress(&mut self, motif: &Path) {
        self.skin = Skin::load(motif);
    }

    fn art(&mut self, r: &mut Renderer) -> &mut Art {
        self.art.get_or_insert_with(|| Art {
            disc: r.add_rgba(DISC, DISC, &disc_image()),
            labels: Default::default(),
            signs: Default::default(),
        })
    }

    /// Free the words the editor drew (they change with every edit).
    pub fn drop_words(&mut self, r: &mut Renderer) {
        if let Some(a) = self.art.as_mut() {
            r.free_textures(a.labels.drain().map(|(_, (t, _))| t));
        }
    }

    /// The pad as the fight on screen needs it.
    pub fn layout(&self, w: f32, h: f32, cfg: &TouchCfg) -> Layout {
        Layout::of(w, h, cfg)
            .with_depth(self.depth.is_some())
            .with_arena(self.arena.as_ref(), cfg.scale)
            .with_look(self.look)
    }

    /// The pad of a Free Arena or an Arena Brawl: the dash shows how many
    /// are left and how far the next one is, a move how much of its wait is
    /// over, the ultimate how full its bar is.
    fn draw_arena(&mut self, r: &mut Renderer, cam: &Camera, cfg: &TouchCfg, l: &Layout) {
        let view = self.arena.unwrap_or_default();
        let mask = self.pad.mask(l);
        let lit: Vec<u16> = self
            .pad
            .fingers
            .iter()
            .filter(|h| !h.stick && h.look.is_none())
            .map(|h| l.button_bits(h.x, h.y))
            .collect();
        let (kx, ky) = self.pad.knob(l);
        let knob = Disc {
            x: kx,
            y: ky,
            r: l.stick.r * 0.45,
        };
        let began = self.began.get_or_insert_with(std::time::Instant::now);
        let now = began.elapsed().as_secs_f32();
        self.since.see(&view, now);
        let (skin, since) = (self.skin, self.since);
        let step = ((now - self.given_at) * 6.0).clamp(0.0, 1.0);
        self.given_at = now;
        let none = [None; ARENA.len()];
        let all = l.arena.as_ref().unwrap_or(&none);
        let all = all.iter().copied().chain([Some(l.stick)]);
        for (given, d) in self.given.iter_mut().zip(all) {
            let over = |d: &Disc| {
                self.under.iter().any(|b| {
                    let x = d.x - d.x.max(b[0]).min(b[2]);
                    let y = d.y - d.y.max(b[1]).min(b[3]);
                    x * x + y * y < d.r * d.r
                })
            };
            let to = f32::from(d.as_ref().is_some_and(over));
            *given += (to - *given).clamp(-step, step);
        }
        let given = self.given;
        let art = self.art(r);
        let mark = r.vertex_mark();
        let glass = glass(r);
        let at_rest = |a: f32| if skin.is_some() { solid(a) } else { a };
        let rest = at_rest(cfg.opacity_of("stick").clamp(0.1, 1.0));
        let rest = rest * (1.0 - GIVE * given[ARENA.len()]);
        match &skin {
            Some(skin) => stick(r, skin, l.stick, knob, mask, rest),
            None => {
                disc(r, &glass, art, l.stick, rest * 0.6, "");
                disc(r, &glass, art, knob, rest, "");
            }
        }
        let start = BUTTONS.iter().position(|b| b.1 == "START").unwrap_or(0);
        let start = (
            l.buttons[start],
            1u16 << BUTTONS[start].0,
            "START",
            usize::MAX,
        );
        let arena = l.arena.iter().flatten().zip(ARENA).enumerate();
        let arena = arena.filter_map(|(i, (d, (bits, word, _)))| Some(((*d)?, bits, word, i)));
        for (d, bits, word, i) in arena.chain([start]) {
            let on = lit.contains(&bits);
            let name = if word.contains('.') { t(word) } else { word };
            let part = ready(&view, i);
            let waits = part.is_some_and(|p| p < 1.0);
            let empty = waits || word == "special.dash" && view.charges == 0;
            let own = if i == usize::MAX { "start" } else { "a" };
            let a = at_rest(cfg.opacity_of(own).clamp(0.1, 1.0));
            let a = if on || i == ARENA_FORM {
                1.0
            } else {
                a * (1.0 - GIVE * given.get(i).copied().unwrap_or(0.0))
            };
            // (another form asks to be seen)
            let age = since.ready.get(i).copied().flatten().map(|t| now - t);
            let d = match age {
                Some(age) if i == ARENA_FORM => Disc {
                    r: d.r * beat(age),
                    ..d
                },
                _ => d,
            };
            match &skin {
                Some(skin) if i < ARENA.len() => {
                    let look = Look {
                        i,
                        on,
                        empty,
                        part,
                        age,
                        left: i
                            .checked_sub(ARENA_SKILLS)
                            .and_then(|k| view.left.get(k).copied())
                            .unwrap_or(0),
                        name,
                    };
                    button(r, art, skin, d, a, &look);
                }
                Some(skin) => toned(r, art, skin, &skin.others, d, a, on, name),
                None => {
                    let a = if empty && !on { a * 0.5 } else { a };
                    disc(r, &glass, art, d, a, name);
                    if let Some(part) = part {
                        around(r, d, part, [1.0, 0.85, 0.2, 1.0]);
                    }
                }
            }
            if word == "special.dash" {
                let most = usize::from(rugen_sim::pad::DASHES);
                let (wide, thick) = (d.r * 0.42, d.r * 0.17);
                for k in 0..most {
                    let x = d.x + (k as f32 - (most as f32 - 1.0) / 2.0) * d.r * 0.5;
                    let y = d.y - d.r * 0.98;
                    let full = match k.cmp(&usize::from(view.charges)) {
                        std::cmp::Ordering::Less => 1.0,
                        std::cmp::Ordering::Equal => view.filling,
                        std::cmp::Ordering::Greater => 0.0,
                    };
                    plate(r, (x, y), wide, thick, [0.0, 0.0, 0.0, 0.75]);
                    if full > 0.05 {
                        let c = if full < 1.0 {
                            [1.0, 1.0, 1.0, 0.45]
                        } else {
                            [1.0, 0.85, 0.2, 1.0]
                        };
                        let x = x - wide * (1.0 - full) / 2.0;
                        plate(r, (x, y), wide * full, thick * 0.7, c);
                    }
                }
            }
        }
        place(r, cam, mark);
    }

    /// Draw the fight pad over the frame queued for `cam`. `sequences` as
    /// in [`Macros::tick`]: the macros that do not work are left out.
    pub fn draw_pad(&mut self, r: &mut Renderer, cam: &Camera, cfg: &TouchCfg, sequences: bool) {
        let (w, h) = r.size();
        let l = self.layout(w as f32, h as f32, cfg);
        if self.arena.is_some() {
            return self.draw_arena(r, cam, cfg, &l);
        }
        // where up and down walk, the TAG button is the one that jumps
        let depth = self.depth;
        let says = |label: &'static str| depth.filter(|_| label == "TAG").unwrap_or(label);
        let mask = self.pad.mask(&l);
        let held = self.pad.macros(&l);
        let knob = self.pad.knob(&l);
        let k = Disc {
            x: knob.0,
            y: knob.1,
            r: l.stick.r * 0.45,
        };
        if let Some(skin) = self.skin {
            let art = self.art(r);
            let mark = r.vertex_mark();
            // (a finger's button is lit whatever the opacity)
            let strong = |on: bool, a: f32| if on { 1.0 } else { solid(a) };
            stick(
                r,
                &skin,
                l.stick,
                k,
                mask,
                strong(false, cfg.opacity_of("stick")),
            );
            for (i, (d, (slot, label))) in l.buttons.iter().zip(BUTTONS).enumerate() {
                if !l.hidden[i] {
                    let on = mask & (1 << slot) != 0;
                    let a = strong(on, cfg.opacity_of(label));
                    dressed(r, art, &skin, *d, a, on, says(label));
                }
            }
            for (i, (d, m)) in l.macros.iter().zip(&cfg.macros).enumerate() {
                if macro_steps(m).len() < 2 || sequences {
                    let on = held & (1 << i) != 0;
                    let a = strong(on, m.opacity.unwrap_or(cfg.opacity));
                    dressed(r, art, &skin, *d, a, on, &macro_label(m));
                }
            }
            place(r, cam, mark);
            return;
        }
        let art = self.art(r);
        let a = cfg.opacity_of("stick").clamp(0.1, 1.0);
        disc(r, cam, art, l.stick, a * 0.6, "");
        let on = if mask & 15 != 0 { 1.5 } else { 1.0 };
        disc(r, cam, art, k, a * on, "");
        for (i, (d, (slot, label))) in l.buttons.iter().zip(BUTTONS).enumerate() {
            if l.hidden[i] {
                continue;
            }
            let on = if mask & (1 << slot) != 0 { 1.8 } else { 1.0 };
            let a = cfg.opacity_of(label).clamp(0.1, 1.0);
            disc(r, cam, art, *d, a * on, says(label));
        }
        for (i, (d, m)) in l.macros.iter().zip(&cfg.macros).enumerate() {
            if macro_steps(m).len() > 1 && !sequences {
                continue;
            }
            let on = if held & (1 << i) != 0 { 1.8 } else { 1.0 };
            let a = m.opacity.unwrap_or(cfg.opacity).clamp(0.1, 1.0);
            disc(r, cam, art, *d, a * on, &macro_label(m));
        }
    }

    /// How solid a control of opacity `a` shows at rest, for the editor.
    pub fn at_rest(&self, a: f32) -> f32 {
        if self.skin.is_some() {
            solid(a)
        } else {
            a.clamp(0.1, 1.0)
        }
    }

    /// One control in the editor.
    pub fn draw_disc(&mut self, r: &mut Renderer, cam: &Camera, d: Disc, alpha: f32, label: &str) {
        let skin = self.skin;
        let art = self.art(r);
        match skin {
            Some(skin) => {
                let mark = r.vertex_mark();
                dressed(r, art, &skin, d, alpha, false, label);
                place(r, cam, mark);
            }
            None => disc(r, cam, art, d, alpha, label),
        }
    }

    /// The box `[x, y, w, h]` (window pixels) of an editor's button in the
    /// theme's look; false when the theme has none for the controls.
    pub fn draw_plate(
        &mut self,
        r: &mut Renderer,
        cam: &Camera,
        [x, y, w, h]: [f32; 4],
        on: bool,
        held: bool,
    ) -> bool {
        let Some(skin) = self.skin else {
            return false;
        };
        let (fill, edge) = match (held, on) {
            (true, _) => (skin.others.lit, skin.others.ink),
            (_, true) => (skin.punches.lit, skin.punches.ink),
            _ => (skin.face, skin.others.rim),
        };
        let look = Shape {
            radius: h * 0.2,
            fill,
            edge,
            edge_w: (h * 0.035).max(1.5),
            light: Light::Top,
            ..Default::default()
        };
        let mark = r.vertex_mark();
        r.shape(&boxed((x + w / 2.0, y + h / 2.0), w, h, 0.0), &look);
        place(r, cam, mark);
        true
    }

    /// `text` centred in `[x, y, w, h]` (window pixels), shrunk to fit it.
    pub fn draw_word(
        &mut self,
        r: &mut Renderer,
        cam: &Camera,
        text: &str,
        at: [f32; 4],
        color: [f32; 4],
    ) {
        if text.is_empty() {
            return;
        }
        let smooth = self.skin.is_some();
        let (tex, size) = self.art(r).label(r, text, WORD_PX, smooth);
        let k = (at[3] / size.1 as f32).min(at[2] / size.0 as f32);
        let c = (at[0] + at[2] / 2.0, at[1] + at[3] / 2.0);
        sprite(r, cam, tex, size, c, k, color);
    }

    /// Draw the menus' own button.
    pub fn draw_corner(&mut self, r: &mut Renderer, cam: &Camera, menu: Menu) {
        let (w, h) = r.size();
        let (act, d) = corner(w as f32, h as f32, menu);
        let held = self.gesture.corner == Some(act);
        if let Some(skin) = self.skin {
            let art = self.art(r);
            let mark = r.vertex_mark();
            dressed(r, art, &skin, d, 1.0, held, " ");
            let ink = skin.others.ink;
            if act == MenuAct::Import {
                bar(r, (d.x, d.y), d.r * 0.92, d.r * 0.2, 0.0, ink);
                bar(r, (d.x, d.y), d.r * 0.92, d.r * 0.2, 90.0, ink);
            } else {
                // a chevron: two bars that meet at its left
                let (x, y) = (d.x - d.r * 0.06, d.r * 0.21);
                bar(r, (x, d.y - y), d.r * 0.68, d.r * 0.2, 45.0, ink);
                bar(r, (x, d.y + y), d.r * 0.68, d.r * 0.2, -45.0, ink);
            }
            place(r, cam, mark);
            return;
        }
        let a = if held { 1.0 } else { 0.8 };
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
fn disc(r: &mut Renderer, cam: &Camera, art: &mut Art, d: Disc, alpha: f32, label: &str) {
    let white = [1.0, 1.0, 1.0, alpha.min(1.0)];
    let k = d.r * 2.0 / DISC as f32;
    sprite(r, cam, art.disc, (DISC, DISC), (d.x, d.y), k, white);
    if !label.is_empty() {
        let (tex, size) = art.label(r, label, LABEL_PX, false);
        // the height of one letter, or whatever fits a word inside the rim
        let k = (d.r * 1.15 / size.1 as f32).min(d.r * 1.5 / size.0 as f32);
        sprite(r, cam, tex, size, (d.x, d.y), k, white);
    }
}

/// The camera of what is drawn in window pixels.
fn glass(r: &Renderer) -> Camera {
    let (w, h) = r.size();
    let (w, h) = (w as f32, h as f32);
    Camera {
        screen: [w, h],
        center: [w / 2.0, h / 2.0],
        zoom: 1.0,
    }
}

/// Boxes of `cam`'s view, in window pixels.
pub fn to_glass(r: &Renderer, cam: &Camera, boxes: &mut [[f32; 4]]) {
    let ([x, y], px) = view(r, cam);
    for b in boxes {
        *b = [
            (b[0] - x) / px[0],
            (b[1] - y) / px[1],
            (b[2] - x) / px[0],
            (b[3] - y) / px[1],
        ];
    }
}

/// Move what was drawn in window pixels since `mark` into `cam`'s view.
fn place(r: &mut Renderer, cam: &Camera, mark: usize) {
    let from = glass(r);
    let ([x, y], px) = view(r, cam);
    let [w, h] = from.screen;
    r.remap_since(mark, &from, [x, y, x + w * px[0], y + h * px[1]]);
}

fn faded(c: [f32; 4], alpha: f32) -> [f32; 4] {
    [c[0], c[1], c[2], c[3] * alpha.min(1.0)]
}

/// A box of `w` by `h` window pixels turned around its middle.
fn boxed((x, y): (f32, f32), w: f32, h: f32, angle: f32) -> Frame {
    Frame {
        min: [x - w / 2.0, y - h / 2.0],
        max: [x + w / 2.0, y + h / 2.0],
        skew: 0.0,
        angle,
        pivot: [x, y],
        clip: None,
    }
}

/// A round-ended bar.
fn bar(r: &mut Renderer, at: (f32, f32), len: f32, thick: f32, angle: f32, color: [f32; 4]) {
    let look = Shape {
        radius: thick / 2.0,
        fill: [color; 2],
        ..Default::default()
    };
    r.shape(&boxed(at, len, thick, angle), &look);
}

/// How ready button `i` of [`ARENA`] is, if it is a move the fighter has.
fn ready(view: &rugen_sim::pad::PadView, i: usize) -> Option<f32> {
    if i == ARENA_ULT {
        return view.ultimate;
    }
    let k = i.checked_sub(ARENA_SKILLS)?;
    view.skills.get(k).copied().flatten()
}

/// A ring round a button, closed clockwise from the top as `part` goes to 1,
/// where it takes the colour `done`.
fn around(r: &mut Renderer, d: Disc, part: f32, done: [f32; 4]) {
    const STEPS: usize = 40;
    let (at, thick) = (d.r * 1.05, d.r * 0.1);
    // (each a little over the next)
    let long = std::f32::consts::TAU * at / STEPS as f32 + thick * 0.6;
    let full = part >= 1.0;
    for k in 0..STEPS {
        let on = (k as f32) < part * STEPS as f32;
        let a = std::f32::consts::TAU * (k as f32 + 0.5) / STEPS as f32;
        let (x, y) = (d.x + libm::sinf(a) * at, d.y - libm::cosf(a) * at);
        let color = match (on, full) {
            (true, true) => done,
            (true, false) => [1.0, 1.0, 1.0, 0.85],
            _ => continue,
        };
        // (a shape turns the other way round)
        bar(r, (x, y), long, thick, -a.to_degrees(), color);
    }
}

/// A leaning box, as the theme's own.
fn plate(r: &mut Renderer, at: (f32, f32), w: f32, h: f32, color: [f32; 4]) {
    let look = Shape {
        fill: [color; 2],
        ..Default::default()
    };
    let lean = Frame {
        skew: h * 0.32,
        ..boxed(at, w, h, 0.0)
    };
    r.shape(&lean, &look);
}

/// The size of the button of another form `age` seconds after it came: it
/// springs up and then beats.
fn beat(age: f32) -> f32 {
    let up = (age / 0.28).clamp(0.0, 1.0);
    let spring = up + libm::sinf(up * std::f32::consts::PI) * 0.35;
    spring * (1.0 + 0.075 * libm::sinf(age * 8.5))
}

/// How one of an arena's buttons is.
struct Look<'a> {
    /// Its place in [`ARENA`].
    i: usize,
    on: bool,
    /// It would do nothing now.
    empty: bool,
    part: Option<f32>,
    /// Seconds since it was ready.
    age: Option<f32>,
    /// Ticks of its wait.
    left: i32,
    name: &'a str,
}

/// One of an arena's buttons in a theme's look: a body in the colour of its
/// kind with a sign or a number, its word on a leaning plate, and what is left
/// of its wait.
fn button(r: &mut Renderer, art: &mut Art, skin: &Skin, d: Disc, alpha: f32, l: &Look) {
    let gold = Tone {
        rim: [1.0, 0.85, 0.2, 1.0],
        ..skin.others
    };
    let tone = match l.i {
        0 => skin.punches,
        ARENA_SKILLS..ARENA_ULT => skin.kicks,
        ARENA_ULT => gold,
        ARENA_FORM => Tone {
            rim: [1.0, 1.0, 1.0, 1.0],
            ..skin.punches
        },
        _ => skin.stick,
    };
    let plain = (1..ARENA_SKILLS).contains(&l.i);
    let size = d.r * 2.0;
    // what moves behind it
    let mut fx = |effect: Effect, k: f32, a: [f32; 4], b: [f32; 4], time: f32, n: [f32; 4]| {
        let fx = Fx {
            effect,
            a,
            b: [b[0], b[1], b[2]],
            time,
            n,
            add: true,
        };
        r.fx(&boxed((d.x, d.y), size * k, size * k, 0.0), &fx);
    };
    let age = l.age.unwrap_or(9.0);
    if l.i == ARENA_FORM {
        let blue = skin.kicks.rim;
        fx(
            Effect::Burst,
            2.5,
            gold.rim,
            tone.lit[1],
            age,
            [18.0, 0.18, 0.12, 0.0],
        );
        for late in [0.0, 0.5] {
            let run = (age / 1.1 + late) % 1.0;
            fx(Effect::Ring, 2.6, [1.0; 4], blue, 0.0, [run, 0.0, 0.0, 0.0]);
        }
    } else if l.i == ARENA_ULT && l.age.is_some() {
        let a = [gold.rim[0], gold.rim[1], gold.rim[2], 0.55];
        fx(
            Effect::Burst,
            1.9,
            a,
            gold.lit[1],
            age,
            [14.0, 0.24, 0.06, 0.0],
        );
    }
    if l.part.is_some() && age < 0.6 {
        fx(
            Effect::Ring,
            2.2,
            tone.rim,
            tone.rim,
            0.0,
            [age / 0.6, 0.0, 0.0, 0.0],
        );
    }
    let dark = |c: [f32; 4], k: f32| [c[0] * k, c[1] * k, c[2] * k, c[3]];
    let fill = match (l.on, l.empty || plain) {
        (true, _) => tone.lit,
        (_, true) => skin.face,
        _ => [dark(tone.lit[0], 0.92), dark(tone.lit[1], 0.5)],
    };
    let calls = l.i >= ARENA_ULT && l.age.is_some();
    let look = Shape {
        radius: d.r,
        fill: fill.map(|c| faded(c, alpha)),
        edge: faded(if l.on { tone.ink } else { tone.rim }, alpha),
        edge_w: (d.r * 0.07).max(1.5),
        light: Light::Top,
        glow: if l.on || calls { tone.rim } else { [0.0; 4] },
        glow_w: d.r
            * if calls {
                0.4 + 0.15 * libm::sinf(age * 5.0)
            } else {
                0.5
            },
        ..Default::default()
    };
    r.shape(&boxed((d.x, d.y), size, size, 0.0), &look);
    // a thin line inside the rim
    let inner = Shape {
        radius: d.r * 0.86,
        edge: faded(tone.ink, alpha * 0.22),
        edge_w: (d.r * 0.025).max(1.0),
        ..Default::default()
    };
    r.shape(&boxed((d.x, d.y), size * 0.86, size * 0.86, 0.0), &inner);
    let ink = faded(tone.ink, if l.empty { alpha * 0.5 } else { alpha });
    if let Some(sign) = SIGNS[l.i] {
        let tex =
            *art.signs[l.i].get_or_insert_with(|| r.add_rgba(SIGN_PX, SIGN_PX, &sign_image(sign)));
        let k = d.r * 1.02 / SIGN_PX as f32;
        let from = glass(r);
        let at = (d.x, d.y - d.r * 0.16);
        sprite(r, &from, tex, (SIGN_PX, SIGN_PX), at, k, ink);
        word(
            r,
            art,
            (d.x, d.y + d.r * 0.62),
            d.r,
            l.name,
            tone.rim,
            alpha,
        );
    } else if l.i == ARENA_ULT {
        write(r, art, (d.x, d.y), [1.45, 0.72], d.r, l.name, ink);
        if l.empty {
            // held, it charges
            word(
                r,
                art,
                (d.x, d.y + d.r * 0.62),
                d.r * 0.8,
                "KI",
                tone.rim,
                alpha,
            );
        }
    } else if l.empty {
        // the seconds that are left, and which button it is
        let left = ((l.left + 59) / 60).to_string();
        write(
            r,
            art,
            (d.x, d.y),
            [1.2, 0.95],
            d.r,
            &left,
            faded(tone.ink, alpha),
        );
        let at = (d.x - d.r * 0.74, d.y - d.r * 0.74);
        plate(r, at, d.r * 0.62, d.r * 0.58, faded(tone.lit[1], alpha));
        write(r, art, at, [0.5, 0.42], d.r, l.name, faded(tone.ink, alpha));
    } else {
        write(r, art, (d.x, d.y), [1.2, 1.1], d.r, l.name, ink);
    }
    if let Some(part) = l.part.filter(|p| *p < 1.0 || l.i == ARENA_ULT) {
        around(r, d, part, gold.rim);
    }
}

/// `text` at most `w` by `h` (of `unit`) around a point.
fn write(
    r: &mut Renderer,
    art: &mut Art,
    at: (f32, f32),
    [w, h]: [f32; 2],
    unit: f32,
    text: &str,
    color: [f32; 4],
) {
    // (a few sizes only: one that beats would fill the memory with letters)
    let px = libm::ceilf(unit * h * 1.4 / 8.0) * 8.0;
    let (tex, size) = art.label(r, text, px, true);
    let k = (unit * h / size.1 as f32).min(unit * w / size.0 as f32);
    let from = glass(r);
    sprite(r, &from, tex, size, at, k, color);
}

/// A word on a dark leaning plate with a coloured foot.
fn word(
    r: &mut Renderer,
    art: &mut Art,
    (x, y): (f32, f32),
    unit: f32,
    text: &str,
    foot: [f32; 4],
    alpha: f32,
) {
    let long = text.chars().count().clamp(2, 11) as f32;
    let (w, h) = (unit * (0.45 + 0.17 * long), unit * 0.44);
    plate(r, (x, y), w, h, [0.02, 0.02, 0.03, 0.9 * alpha]);
    let line = h * 0.12;
    plate(r, (x, y + h / 2.0), w, line, faded(foot, alpha));
    let room = [w / unit - 0.22, 0.27];
    write(r, art, (x, y), room, unit, text, [1.0, 1.0, 1.0, alpha]);
}

const SIGN_PX: u32 = 160;

fn sign_image(sign: Sign) -> Vec<u8> {
    // even-odd: a line to the left crosses the shape's sides
    let inside = |x: f32, y: f32| {
        let sides = sign.iter().flat_map(|p| {
            let next = p.iter().cycle().skip(1);
            p.iter().zip(next)
        });
        let hits = sides.filter(|(a, b)| {
            (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]
        });
        hits.count() % 2 == 1
    };
    const N: u32 = 4;
    let unit = |p: u32, n: u32| ((p * N + n) as f32 + 0.5) / (SIGN_PX * N) as f32 * 2.0 - 1.0;
    let mut out = Vec::with_capacity((SIGN_PX * SIGN_PX * 4) as usize);
    for y in 0..SIGN_PX {
        for x in 0..SIGN_PX {
            let all = (0..N * N).filter(|n| {
                let v = unit(y, n / N);
                // (leaning a little, as the theme's letters)
                inside((unit(x, n % N) + v * 0.12) * 1.1, v * 1.02)
            });
            let a = all.count() as u32 * 255 / (N * N);
            out.extend([255, 255, 255, a as u8]);
        }
    }
    out
}

/// The alpha of a control in a theme's look: thin colours need more than
/// their opacity, and every step up to 100% still shows.
fn solid(a: f32) -> f32 {
    let a = a.clamp(0.1, 1.0);
    (a * 1.5).min(0.5 + a * 0.5)
}

/// One control in a theme's look, in window pixels.
fn dressed(
    r: &mut Renderer,
    art: &mut Art,
    skin: &Skin,
    d: Disc,
    alpha: f32,
    held: bool,
    label: &str,
) {
    toned(r, art, skin, skin.tone(label), d, alpha, held, label);
}

/// The same in colours of its own.
#[allow(clippy::too_many_arguments)]
fn toned(
    r: &mut Renderer,
    art: &mut Art,
    skin: &Skin,
    tone: &Tone,
    d: Disc,
    alpha: f32,
    held: bool,
    label: &str,
) {
    let fill = if held { tone.lit } else { skin.face };
    let look = Shape {
        radius: d.r,
        fill: fill.map(|c| faded(c, alpha)),
        edge: faded(if held { tone.ink } else { tone.rim }, alpha),
        edge_w: (d.r * 0.055).max(1.5),
        light: Light::Top,
        glow: if held { tone.rim } else { [0.0; 4] },
        glow_w: d.r * 0.5,
        ..Default::default()
    };
    r.shape(&boxed((d.x, d.y), d.r * 2.0, d.r * 2.0, 0.0), &look);
    if !label.trim().is_empty() {
        // cut at the size it shows, a word's letters smaller than a single one
        let long = label.lines().map(|l| l.chars().count()).max().unwrap_or(1);
        let px = d.r * if long > 1 { 0.9 } else { 1.5 };
        let (tex, size) = art.label(r, label, libm::roundf(px), true);
        let k = (d.r * 1.15 / size.1 as f32)
            .min(d.r * 1.45 / size.0 as f32)
            .min(1.0);
        let from = glass(r);
        sprite(r, &from, tex, size, (d.x, d.y), k, faded(tone.ink, alpha));
    }
}

/// The stick in a theme's look: its rim, a mark for each direction, lit while
/// it is held, and the knob.
fn stick(r: &mut Renderer, skin: &Skin, rim: Disc, knob: Disc, mask: u16, alpha: f32) {
    let tone = &skin.stick;
    let base = Shape {
        radius: rim.r,
        fill: skin.face.map(|c| faded(c, alpha * 0.55)),
        edge: faded(tone.rim, alpha * 0.8),
        edge_w: rim.r * 0.03,
        light: Light::Top,
        ..Default::default()
    };
    let size = rim.r * 2.0;
    r.shape(&boxed((rim.x, rim.y), size, size, 0.0), &base);
    for (bit, (x, y)) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)]
        .into_iter()
        .enumerate()
    {
        let on = mask & (1 << bit) != 0;
        let side = rim.r * 0.13;
        let look = Shape {
            radius: side * 0.2,
            fill: [faded(tone.ink, if on { 1.0 } else { alpha * 0.45 }); 2],
            glow: if on { tone.rim } else { [0.0; 4] },
            glow_w: side,
            ..Default::default()
        };
        let far = rim.r * 0.78;
        r.shape(
            &boxed((rim.x + x * far, rim.y + y * far), side, side, 45.0),
            &look,
        );
    }
    let on = mask & 15 != 0;
    let look = Shape {
        radius: knob.r,
        fill: if on { tone.lit } else { skin.face }.map(|c| faded(c, alpha)),
        edge: faded(if on { tone.ink } else { tone.rim }, alpha),
        edge_w: knob.r * 0.06,
        light: Light::Top,
        glow: if on { tone.rim } else { [0.0; 4] },
        glow_w: knob.r * 0.4,
        ..Default::default()
    };
    let size = knob.r * 2.0;
    r.shape(&boxed((knob.x, knob.y), size, size, 0.0), &look);
}

/// Window pixels as the coordinates of `cam`'s view: the view's corner and
/// its units per pixel.
pub fn view(r: &Renderer, cam: &Camera) -> ([f32; 2], [f32; 2]) {
    let (w, h) = r.size();
    let view = [cam.screen[0] / cam.zoom, cam.screen[1] / cam.zoom];
    let px = [view[0] / w as f32, view[1] / h as f32];
    let corner = [cam.center[0] - view[0] / 2.0, cam.center[1] - view[1] / 2.0];
    (corner, px)
}

/// A texture centred on a window pixel, `k` window pixels a texel.
fn sprite(
    r: &mut Renderer,
    cam: &Camera,
    tex: TextureId,
    (tw, th): (u32, u32),
    (x, y): (f32, f32),
    k: f32,
    color: [f32; 4],
) {
    let (corner, px) = view(r, cam);
    let pos = [corner[0] + x * px[0], corner[1] + y * px[1]];
    let mut q = Draw::new(tex, None, pos, [tw as f32 / 2.0, th as f32 / 2.0]);
    q.scale = [k * px[0], k * px[1]];
    q.color = color;
    r.draw(q);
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

/// `text` in white on transparent, cropped to its ink; its lines centred.
/// `smooth`: the lettering of a [`Skin`], not the pixel one.
fn label_image(text: &str, px: f32, smooth: bool) -> (u32, u32, Vec<u8>) {
    const PIXEL: &[u8] = include_bytes!("../../../motif/font/src/Jersey10-Regular.ttf");
    const SMOOTH: &[u8] = include_bytes!("../../../motif/font/src/Kanit-BlackItalic.ttf");
    // arrows and Japanese
    const WIDE: &[u8] = include_bytes!("../../../motif/font/src/DotGothic16-Regular.ttf");
    let first = if smooth { SMOOTH } else { PIXEL };
    let fonts = [first, WIDE].map(|f| FontRef::try_from_slice(f).expect("the bundled font parses"));
    let scale = PxScale::from(px);
    let base = fonts[0].as_scaled(scale).ascent();
    let mut glyphs = Vec::new();
    for (n, line) in text.split('\n').enumerate() {
        let of = |c: char| &fonts[usize::from(fonts[0].glyph_id(c).0 == 0)];
        let width: f32 = line
            .chars()
            .map(|c| of(c).as_scaled(scale).h_advance(of(c).glyph_id(c)))
            .sum();
        let mut x = -width / 2.0;
        for c in line.chars() {
            let font = of(c);
            let id = font.glyph_id(c);
            let y = base + n as f32 * px;
            let g = id.with_scale_and_position(scale, ab_glyph::point(x, y));
            x += font.as_scaled(scale).h_advance(id);
            glyphs.extend(font.outline_glyph(g));
        }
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
    /// BACK stays off what the online pages can be tapped on.
    #[test]
    fn back_covers_no_button_of_the_online_pages() {
        for text in [
            include_str!("inkscreens/online.toml"),
            include_str!("dojoscreens/online.toml"),
        ] {
            let page: toml::Table = toml::from_str(text).unwrap();
            let nodes = page["node"].as_array().unwrap();
            let num = |n: &toml::Value, k: &str| n[k].as_integer().unwrap() as f32;
            let clear = |menu, n: &toml::Value| {
                let d = corner(1280.0, 720.0, menu).1;
                let (x, y) = (num(n, "x"), num(n, "y"));
                let near = (d.x.clamp(x, x + num(n, "w")), d.y.clamp(y, y + num(n, "h")));
                assert!(d.dist(near.0, near.1) > d.r, "{menu:?} covers {n}");
            };
            for id in ["lobby_create", "lobby_join"] {
                let n = nodes
                    .iter()
                    .find(|n| n.get("id").and_then(|i| i.as_str()) == Some(id));
                clear(Menu::Lobby, n.unwrap());
            }
            // the row of CONFIRM, CHANGE and LEAVE
            let row = nodes.iter().find(|n| {
                n.get("children")
                    .and_then(|c| c.as_array())
                    .is_some_and(|c| {
                        c.iter()
                            .any(|c| c.get("id").and_then(|i| i.as_str()) == Some("mx_leave"))
                    })
            });
            clear(Menu::Matchup, row.unwrap());
        }
    }

    /// An arena's: on the glass, off the stick and each other, one a finger.
    #[test]
    fn an_arenas_buttons_press_themselves() {
        let view = rugen_sim::pad::PadView {
            skills: [Some(1.0); 3],
            ultimate: Some(0.5),
            form: true,
            ..Default::default()
        };
        for (w, h) in [(W, H), (1280.0, 720.0), (2560.0, 1600.0), (2176.0, 1812.0)] {
            for scale in [0.6, 1.0] {
                let l = Layout::new(w, h, scale).with_arena(Some(&view), scale);
                let mut all: Vec<Disc> = l.arena.unwrap().into_iter().flatten().collect();
                assert_eq!(all.len(), ARENA.len());
                for (d, (bits, word, _)) in all.iter().zip(ARENA) {
                    assert!(d.x + d.r <= w && d.y + d.r <= h, "{word}");
                    let mut p = Pad::default();
                    p.event(f(1, Phase::Down, d.x, d.y), &l);
                    assert_eq!(p.mask(&l), bits, "{word} {w}x{h}");
                }
                all.extend([l.stick, l.buttons[7]]);
                for (i, a) in all.iter().enumerate() {
                    for (k, b) in all.iter().enumerate().skip(i + 1) {
                        assert!(a.dist(b.x, b.y) >= a.r + b.r, "{i} over {k} {w}x{h}");
                    }
                }
            }
        }
        // the other form comes and goes; a finger left there presses nothing
        let mut view = view;
        view.form = false;
        for (w, h) in [(W, H), (2176.0, 1812.0)] {
            let with = |form| {
                let v = rugen_sim::pad::PadView { form, ..view };
                Layout::new(w, h, 1.0).with_arena(Some(&v), 1.0)
            };
            let d = with(true).arena.unwrap()[ARENA_FORM].unwrap();
            let mut p = Pad::default();
            p.event(
                f(1, Phase::Down, d.x - d.r * 0.5, d.y + d.r * 0.5),
                &with(true),
            );
            assert_eq!(p.mask(&with(true)), 1 << 8 | 1 << 10);
            assert_eq!(p.mask(&with(false)), 0);
        }
        // a move the fighter lacks has no button
        view.skills[1] = None;
        let l = Layout::new(W, H, 1.0).with_arena(Some(&view), 1.0);
        assert!(l.arena.unwrap()[ARENA_SKILLS + 1].is_none());
    }

    #[test]
    fn a_finger_on_the_picture_turns_the_camera() {
        let view = rugen_sim::pad::PadView {
            skills: [Some(Default::default()); 3],
            ..Default::default()
        };
        let of = |look| {
            let l = Layout::new(W, H, 1.0).with_arena(Some(&view), 1.0);
            l.with_look(look)
        };
        let (x, y) = (W * 0.5, H * 0.3);
        let l = of(true);
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, x, y), &l);
        // (sliding onto a button presses nothing)
        let hit = l.arena.unwrap()[0].unwrap();
        p.event(f(1, Phase::Move, hit.x, hit.y), &l);
        assert_eq!(p.mask(&l), 0);
        let ([dx, dy], back) = p.look();
        assert!((dx - hit.x + x).abs() < 0.01 && (dy - hit.y + y).abs() < 0.01 && !back);
        assert_eq!(p.look(), ([0.0; 2], false));
        p.event(f(1, Phase::Up, hit.x, hit.y), &l);
        // two taps put it back, a drag is none
        for want in [false, true, false] {
            p.event(f(2, Phase::Down, x, y), &l);
            p.event(f(2, Phase::Up, x, y), &l);
            assert_eq!(p.look().1, want);
        }
        // every button and the stick are as they were
        for d in l.arena.unwrap().iter().flatten().chain([&l.stick]) {
            assert!(!l.look_area(d.x, d.y) && !l.look_area(d.x + d.r * 1.3, d.y));
        }
        // with the other camera nothing is there
        let l = of(false);
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, x, y), &l);
        p.event(f(1, Phase::Move, x + 90.0, y), &l);
        assert_eq!(p.look(), ([0.0; 2], false));
    }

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
    fn a_free_scroller_follows_the_finger() {
        let mut g = Gesture::default();
        let mut go = |phase, x, y| g.event(f(0, phase, x, y), W, H, Menu::Select);
        assert_eq!(
            go(Phase::Down, 900.0, 500.0),
            [MenuAct::Hover(900.0, 500.0)]
        );
        go(Phase::Up, 900.0, 500.0);
        g.down(true);
        let mut go = |phase, x, y| g.event(f(0, phase, x, y), W, H, Menu::Select);
        assert_eq!(go(Phase::Down, 900.0, 500.0), [MenuAct::Grab(900.0, 500.0)]);
        assert!(go(Phase::Move, 905.0, 503.0).is_empty(), "still a tap");
        assert_eq!(go(Phase::Move, 860.0, 503.0), [MenuAct::Pull(-40.0, 3.0)]);
        assert_eq!(go(Phase::Move, 850.0, 500.0), [MenuAct::Pull(-10.0, -3.0)]);
        assert_eq!(go(Phase::Up, 850.0, 500.0), [MenuAct::Release], "no click");
        // a tap there still clicks
        go(Phase::Down, 900.0, 500.0);
        assert_eq!(
            go(Phase::Up, 902.0, 500.0),
            [MenuAct::Release, MenuAct::Click(902.0, 500.0)]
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

    fn made(steps: &[&str], x: f32) -> TouchMacro {
        TouchMacro {
            steps: steps.iter().map(|s| s.to_string()).collect(),
            x,
            y: 0.5,
            size: 1.0,
            opacity: None,
        }
    }

    /// B+Z holds as long as the finger does, even a tap lasts, and the
    /// button beside a macro does not join in.
    #[test]
    fn a_macro_presses_its_buttons_together() {
        let mut cfg = TouchCfg {
            macros: vec![made(&["b+z"], 0.5)],
            ..TouchCfg::default()
        };
        // right against A
        let a = Layout::of(W, H, &cfg).buttons[0];
        (cfg.macros[0].x, cfg.macros[0].y) = ((a.x - a.r) / W, a.y / H);
        let l = Layout::of(W, H, &cfg);
        let d = l.macros[0];
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        assert_eq!((p.mask(&l), p.macros(&l)), (0, 1));
        let bz = 1 << 5 | 1 << 9;
        let mut m = Macros::default();
        m.hold(1);
        for _ in 0..40 {
            assert_eq!(m.tick(&cfg.macros, true, false), bz);
        }
        m.hold(0);
        assert_eq!(m.tick(&cfg.macros, true, false), 0);
        // down and up between two ticks
        m.hold(1);
        m.hold(0);
        let got: Vec<u16> = (0..5).map(|_| m.tick(&cfg.macros, true, false)).collect();
        assert_eq!(got, [bz, bz, bz, 0, 0]);
        // twice in a row: let go in between, or it would be one press
        m.hold(1);
        m.hold(0);
        m.hold(1);
        m.hold(0);
        let got: Vec<u16> = (0..8).map(|_| m.tick(&cfg.macros, true, false)).collect();
        assert_eq!(got, [bz, bz, bz, 0, bz, bz, bz, 0]);
    }

    /// Forward follows the fighter, a repeated button is let go of, a
    /// direction rolled through is not, and online only one step works.
    #[test]
    fn a_macro_plays_its_steps() {
        let play = |steps: &[&str], right, sequences| {
            let macros = [made(steps, 0.5)];
            let mut m = Macros::default();
            m.hold(1);
            m.hold(0);
            let mut out: Vec<u16> = (0..40).map(|_| m.tick(&macros, right, sequences)).collect();
            out.dedup();
            out
        };
        let (d, l, r, a) = (2, 4, 8, 1 << 4);
        let qcf = ["down", "down+forward", "forward+a"];
        assert_eq!(play(&qcf, true, true), [d, d | r, r | a, 0]);
        assert_eq!(play(&qcf, false, true), [d, d | l, l | a, 0]);
        assert_eq!(play(&qcf, true, false), [0]);
        assert_eq!(play(&["back+s"], false, false), [r | 1 << 10, 0]);
        assert_eq!(play(&["forward", "forward"], true, true), [r, 0, r, 0]);
        assert_eq!(play(&["a", "down+a"], true, true), [a, 0, d | a, 0]);
        assert_eq!(parse_step(" Forward + S + junk+start"), r | 1 << 10);
        assert_eq!(
            parse_step(&step_name(0b1_0111_1111_1111)),
            0b1_0111_1111_1111
        );
        assert_eq!(
            macro_label(&made(&qcf, 0.5)),
            "\u{2193} \u{2193}\u{2192}\n\u{2192}A"
        );
        assert_eq!(macro_label(&made(&["b+z"], 0.5)), "B+Z");
    }

    /// `[touch]` survives rugen.toml, and a file without the new keys loads.
    #[test]
    fn the_arrangement_survives_the_file() {
        let mut c = crate::config::Config::default();
        c.touch.places.insert(
            "a".into(),
            TouchPlace {
                x: 0.25,
                hidden: true,
                ..Default::default()
            },
        );
        c.touch.macros = vec![made(&["down", "forward+a"], 0.75)];
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<crate::config::Config>(&text).unwrap(), c);
        let old: crate::config::Config = toml::from_str("[touch]\nscale = 1.2\n").unwrap();
        assert!(old.touch.places.is_empty() && old.touch.macros.is_empty());
        assert_eq!(
            Layout::of(W, H, &old.touch),
            Layout::new(W, H, 1.2),
            "nothing moved"
        );
    }

    /// A theme's `pad.toml` dresses the controls by kind; one without the
    /// file keeps the grey discs.
    #[test]
    fn a_theme_dresses_the_pad() {
        let themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes");
        let skin = Skin::load(&themes.join("clash")).expect("clash has a pad.toml");
        assert_eq!(skin.tone("X"), skin.tone("Z"));
        assert_eq!(skin.tone("START"), skin.tone("A+B"));
        assert_ne!(skin.tone("X"), skin.tone("A"));
        assert_ne!(skin.tone(""), skin.tone("A"));
        for theme in ["ink", "dojo", "beyond"] {
            assert!(Skin::load(&themes.join(theme)).is_none(), "{theme}");
        }
    }

    #[test]
    fn labels_have_ink_and_scripts_parse() {
        for (_, l) in BUTTONS {
            for smooth in [false, true] {
                let (w, h, px) = label_image(l, LABEL_PX, smooth);
                assert_eq!(px.len(), (w * h * 4) as usize);
                assert!(px.chunks_exact(4).any(|p| p[3] > 200), "{l}");
            }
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
