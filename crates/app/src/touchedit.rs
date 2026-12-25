//! The editor of the on-screen pad (OPTIONS › CONTROLS, or BUTTON CONFIG in
//! the pause menu of a touch device): drag a control to move it, size it,
//! hide it, and make macros, buttons that press several others at once or
//! one after the other. Drawn over whatever screen is open and driven by
//! fingers alone; how solid they are drawn is set here too, for all or for
//! one; it edits a copy of `[touch]` the shell saves.

use rugen_render::{Camera, Renderer};

use crate::config::{TouchCfg, TouchMacro, TouchPlace};
use crate::lang::t;
use crate::touch::{
    BUTTONS, Disc, Finger, Layout, MAX_MACROS, MAX_STEPS, Phase, Touch, macro_label, macro_steps,
    parse_step, step_label, step_name,
};

/// Share of the height the tools take: no control goes under them (the life
/// bars are there in a fight).
const TOP: f32 = 0.21;
/// Size step of `-` and `+`.
const STEP: f32 = 0.1;
/// Opacity step of its `-` and `+`.
const FADE: f32 = 0.1;

/// Ready-made macros: the engine's own commands of more than one button.
const PRESETS: [&str; 11] = [
    "b+z",
    "a+y",
    "b+y",
    "forward+s",
    "back+s",
    "down+s",
    "back+tag",
    "forward+tag",
    "down+tag",
    "a+b",
    "a+b+c",
];

/// The buttons a step is made of, as the panel lays them out.
const KEYS: [&str; 12] = [
    "back", "down", "up", "forward", "a", "b", "c", "x", "y", "z", "s", "tag",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Stick,
    Button(usize),
    Macro(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Save,
    Cancel,
    Defaults,
    Size(f32),
    Fade(f32),
    Hide,
    NewMacro,
    EditMacro,
    // the macro panel
    Preset(usize),
    Step(usize),
    AddStep,
    DropStep,
    Key(usize),
    PanelOk,
    PanelCancel,
    Delete,
}

/// A tool on the glass: `[x, y, w, h]` in window pixels.
struct Item {
    at: [f32; 4],
    text: String,
    act: Act,
    on: bool,
}

/// The macro being made or changed.
struct Panel {
    /// Which one; none: a new one.
    index: Option<usize>,
    steps: Vec<u16>,
    at: usize,
}

/// What the shell does after a finger's event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Save,
    Cancel,
}

pub struct Editor {
    pub cfg: TouchCfg,
    selected: Option<Control>,
    /// Finger on a control, and how far from its centre it came down.
    drag: Option<(u64, Control, f32, f32)>,
    /// Finger on a tool: acts on release.
    press: Option<(u64, Act)>,
    panel: Option<Panel>,
}

impl Editor {
    pub fn new(cfg: TouchCfg) -> Self {
        Self {
            cfg,
            selected: None,
            drag: None,
            press: None,
            panel: None,
        }
    }

    /// The system's back: out of the macro panel, else done.
    pub fn back(&mut self) -> Outcome {
        self.release();
        if self.panel.take().is_some() {
            return Outcome::Stay;
        }
        Outcome::Save
    }

    /// Forget the fingers (the window lost the focus).
    pub fn release(&mut self) {
        self.drag = None;
        self.press = None;
    }

    pub fn event(&mut self, f: Finger, w: f32, h: f32) -> Outcome {
        match f.phase {
            Phase::Down if self.drag.is_none() && self.press.is_none() => {
                if let Some(act) = self.tool_at(f.x, f.y, w, h) {
                    self.press = Some((f.id, act));
                } else if self.panel.is_none() {
                    let l = Layout::of(w, h, &self.cfg);
                    self.selected = control_at(&l, f.x, f.y);
                    if let Some(c) = self.selected {
                        let d = disc_of(&l, c);
                        self.drag = Some((f.id, c, d.x - f.x, d.y - f.y));
                    }
                }
            }
            Phase::Move => {
                if let Some((id, c, dx, dy)) = self.drag
                    && id == f.id
                {
                    self.put(c, f.x + dx, f.y + dy, w, h);
                }
            }
            Phase::Up | Phase::Cancel => {
                if self.drag.is_some_and(|d| d.0 == f.id) {
                    self.drag = None;
                }
                if let Some((id, act)) = self.press
                    && id == f.id
                {
                    self.press = None;
                    if f.phase == Phase::Up && self.tool_at(f.x, f.y, w, h) == Some(act) {
                        return self.act(act, w, h);
                    }
                }
            }
            Phase::Down => {}
        }
        Outcome::Stay
    }

    fn tool_at(&self, x: f32, y: f32, w: f32, h: f32) -> Option<Act> {
        self.items(w, h)
            .into_iter()
            .find(|i| {
                let [ix, iy, iw, ih] = i.at;
                x >= ix && x <= ix + iw && y >= iy && y <= iy + ih
            })
            .map(|i| i.act)
    }

    /// The stored place of a control that is no macro, made from where it
    /// sits by default when it never moved.
    fn place(&mut self, c: Control, w: f32, h: f32) -> Option<&mut TouchPlace> {
        let name = match c {
            Control::Stick => "stick".to_string(),
            Control::Button(i) => BUTTONS[i].1.to_lowercase(),
            Control::Macro(_) => return None,
        };
        let d = disc_of(&Layout::of(w, h, &self.cfg), c);
        Some(self.cfg.places.entry(name).or_insert(TouchPlace {
            x: d.x / w,
            y: d.y / h,
            ..TouchPlace::default()
        }))
    }

    fn put(&mut self, c: Control, x: f32, y: f32, w: f32, h: f32) {
        let r = disc_of(&Layout::of(w, h, &self.cfg), c).r;
        let (lo, hi) = (h * TOP + r, h - r);
        let x = x.clamp(r, (w - r).max(r)) / w;
        let y = y.min(hi).max(lo.min(hi)) / h;
        if let Control::Macro(i) = c {
            if let Some(m) = self.cfg.macros.get_mut(i) {
                (m.x, m.y) = (x, y);
            }
        } else if let Some(p) = self.place(c, w, h) {
            (p.x, p.y) = (x, y);
        }
    }

    fn size(&self) -> f32 {
        match self.selected {
            None => self.cfg.scale,
            Some(Control::Macro(i)) => self.cfg.macros.get(i).map_or(1.0, |m| m.size),
            Some(c) => self.stored(c).map_or(1.0, |p| p.size),
        }
    }

    fn opacity(&self) -> f32 {
        let own = match self.selected {
            None => None,
            Some(Control::Macro(i)) => self.cfg.macros.get(i).and_then(|m| m.opacity),
            Some(c) => self.stored(c).and_then(|p| p.opacity),
        };
        own.unwrap_or(self.cfg.opacity)
    }

    fn stored(&self, c: Control) -> Option<&TouchPlace> {
        match c {
            Control::Stick => self.cfg.places.get("stick"),
            Control::Button(i) => self.cfg.places.get(&BUTTONS[i].1.to_lowercase()),
            Control::Macro(_) => None,
        }
    }

    fn act(&mut self, act: Act, w: f32, h: f32) -> Outcome {
        match act {
            Act::Save => return Outcome::Save,
            Act::Cancel => return Outcome::Cancel,
            // the macros stay: DELETE takes them one by one
            Act::Defaults => {
                self.cfg.places.clear();
                self.cfg.scale = TouchCfg::default().scale;
                self.cfg.set_opacity(TouchCfg::default().opacity);
                self.selected = None;
            }
            Act::Size(d) => {
                let to = |v: f32, lo, hi| (libm::roundf((v + d) * 20.0) / 20.0).clamp(lo, hi);
                match self.selected {
                    None => self.cfg.scale = to(self.cfg.scale, 0.6, 1.5),
                    Some(Control::Macro(i)) => {
                        if let Some(m) = self.cfg.macros.get_mut(i) {
                            m.size = to(m.size, 0.5, 2.0);
                        }
                    }
                    Some(c) => {
                        if let Some(p) = self.place(c, w, h) {
                            p.size = to(p.size, 0.5, 2.0);
                        }
                    }
                }
                // a grown control stays on the glass
                if let Some(c) = self.selected {
                    let at = disc_of(&Layout::of(w, h, &self.cfg), c);
                    self.put(c, at.x, at.y, w, h);
                }
            }
            Act::Fade(d) => {
                let to = (libm::roundf((self.opacity() + d) * 20.0) / 20.0).clamp(0.1, 1.0);
                match self.selected {
                    None => self.cfg.set_opacity(to),
                    Some(Control::Macro(i)) => {
                        if let Some(m) = self.cfg.macros.get_mut(i) {
                            m.opacity = Some(to);
                        }
                    }
                    Some(c) => {
                        if let Some(p) = self.place(c, w, h) {
                            p.opacity = Some(to);
                        }
                    }
                }
            }
            Act::Hide => {
                if let Some(c) = self.selected
                    && let Some(p) = self.place(c, w, h)
                {
                    p.hidden = !p.hidden;
                }
            }
            Act::NewMacro => {
                self.panel = Some(Panel {
                    index: None,
                    steps: vec![0],
                    at: 0,
                });
            }
            Act::EditMacro => {
                if let Some(Control::Macro(i)) = self.selected
                    && let Some(m) = self.cfg.macros.get(i)
                {
                    let mut steps = macro_steps(m);
                    if steps.is_empty() {
                        steps.push(0);
                    }
                    self.panel = Some(Panel {
                        index: Some(i),
                        steps,
                        at: 0,
                    });
                }
            }
            Act::Delete => {
                let at = match (&self.panel, self.selected) {
                    (Some(p), _) => p.index,
                    (None, Some(Control::Macro(i))) => Some(i),
                    _ => None,
                };
                if let Some(i) = at.filter(|i| *i < self.cfg.macros.len()) {
                    self.cfg.macros.remove(i);
                }
                self.panel = None;
                self.selected = None;
            }
            Act::PanelCancel => self.panel = None,
            Act::PanelOk => self.finish_macro(w, h),
            Act::Preset(_) | Act::Step(_) | Act::AddStep | Act::DropStep | Act::Key(_) => {
                if let Some(p) = self.panel.as_mut() {
                    p.act(act);
                }
            }
        }
        Outcome::Stay
    }

    fn finish_macro(&mut self, w: f32, h: f32) {
        let Some(p) = self.panel.take() else {
            return;
        };
        let steps: Vec<String> = p
            .steps
            .iter()
            .filter(|b| **b != 0)
            .map(|b| step_name(*b))
            .collect();
        if steps.is_empty() {
            return;
        }
        if let Some(m) = p.index.and_then(|i| self.cfg.macros.get_mut(i)) {
            m.steps = steps;
            return;
        }
        let (x, y) = self.free_spot(w, h);
        self.cfg.macros.push(TouchMacro {
            steps,
            x,
            y,
            size: 1.0,
            opacity: None,
        });
        self.selected = Some(Control::Macro(self.cfg.macros.len() - 1));
    }

    /// Where a new macro lands: the spot farthest from every other control
    /// among a few within a thumb's reach.
    fn free_spot(&self, w: f32, h: f32) -> (f32, f32) {
        let l = Layout::of(w, h, &self.cfg);
        let others: Vec<Disc> = std::iter::once(l.stick)
            .chain(l.buttons.iter().copied())
            .chain(l.macros.iter().copied())
            .collect();
        let room = |x: f32, y: f32| {
            others
                .iter()
                .map(|d| libm::hypotf(d.x - x * w, d.y - y * h) - d.r)
                .fold(f32::MAX, f32::min)
        };
        let mut best = (0.5, 0.5, f32::MIN);
        for y in [0.62, 0.48, 0.34, 0.76] {
            for x in [0.62, 0.55, 0.7, 0.4, 0.3, 0.08, 0.18, 0.93] {
                // the thumb that presses is the right one
                let right = if x > 0.5 { h * 0.05 } else { 0.0 };
                let k = room(x, y).min(h * 0.12) + right;
                if k > best.2 {
                    best = (x, y, k);
                }
            }
        }
        (best.0, best.1)
    }

    /// Everything that can be tapped now.
    fn items(&self, w: f32, h: f32) -> Vec<Item> {
        match &self.panel {
            Some(p) => p.items(w, h),
            None => self.tools(w, h),
        }
    }

    fn tools(&self, w: f32, h: f32) -> Vec<Item> {
        let u = h.min(w * 0.5625);
        let (bh, y1, y2) = (0.078 * u, 0.02 * u, 0.112 * u);
        let mut out = Vec::new();
        let mut put = |x: f32, y: f32, bw: f32, text: &str, act| {
            out.push(Item {
                at: [x, y, bw, bh],
                text: text.to_string(),
                act,
                on: false,
            });
        };
        let side = 0.3 * u;
        put(0.02 * u, y1, side, t("online.cancel"), Act::Cancel);
        put(w - 0.02 * u - side, y1, side, t("options.save"), Act::Save);
        // between them: how solid
        let [x, _, bw, _] = Self::fade_box(w, h);
        put(x - 0.1 * u, y1, 0.1 * u, "-", Act::Fade(-FADE));
        put(x + bw, y1, 0.1 * u, "+", Act::Fade(FADE));
        // the second row, centred: size, then what the selection offers
        let mut row: Vec<(f32, String, Option<Act>)> = vec![
            (0.1, "-".into(), Some(Act::Size(-STEP))),
            (0.3, String::new(), None), // the size, drawn as text
            (0.1, "+".into(), Some(Act::Size(STEP))),
        ];
        match self.selected {
            Some(Control::Macro(_)) => {
                row.push((0.28, t("touchpad.edit").into(), Some(Act::EditMacro)));
                row.push((0.28, t("online.remove").into(), Some(Act::Delete)));
            }
            Some(Control::Button(i)) if BUTTONS[i].1 != "START" => {
                let hidden = self.stored(Control::Button(i)).is_some_and(|p| p.hidden);
                let text = if hidden {
                    t("profile.show")
                } else {
                    t("profile.hide")
                };
                row.push((0.28, text.into(), Some(Act::Hide)));
            }
            _ => {}
        }
        if self.cfg.macros.len() < MAX_MACROS {
            row.push((0.28, t("touchpad.new_macro").into(), Some(Act::NewMacro)));
        }
        row.push((0.28, t("common.defaults").into(), Some(Act::Defaults)));
        let gap = 0.015 * u;
        let width: f32 = row.iter().map(|(k, ..)| k * u + gap).sum::<f32>() - gap;
        let mut x = (w - width) / 2.0;
        for (k, text, act) in row {
            if let Some(act) = act {
                put(x, y2, k * u, &text, act);
            }
            x += k * u + gap;
        }
        out
    }

    /// Where the opacity is written.
    fn fade_box(w: f32, h: f32) -> [f32; 4] {
        let u = h.min(w * 0.5625);
        [w / 2.0 - 0.36 * u, 0.02 * u, 0.72 * u, 0.078 * u]
    }

    /// Where the size is written: between `-` and `+`.
    fn size_box(&self, w: f32, h: f32) -> Option<[f32; 4]> {
        let items = self.tools(w, h);
        let find = |plus: bool| {
            items
                .iter()
                .find(|i| matches!(i.act, Act::Size(d) if (d > 0.0) == plus))
        };
        let (a, b) = (find(false)?.at, find(true)?.at);
        let x = a[0] + a[2];
        Some([x, a[1], b[0] - x, a[3]])
    }

    fn selected_name(&self) -> String {
        match self.selected {
            None => t("training.all").to_string(),
            Some(Control::Stick) => step_label(15),
            Some(Control::Button(i)) => BUTTONS[i].1.to_string(),
            Some(Control::Macro(_)) => t("touchpad.macro").to_string(),
        }
    }

    pub fn draw(&self, r: &mut Renderer, cam: &Camera, touch: &mut Touch) {
        let (w, h) = r.size();
        let (w, h) = (w as f32, h as f32);
        let u = h.min(w * 0.5625);
        fill(r, cam, [0.0, 0.0, w, h], [0.05, 0.05, 0.08, 1.0]);
        // a grid to line things up by
        let cell = u / 10.0;
        let line = [1.0, 1.0, 1.0, 0.06];
        for i in 1..=(w / cell) as i32 {
            fill(r, cam, [i as f32 * cell, h * TOP, 1.0, h], line);
        }
        for i in 1..=(h / cell) as i32 {
            let y = i as f32 * cell;
            if y > h * TOP {
                fill(r, cam, [0.0, y, w, 1.0], line);
            }
        }
        let l = Layout::of(w, h, &self.cfg);
        // each as solid as in a fight, the selected one in a frame
        let mut put = |r: &mut Renderer, c: Control, a: Option<f32>, label: &str| {
            let d = disc_of(&l, c);
            if self.selected == Some(c) {
                corners(r, cam, d, (u * 0.005).max(2.0));
            }
            let a = a.map_or(0.12, |a| touch.at_rest(a));
            touch.draw_disc(r, cam, d, a, label);
        };
        let stick = self.cfg.opacity_of("stick");
        put(r, Control::Stick, Some(stick * 0.6), "");
        for (i, (_, label)) in BUTTONS.iter().enumerate() {
            let a = (!l.hidden[i]).then(|| self.cfg.opacity_of(label));
            put(r, Control::Button(i), a, label);
        }
        for (i, m) in self.cfg.macros.iter().take(MAX_MACROS).enumerate() {
            let a = m.opacity.unwrap_or(self.cfg.opacity);
            put(r, Control::Macro(i), Some(a), &macro_label(m));
        }
        fill(r, cam, [0.0, 0.0, w, h * TOP], [0.0, 0.0, 0.0, 0.85]);
        let white = [1.0; 4];
        let dim = [0.75, 0.75, 0.8, 1.0];
        if let Some(p) = &self.panel {
            fill(r, cam, [0.0, 0.0, w, h], [0.04, 0.04, 0.07, 0.97]);
            let left = (w - PANEL_W * u) / 2.0;
            let row = |y: f32, k: f32| [left, y * u, PANEL_W * u, k * u];
            touch.draw_word(r, cam, t("touchpad.macro"), row(0.025, 0.055), white);
            touch.draw_word(r, cam, t("touchpad.panel_help"), row(0.09, 0.034), dim);
            touch.draw_word(r, cam, t("touchpad.steps_help"), row(0.355, 0.034), dim);
            touch.draw_word(r, cam, t("touchpad.online_note"), row(0.8, 0.034), dim);
            debug_assert!(p.at < p.steps.len());
        } else {
            let at = [0.02 * u, h * TOP + 0.012 * u, w - 0.04 * u, 0.034 * u];
            touch.draw_word(r, cam, t("touchpad.help"), at, dim);
            let mut text = format!(
                "{} {}%",
                t("touchpad.opacity"),
                libm::roundf(self.opacity() * 100.0)
            );
            if self.selected.is_some() {
                text = format!("{}: {text}", self.selected_name());
            }
            touch.draw_word(r, cam, &text, inset(Self::fade_box(w, h), 0.22), white);
            if let Some(at) = self.size_box(w, h) {
                let text = format!(
                    "{} {}%",
                    self.selected_name(),
                    libm::roundf(self.size() * 100.0)
                );
                touch.draw_word(r, cam, &text, inset(at, 0.22), white);
            }
        }
        for i in self.items(w, h) {
            let held = self.press.is_some_and(|(_, a)| a == i.act);
            let color = match (i.on, held) {
                (_, true) => [1.0, 1.0, 1.0, 1.0],
                (true, _) => [0.85, 0.13, 0.13, 1.0],
                _ => [0.2, 0.2, 0.26, 1.0],
            };
            let skinned = touch.draw_plate(r, cam, i.at, i.on, held);
            if !skinned {
                fill(r, cam, i.at, color);
            }
            let ink = if held && !skinned {
                [0.0, 0.0, 0.0, 1.0]
            } else {
                white
            };
            touch.draw_word(r, cam, &i.text, inset(i.at, 0.24), ink);
        }
    }
}

/// Width of the macro panel (of the pad's unit).
const PANEL_W: f32 = 1.6;

impl Panel {
    fn act(&mut self, act: Act) {
        match act {
            // a preset is a whole macro of one step
            Act::Preset(i) => {
                self.steps = vec![parse_step(PRESETS[i])];
                self.at = 0;
            }
            Act::Step(i) => self.at = i.min(self.steps.len() - 1),
            Act::AddStep if self.steps.len() < MAX_STEPS => {
                self.at += 1;
                self.steps.insert(self.at, 0);
            }
            Act::DropStep if self.steps.len() > 1 => {
                self.steps.remove(self.at);
                self.at = self.at.min(self.steps.len() - 1);
            }
            Act::Key(i) => {
                let bit = parse_step(KEYS[i]);
                let s = &mut self.steps[self.at];
                *s ^= bit;
                // up against down, back against forward
                let other = match bit {
                    1 | 4 => bit << 1,
                    2 | 8 => bit >> 1,
                    _ => 0,
                };
                if *s & bit != 0 {
                    *s &= !other;
                }
            }
            _ => {}
        }
    }

    fn items(&self, w: f32, h: f32) -> Vec<Item> {
        let u = h.min(w * 0.5625);
        let left = (w - PANEL_W * u) / 2.0;
        let gap = 0.012;
        let mut out = Vec::new();
        // `n` cells of a row that would hold `of`
        let mut row = |y: f32, bh: f32, of: usize, cells: Vec<(String, Act, bool)>| {
            let bw = (PANEL_W + gap) / of as f32 - gap;
            for (i, (text, act, on)) in cells.into_iter().enumerate() {
                let x = left + i as f32 * (bw + gap) * u;
                out.push(Item {
                    at: [x, y * u, bw * u, bh * u],
                    text,
                    act,
                    on,
                });
            }
        };
        let presets: Vec<(String, Act, bool)> = PRESETS
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let bits = parse_step(p);
                (step_label(bits), Act::Preset(i), self.steps == [bits])
            })
            .collect();
        row(0.14, 0.085, 6, presets[..6].to_vec());
        row(0.24, 0.085, 6, presets[6..].to_vec());
        let mut steps: Vec<(String, Act, bool)> = self
            .steps
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let text = if *b == 0 {
                    "...".to_string()
                } else {
                    step_label(*b)
                };
                (text, Act::Step(i), i == self.at)
            })
            .collect();
        if self.steps.len() < MAX_STEPS {
            steps.push(("+".into(), Act::AddStep, false));
        }
        if self.steps.len() > 1 {
            steps.push(("-".into(), Act::DropStep, false));
        }
        row(0.405, 0.095, MAX_STEPS + 1, steps);
        let now = self.steps[self.at];
        let keys: Vec<(String, Act, bool)> = KEYS
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let bit = parse_step(k);
                (step_label(bit), Act::Key(i), now & bit != 0)
            })
            .collect();
        row(0.53, 0.115, 6, keys[..6].to_vec());
        row(0.66, 0.115, 6, keys[6..].to_vec());
        let mut end = vec![(t("online.cancel").to_string(), Act::PanelCancel, false)];
        if self.index.is_some() {
            end.push((t("online.remove").to_string(), Act::Delete, false));
        }
        if self.steps.iter().any(|b| *b != 0) {
            end.push((t("common.ok").to_string(), Act::PanelOk, false));
        }
        let n = end.len();
        row(0.865, 0.1, n, end);
        out
    }
}

/// `[x, y, w, h]` less a share of its height on every side.
fn inset(at: [f32; 4], k: f32) -> [f32; 4] {
    let d = at[3] * k;
    [at[0] + d, at[1] + d, at[2] - 2.0 * d, at[3] - 2.0 * d]
}

fn fill(r: &mut Renderer, cam: &Camera, at: [f32; 4], color: [f32; 4]) {
    let (corner, px) = crate::touch::view(r, cam);
    let p = |x: f32, y: f32| [corner[0] + x * px[0], corner[1] + y * px[1]];
    r.rect(p(at[0], at[1]), p(at[0] + at[2], at[1] + at[3]), color);
}

/// The four corners of a frame around `d`, `t` thick.
fn corners(r: &mut Renderer, cam: &Camera, d: Disc, t: f32) {
    let (k, len) = (d.r * 1.1, d.r * 0.4);
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (x, y) = (d.x + sx * k, d.y + sy * k);
        let from = |at: f32, s: f32, len: f32| if s > 0.0 { at - len } else { at };
        fill(r, cam, [from(x, sx, len), from(y, sy, t), len, t], [1.0; 4]);
        fill(r, cam, [from(x, sx, t), from(y, sy, len), t, len], [1.0; 4]);
    }
}

fn disc_of(l: &Layout, c: Control) -> Disc {
    match c {
        Control::Stick => l.stick,
        Control::Button(i) => l.buttons[i],
        Control::Macro(i) => l.macros.get(i).copied().unwrap_or(l.stick),
    }
}

/// The control a finger picks up: the nearest one it is on.
fn control_at(l: &Layout, x: f32, y: f32) -> Option<Control> {
    let macros = (0..l.macros.len()).map(Control::Macro);
    let buttons = (0..l.buttons.len()).map(Control::Button);
    macros
        .chain(buttons)
        .chain([Control::Stick])
        .map(|c| {
            let d = disc_of(l, c);
            (c, libm::hypotf(d.x - x, d.y - y) / d.r)
        })
        .filter(|(_, k)| *k <= 1.15)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 2400.0;
    const H: f32 = 1080.0;

    fn tap(e: &mut Editor, act: Act) -> Outcome {
        let [x, y, w, h] = e
            .items(W, H)
            .iter()
            .find(|i| i.act == act)
            .unwrap_or_else(|| panic!("{act:?} is not offered"))
            .at;
        finger(e, Phase::Down, x + w / 2.0, y + h / 2.0);
        finger(e, Phase::Up, x + w / 2.0, y + h / 2.0)
    }

    fn finger(e: &mut Editor, phase: Phase, x: f32, y: f32) -> Outcome {
        e.event(Finger { id: 1, phase, x, y }, W, H)
    }

    fn key(name: &str) -> Act {
        Act::Key(KEYS.iter().position(|k| *k == name).unwrap())
    }

    /// A dragged button stays where it was let go, alone, on every screen
    /// of that shape; never off the glass nor under the tools.
    #[test]
    fn a_control_is_dragged_and_sized() {
        let mut e = Editor::new(TouchCfg::default());
        let before = Layout::of(W, H, &e.cfg);
        let a = before.buttons[0];
        finger(&mut e, Phase::Down, a.x + 10.0, a.y);
        finger(&mut e, Phase::Move, 1210.0, 600.0);
        finger(&mut e, Phase::Up, 1210.0, 600.0);
        let l = Layout::of(W, H, &e.cfg);
        assert!((l.buttons[0].x - 1200.0).abs() < 1.0 && (l.buttons[0].y - 600.0).abs() < 1.0);
        assert_eq!(l.buttons[1..], before.buttons[1..]);
        assert_eq!(l.stick, before.stick);
        let half = Layout::of(W / 2.0, H / 2.0, &e.cfg).buttons[0];
        assert!((half.x - 600.0).abs() < 1.0 && (half.y - 300.0).abs() < 1.0);
        tap(&mut e, Act::Size(STEP));
        let big = Layout::of(W, H, &e.cfg).buttons[0];
        assert!((big.r / a.r - 1.1).abs() < 0.01);
        finger(&mut e, Phase::Down, big.x, big.y);
        finger(&mut e, Phase::Move, 9000.0, -50.0);
        finger(&mut e, Phase::Up, 9000.0, -50.0);
        let d = Layout::of(W, H, &e.cfg).buttons[0];
        assert!(d.x + d.r <= W + 0.5 && d.y - d.r >= H * TOP - 0.5);
        tap(&mut e, Act::Defaults);
        assert_eq!(Layout::of(W, H, &e.cfg), before);
    }

    /// All together, or one alone; it is kept in the file, and all together
    /// again takes the one along.
    #[test]
    fn the_opacity_is_set_for_all_or_for_one() {
        let mut e = Editor::new(TouchCfg::default());
        e.cfg.macros.push(TouchMacro::default());
        tap(&mut e, Act::Fade(-FADE));
        assert!((e.cfg.opacity - 0.4).abs() < 0.001);
        e.selected = Some(Control::Button(0));
        let name = BUTTONS[0].1;
        tap(&mut e, Act::Fade(FADE));
        tap(&mut e, Act::Fade(FADE));
        assert!((e.cfg.opacity_of(name) - 0.6).abs() < 0.001);
        assert!((e.cfg.opacity_of(BUTTONS[1].1) - 0.4).abs() < 0.001);
        e.selected = Some(Control::Macro(0));
        for _ in 0..9 {
            tap(&mut e, Act::Fade(-FADE));
        }
        assert_eq!(e.cfg.macros[0].opacity, Some(0.1), "never out of sight");
        let text = toml::to_string(&e.cfg).unwrap();
        assert_eq!(toml::from_str::<TouchCfg>(&text).unwrap(), e.cfg);
        e.selected = None;
        tap(&mut e, Act::Fade(FADE));
        assert!((e.cfg.opacity_of(name) - 0.5).abs() < 0.001);
        assert_eq!(e.cfg.macros[0].opacity, None);
    }

    #[test]
    fn a_button_hides_but_start_does_not() {
        let mut e = Editor::new(TouchCfg::default());
        e.selected = Some(Control::Button(3));
        tap(&mut e, Act::Hide);
        assert!(Layout::of(W, H, &e.cfg).hidden[3]);
        let start = BUTTONS.iter().position(|b| b.1 == "START").unwrap();
        e.selected = Some(Control::Button(start));
        assert!(e.items(W, H).iter().all(|i| i.act != Act::Hide));
    }

    #[test]
    fn a_macro_is_made_changed_and_deleted() {
        let mut e = Editor::new(TouchCfg::default());
        tap(&mut e, Act::NewMacro);
        assert!(
            e.items(W, H).iter().all(|i| i.act != Act::PanelOk),
            "nothing to keep yet"
        );
        tap(&mut e, key("down"));
        tap(&mut e, Act::AddStep);
        tap(&mut e, key("back"));
        tap(&mut e, key("forward")); // takes back's place
        tap(&mut e, key("a"));
        tap(&mut e, Act::PanelOk);
        assert_eq!(e.cfg.macros[0].steps, ["down", "forward+a"]);
        // it lands clear of the others
        let l = Layout::of(W, H, &e.cfg);
        let m = l.macros[0];
        for d in l.buttons.iter().chain([&l.stick]) {
            assert!(libm::hypotf(d.x - m.x, d.y - m.y) > d.r + m.r, "{d:?}");
        }
        tap(&mut e, Act::EditMacro);
        tap(&mut e, Act::Preset(0));
        tap(&mut e, Act::PanelOk);
        assert_eq!(e.cfg.macros[0].steps, ["b+z"]);
        assert_eq!(e.cfg.macros.len(), 1);
        tap(&mut e, Act::EditMacro);
        assert_eq!(e.back(), Outcome::Stay, "back leaves the panel first");
        tap(&mut e, Act::Delete);
        assert!(e.cfg.macros.is_empty());
        assert_eq!(tap(&mut e, Act::Save), Outcome::Save);
        assert_eq!(tap(&mut e, Act::Cancel), Outcome::Cancel);
    }

    /// Every tool is on the glass and on no other one, whatever the screen.
    #[test]
    fn the_tools_fit_every_screen() {
        for (w, h) in [
            (W, H),
            (1280.0, 720.0),
            (2560.0, 1600.0),
            (2176.0, 1812.0),
            (2400.0, 1000.0),
        ] {
            let mut e = Editor::new(TouchCfg::default());
            e.cfg.macros.push(TouchMacro::default());
            let mut views = vec![e.items(w, h)];
            for c in [Control::Macro(0), Control::Button(0), Control::Stick] {
                e.selected = Some(c);
                views.push(e.items(w, h));
            }
            for n in [1, MAX_STEPS] {
                e.panel = Some(Panel {
                    index: Some(0),
                    steps: vec![1; n],
                    at: 0,
                });
                views.push(e.items(w, h));
            }
            for v in views {
                for (i, a) in v.iter().enumerate() {
                    let [x, y, iw, ih] = a.at;
                    assert!(
                        x >= 0.0 && y >= 0.0 && x + iw <= w + 0.5 && y + ih <= h,
                        "{:?} {w}x{h}",
                        a.act
                    );
                    for b in &v[i + 1..] {
                        let [bx, by, bw, bh] = b.at;
                        assert!(
                            x + iw <= bx + 0.5
                                || bx + bw <= x + 0.5
                                || y + ih <= by
                                || by + bh <= y,
                            "{:?} on {:?} {w}x{h}",
                            a.act,
                            b.act
                        );
                    }
                }
            }
        }
    }
}
