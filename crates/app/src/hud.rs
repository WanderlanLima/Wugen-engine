//! The fight HUD as a screen. A theme with a `ui/hud.toml` lays out all that
//! shows over a fight like its menus (`crates/ui`): bars, names, clock, combo
//! counters, announcements, speech, the online menu, TRAINING's displays. This
//! module follows the fight and hands that screen its numbers every tick; a
//! theme without the file keeps the sprites of its `fight.def`
//! ([`crate::lifebar`]).
//!
//! The screen is 1280x720 like every other, `dock` puts each side on its edge
//! of a wider window. Fonts are the `fight.def`'s (`[Files] fontN`). Data:
//!
//! - `bars` (false while a fighter hides them, the calls stay), `slide` 0..1
//!   (how far they are in; `top` and `clock_y` are where that puts the sides
//!   and the clock), `size` (the FIGHT TEXT option),
//! - `p1` / `p2`: `name face has_face life trail` (percent) `low beat hit
//!   shake wins[] {on}` (rounds won, an arena's lives left) `level full cell_w
//!   cells[] {w x full some} cpu tag_key`, `cells_in` (the same, filling from
//!   the clock), `life_text`, `bare` (neither of the next two gauges is on),
//!   the guard's and the dizzy points `wear` / `daze {on fill low}` (only on
//!   while some are gone),
//!   the dash gauge `dash {on fill ready low out mega}`, the Break System
//!   `guard {on fill marks[] {on}}`, `combo {on hits damage has_damage live
//!   hot in x}`, a team's `team[] {name state face has_face life red fallen up}`,
//!   call-outs `calls[] {text in x}`, `chips[] {row[] {text mark}}` (items,
//!   support, status; one of `item status world ready support class`),
//!   TRAINING's `meter {on title moves contact damage guard}` and `inputs[] {frames dir keys
//!   new fade}`. What piles up under the bars has its place in `team_y chips_y
//!   meter_y inputs_y calls_y combo_y`, `aside` is how far the last two keep from
//!   the edge; `say {on text alpha x y}` is a bubble
//!   whose tail ends at x, y,
//! - `clock {on text inf hot beat}`, `round`, the Flow Grid `flow {on fill
//!   plain hot cold both turn state}`,
//! - `call` (ROUND n, FIGHT, K.O...): `on text scale alpha flash ring band`
//!   and one of `round fight ko over win draw`, `hot` / `cold` (who won),
//! - `board`: the score board of the end ([`crate::board::Board::data`] and its
//!   `y`), `call_y` where the announcement is meanwhile,
//! - `strip {on left right}` (a run's), `caption {on text alpha}`,
//!   `intro {on x1 x2 alpha}` (the cards of a match's intro, `x1` / `x2` 0
//!   when they are in; `p1.big has_big` are their portraits),
//! - `ask {on title line rows[] {name help both alone on} rows_h note warn calm
//!   won menu}` (`rows_h`: 54 a row): the online
//!   menu, a run's pick, the win over a player who left; `lesson {on title text
//!   note}`, `rec {on text red}`, `watch {on tag live wait busy fill}`, `link
//!   {on bars[] {on} label unstable good}`.
//!
//! `ui/super.toml` next to it is the band behind the fighters while a super
//! starts: `hot` / `cold` (whose it is), `name`, `image has_image` (the big
//! portrait), `k` 0..1 how far it is in, `band` the same in percent, `x` where
//! the portrait slides.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rugen_render::{Camera, Renderer};
use rugen_sim::World;
use rugen_sim::team::TeamMode;
use rugen_ui::{Nav, ScreenDef, Ui};
use serde_json::{Value, json};

use crate::lang::{t, tf};
use crate::lifebar::Portrait;
use crate::perkhud::{Line, LineKind};
use crate::sprites::{FontGpu, SpriteSheet};
use crate::uiscreen::{Cached, Host};

/// Life below this share is low.
const LOW: f32 = 0.25;
/// Ticks the damage trail waits before it drains.
const TRAIL_WAIT: i32 = 26;
/// Ticks a combo counter stays after the combo.
const COMBO_STAYS: i32 = 80;
/// Ticks K.O. and TIME OVER have before the winner's name.
const KO_STAYS: i32 = 54;
/// The clock hurries from here on.
const HURRY: i32 = 10;
/// Cells of a power bar at most.
const CELLS: i32 = 5;
/// Where the lines under the bars start, and what each kind of them takes.
const UNDER: f32 = 136.0;
const PARTNER_H: f32 = 38.0;
const CHIP_H: f32 = 25.0;
const CALL_H: f32 = 36.0;
/// Chips in a row.
const CHIPS: usize = 3;
/// Letters of a chip at most.
const CHIP_TEXT: usize = 20;
const METER_H: f32 = 110.0;
/// Lines of the input display, and the room they take from the edge.
const INPUTS: usize = 9;
const INPUTS_W: f32 = 172.0;
/// The big portrait of a super's band.
const SUPER_ART: &str = "big:super";
/// Ticks a frame catches up at most.
const MOST_TICKS: i32 = 8;

/// What an announcement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Round,
    Fight,
    Ko,
    /// TIME OVER and DOUBLE K.O.
    Over,
    /// The team that won.
    Win(usize),
    Draw,
}

#[derive(Clone, Debug)]
struct Call {
    kind: CallKind,
    text: String,
    age: i32,
    time: i32,
}

/// What the engine knows beyond the world, for one frame.
#[derive(Default)]
pub struct Extras {
    /// Sides the computer plays, where that is worth a tag.
    pub cpu: [bool; 2],
    pub tag_keys: [Option<String>; 2],
    /// Call-outs per side: text, ticks shown, ticks left.
    pub calls: [Vec<(String, i32, i32)>; 2],
    /// A CHALLENGE run's line under the clock.
    pub strip: Option<(String, String)>,
    /// The narrator's line and how strongly it shows.
    pub caption: Option<(String, f32)>,
    /// Items, support and status per side.
    pub perks: [Vec<Line>; 2],
    /// How far the intro's cards are in (0..1), and their big portraits.
    pub cards: f32,
    pub big: [Option<Portrait>; 2],
    /// An `[Arena]` fight: lives instead of rounds.
    pub arena: bool,
    /// The score board ([`crate::board::Board::data`]; null: not up).
    pub board: Value,
    pub say: [Option<Say>; 2],
    pub ask: Option<Ask>,
    pub watch: Option<Watch>,
    pub link: Option<Link>,
    /// The tutorial's title, text and note.
    pub lesson: Option<[String; 3]>,
    pub drill: Drill,
}

/// A line over a fighter's head.
#[derive(Clone, Debug)]
pub struct Say {
    pub text: String,
    pub alpha: f32,
    /// The spot over its head, in shares of the window.
    pub head: [f32; 2],
}

/// A question over the fight: the online menu, what a run picks next; or the
/// news that the other player left.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub title: String,
    /// One more line under the title.
    pub line: String,
    /// What there is to pick, each with a word about it.
    pub rows: Vec<[String; 2]>,
    pub at: usize,
    pub note: String,
    /// The note is a warning.
    pub warn: bool,
    /// The fight is won: nothing to pick.
    pub won: bool,
}

/// A fight somebody else plays.
#[derive(Clone, Debug)]
pub struct Watch {
    pub tag: String,
    /// It runs right now; a replay does not.
    pub live: bool,
    /// What the viewer waits for, and how far that is (0..1) if it is known.
    pub wait: Option<(String, Option<f32>)>,
}

/// The connection of an online match.
#[derive(Clone, Debug)]
pub struct Link {
    /// 0..=4, from the ping.
    pub bars: u8,
    pub label: String,
    pub unstable: bool,
}

/// TRAINING's displays.
#[derive(Clone, Debug, Default)]
pub struct Drill {
    /// The recorder's line, and whether it records.
    pub recorder: Option<(String, bool)>,
    /// INPUT DISPLAY per side, newest first: frames held, direction (numpad),
    /// keys.
    pub inputs: [Vec<(String, u8, String)>; 2],
    /// FRAME DATA per side: what was measured, and its lines.
    pub meters: [Option<[String; 5]>; 2],
}

/// What a HUD screen is drawn with.
pub struct Kit<'a> {
    pub r: &'a mut Renderer,
    /// The `fight.def`'s.
    pub fonts: &'a mut HashMap<i32, FontGpu>,
    pub sheet: &'a mut SpriteSheet,
    /// The window's corners in the world: left, top, right, bottom.
    pub view: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default)]
struct Side {
    seen: bool,
    who: usize,
    life: f32,
    trail: f32,
    wait: i32,
    /// Ticks since life was lost last.
    hurt: i32,
    combo: Combo,
}

/// The combo a side is landing.
#[derive(Clone, Copy, Debug, Default)]
struct Combo {
    hits: i32,
    age: i32,
    left: i32,
    /// The other side's life when it began, and what it cost so far.
    from: f32,
    damage: f32,
}

pub struct Hud {
    ui: Ui,
    /// The screen has a place for the score board.
    board: bool,
    /// The band behind the fighters while a super starts.
    band: Option<Ui>,
    motif: PathBuf,
    textures: HashMap<String, Cached>,
    /// Ticks the fight ran since the last frame.
    due: i32,
    sides: [Side; 2],
    /// How far the intro's cards were in, a tick ago.
    cards: f32,
    call: Option<Call>,
    /// What follows it.
    next: Option<Call>,
    /// How far the bars are in, 0..1.
    slide: f32,
    tick: i32,
}

/// The HUD screens of `chain`, the theme's own first (the next one stands in
/// for one that does not parse). A `fight.def` with no screen next to it ends
/// the search: its bars are sprites.
fn screens(chain: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in chain {
        let screen = dir.join("ui/hud.toml");
        if screen.is_file() {
            found.push(screen);
        } else if dir.join("fight.def").is_file() {
            break;
        }
    }
    found
}

fn read_screen(path: &Path) -> Option<Ui> {
    let read = std::fs::read_to_string(path).map_err(anyhow::Error::from);
    let def = read.and_then(|text| {
        ScreenDef::parse_for(&text, crate::deck::screen_profile()).map_err(anyhow::Error::from)
    });
    match def {
        Ok(def) => Some(Ui::new(def, Value::Null)),
        Err(e) => {
            log::warn!("{}: {e:#}", path.display());
            None
        }
    }
}

impl Hud {
    /// The HUD of the theme `motif`, if it has a screen for it.
    pub fn load(motif: &Path, chain: &[PathBuf]) -> Option<Self> {
        let read = |path: PathBuf| Some((read_screen(&path)?, path));
        let (ui, path) = screens(chain).into_iter().find_map(read)?;
        let band = path.with_file_name("super.toml");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        Some(Self {
            ui,
            board: text.contains("\"board.on\""),
            band: band.is_file().then(|| read_screen(&band)).flatten(),
            motif: motif.to_path_buf(),
            textures: HashMap::new(),
            due: 0,
            sides: Default::default(),
            cards: 0.0,
            call: None,
            next: None,
            slide: 0.0,
            tick: 0,
        })
    }

    pub fn has_board(&self) -> bool {
        self.board
    }

    /// The match is over: its own pictures go (portraits are the match's).
    pub fn release_gpu(&mut self, r: &mut Renderer) {
        for (key, c) in self.textures.drain() {
            if let Some((tex, ..)) = c
                && !borrowed(&key)
                && !key.starts_with("sff:")
            {
                r.free_texture(tex);
            }
        }
    }

    pub fn step(&mut self) {
        self.due += 1;
    }

    /// Put an announcement up, in the place of the last one.
    pub fn call(&mut self, kind: CallKind, text: &str, time: i32) {
        let c = Call {
            kind,
            text: text.to_uppercase(),
            age: 0,
            time: time.max(1),
        };
        self.next = None;
        match self.call.as_mut() {
            // who won is known ten ticks after the K.O.: that has its moment
            Some(up)
                if matches!(kind, CallKind::Win(_))
                    && matches!(up.kind, CallKind::Ko | CallKind::Over)
                    && up.age < KO_STAYS =>
            {
                up.time = up.time.min(KO_STAYS);
                self.next = Some(c);
            }
            _ => self.call = Some(c),
        }
    }

    fn age_call(&mut self) {
        if let Some(c) = self.call.as_mut() {
            c.age += 1;
            if c.age >= c.time {
                self.call = self.next.take();
            }
        }
    }

    /// Follow the fight by one tick.
    fn follow(&mut self, w: &World, bars: bool) {
        self.tick += 1;
        let goal = f32::from(u8::from(bars));
        self.slide += (goal - self.slide).clamp(-1.0 / 14.0, 1.0 / 22.0);
        self.age_call();
        let mut lives = [None; 2];
        for (side, s) in self.sides.iter_mut().enumerate() {
            let Some(i) = w.shown_leader(side) else {
                continue;
            };
            let p = &w.players[i];
            let life = (p.life.max(0) as f32 / p.life_max.max(1) as f32).min(1.0);
            lives[side] = Some((life, s.life, p.received_hits));
            if !s.seen || s.who != i {
                (s.seen, s.who, s.trail, s.wait) = (true, i, life, 0);
                (s.life, s.hurt) = (life, i32::MAX / 2);
                lives[side] = Some((life, life, p.received_hits));
            }
            s.hurt = s.hurt.saturating_add(1);
            if life < s.life - 0.0005 {
                (s.wait, s.hurt) = (TRAIL_WAIT, 0);
            }
            s.life = life;
            if life >= s.trail {
                s.trail = life;
            } else if s.wait > 0 {
                s.wait -= 1;
            } else {
                let step = ((s.trail - life) * 0.09).max(0.004);
                s.trail = (s.trail - step).max(life);
            }
        }
        for side in 0..2 {
            let c = &mut self.sides[side].combo;
            c.age = c.age.saturating_add(1);
            let Some((life, before, hits)) = lives[1 - side] else {
                continue;
            };
            if hits >= 1 && (hits < c.hits || c.left < COMBO_STAYS) {
                // the first hit: the life it took counts too
                *c = Combo {
                    from: before,
                    ..Default::default()
                };
            }
            if hits >= 1 {
                c.hits = hits;
                c.left = COMBO_STAYS;
                c.damage = c.damage.max(c.from - life);
            } else if c.left > 0 {
                c.left -= 1;
            }
        }
    }

    /// Advance to the ticks the fight ran and queue this frame's draws.
    /// `faces`: every player's portrait. `shown`: the bars, and the
    /// announcements (a fighter's intro can hide either).
    pub fn draw(
        &mut self,
        kit: &mut Kit,
        w: &World,
        faces: &[Option<Portrait>],
        size: f32,
        [bars, calls]: [bool; 2],
        more: &Extras,
    ) {
        // the portraits change with the palette: named anew every frame
        self.textures.retain(|k, _| !borrowed(k) || k == SUPER_ART);
        for (i, f) in faces.iter().enumerate() {
            self.lend(kit.r, format!("face:{i}"), *f);
        }
        for (i, f) in more.big.iter().enumerate() {
            self.lend(kit.r, format!("big:{i}"), *f);
        }
        // (a stalled frame catches up in a few steps, not in a hundred)
        let due = std::mem::take(&mut self.due).min(MOST_TICKS);
        for _ in 0..due {
            self.follow(w, bars);
        }
        if due > 0 || self.ui.data().is_null() {
            let (vw, vh) = rugen_ui::viewport(kit.r.size());
            let mut data = self.data(w, faces, size, more, [vw, vh]);
            let none = Value::Null;
            place_board(&mut data, if self.board { &more.board } else { &none });
            if !calls {
                data["call"] = json!({ "on": false });
            }
            self.ui.set_data(data);
            self.cards = more.cards.min(1.0);
        }
        show(&mut self.ui, kit, &mut self.textures, &self.motif, due);
    }

    /// The band behind the fighters while `side` starts a super; false when
    /// the theme has none. Before [`Hud::draw`] in a frame.
    pub fn draw_super(
        &mut self,
        kit: &mut Kit,
        side: usize,
        name: &str,
        art: Option<Portrait>,
        amount: f32,
    ) -> bool {
        if self.band.is_none() {
            return false;
        }
        self.lend(kit.r, SUPER_ART.into(), art);
        let k = ease(amount);
        let away = if side == 0 { -420.0 } else { 420.0 };
        let data = json!({
            "hot": side == 0,
            "cold": side == 1,
            "name": name,
            "image": SUPER_ART,
            "has_image": art.is_some(),
            "k": k,
            "band": 100.0 * k,
            "x": away * (1.0 - k),
        });
        let due = self.due.min(MOST_TICKS);
        if let Some(ui) = self.band.as_mut() {
            ui.set_data(data);
            show(ui, kit, &mut self.textures, &self.motif, due);
        }
        true
    }

    /// Give a portrait of the match a name the screens can use.
    fn lend(&mut self, r: &Renderer, key: String, art: Option<Portrait>) {
        let known = art.map(|(tex, pal, _)| {
            let (tw, th) = r.texture_size(tex);
            (tex, tw, th, pal)
        });
        self.textures.insert(key, known);
    }

    /// `window`: its size in the screen's units.
    fn data(
        &self,
        w: &World,
        faces: &[Option<Portrait>],
        size: f32,
        more: &Extras,
        window: [f32; 2],
    ) -> Value {
        let clock = w.round.clock();
        let running = w.round.round_state() == 2;
        let hot = running && (0..=HURRY).contains(&clock);
        // a second's beat: strong on the tick, gone before the next
        let beat = |every: f32| {
            let k = (self.tick as f32 / every).fract();
            (1.0 - k) * (1.0 - k)
        };
        let (on, inf) = (clock >= 0, clock < 0);
        let top = -150.0 * (1.0 - ease(self.slide));
        // the cards come in settling and leave at once
        let cards = more.cards.min(1.0);
        let away = 760.0
            * if cards < self.cards {
                1.0 - cards * cards
            } else {
                1.0 - ease(cards)
            };
        json!({
            "bars": self.slide > 0.0,
            "slide": self.slide,
            "top": top,
            "clock_y": top + 8.0,
            "size": size,
            "p1": self.side(0, w, faces, more, window),
            "p2": self.side(1, w, faces, more, window),
            "clock": {
                "on": on,
                "inf": inf,
                "text": if on { format!("{clock:02}") } else { String::new() },
                "hot": hot,
                "calm": !hot,
                "beat": if hot { beat(60.0) } else { 0.0 },
                // (the Flow Grid goes between the clock and the round)
                "round_y": if w.flow_meter().is_some() { 93.0 } else { 81.0 },
            },
            "flow": flow(w),
            "round": round_line(w),
            "call": self.call_json(),
            "strip": more.strip.as_ref().map_or(
                json!({ "on": false }),
                |(left, right)| json!({ "on": true, "left": left, "right": right }),
            ),
            "intro": {
                "on": cards > 0.0,
                "alpha": cards,
                "x1": -away,
                "x2": away,
            },
            "caption": more.caption.as_ref().map_or(
                json!({ "on": false }),
                |(text, alpha)| json!({ "on": true, "text": text, "alpha": alpha }),
            ),
            "ask": more.ask.as_ref().map_or(json!({ "on": false }), ask_json),
            "lesson": more.lesson.as_ref().map_or(
                json!({ "on": false }),
                |[title, text, note]| json!({
                    "on": true, "title": title, "text": text, "note": note,
                }),
            ),
            "rec": more.drill.recorder.as_ref().map_or(
                json!({ "on": false }),
                |(text, red)| json!({ "on": true, "text": text, "red": red, "green": !red }),
            ),
            "watch": more.watch.as_ref().map_or(json!({ "on": false }), |s| json!({
                "on": true,
                "tag": s.tag,
                "live": s.live,
                "busy": s.wait.is_some(),
                "wait": s.wait.as_ref().map_or("", |(line, _)| line),
                "has_fill": matches!(s.wait, Some((_, Some(_)))),
                "fill": s.wait.as_ref().and_then(|(_, k)| *k).unwrap_or(0.0) * 100.0,
            })),
            "link": more.link.as_ref().map_or(json!({ "on": false }), |l| json!({
                "on": true,
                "label": l.label,
                "unstable": l.unstable,
                "good": l.bars >= 3,
                "fair": l.bars == 2,
                "poor": l.bars < 2,
                "bars": (0..4u8).map(|k| json!({
                    "on": k < l.bars, "h": 6 + 4 * i32::from(k),
                })).collect::<Vec<_>>(),
            })),
        })
    }

    fn side(
        &self,
        side: usize,
        w: &World,
        faces: &[Option<Portrait>],
        more: &Extras,
        window: [f32; 2],
    ) -> Value {
        let Some(i) = w.shown_leader(side) else {
            return json!({});
        };
        let s = &self.sides[side];
        let p = &w.players[i];
        let has = |i: usize| faces.get(i).is_some_and(Option::is_some);
        let low = s.life > 0.0 && s.life < LOW;
        let pulse = 0.5 + 0.5 * libm::sinf(self.tick as f32 * 0.2);
        // a knock: a few quick swings that die out
        let knock = (1.0 - s.hurt as f32 / 14.0).max(0.0);
        let shake = libm::sinf(s.hurt as f32 * 2.2) * 6.0 * knock;
        let lives = w.stage.arena.stocks.max(0);
        let (won, needed) = if more.arena && lives > 0 {
            (p.stocks.clamp(0, lives) as usize, lives as usize)
        } else {
            let won = usize::from(w.round.wins[p.team as usize]);
            (won, usize::from(w.wins_needed(p.team as usize)).max(won))
        };
        let max = p.power_max.max(1);
        // a cell a level, or three of a bar that counts otherwise
        let levels = max / 1000;
        let count = if (1..=CELLS).contains(&levels) {
            levels
        } else {
            3
        };
        let charge = p.power.max(0) as f32 / max as f32 * count as f32;
        let full = p.power >= max;
        // (shares of the bar, 1% apart)
        let wide = (100.0 - (count - 1) as f32) / count as f32;
        // (`cells` fill away from the portrait, `cells_in` from the clock)
        let cells = |from_right: bool| {
            let mut cells: Vec<Value> = (0..count)
                .map(|k| {
                    let part = (charge - k as f32).clamp(0.0, 1.0);
                    let x = if from_right { wide * (1.0 - part) } else { 0.0 };
                    json!({
                        "w": wide * part, "x": x,
                        "full": part >= 1.0, "some": part > 0.0 && part < 1.0,
                    })
                })
                .collect();
            if from_right {
                cells.reverse();
            }
            cells
        };
        let partners = team(w, side, i, &has);
        let rows: Vec<Value> = more.perks[side].chunks(CHIPS).map(chips).collect();
        // one under the other, whatever shows
        let team_y = UNDER;
        let chips_y = team_y + partners.len() as f32 * PARTNER_H;
        let meter_y = chips_y + rows.len() as f32 * CHIP_H;
        let meter = more.drill.meters[side].as_ref();
        let inputs = &more.drill.inputs[side];
        let inputs_y = meter_y + if meter.is_some() { METER_H } else { 0.0 };
        // (the inputs run down the edge: call-outs and combos go beside them)
        let aside = if inputs.is_empty() { 0.0 } else { INPUTS_W };
        let calls_y = inputs_y + 6.0;
        let combo_y = (calls_y + more.calls[side].len() as f32 * CALL_H).max(232.0);
        json!({
            "on": true,
            "name": crate::panel::fight_name(&w.data[p.data]).to_uppercase(),
            "face": format!("face:{i}"),
            "has_face": has(i),
            "life": s.life * 100.0,
            "life_text": format!("{}%", libm::ceilf(s.life * 100.0) as i32),
            "trail": s.trail * 100.0,
            "low": low,
            "beat": if low { pulse } else { 0.0 },
            "hit": knock,
            "shake": shake,
            "wins": (0..needed.min(8)).map(|k| json!({ "on": k < won })).collect::<Vec<_>>(),
            "level": (p.power / 1000).max(0),
            "full": full,
            "cells": cells(side == 1),
            "cells_in": cells(side == 0),
            "cell_w": wide,
            "bare": !w.combat.gauge() && !w.combat.break_system,
            "wear": wear(w.combat.guard_break, p.stun.guard_points, p.stun.guard_max),
            "daze": wear(w.combat.dizzy, p.stun.dizzy_points, p.stun.dizzy_max),
            "dash": dash(w, i),
            "guard": guard(w, i),
            "combo": self.combo_json(side, w),
            "cpu": more.cpu[side],
            "tag_key": match &more.tag_keys[side] {
                // (the pad's button is called TAG itself)
                Some(key) if key == "TAG" => key.clone(),
                Some(key) => tf("fight.tag_key", &[("key", key)]),
                None => String::new(),
            },
            "big": format!("big:{side}"),
            "has_big": more.big[side].is_some(),
            "team": partners,
            "team_y": team_y,
            "chips": rows,
            "chips_y": chips_y,
            "meter_y": meter_y,
            "meter": meter.map_or(json!({ "on": false }), |[title, moves, contact, damage, guard]| json!({
                "on": true, "title": title, "moves": moves, "contact": contact,
                "damage": damage, "guard": guard,
            })),
            "inputs_y": inputs_y,
            "inputs": inputs.iter().take(INPUTS).enumerate().map(|(k, (frames, dir, keys))| {
                let fade = 1.0 - 0.85 * k as f32 / INPUTS as f32;
                json!({
                    "frames": frames.trim(), "dir": arrow(*dir), "keys": keys,
                    "new": k == 0, "fade": fade,
                })
            }).collect::<Vec<_>>(),
            "say": say_json(more.say[side].as_ref(), side == 1 && more.say[0].is_some(), window),
            "calls_y": calls_y,
            "combo_y": combo_y,
            "aside": aside,
            "calls": more.calls[side].iter().map(|(text, shown, left)| json!({
                "text": text,
                "in": (*left as f32 / 12.0).min(1.0),
                "x": -70.0 * (1.0 - ease(*shown as f32 / 9.0)),
            })).collect::<Vec<_>>(),
        })
    }

    fn combo_json(&self, side: usize, w: &World) -> Value {
        let c = &self.sides[side].combo;
        let on = c.hits >= 2 && c.left > 0;
        let landing = w
            .shown_leader(1 - side)
            .is_some_and(|i| w.players[i].received_hits >= 1);
        let damage = libm::roundf(c.damage * 100.0) as i32;
        // it comes in from its side's edge
        let away = if side == 0 { -90.0 } else { 90.0 };
        json!({
            "on": on,
            "hits": c.hits,
            "damage": format!("{damage}%"),
            "has_damage": damage > 0,
            "live": landing,
            // big ones burn
            "hot": c.hits >= 10,
            "in": (c.left as f32 / 14.0).min(1.0),
            "x": away * (1.0 - ease(c.age as f32 / 8.0)),
        })
    }

    fn call_json(&self) -> Value {
        let Some(c) = &self.call else {
            return json!({ "on": false });
        };
        let (age, left) = (c.age as f32, (c.time - c.age) as f32);
        let is = |k: CallKind| c.kind == k;
        let win = match c.kind {
            CallKind::Win(side) => Some(side),
            _ => None,
        };
        // it slams in and leaves growing a little
        let slam = matches!(c.kind, CallKind::Fight | CallKind::Ko);
        let from = if slam { 3.4 } else { 1.9 };
        let k = ease(age / if slam { 9.0 } else { 12.0 });
        let out = (left / 10.0).clamp(0.0, 1.0);
        json!({
            "on": true,
            "text": c.text,
            "round": is(CallKind::Round),
            "fight": is(CallKind::Fight),
            "ko": is(CallKind::Ko),
            "over": is(CallKind::Over),
            "draw": is(CallKind::Draw),
            "win": win.is_some(),
            "hot": win == Some(0),
            "cold": win == Some(1),
            "scale": (from + (1.0 - from) * k) * (1.0 + 0.16 * (1.0 - out)),
            "alpha": (age / 5.0).min(1.0) * out,
            "flash": if slam { (1.0 - age / 16.0).max(0.0) } else { 0.0 },
            "ring": (age / 34.0).min(1.0),
            "band": 100.0 * ease(age / 10.0) * out,
        })
    }
}

/// Tick a screen and queue its draws onto the part of the world it covers.
fn show(
    ui: &mut Ui,
    kit: &mut Kit,
    textures: &mut HashMap<String, Cached>,
    motif: &Path,
    ticks: i32,
) {
    let (vw, vh) = rugen_ui::viewport(kit.r.size());
    ui.set_size(vw, vh);
    let mark = kit.r.vertex_mark();
    let mut host = Host {
        r: &mut *kit.r,
        fonts: &mut *kit.fonts,
        sheet: &mut *kit.sheet,
        textures,
        motif,
        mem: None,
        rot: None,
        stages: None,
    };
    for _ in 0..ticks {
        ui.tick(Nav::default(), &mut host);
    }
    ui.draw(&mut host);
    let from = Camera {
        screen: [vw, vh],
        center: [vw / 2.0, vh / 2.0],
        zoom: 1.0,
    };
    kit.r.remap_since(mark, &from, kit.view);
}

fn ask_json(a: &Ask) -> Value {
    let rows = a.rows.iter().enumerate();
    json!({
        "on": true,
        "title": a.title,
        "line": a.line,
        "note": a.note,
        "warn": a.warn && !a.note.is_empty(),
        "calm": !a.warn && !a.note.is_empty(),
        "won": a.won,
        "menu": !a.won,
        "rows_h": a.rows.len() * 54,
        "rows": rows.map(|(k, [name, help])| json!({
            "name": name, "help": help, "on": k == a.at,
            "alone": help.is_empty(), "both": !help.is_empty(),
        })).collect::<Vec<_>>(),
    })
}

/// A bubble with its tail at x, y; `lift`ed over the other one's.
fn say_json(say: Option<&Say>, lift: bool, [vw, vh]: [f32; 2]) -> Value {
    let Some(s) = say else {
        return json!({ "on": false });
    };
    let lift = if lift { 46.0 } else { 0.0 };
    json!({
        "on": true,
        "text": s.text,
        "alpha": s.alpha,
        "x": s.head[0] * vw,
        "y": (s.head[1] * vh - lift).max(190.0),
    })
}

/// A numpad direction as the fonts draw it.
fn arrow(dir: u8) -> &'static str {
    match dir {
        1 => "↙",
        2 => "↓",
        3 => "↘",
        4 => "←",
        6 => "→",
        7 => "↖",
        8 => "↑",
        9 => "↗",
        _ => "·",
    }
}

/// A portrait of the match, not a picture of this screen.
fn borrowed(key: &str) -> bool {
    key.starts_with("face:") || key.starts_with("big:")
}

/// Fast first, then settling.
fn ease(k: f32) -> f32 {
    let k = 1.0 - k.clamp(0.0, 1.0);
    1.0 - k * k * k
}

/// `ROUND 2`, a team match with its mode in front.
fn round_line(w: &World) -> String {
    let line = tf("fight.round_n", &[("n", &w.round.round_no.max(1))]).to_uppercase();
    if !w.teams.active() {
        return line;
    }
    let mut modes: Vec<String> = Vec::new();
    for m in [w.team_mode(0), w.team_mode(1)] {
        let m = m.as_str().to_uppercase();
        if m != "SINGLE" && !modes.contains(&m) {
            modes.push(m);
        }
    }
    match &modes[..] {
        [] => line,
        [mode] => format!("{mode} · {line}"),
        _ => tf("fight.teams_line", &[("line", &line)]),
    }
}

/// A row of items, support and status.
fn chips(lines: &[Line]) -> Value {
    let one = |l: &Line| {
        let is = |k: LineKind| l.kind == k;
        // (a long name must not push the row out of the window)
        let text = if l.text.chars().count() > CHIP_TEXT {
            let kept: String = l.text.chars().take(CHIP_TEXT - 1).collect();
            format!("{}…", kept.trim_end())
        } else {
            l.text.clone()
        };
        let text = format!("{text} {}", l.tail);
        json!({
            "text": text.trim_end(),
            "mark": l.mark,
            "marked": !l.mark.is_empty(),
            "item": is(LineKind::Item) || is(LineKind::WorldReady),
            "status": is(LineKind::Status),
            "world": is(LineKind::World),
            "ready": is(LineKind::SupportReady),
            "support": is(LineKind::Support),
            "class": is(LineKind::Class),
        })
    };
    json!({ "row": lines.iter().map(one).collect::<Vec<_>>() })
}

/// The dash gauge (`rugen_sim::arts`), with the mark a combo breaker needs.
fn dash(w: &World, i: usize) -> Value {
    if !w.combat.gauge() {
        return json!({ "on": false });
    }
    let art = w.arts.get(i);
    let part = (art.gauge / rugen_sim::arts::GAUGE_MAX).clamp(0.0, 1.0);
    let ready = !art.burnout && part >= 0.6;
    json!({
        "on": true,
        "fill": part * 100.0,
        "ready": ready,
        "low": !ready && !art.burnout,
        "out": art.burnout,
        "mega": art.mega,
    })
}

/// The score board goes under the bars and the partners, in the place of
/// everything else there; who won makes room for it.
fn place_board(data: &mut Value, board: &Value) {
    const H: f32 = 290.0;
    const CALL: f32 = 250.0;
    let Some(k) = board["k"].as_f64() else {
        data["board"] = json!({ "on": false });
        data["call_y"] = json!(CALL);
        return;
    };
    let partners = ["p1", "p2"].map(|p| data[p]["team"].as_array().map_or(0, Vec::len));
    let y = UNDER + 8.0 + partners[0].max(partners[1]) as f32 * PARTNER_H;
    for p in ["p1", "p2"] {
        let side = &mut data[p];
        for list in ["calls", "chips", "inputs"] {
            side[list] = json!([]);
        }
        for off in ["combo", "say", "wear", "daze", "meter"] {
            side[off] = json!({ "on": false });
        }
    }
    data["call_y"] = json!(CALL + (y + H - CALL) * k as f32);
    data["board"] = board.clone();
    data["board"]["y"] = json!(y);
}

/// The Flow Grid (`rugen_sim::flow`): how full, whose turn it is to take it
/// (`hot` / `cold` / `both`), whose Flow State runs (`state` with it).
fn flow(w: &World) -> Value {
    let Some((full, turn, on)) = w.flow_meter() else {
        return json!({ "on": false });
    };
    let who = [turn[0] || on[0], turn[1] || on[1]];
    json!({
        "on": true,
        "fill": full * 100.0,
        "hot": who == [true, false],
        "cold": who == [false, true],
        "both": who == [true, true],
        "plain": who == [false, false],
        "turn": turn[0] || turn[1],
        "state": on[0] || on[1],
    })
}

/// Guard or dizzy points (`rugen_sim::stun`): a bar only while some are gone.
fn wear(on: bool, left: i32, most: i32) -> Value {
    if !on || most <= 0 || left >= most {
        return json!({ "on": false });
    }
    let part = (left as f32 / most as f32).clamp(0.0, 1.0);
    json!({ "on": true, "fill": part * 100.0, "low": part <= 1.0 / 3.0 })
}

/// The Break System (`rugen_sim::breaks`): what is left before the next
/// break, and a mark for each one so far.
fn guard(w: &World, i: usize) -> Value {
    if !w.combat.break_system {
        return json!({ "on": false });
    }
    let b = w.arts.get(i).breaks;
    let marks: Vec<Value> = (0..rugen_sim::breaks::BREAKS)
        .map(|n| json!({ "on": n < b.count }))
        .collect();
    json!({ "on": true, "fill": b.left() * 100.0, "marks": marks })
}

/// The partners of a team match, whoever is not in the fight.
fn team(w: &World, side: usize, leader: usize, has: &dyn Fn(usize) -> bool) -> Vec<Value> {
    if !w.teams.active() {
        return Vec::new();
    }
    let mode = w.team_mode(side);
    let active = w.players[leader].member;
    let partners = w.teams.members[side].iter().filter(|&&i| i != leader);
    partners
        .map(|&i| {
            let p = &w.players[i];
            let part = |v: i32| (v.max(0) as f32 / p.life_max.max(1) as f32).clamp(0.0, 1.0);
            let fallen = !p.alive() || (mode == TeamMode::Turns && p.member < active);
            let life = if fallen { 0.0 } else { part(p.life) };
            let red = if mode == TeamMode::Tag && !fallen {
                part(p.red_life).max(life)
            } else {
                life
            };
            let state = match mode {
                _ if fallen => t("fight.down"),
                TeamMode::Turns if p.member == active + 1 => t("common.next"),
                TeamMode::Turns => t("fight.waiting"),
                TeamMode::Tag if red > life => t("fight.recovering"),
                TeamMode::Tag => t("teams.ready"),
                _ => "",
            };
            json!({
                "name": crate::panel::fight_name(&w.data[p.data]).to_uppercase(),
                "state": state,
                "face": format!("face:{i}"),
                "has_face": has(i),
                "life": life * 100.0,
                "red": red * 100.0,
                "fallen": fallen,
                "up": !fallen,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_s_own_fight_def_comes_before_the_screen_of_its_base() {
        let root = std::env::temp_dir().join(format!("rugen-hud-{}", std::process::id()));
        let (own, base) = (root.join("own"), root.join("base"));
        std::fs::create_dir_all(own.join("ui")).unwrap();
        std::fs::create_dir_all(base.join("ui")).unwrap();
        let chain = [own.clone(), base.clone()];
        let (mine, theirs) = (own.join("ui/hud.toml"), base.join("ui/hud.toml"));
        assert!(screens(&chain).is_empty());
        std::fs::write(&theirs, "[[node]]\nkind = \"panel\"\n").unwrap();
        std::fs::write(base.join("fight.def"), "").unwrap();
        assert_eq!(screens(&chain), std::slice::from_ref(&theirs));
        std::fs::write(own.join("fight.def"), "").unwrap();
        assert!(screens(&chain).is_empty());
        // a screen of its own; the base's stands in while it does not parse
        std::fs::write(&mine, "[[node").unwrap();
        assert_eq!(screens(&chain), [mine, theirs]);
        assert!(Hud::load(&own, &chain).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The winner's name comes ten ticks after the K.O. and waits its turn;
    /// the next round clears both.
    #[test]
    fn a_knock_out_has_its_moment() {
        let motif = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/themes/clash");
        let mut hud = Hud::load(&motif, std::slice::from_ref(&motif)).expect("clash draws its HUD");
        let up = |h: &Hud| h.call.as_ref().map(|c| c.kind);
        hud.call(CallKind::Ko, "k.o.", 90);
        for _ in 0..10 {
            hud.age_call();
        }
        hud.call(CallKind::Win(1), "zed wins", 540);
        assert_eq!(up(&hud), Some(CallKind::Ko));
        for _ in 10..KO_STAYS {
            hud.age_call();
        }
        assert_eq!(up(&hud), Some(CallKind::Win(1)));
        assert_eq!(hud.call.as_ref().unwrap().text, "ZED WINS");
        hud.call(CallKind::Round, "round 2", 60);
        assert_eq!(up(&hud), Some(CallKind::Round));
        for _ in 0..60 {
            hud.age_call();
        }
        assert_eq!(up(&hud), None);
    }

    #[test]
    fn a_menu_marks_its_row_and_a_bubble_stays_under_the_bars() {
        let ask = Ask {
            title: "MENU".into(),
            rows: vec![["GO".into(), String::new()], ["A".into(), "help".into()]],
            at: 1,
            warn: true,
            ..Default::default()
        };
        let j = ask_json(&ask);
        assert_eq!((&j["warn"], &j["calm"]), (&json!(false), &json!(false)));
        assert_eq!(
            (&j["rows"][0]["on"], &j["rows"][1]["on"]),
            (&json!(false), &json!(true))
        );
        assert_eq!(j["rows"][1]["both"], json!(true));
        assert_eq!(say_json(None, false, [1280.0, 720.0])["on"], json!(false));
        let say = Say {
            text: "hi".into(),
            alpha: 1.0,
            head: [0.5, -0.2],
        };
        // never over the bars
        assert_eq!(
            say_json(Some(&say), false, [1280.0, 720.0])["y"],
            json!(190.0)
        );
    }

    #[test]
    fn worn_points_show_only_while_some_are_gone() {
        assert_eq!(wear(false, 10, 100)["on"], json!(false));
        assert_eq!(wear(true, 100, 100)["on"], json!(false));
        assert_eq!(wear(true, 0, 0)["on"], json!(false));
        let half = wear(true, 50, 100);
        assert_eq!((&half["on"], &half["low"]), (&json!(true), &json!(false)));
        assert_eq!(wear(true, 20, 100)["low"], json!(true));
        assert_eq!(wear(true, -5, 100)["fill"], json!(0.0));
    }

    #[test]
    fn motion_starts_and_ends_at_rest() {
        assert_eq!(
            (ease(-1.0), ease(0.0), ease(1.0), ease(9.0)),
            (0.0, 0.0, 1.0, 1.0)
        );
        assert!(ease(0.3) > 0.6, "most of the way early on");
    }
}
