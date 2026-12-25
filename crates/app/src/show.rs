//! What goes around a fight, after the presentation modules of BEYOND JUMP
//! (`VP_Commentator`, `VP_Portrait`, `VP_Intro`, `VP_Win`): a narrator's
//! captions, the fighters' speech bubbles, the cards of an intro, the flash
//! at FIGHT and the confetti of a won match. Reads the [`World`] after each
//! step and never writes to it. The lines are ours (`[narrator]` and
//! `[talk]` of the language files).

use crate::config::Video;
use rugen_render::Renderer;
use rugen_sim::hit::MoveContact;
use rugen_sim::stun::Announce;
use rugen_sim::world::Event;
use rugen_sim::{Player, World};

/// Ticks a caption stays, and from the start of one to the next.
const CAPTION: i32 = 150;
const CAPTION_WAIT: i32 = 300;
/// The same for a fighter's bubble.
const BUBBLE: i32 = 110;
const BUBBLE_WAIT: i32 = 260;
/// Nobody hit anybody for this long: a calm start.
const CALM: i32 = 360;
/// A first hit this early is a sneaky one.
const EARLY: i32 = 120;
const LONG_COMBO: i32 = 10;
/// Share of life one combo takes to be a Power Break.
const HEAVY: f32 = 0.33;
const LOW: f32 = 0.25;
/// Life of the intro's cards: in, up to, out.
const CARD: [i32; 3] = [14, 95, 110];
const FLASH: i32 = 14;
const CONFETTI: usize = 60;
/// Variants of every line.
const LINES: usize = 2;

pub struct Caption {
    pub text: String,
    /// Ticks shown and left.
    pub shown: i32,
    pub left: i32,
}

impl Caption {
    /// How strongly it shows, 0..1: in, there, out.
    pub fn fade(&self) -> f32 {
        let (shown, left) = (self.shown as f32, self.left as f32);
        (shown / 8.0).min(left / 10.0).clamp(0.0, 1.0)
    }
}

struct Paper {
    /// Shares of the screen.
    pos: [f32; 2],
    fall: f32,
    sway: f32,
    color: [f32; 3],
}

#[derive(Clone, Copy, Default)]
struct Seen {
    hits: i32,
    /// Life when the running combo began.
    from: i32,
    life: i32,
    heavy: bool,
    danger: bool,
    power: bool,
    taunt: bool,
}

#[derive(Default)]
pub struct Show {
    narrator: bool,
    speech: bool,
    cards: bool,
    win: bool,
    round: i32,
    seen: [Seen; 2],
    /// Ticks of this round's fight.
    fight: i32,
    /// Ticks since the match began.
    ticks: i32,
    first: bool,
    clutch: bool,
    time: bool,
    ended: bool,
    last_win: Option<usize>,
    pub caption: Option<Caption>,
    caption_wait: i32,
    pub bubbles: [Option<Caption>; 2],
    bubble_wait: [i32; 2],
    card: i32,
    flash: i32,
    paper: Vec<Paper>,
    /// The recording to play (`motif/sound/narrator.snd`).
    pub voice: Option<i32>,
    voices: bool,
    season: u8,
    rng: u32,
}

impl Show {
    pub fn new(cfg: &Video) -> Self {
        Self {
            narrator: cfg.narrator,
            speech: cfg.speech,
            cards: cfg.intro_cards,
            win: cfg.win_fx,
            voices: cfg.narrator_voice,
            rng: 0x2545_f491,
            ..Default::default()
        }
    }

    fn dice(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / 16_777_216.0
    }

    /// One of the variants of a line.
    fn line(&mut self, key: &str, name: &str) -> String {
        let n = 1 + (self.dice() * LINES as f32) as usize % LINES;
        crate::lang::tf(&format!("{key}_{n}"), &[("name", &name)])
    }

    /// `must`: over whatever is up.
    fn narrate(&mut self, key: &str, name: &str, must: bool) {
        if !self.narrator || (self.caption_wait > 0 && !must) {
            return;
        }
        let text = self.line(&format!("narrator.{key}"), name);
        self.caption_wait = CAPTION_WAIT;
        // (the pack plays its fourth nowhere: the combos get it)
        self.voice = ["calm", "sneaky", "damage", "combo"]
            .iter()
            .position(|k| *k == key)
            .filter(|_| self.voices)
            .map(|n| n as i32);
        self.caption = Some(Caption {
            text,
            shown: 0,
            left: CAPTION,
        });
    }

    fn say(&mut self, side: usize, key: &str) {
        if !self.speech || self.bubble_wait[side] > 0 {
            return;
        }
        let text = self.line(&format!("talk.{key}"), "");
        self.bubble_wait[side] = BUBBLE_WAIT;
        self.bubbles[side] = Some(Caption {
            text,
            shown: 0,
            left: BUBBLE,
        });
    }

    fn age(&mut self) {
        let old = |c: &mut Option<Caption>| {
            if let Some(b) = c {
                b.shown += 1;
                b.left -= 1;
                if b.left <= 0 {
                    *c = None;
                }
            }
        };
        old(&mut self.caption);
        for b in &mut self.bubbles {
            old(b);
        }
        self.caption_wait -= i32::from(self.caption_wait > 0);
        for t in &mut self.bubble_wait {
            *t -= i32::from(*t > 0);
        }
        self.flash -= i32::from(self.flash > 0);
        for p in &mut self.paper {
            p.pos[1] += p.fall;
            p.sway += 0.08;
            p.pos[0] += libm::sinf(p.sway) * 0.0012;
        }
        self.paper.retain(|p| p.pos[1] < 1.05);
    }

    /// Call after every step: the call-outs (side, language key) due.
    pub fn observe(&mut self, w: &World) -> Vec<(usize, &'static str)> {
        let mut out = Vec::new();
        self.age();
        let (Some(a), Some(b)) = (w.side_leader(0), w.side_leader(1)) else {
            return out;
        };
        let who: [&Player; 2] = [&w.players[a], &w.players[b]];
        let name = |s: usize| w.data[who[s].data].display_name.clone();
        let state = w.round.round_state();
        self.weather(w.perks.season);
        self.ticks += 1;
        if self.round != w.round.round_no {
            self.round = w.round.round_no;
            self.seen = Default::default();
            (self.first, self.clutch, self.time, self.ended) = (false, false, false, false);
            self.fight = 0;
            if let Some(won) = self.last_win.filter(|_| w.round.round_no > 1) {
                self.say(won, "won");
                self.say(1 - won, "lost");
            }
        }
        if w.events.iter().any(|e| matches!(e, Event::Fight)) && self.cards {
            self.flash = FLASH;
        }
        if state < 2 {
            if w.round.round_no <= 1 {
                self.card = self.ticks;
                if self.ticks == CARD[0] {
                    self.narrate("intro", "", true);
                }
            }
            return out;
        }
        // the fight is on: a card still up leaves
        self.card = if self.card < CARD[1] {
            CARD[1]
        } else {
            self.card + 1
        };
        if state > 2 {
            self.round_over(w, &who, &name);
            return out;
        }
        self.fight += 1;
        for s in 0..2 {
            let p = who[s];
            let last = self.seen[s];
            let max = p.life_max.max(1) as f32;
            let now = &mut self.seen[s];
            let opened = p.received_hits > 0 && last.hits == 0;
            if opened || p.received_hits == 0 {
                now.from = last.life.max(p.life);
                now.heavy = false;
            }
            (now.hits, now.life) = (p.received_hits, p.life);
            let share = (now.from - p.life) as f32 / max;
            let heavy = p.received_hits > 0 && share >= HEAVY && !last.heavy;
            now.heavy |= heavy;
            let low = p.life > 0 && p.life as f32 <= max * LOW;
            let danger = low && !last.danger;
            now.danger |= low;
            let full = p.power_max > 0 && p.power >= p.power_max;
            let power = full && !last.power;
            now.power |= full;
            let taunt = (120..200).contains(&p.state_no) && p.input.sb == 1 && !last.taunt;
            now.taunt |= taunt;
            if opened {
                let early = !self.first && self.fight < EARLY;
                if early {
                    self.narrate("sneaky", &name(1 - s), false);
                }
                let e = who[1 - s];
                if e.counter_hit && e.mctype == MoveContact::Hit {
                    self.say(s, "countered");
                } else if !self.first {
                    self.say(1 - s, "first");
                }
                self.first = true;
            }
            if heavy {
                // (the rule of the same name says it itself)
                if !w.combat.power_break {
                    out.push((1 - s, "fight.power_break"));
                }
                self.narrate("damage", &name(1 - s), false);
                self.say(s, "heavy");
            }
            if p.received_hits >= LONG_COMBO && last.hits < LONG_COMBO {
                self.narrate("combo", &name(1 - s), false);
            }
            if danger {
                self.say(s, "danger");
            }
            if power {
                self.say(s, "power");
            }
            if taunt {
                self.say(s, "taunt");
            }
            let dizzy = w.events.iter().any(
                |e| matches!(e, Event::Announce { side, kind: Announce::Dizzy } if *side == s),
            );
            if dizzy {
                self.say(s, "dizzy");
            }
        }
        if self.fight == CALM && !self.first {
            self.narrate("calm", "", false);
        }
        if !self.clutch && self.seen.iter().all(|s| s.danger) {
            self.clutch = true;
            self.narrate("clutch", "", false);
        }
        if !self.time && (1..600).contains(&w.round.time_left) {
            self.time = true;
            self.narrate("time", "", false);
        }
        out
    }

    fn round_over(&mut self, w: &World, who: &[&Player; 2], name: &dyn Fn(usize) -> String) {
        if self.ended {
            return;
        }
        let Some(won) = usize::try_from(w.round.win_team).ok().filter(|s| *s < 2) else {
            return;
        };
        self.last_win = Some(won);
        if self.fight > 0 {
            // the winner's name takes the screen
            self.bubbles = [None, None];
        }
        if w.round.match_over {
            self.ended = true;
            if self.win {
                self.throw_paper(won);
            }
        }
        if self.fight > 0 {
            self.fight = 0;
            let whole = who[won].life >= who[won].life_max;
            let key = if whole { "perfect" } else { "ko" };
            self.narrate(key, &name(won), true);
        }
    }

    /// Snow, petals, light and leaves.
    fn weather(&mut self, s: rugen_sim::perks::Season) {
        if s.kind != self.season {
            self.season = s.kind;
            self.paper.clear();
        }
        if s.kind == 0 || self.paper.len() >= 70 || self.dice() > 0.3 {
            return;
        }
        let color = match s.kind {
            1 => [0.92, 0.96, 1.0],
            2 => [1.0, 0.62, 0.76],
            3 => [1.0, 0.9, 0.35],
            _ => [0.88, 0.42, 0.1],
        };
        let fast = if s.face == 2 { 2.0 } else { 1.0 };
        let paper = Paper {
            pos: [self.dice(), -0.05],
            fall: (0.002 + 0.003 * self.dice()) * fast,
            sway: self.dice() * std::f32::consts::TAU,
            color,
        };
        self.paper.push(paper);
    }

    fn throw_paper(&mut self, side: usize) {
        let side = [[1.0, 0.55, 0.1], [0.1, 0.65, 1.0]][side];
        for i in 0..CONFETTI {
            let color = match i % 3 {
                0 => side,
                1 => [1.0, 0.85, 0.2],
                _ => [0.95, 0.94, 0.9],
            };
            let paper = Paper {
                pos: [self.dice(), -0.8 * self.dice()],
                fall: 0.004 + 0.005 * self.dice(),
                sway: self.dice() * std::f32::consts::TAU,
                color,
            };
            self.paper.push(paper);
        }
    }

    /// How far in the intro's cards are: 0 (away) ..= 1.
    pub fn cards(&self) -> f32 {
        if !self.cards || self.card <= 0 || self.card >= CARD[2] {
            return 0.0;
        }
        let up = self.card as f32 / CARD[0] as f32;
        let down = (CARD[2] - self.card) as f32 / (CARD[2] - CARD[1]) as f32;
        let k = up.min(down).clamp(0.0, 1.0);
        1.0 - (1.0 - k) * (1.0 - k)
    }

    /// Confetti and the flash, over the fight. `hud` maps shares of the
    /// screen scaled by `size`.
    pub fn draw(&self, r: &mut Renderer, hud: &dyn Fn(f32, f32) -> [f32; 2], size: [f32; 2]) {
        for p in &self.paper {
            let (x, y) = (p.pos[0] * size[0], p.pos[1] * size[1]);
            // it turns as it falls
            let w = size[0] * 0.005 * (0.3 + 0.7 * libm::cosf(p.sway * 2.0).abs());
            let h = size[0] * 0.004;
            let c = [p.color[0], p.color[1], p.color[2], 1.0];
            r.rect(hud(x - w, y - h), hud(x + w, y + h), c);
        }
        if self.flash > 0 {
            let a = 0.6 * self.flash as f32 / FLASH as f32;
            r.rect(hud(0.0, 0.0), hud(size[0], size[1]), [1.0, 1.0, 1.0, a]);
        }
    }
}

/// Ranks go from 0 to this.
pub const RANK_MAX: u32 = 30;

/// EXP (counted from the first match) that ends `rank` (`VP_Win`).
pub fn rank_goal(rank: u32) -> u32 {
    if rank == 0 {
        return 500;
    }
    rank * 1500
        + rank.saturating_sub(10) * 1000
        + rank.saturating_sub(20) * 2000
        + rank.saturating_sub(25) * 12_000
}

/// EXP of a match (the module's comes from Ikemen's score, which rugen does
/// not keep: this one is ours): damage in whole lives, the best combo, the
/// win.
pub fn exp_earned(lives: f32, combo: i32, won: bool) -> u32 {
    let base = if won { 200 } else { 50 };
    base + (lives.clamp(0.0, 10.0) * 100.0) as u32 + combo.clamp(0, 60) as u32 * 5
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_sim::Buttons;

    fn world() -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let spec = rugen_sim::headless::MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: None,
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: Default::default(),
            round_time: None,
            ai: [0, 0],
            fighter_size: Default::default(),
            seed: rugen_sim::headless::LEGACY_SEED,
        };
        Some(rugen_sim::headless::build_world(&spec).expect("KFM world"))
    }

    #[test]
    fn the_show_follows_a_match() {
        let Some(mut w) = world() else { return };
        let mut show = Show::new(&Video::default());
        let mut most = 0.0f32;
        while w.round.round_state() != 2 {
            w.step(&[]);
            show.observe(&w);
            most = most.max(show.cards());
        }
        assert_eq!(most, 1.0, "the intro's cards came in");
        for _ in 0..30 {
            w.step(&[]);
            show.observe(&w);
        }
        assert_eq!(show.cards(), 0.0, "and left");
        // a combo that takes a third of the life
        w.players[1].received_hits = 3;
        w.players[1].life -= w.players[1].life_max * 4 / 10;
        assert!(show.observe(&w).contains(&(0, "fight.power_break")));
        assert!(show.observe(&w).is_empty(), "once");
        assert!(show.bubbles[1].is_some());
        w.players[1].received_hits = 0;
        w.players[1].life = 0;
        for _ in 0..3000 {
            w.step(&[Buttons::default(); 2]);
            show.observe(&w);
            if w.round.round_state() == 2 && w.players[1].alive() && w.round.round_no > 1 {
                w.players[1].life = 0;
            }
            if w.round.match_over {
                break;
            }
        }
        show.observe(&w);
        assert!(w.round.match_over && !show.paper.is_empty());
    }

    #[test]
    fn every_line_exists() {
        let narr = [
            "intro", "calm", "sneaky", "combo", "damage", "clutch", "time", "ko", "perfect",
        ];
        let talk = [
            "countered",
            "danger",
            "heavy",
            "first",
            "taunt",
            "dizzy",
            "power",
            "won",
            "lost",
        ];
        for (sec, keys) in [("narrator", narr), ("talk", talk)] {
            for k in keys {
                for n in 1..=LINES {
                    let key = format!("{sec}.{k}_{n}");
                    assert_ne!(crate::lang::tf(&key, &[]), key);
                }
            }
        }
    }

    #[test]
    fn ranks_need_more_each_time() {
        assert_eq!(
            (rank_goal(0), rank_goal(1), rank_goal(10)),
            (500, 1500, 15_000)
        );
        assert_eq!(rank_goal(20), 40_000);
        assert!((0..RANK_MAX).all(|r| rank_goal(r + 1) > rank_goal(r)));
        assert!(exp_earned(2.0, 12, true) > exp_earned(2.0, 12, false));
    }
}
