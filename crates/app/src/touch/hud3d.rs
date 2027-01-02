//! The pad of a Free Arena and an Arena Brawl: `A B C`, each a blow when it
//! is tapped and a move when the finger slides off it to either side, jump,
//! dash, guard, the ki that becomes the ultimate once it is full, the two
//! items taken along, and the other form. Pictures and effects are in `motif/hud3d`.
//!
//! What a slide means goes to the fight as buttons ([`rugen_sim::pad`]): the
//! letter with Z, and with Y too for the one back (to the left on the glass,
//! whichever way the fighter looks).

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::Receiver;

use rugen_render::{Blend, Camera, Draw, Renderer, TextureId};
use rugen_sim::pad::{DASHES, PadView};

use super::{Disc, Layout, Phase, Touch, bar, disc, faded, glass, place, solid, stick, write};
use crate::config::TouchCfg;
use crate::lang::t;
use crate::uiscreen::MemImage;

/// A finger that goes this far to a side does the move there at once; one
/// that stayed within `STILL` for `WAIT` ticks sees the two of them first, and
/// does the one it leaves from. (All lengths are pixels of a screen 1080
/// high.) The blow comes as the finger leaves: never before a move, which
/// would have to wait for it.
const SLIDE: f32 = 40.0;
const STILL: f32 = 12.0;
const WAIT: u32 = 12;
/// How far a finger goes before it is no tap any more.
const DRAG: f32 = 24.0;
/// A finger counts for a button this far beyond its rim.
const REACH: f32 = 10.0;
/// Ticks a press lasts for the fight, and is let go of before the next.
const PRESS: u8 = 2;
const PAUSE: u8 = 1;
/// Presses that may wait for their turn.
const QUEUE: usize = 3;

const Y: u16 = 1 << 8;
const Z: u16 = 1 << 9;

/// A button: what it presses, its picture, and where its middle is from the
/// lower right corner, and its radius.
pub(super) struct Place {
    pub bits: u16,
    pic: &'static str,
    word: &'static str,
    at: [f32; 3],
}

const fn button(bits: u16, pic: &'static str, word: &'static str, at: [f32; 3]) -> Place {
    Place {
        bits,
        pic,
        word,
        at,
    }
}

pub(super) const ARENA: [Place; 11] = [
    button(1 << 4, "btn_a", "A", [240.0, 220.0, 112.0]),
    button(1 << 5, "btn_b", "B", [465.0, 150.0, 90.0]),
    button(1 << 6, "btn_c", "C", [395.0, 390.0, 90.0]),
    button(1 << 12, "btn_pulo", "special.jump", [170.0, 440.0, 78.0]),
    button(1 << 7, "btn_dash", "special.dash", [655.0, 95.0, 76.0]),
    button(Y, "btn_defesa", "special.guard", [615.0, 290.0, 76.0]),
    button(1 << 10, "btn_ki", "KI", [565.0, 490.0, 82.0]),
    button(
        Y | 1 << 10,
        "btn_transformar",
        "special.form",
        [340.0, 590.0, 68.0],
    ),
    button(Z | 1 << 10, "btn_item", "", [800.0, 205.0, 60.0]),
    button(Z | 1 << 7, "btn_item", "", [775.0, 355.0, 60.0]),
    button(1 << 13, "btn_alvo", "special.foe", [722.0, 492.0, 62.0]),
];
/// The letters come first; then the ones with something of their own to show.
const LETTERS: usize = 3;
const DASH: usize = 4;
const KI: usize = 6;
pub(super) const FORM: usize = 7;
/// The two items.
pub(super) const ITEMS: std::ops::Range<usize> = 8..10;
/// Another enemy, where there is a choice.
pub(super) const FOE: usize = 10;
/// START, after them.
pub(super) const START: usize = ARENA.len();

/// The picture of a button is this much wider than the button (room for its
/// light).
const ROOM: f32 = 3.2;
/// An item's picture on its button, in the button's radii, and what is left of
/// one that would do nothing now, and of one used up.
const ITEM: f32 = 1.16;
const IDLE: f32 = 0.55;
const USED: f32 = 0.2;
/// The two moves of a letter: how far from it, their radius and that of the
/// one aimed at, and the panel behind them.
const ASIDE: f32 = 165.0;
const SMALL: [f32; 2] = [60.0, 72.0];
const PANEL: [f32; 2] = [474.0, 144.0];
/// What is left of the other buttons while they are open.
const DIM: f32 = 0.38;

pub(super) fn unit(l: &Layout, scale: f32) -> f32 {
    l.h.min(l.w * 0.5625) * scale.clamp(0.6, 1.5) / 1080.0
}

/// The button at `i` in a window `w` by `h`.
pub(super) fn disc_of(i: usize, w: f32, h: f32, unit: f32) -> Disc {
    let [x, y, r] = ARENA[i].at.map(|v| v * unit);
    Disc {
        x: w - x,
        y: h - y,
        r,
    }
}

/// How far a finger is from the button, in its radii; `None` out of reach.
pub(super) fn reaches(d: &Disc, x: f32, y: f32, unit: f32) -> Option<f32> {
    let far = d.dist(x, y);
    (far <= d.r + REACH * unit).then_some(far / d.r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Back,
    Forward,
}

impl Side {
    /// The move of `letter` on this side, by its place in the fighter's.
    fn of(self, letter: usize) -> usize {
        letter * 2 + usize::from(self == Self::Back)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// It may still be a tap, or a slide.
    New,
    /// The moves are on show.
    Held,
    Aims(Option<Side>),
}

/// A finger on a letter.
#[derive(Clone, Copy, Debug)]
pub(super) struct Swipe {
    letter: usize,
    from: [f32; 2],
    age: u32,
    step: Step,
}

impl Swipe {
    pub fn new(letter: usize, x: f32, y: f32) -> Self {
        Self {
            letter,
            from: [x, y],
            age: 0,
            step: Step::New,
        }
    }

    fn open(&self) -> bool {
        matches!(self.step, Step::Held | Step::Aims(_))
    }
}

/// What a finger just did, for the glass to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    Blow(usize),
    Move(usize, Side),
}

/// The presses that go to the fight, one after the other.
#[derive(Clone, Debug, Default)]
pub(super) struct Presses {
    queue: VecDeque<u16>,
    now: u16,
    left: u8,
    pub did: Vec<Did>,
}

impl Presses {
    fn send(&mut self, did: Did) {
        if self.queue.len() >= QUEUE {
            return;
        }
        self.queue.push_back(match did {
            Did::Blow(k) => 1 << (4 + k),
            Did::Move(k, Side::Forward) => 1 << (4 + k) | Z,
            Did::Move(k, Side::Back) => 1 << (4 + k) | Z | Y,
        });
        self.did.push(did);
    }

    /// The buttons of this tick.
    fn tick(&mut self) -> u16 {
        if self.left == 0 {
            let Some(next) = self.queue.pop_front() else {
                self.now = 0;
                return 0;
            };
            (self.now, self.left) = (next, PRESS + PAUSE);
        }
        self.left -= 1;
        if self.left < PAUSE {
            self.now = 0;
        }
        self.now
    }

    /// Buttons held by another finger that would change what is pressed now:
    /// a guard makes a move the one back.
    pub fn hides(&self) -> u16 {
        if self.now & Z != 0 { Y } else { 0 }
    }
}

impl super::Pad {
    /// Is a finger other than `id` showing the moves of a letter?
    fn others_open(&self, id: u64) -> bool {
        let open = |h: &super::Held| h.id != id && h.swipe.is_some_and(|s| s.open());
        self.fingers.iter().any(open)
    }

    /// Finger `id` moved (it is at `x`, `y`) or left.
    pub(super) fn swipes(&mut self, id: u64, phase: Phase, x: f32, y: f32, unit: f32) {
        let busy = self.others_open(id);
        let Some(s) = self
            .fingers
            .iter_mut()
            .find(|h| h.id == id)
            .and_then(|h| h.swipe.as_mut())
        else {
            return;
        };
        let (dx, dy) = (x - s.from[0], y - s.from[1]);
        let side =
            (dx.abs() >= SLIDE * unit).then_some(if dx < 0.0 { Side::Back } else { Side::Forward });
        // (one that slides sees them too: what it is about to do, and that the
        // other way or the middle is still open to it)
        let far = libm::hypotf(dx, dy) > DRAG * unit;
        s.step = match s.step {
            Step::New | Step::Held if !busy && side.is_some() && dx.abs() > dy.abs() => {
                Step::Aims(side)
            }
            Step::New if !busy && far => Step::Held,
            Step::Aims(_) => Step::Aims(side),
            step => step,
        };
        if phase == Phase::Up {
            let (letter, step) = (s.letter, s.step);
            match step {
                Step::New | Step::Held => self.presses.send(Did::Blow(letter)),
                Step::Aims(Some(side)) => self.presses.send(Did::Move(letter, side)),
                _ => {}
            }
        }
    }

    /// One tick of the fight went by: the presses it gets.
    pub fn tick(&mut self, l: &Layout) -> u16 {
        for k in 0..self.fingers.len() {
            let h = self.fingers[k];
            let Some(mut s) = h.swipe else {
                continue;
            };
            s.age += 1;
            let far = libm::hypotf(h.x - s.from[0], h.y - s.from[1]);
            let still = s.step == Step::New && s.age >= WAIT && far <= STILL * l.unit;
            if still && !self.others_open(h.id) {
                s.step = Step::Held;
            }
            self.fingers[k].swipe = Some(s);
        }
        self.presses.tick()
    }

    /// The letter whose moves are on show, and the one aimed at.
    fn opened(&self) -> Option<(usize, Option<Side>)> {
        self.fingers
            .iter()
            .filter_map(|h| h.swipe)
            .find(Swipe::open)
            .map(|s| match s.step {
                Step::Aims(side) => (s.letter, side),
                _ => (s.letter, None),
            })
    }
}

/// A sheet of 4 by 4 pictures.
struct Sheet {
    name: &'static str,
    fps: f32,
    lasts: bool,
}

const fn sheet(name: &'static str, fps: f32, lasts: bool) -> Sheet {
    Sheet { name, fps, lasts }
}

const CELLS: u32 = 4;
const RAYS: Sheet = sheet("ult_raios_loop", 20.0, true);
const FIRED: Sheet = sheet("ult_disparo", 30.0, false);
const FREED: Sheet = sheet("ult_liberada", 30.0, false);
const CHARGE: Sheet = sheet("ki_carga_botao_loop", 20.0, true);
const AURA: Sheet = sheet("ki_aura_personagem_loop", 20.0, true);
const FLAMES: Sheet = sheet("transformar_fogo_loop", 20.0, true);
const COMES: Sheet = sheet("transformar_aparece", 30.0, false);
const BLUE: Sheet = sheet("impacto_azul", 40.0, false);
const PURPLE: Sheet = sheet("impacto_roxo", 40.0, false);
const GREEN: Sheet = sheet("impacto_verde", 40.0, false);
const SHEETS: [&Sheet; 10] = [
    &RAYS, &FIRED, &FREED, &CHARGE, &AURA, &FLAMES, &COMES, &BLUE, &PURPLE, &GREEN,
];
/// Sides of the effects of a button, in its radii.
const LOOP: f32 = 3.2;
const FLASH: f32 = 6.4;
/// The aura: its side in heights of the fighter, where in it the feet are, and
/// how much of it is over the fighter.
pub const AURA_SIDE: f32 = 2.6;
pub const AURA_FEET: [f32; 2] = [0.5, 0.86];
const AURA_OVER: f32 = 0.4;

impl Sheet {
    /// The cell `age` seconds in, of a sheet `side` wide; `None` once over.
    fn cell(&self, age: f32, side: u32) -> Option<[u32; 4]> {
        let all = CELLS * CELLS;
        let n = (age.max(0.0) * self.fps) as u32;
        let n = if self.lasts { n % all } else { n };
        let s = side / CELLS;
        (n < all).then_some([n % CELLS * s, n / CELLS * s, s, s])
    }
}

/// The names of the buttons' pictures.
fn pictures() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for b in &ARENA {
        out.push(format!("{}_normal", b.pic));
        out.push(format!("{}_pressionado", b.pic));
    }
    out.extend(["btn_ult_pronto", "btn_ult_pressionado", "painel_expansao"].map(String::from));
    out.extend(rugen_sim::skills::ITEMS.map(item_pic));
    out.extend((1..=DASHES).map(|k| format!("dash_carga_{k}")));
    for letter in 0..LETTERS {
        for side in [Side::Back, Side::Forward] {
            for on in [false, true] {
                out.push(skill_pic(letter, side, on));
            }
        }
    }
    out
}

fn item_pic(n: u8) -> String {
    format!("item_{n}")
}

fn skill_pic(letter: usize, side: Side, on: bool) -> String {
    let letter = ["a", "b", "c"][letter];
    let side = match side {
        Side::Back => "tras",
        Side::Forward => "frente",
    };
    let on = if on { "selecionado" } else { "normal" };
    format!("skill_{letter}_{side}_{on}")
}

/// Pictures read on a thread of their own: the fight does not wait for them.
struct Reader(Receiver<(String, MemImage)>);

impl Reader {
    fn new(motif: &Path, names: Vec<String>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let motif = motif.to_path_buf();
        let read = move || {
            for name in names {
                let path = crate::uiscreen::motif_file(&motif, &format!("hud3d/{name}.webp"));
                let Some(path) = path else {
                    log::warn!("hud3d/{name}.webp is missing");
                    continue;
                };
                match crate::uiscreen::load_image(&path) {
                    Ok(img) => {
                        if tx.send((name, img)).is_err() {
                            return;
                        }
                    }
                    Err(e) => log::warn!("{e:#}"),
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("hud3d".into()).spawn(read) {
            log::warn!("hud3d: {e}");
        }
        Self(rx)
    }
}

/// Pictures put on the GPU in one frame, at most.
const UPLOADS: usize = 3;

/// An effect that plays once.
struct Flash {
    sheet: &'static Sheet,
    at: (f32, f32),
    side: f32,
    began: f32,
}

/// What the glass keeps of an arena's pad.
#[derive(Default)]
pub(super) struct Hud {
    pics: Option<Reader>,
    sheets: Option<Reader>,
    tex: HashMap<String, (TextureId, (u32, u32))>,
    flashes: Vec<Flash>,
    /// How far each button is pressed in, the charge is on, the moves are open
    /// and the other form is there (0 to 1), and the letter that was open.
    pressed: [f32; ARENA.len()],
    charge: f32,
    open: f32,
    letter: usize,
    form: f32,
    /// When the ki was last full and the other form last came.
    full: Option<f32>,
    came: Option<f32>,
    seen: Option<PadView>,
    at: f32,
}

impl Hud {
    /// Take in what was read, and ask for what is needed.
    fn load(&mut self, r: &mut Renderer, motif: &Path, effects: bool) {
        self.pics
            .get_or_insert_with(|| Reader::new(motif, pictures()));
        if effects {
            let all = || SHEETS.iter().map(|s| s.name.to_string()).collect();
            self.sheets.get_or_insert_with(|| Reader::new(motif, all()));
        }
        let new: Vec<(String, MemImage)> = [&self.pics, &self.sheets]
            .into_iter()
            .flatten()
            .flat_map(|r| r.0.try_iter().take(UPLOADS))
            .collect();
        for (name, (w, h, rgba)) in new {
            self.tex.insert(name, (r.add_smooth(w, h, &rgba), (w, h)));
        }
    }

    fn pic(
        &self,
        r: &mut Renderer,
        name: &str,
        (x, y): (f32, f32),
        [w, h]: [f32; 2],
        color: [f32; 4],
    ) -> bool {
        let Some((tex, (tw, th))) = self.tex.get(name).copied() else {
            return false;
        };
        let (tw, th) = (tw as f32, th as f32);
        let mut q = Draw::new(tex, None, [x, y], [tw / 2.0, th / 2.0]);
        q.scale = [w / tw, h / th];
        q.color = color;
        r.draw(q);
        true
    }

    /// `sheet`, `age` seconds in; false once it is over.
    fn cell(
        &self,
        r: &mut Renderer,
        sheet: &Sheet,
        age: f32,
        (x, y): (f32, f32),
        side: f32,
        alpha: f32,
    ) -> bool {
        let Some((tex, (tw, _))) = self.tex.get(sheet.name).copied() else {
            return false;
        };
        let Some(src) = sheet.cell(age, tw) else {
            return false;
        };
        let s = src[2] as f32;
        let mut q = Draw::new(tex, None, [x, y], [s / 2.0, s / 2.0]);
        q.scale = [side / s; 2];
        q.src = Some(src);
        q.color = [1.0, 1.0, 1.0, alpha];
        q.blend = Blend::Alpha;
        r.draw(q);
        true
    }

    fn flash(&mut self, sheet: &'static Sheet, d: Disc, side: f32) {
        self.flashes.push(Flash {
            sheet,
            at: (d.x, d.y),
            side: d.r * side,
            began: self.at,
        });
    }

    /// Follow what changed since the last picture.
    fn see(&mut self, view: &PadView, held: &[bool], open: Option<usize>, now: f32) {
        let dt = (now - self.at).clamp(0.0, 0.1);
        self.at = now;
        let go = |v: &mut f32, on: bool, up: f32, down: f32| {
            let step = if on { dt / up } else { -dt / down };
            *v = (*v + step).clamp(0.0, 1.0);
        };
        for (p, on) in self.pressed.iter_mut().zip(held) {
            go(p, *on, 0.06, 0.1);
        }
        go(&mut self.charge, view.charging, 0.25, 0.3);
        go(&mut self.open, open.is_some(), 0.1, 0.12);
        go(&mut self.form, view.form, 0.3, 0.2);
        if let Some(k) = open {
            self.letter = k;
        }
        self.seen = Some(*view);
    }
}

fn is_full(v: &PadView) -> bool {
    v.ultimate.is_some_and(|p| p >= 1.0)
}

/// Going a little too far before it stands still.
fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t + libm::sinf(t * std::f32::consts::PI) * 0.18 * t
}

/// An arc round a button from `from` to `to` (turns, clockwise from the top).
fn arc(r: &mut Renderer, d: Disc, [at, thick]: [f32; 2], [from, to]: [f32; 2], color: [f32; 4]) {
    let turn = std::f32::consts::TAU;
    let (at, thick) = (d.r * at, d.r * thick);
    let steps = libm::ceilf((to - from).abs() * 48.0).max(1.0);
    let long = turn * at * (to - from).abs() / steps + thick * 0.5;
    for k in 0..steps as usize {
        let a = turn * (from + (to - from) * (k as f32 + 0.5) / steps);
        let p = (d.x + libm::sinf(a) * at, d.y - libm::cosf(a) * at);
        // (a shape turns the other way round)
        bar(r, p, long, thick, -a.to_degrees(), color);
    }
}

const COLOURS: [[f32; 4]; 2] = [[0.72, 0.5, 1.0, 1.0], [0.36, 0.95, 0.62, 1.0]];
const KI_RING: [f32; 4] = [1.0, 0.68, 0.16, 1.0];

/// The aura for the fight to draw behind its fighter: picture, cell, alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aura {
    pub tex: TextureId,
    pub src: [u32; 4],
    pub alpha: f32,
}

impl Touch {
    pub(super) fn draw_arena(
        &mut self,
        r: &mut Renderer,
        cam: &Camera,
        cfg: &TouchCfg,
        l: &Layout,
    ) {
        let view = self.arena.unwrap_or_default();
        let mask = self.pad.mask(l);
        let mut hud = std::mem::take(&mut self.hud);
        let motif = self.motif.clone().unwrap_or_default();
        hud.load(r, &motif, cfg.effects);
        let began = self.began.get_or_insert_with(std::time::Instant::now);
        let now = began.elapsed().as_secs_f32();
        let given = self.gives(l, now);
        let opened = self.pad.opened();
        let mut held = [false; ARENA.len() + 1];
        for h in &self.pad.fingers {
            if let Some(i) = h.button {
                held[i] = true;
            }
        }
        let place_of = |i: usize| disc_of(i, l.w, l.h, l.unit);
        let was = hud.seen.unwrap_or(view);
        hud.see(&view, &held[..START], opened.map(|o| o.0), now);
        // what just happened
        if is_full(&view) && !is_full(&was) {
            hud.full = Some(now);
            hud.flash(&FREED, place_of(KI), FLASH);
        } else if is_full(&was) && !is_full(&view) {
            hud.full = None;
            if view.power < 0.5 {
                hud.flash(&FIRED, place_of(KI), FLASH);
            }
        }
        for k in 0..ITEMS.len() {
            let used = |v: &PadView| v.items[k].is_none_or(|i| !i.left);
            if used(&view) && !used(&was) {
                hud.flash(&GREEN, place_of(ITEMS.start + k), FLASH);
            }
        }
        if view.form && !was.form {
            hud.came = Some(now);
            hud.flash(&COMES, place_of(FORM), FLASH);
        }
        let small = |letter: usize, side: Side, out: f32, r: f32| {
            let d = place_of(letter);
            let x = ASIDE * l.unit * out * if side == Side::Back { -1.0 } else { 1.0 };
            Disc {
                x: d.x + x,
                y: d.y,
                r: r * l.unit,
            }
        };
        for did in std::mem::take(&mut self.pad.presses.did) {
            match did {
                Did::Blow(k) => hud.flash(&BLUE, place_of(k), FLASH),
                // (one there is too little ki for does nothing)
                Did::Move(k, side) if view.skills[side.of(k)].is_some_and(|p| p >= 1.0) => {
                    let sheet = if side == Side::Back { &PURPLE } else { &GREEN };
                    hud.flash(sheet, small(k, side, 1.0, SMALL[0]), FLASH);
                }
                Did::Move(..) => {}
            }
        }
        if !cfg.effects {
            hud.flashes.clear();
        }
        // the aura is the fight's to draw, and a little of it over the fighter
        self.aura = hud
            .tex
            .get(AURA.name)
            .filter(|_| cfg.effects && hud.charge > 0.0)
            .and_then(|(tex, (side, _))| {
                Some(Aura {
                    tex: *tex,
                    src: AURA.cell(now, *side)?,
                    alpha: hud.charge,
                })
            });

        let skin = self.skin;
        let (kx, ky) = self.pad.knob(l);
        let knob = Disc {
            x: kx,
            y: ky,
            r: l.stick.r * 0.45,
        };
        let body = self.body;
        let art = self.art(r);
        let mark = r.vertex_mark();
        let glass = glass(r);
        if let (Some([x0, y0, x1, y1]), true) = (body, cfg.effects && hud.charge > 0.0) {
            let side = (y1 - y0) * AURA_SIDE;
            let at = (
                (x0 + x1) / 2.0 + (0.5 - AURA_FEET[0]) * side,
                y1 + (0.5 - AURA_FEET[1]) * side,
            );
            hud.cell(r, &AURA, now, at, side, hud.charge * AURA_OVER);
        }
        let at_rest = |a: f32| {
            if skin.is_some() {
                solid(a)
            } else {
                a.clamp(0.1, 1.0)
            }
        };
        let rest = at_rest(cfg.opacity_of("stick")) * (1.0 - super::GIVE * given[ARENA.len()]);
        match &skin {
            Some(skin) => stick(r, skin, l.stick, knob, mask, rest),
            None => {
                disc(r, &glass, art, l.stick, rest * 0.6, "");
                disc(r, &glass, art, knob, rest, "");
            }
        }
        if let Some(i) = super::BUTTONS.iter().position(|b| b.1 == "START") {
            let a = at_rest(cfg.opacity_of("start"));
            let (d, on) = (l.buttons[i], held[START]);
            match &skin {
                Some(skin) => super::toned(r, art, skin, &skin.others, d, a, on, "START"),
                None => disc(r, &glass, art, d, if on { 1.0 } else { a }, "START"),
            }
        }

        // (thin pictures: as solid as the player wants them, never gone)
        let solid = solid(cfg.opacity).clamp(0.3, 1.0);
        let dim = 1.0 - (1.0 - DIM) * hud.open;
        for (i, b) in ARENA.iter().enumerate() {
            let item = ITEMS.contains(&i).then(|| view.items[i - ITEMS.start]);
            let there = match item {
                Some(None) => 0.0,
                None if i == FORM => hud.form,
                None if i == FOE => f32::from(u8::from(view.foes)),
                _ => 1.0,
            };
            if there <= 0.0 {
                continue;
            }
            let on = held[i];
            let mut d = place_of(i);
            d.r *= 1.0 - 0.06 * hud.pressed[i];
            let mut a = solid * dim;
            let ult = i == KI && is_full(&view);
            let item = item.flatten();
            if let Some(v) = item {
                a *= match (v.left, v.ready) {
                    (false, _) => USED,
                    (_, false) => IDLE,
                    _ => 1.0,
                };
            }
            // a blow that costs more ki than there is
            if view.poor.get(i).is_some_and(|p| *p) {
                a *= IDLE;
            }
            // (the ultimate asks to be seen)
            if !on && !ult {
                a *= 1.0 - super::GIVE * given[i];
            }
            if ult && let Some(at) = hud.full {
                d.r *= 1.18 - 0.18 * ((now - at) / 0.3).clamp(0.0, 1.0);
            }
            if i == FORM {
                if view.form {
                    let age = hud.came.map_or(9.0, |at| now - at);
                    d.r *= spring(age / 0.3);
                    // (it asks to be seen)
                    a = a.max(solid * 0.9);
                } else {
                    a *= there;
                }
                if cfg.effects {
                    hud.cell(r, &FLAMES, now, (d.x, d.y), d.r * LOOP, a);
                }
            }
            let name = match (ult, on) {
                (true, false) => "btn_ult_pronto".to_string(),
                (true, true) => "btn_ult_pressionado".into(),
                (_, false) => format!("{}_normal", b.pic),
                (_, true) => format!("{}_pressionado", b.pic),
            };
            let white = [1.0, 1.0, 1.0, a];
            if !hud.pic(r, &name, (d.x, d.y), [d.r * ROOM; 2], white) {
                // (still being read)
                let word = if b.word.contains('.') {
                    t(b.word)
                } else {
                    b.word
                };
                disc(r, &glass, art, d, a, word);
            }
            if let Some(v) = item {
                hud.pic(r, &item_pic(v.id), (d.x, d.y), [d.r * ITEM; 2], white);
            }
            if i == 0 && (view.takes || view.throws) {
                // (it is no blow now)
                let word = if view.throws {
                    t("special.throw")
                } else {
                    t("special.take")
                };
                let gold = [1.0, 0.85, 0.2, a.max(0.8 * solid)];
                arc(r, d, [1.12, 0.09], [0.0, 1.0], gold);
                write(
                    r,
                    art,
                    (d.x, d.y + d.r * 0.62),
                    [1.7, 0.42],
                    d.r,
                    word,
                    gold,
                );
            }
            match i {
                i if i < LETTERS => {
                    // how much of each side's ki is there
                    for (side, color, way) in [
                        (Side::Back, COLOURS[0], -1.0),
                        (Side::Forward, COLOURS[1], 1.0),
                    ] {
                        let part = view.skills[side.of(i)].filter(|p| *p < 1.0);
                        if let Some(part) = part {
                            let of = |p: f32| [way * (0.5 - 0.02), way * (0.5 - 0.02 - 0.46 * p)];
                            arc(r, d, [1.04, 0.09], of(1.0), [0.0, 0.0, 0.0, 0.6 * a]);
                            if part > 0.02 {
                                arc(r, d, [1.04, 0.07], of(part), faded(color, a));
                            }
                        }
                    }
                }
                DASH => {
                    for k in 1..=view.charges.min(DASHES) {
                        let name = format!("dash_carga_{k}");
                        hud.pic(r, &name, (d.x, d.y), [d.r * ROOM; 2], white);
                    }
                }
                KI if !ult => {
                    let part = view.power.clamp(0.0, 1.0);
                    if part > 0.01 {
                        arc(r, d, [0.95, 0.08], [0.0, part], faded(KI_RING, a));
                    }
                }
                _ => {}
            }
            if cfg.effects && i == KI {
                if ult {
                    hud.cell(r, &RAYS, now, (d.x, d.y), d.r * LOOP, a);
                }
                if hud.charge > 0.0 {
                    let a = a * hud.charge;
                    hud.cell(r, &CHARGE, now, (d.x, d.y), d.r * LOOP, a);
                }
            }
        }

        if hud.open > 0.0 {
            let (letter, out) = (hud.letter, hud.open);
            let aimed = opened.and_then(|o| o.1);
            let d = place_of(letter);
            let a = solid * out;
            let size = [PANEL[0] * l.unit * (0.45 + 0.55 * out), PANEL[1] * l.unit];
            hud.pic(r, "painel_expansao", (d.x, d.y), size, [1.0, 1.0, 1.0, a]);
            for side in [Side::Back, Side::Forward] {
                let k = side.of(letter);
                let Some(part) = view.skills[k] else {
                    continue;
                };
                let on = aimed == Some(side);
                let d = small(letter, side, out, SMALL[usize::from(on)]);
                let name = skill_pic(letter, side, on);
                // (one without its ki is dark, with what it takes of the bar)
                let c = if part < 1.0 { 0.42 } else { 1.0 };
                let color = [c, c, c, a];
                if !hud.pic(r, &name, (d.x, d.y), [d.r * ROOM; 2], color) {
                    disc(r, &glass, art, d, a, ARENA[letter].word);
                }
                if part < 1.0 {
                    let cost = format!("{}%", view.cost[k]);
                    let white = [1.0, 1.0, 1.0, a];
                    write(r, art, (d.x, d.y), [1.5, 0.7], d.r, &cost, white);
                }
            }
        }
        let mut flashes = std::mem::take(&mut hud.flashes);
        flashes.retain(|f| hud.cell(r, f.sheet, now - f.began, f.at, f.side, solid));
        hud.flashes = flashes;
        place(r, cam, mark);
        self.hud = hud;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Finger, Pad};
    use super::*;

    const W: f32 = 2400.0;
    const H: f32 = 1080.0;

    fn layout() -> Layout {
        Layout::new(W, H, 1.0).with_arena(Some(&PadView::default()), 1.0)
    }

    fn f(id: u64, phase: Phase, x: f32, y: f32) -> Finger {
        Finger { id, phase, x, y }
    }

    /// The presses of the next ticks, without the pauses.
    fn sent(p: &mut Pad, l: &Layout, n: usize) -> Vec<u16> {
        let mut out: Vec<u16> = (0..n).map(|_| p.tick(l)).collect();
        out.dedup();
        out.retain(|b| *b != 0);
        out
    }

    #[test]
    fn a_tap_is_one_blow_and_a_slide_one_move() {
        let l = layout();
        for k in 0..LETTERS {
            let d = disc_of(k, W, H, l.unit);
            let bit = 1 << (4 + k);
            for (dx, want) in [
                (0.0, bit),
                (30.0, bit),
                (-90.0, bit | Z | Y),
                (90.0, bit | Z),
                // over the button beside it, still this one's
                (-240.0, bit | Z | Y),
            ] {
                let mut p = Pad::default();
                p.event(f(1, Phase::Down, d.x, d.y), &l);
                assert_eq!(p.tick(&l), 0, "nothing yet");
                p.event(f(1, Phase::Move, d.x + dx, d.y + 5.0), &l);
                assert_eq!(p.mask(&l), 0);
                p.event(f(1, Phase::Up, d.x + dx, d.y + 5.0), &l);
                assert_eq!(sent(&mut p, &l, 60), [want], "{k} {dx}");
            }
        }
    }

    #[test]
    fn a_finger_that_stays_sees_the_moves_and_blows_as_it_leaves() {
        let l = layout();
        let d = disc_of(0, W, H, l.unit);
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        assert_eq!(sent(&mut p, &l, 120), [0u16; 0]);
        assert_eq!(p.opened(), Some((0, None)));
        p.event(f(1, Phase::Up, d.x, d.y), &l);
        assert_eq!(sent(&mut p, &l, 60), [1 << 4]);
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [0u16; 0]);
        p.event(f(1, Phase::Move, d.x + 60.0, d.y), &l);
        assert_eq!(p.opened(), Some((0, Some(Side::Forward))));
        p.event(f(1, Phase::Move, d.x - 60.0, d.y), &l);
        assert_eq!(p.opened(), Some((0, Some(Side::Back))));
        // back in the middle: nothing comes of it
        p.event(f(1, Phase::Move, d.x + 10.0, d.y), &l);
        p.event(f(1, Phase::Up, d.x + 10.0, d.y), &l);
        assert_eq!(sent(&mut p, &l, 60), [0u16; 0]);
        assert_eq!(p.opened(), None);
        // held and slid: the move, and no blow before it
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [0u16; 0]);
        p.event(f(1, Phase::Move, d.x - 60.0, d.y), &l);
        p.event(f(1, Phase::Up, d.x - 60.0, d.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [1 << 4 | Z | Y]);
        // a slide shows them at once, and may still turn to the other side
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        p.event(f(1, Phase::Move, d.x + 60.0, d.y), &l);
        assert_eq!(p.opened(), Some((0, Some(Side::Forward))));
        assert_eq!(sent(&mut p, &l, 30), [0u16; 0]);
        p.event(f(1, Phase::Move, d.x - 60.0, d.y), &l);
        p.event(f(1, Phase::Up, d.x - 60.0, d.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [1 << 4 | Z | Y]);
        // taken away by the system
        p.event(f(1, Phase::Down, d.x, d.y), &l);
        sent(&mut p, &l, 30);
        p.event(f(1, Phase::Move, d.x - 60.0, d.y), &l);
        p.event(f(1, Phase::Cancel, d.x - 60.0, d.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [0u16; 0]);
    }

    #[test]
    fn one_letter_is_open_at_a_time() {
        let l = layout();
        let (a, b) = (disc_of(0, W, H, l.unit), disc_of(1, W, H, l.unit));
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, a.x, a.y), &l);
        sent(&mut p, &l, 30);
        p.event(f(2, Phase::Down, b.x, b.y), &l);
        p.event(f(2, Phase::Move, b.x + 80.0, b.y), &l);
        assert_eq!(p.opened(), Some((0, None)));
        p.event(f(2, Phase::Up, b.x + 80.0, b.y), &l);
        assert_eq!(sent(&mut p, &l, 30), [1 << 5], "its blow");
    }

    #[test]
    fn a_guard_held_does_not_turn_a_move_round() {
        let l = layout();
        let (a, y) = (disc_of(0, W, H, l.unit), disc_of(5, W, H, l.unit));
        let mut p = Pad::default();
        p.event(f(1, Phase::Down, y.x, y.y), &l);
        assert_eq!(p.mask(&l), Y);
        p.event(f(2, Phase::Down, a.x, a.y), &l);
        p.event(f(2, Phase::Up, a.x + 80.0, a.y), &l);
        for _ in 0..PRESS {
            assert_eq!(p.tick(&l) | p.mask(&l), 1 << 4 | Z);
        }
        p.tick(&l);
        assert_eq!(p.mask(&l), Y, "and guards on");
    }

    #[test]
    fn every_picture_is_there() {
        let motif = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif");
        for name in pictures() {
            let path = motif.join(format!("hud3d/{name}.webp"));
            let (w, h, rgba) = crate::uiscreen::load_image(&path).expect(&name);
            assert_eq!(rgba.len(), (w * h * 4) as usize, "{name}");
        }
        for s in SHEETS {
            let path = motif.join(format!("hud3d/{}.webp", s.name));
            let (w, h, _) = crate::uiscreen::load_image(&path).expect(s.name);
            assert!(w == h && w % CELLS == 0, "{}", s.name);
            assert_eq!(s.cell(0.0, w), Some([0, 0, w / 4, w / 4]));
            assert_eq!(s.cell(9.0, w).is_some(), s.lasts);
        }
    }
}
