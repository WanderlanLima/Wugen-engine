//! The buttons of a Free Arena and an Arena Brawl, which are another kind
//! of game: the stick only walks, so nothing asks for a motion.
//!
//! | button | does |
//! |--------|------|
//! | A B C | a blow, one for each press |
//! | Z with A B C | the move of that letter forward: specials 1 and 3, super 1 |
//! | Z Y with A B C | the one back: specials 2 and 4, super 2 |
//! | S | the ultimate, with a full power bar; else it charges while held (and
//!   has to be pressed again once it is full) |
//! | X | a dash where the stick points: three charges that fill again |
//! | Y | guards while held, from any side; with A, a throw |
//! | Y S | another form, when the fighter has one and is ready for it |
//! | TAG | jumps (and flies); in a blow that touched, out of it into a jump |
//!
//! A move asks for no power and takes none: it has a wait of its own
//! ([`COOL`]). The ultimate takes the whole bar, which only fills by hitting,
//! being hit and charging ([`World::arena_earns`]). The computer's fighters
//! begin the same moves by the same controllers, and keep the same rules.
//! Whatever else a move needs (the ground, the air) stays the fighter's own.

use crate::free::Walker;
use crate::hit::MoveContact;
use crate::input::Buttons;
use crate::sctrl::Sctrl;
use crate::skills::{Bonus, Build, SPECIALS, SUPERS, Skills};
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};
use std::sync::Arc;

/// Dashes a fighter holds, and the ticks one takes to come back.
pub const DASHES: u8 = 3;
pub const REFILL: i32 = 100;
/// How long a dash lasts, how fast (320x240 units a tick) and how long
/// nothing hits it.
pub(crate) const DASH: i32 = 11;
pub(crate) const DASH_SPEED: f32 = 10.0;
const SAFE: i32 = 6;
/// What a move takes of a whole power bar, in hundredths: a special, a super.
/// (An ultimate takes all of it.) Nothing comes back by itself: who has spent
/// its ki hits, guards or finds the time to charge.
pub const COST: [i32; 2] = [25, 50];
/// What the fourth and the fifth blow of a chain still do, in hundredths.
pub const WORN: [i32; 2] = [80, 65];
/// Blows of a chain that do all they can.
const WHOLE: usize = 3;
/// The bonus of a build ([`Bonus`]), in hundredths: what its blows do, what a hit still does to it, how long a dash takes to come
/// back, what its moves cost, the ki it gets.
pub const POWER: i32 = 112;
pub const GUARD: i32 = 90;
pub const SPEED: i32 = 70;
pub const FOCUS: i32 = 85;
pub const ENERGY: i32 = 120;
/// What a hit gives back of what it takes, how much harder one hits whose life
/// is down to `FURY_AT`, and the ticks nothing ends who lived through it.
pub const DRAIN: i32 = 5;
pub const FURY: i32 = 115;
pub const FURY_AT: i32 = 30;
const LAST: i32 = 60;
/// Ticks an empty bar takes to fill, at most, while a player charges.
const FILL: i32 = 270;
/// Moves on the buttons: all but the ultimate, by their place in [`Skills`].
pub const MOVES: usize = SPECIALS + SUPERS;
/// `want` and `on` of the ultimate; the others are the moves, from 0.
const ULT: u8 = MOVES as u8;
/// `want` of another form, and how long that waits for the ground.
const FORM: u8 = ULT + 1;
const FORM_KEEP: i32 = 45;
/// BEYOND JUMP's ultimates ask for its awakening, which this helper of each
/// fighter keeps in this variable; a full bar stands for it here.
const AWAKE: (i32, usize) = (30990, 8);
/// Its variable with the state that leads back, and the fighter's own that says
/// it is in another form.
const FORM_BACK: usize = 4;
const FORM_ON: usize = 2;
/// Ticks a press waits for its turn.
const KEEP: i32 = 12;
/// How far a move that has not struck yet turns after its enemy in a tick,
/// and how far to the side it still follows it.
const FOLLOW: f32 = std::f32::consts::PI / 60.0;
const FOLLOWED: f32 = std::f32::consts::PI * 0.6;
/// A press of a blow is held for so many ticks, and in the middle of another
/// blow made again this often while it counts ([`KEEP`]).
const TAP: i32 = 2;
const AGAIN: i32 = 4;
/// Two taps of the stick the same way this close together run for as long as
/// it is held; it may pass its middle for so long on the way to another.
const TWICE: i32 = 26;
const SWING: i32 = 4;
/// Held longer than this it was a walk, not a tap.
const HELD: i32 = 14;
/// An arena's guard lets through this much less: its enemies never stop
/// coming, and a guard that costs half of every blow is worth little.
const CHIP: i32 = 4;
/// The computer dashes to an enemy further than this (320x240 units).
const AI_FAR: f32 = 170.0;

/// A player's blow that would fall short by up to this much (320x240 units)
/// steps in (a special by the second), at most this fast, this far into the
/// enemy and over no more than so many ticks.
const LUNGE: [f32; 2] = [70.0, 100.0];
const LUNGE_SPEED: f32 = 14.0;
const LUNGE_INTO: f32 = 6.0;
const LUNGE_TIME: i32 = 10;
/// Who got up is not hit for so long (until it attacks); longer by `AGAIN_UP`
/// each time, twice at most, when it was down within the last `CALM` ticks.
const LYING: i32 = 5110;
#[cfg(test)]
const GETTING_UP: i32 = 5120;
const RISE: i32 = 40;
const AGAIN_UP: i32 = 20;
const CALM: i32 = 360;
/// Who has been hit without a rest for so long is let go: thrown clear, and
/// left alone until it stands. (Not out of a super.)
const LONG: i32 = 210;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pad {
    pub charges: u8,
    pub refill: i32,
    /// The dash: ticks left and where to; and one asked for.
    pub dash: i32,
    pub to: [f32; 2],
    ask: i32,
    pub guard: bool,
    /// The buttons last tick.
    held: u16,
    /// The move asked for and how long that counts; the one that is on, from 1.
    want: u8,
    want_time: i32,
    on: u8,
    /// The ultimate's button is held to charge; the power that began with,
    /// and the ticks it was at it.
    fill: bool,
    fill_from: i32,
    fill_time: i32,
    /// The state its other form begins with, while it is ready for it; else 0.
    form: i32,
    /// A jump asked for in the middle of a blow, and how long that counts.
    leap: i32,
    /// The item asked for, from 1, and how long that counts.
    item: u8,
    item_time: i32,
    /// [`Bonus::Last`]: 0 unused, the ticks left of it, then -1.
    last: i32,
    /// The blows of this chain so far; the one pressed (a, b, c) and how long
    /// that still counts.
    chain: u8,
    blow: u8,
    tap: i32,
    /// Stepping in: how near to come (stage units) and ticks left.
    lunge: f32,
    pub(crate) lunge_time: i32,
    /// Not up again yet; what is left of the peace after it; how often of late,
    /// and until when that counts.
    rising: bool,
    peace: i32,
    falls: u8,
    calm: i32,
    /// Ticks of being hit without a rest, and let go of.
    stun: i32,
    clear: bool,
    /// The stick's last tap (right, near), how long it counts, how long the
    /// stick has been let go, and the ticks of the run so far.
    tapped: [i8; 2],
    tapped_time: i32,
    loose: i32,
    pub run: i32,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            charges: DASHES,
            refill: 0,
            dash: 0,
            to: [0.0; 2],
            ask: 0,
            guard: false,
            held: 0,
            want: 0,
            want_time: 0,
            on: 0,
            fill: false,
            fill_from: 0,
            fill_time: 0,
            form: 0,
            leap: 0,
            item: 0,
            item_time: 0,
            last: 0,
            chain: 0,
            blow: 0,
            tap: 0,
            lunge: 0.0,
            lunge_time: 0,
            rising: false,
            peace: 0,
            falls: 0,
            calm: 0,
            stun: 0,
            clear: false,
            tapped: [0; 2],
            tapped_time: 0,
            loose: 0,
            run: 0,
        }
    }
}

impl Pad {
    /// Was the jump down already last tick?
    pub(crate) fn jumped(&self) -> bool {
        Buttons::from_bits(self.held).t
    }

    /// Two taps of the stick begin a run, letting go ends it.
    fn stick_taps(&mut self, now: Buttons, was: Buttons, hurt: bool) {
        let way = |b: Buttons| {
            let axis = |plus: bool, minus: bool| i8::from(plus) - i8::from(minus);
            [axis(b.r, b.l), axis(b.d, b.u)]
        };
        let (to, from) = (way(now), way(was));
        self.tapped_time = (self.tapped_time - 1).max(0);
        self.run += i32::from(self.run > 0);
        if to == [0; 2] {
            self.loose += 1;
        } else {
            if from == [0; 2] {
                let [x, z] = self.tapped;
                if self.tapped_time > 0 && x * to[0] + z * to[1] > 0 {
                    (self.run, self.tapped_time) = (self.run.max(1), 0);
                } else {
                    (self.tapped, self.tapped_time) = (to, TWICE);
                }
            }
            self.loose = 0;
            if self.tapped_time <= TWICE - HELD {
                self.tapped_time = 0;
            }
        }
        if self.loose > SWING || now.y || hurt {
            self.run = 0;
        }
    }
}

/// What move `k` of [`Skills`] costs of a bar of `max`, in a build with `bonus`.
pub fn cost_of(k: u8, bonus: Bonus, max: i32) -> i32 {
    let c = max * COST[usize::from(usize::from(k) >= SPECIALS)] / 100;
    match bonus {
        Bonus::Focus => c * FOCUS / 100,
        _ => c,
    }
}

fn refill_of(bonus: Bonus) -> i32 {
    match bonus {
        Bonus::Speed => REFILL * SPEED / 100,
        _ => REFILL,
    }
}

/// A controller that begins moves, while it is asked.
#[derive(Default)]
pub(crate) struct Door {
    pub open: bool,
    /// The helper marked as awake and what it had there.
    mark: Option<(usize, f32)>,
}

/// What the glass shows of a fighter's buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadView {
    pub charges: u8,
    /// How much of the next charge is there, 0 to 1.
    pub filling: f32,
    /// Its moves: how much of their price is there (1: ready).
    pub skills: [Option<f32>; MOVES],
    /// That price, in hundredths of the bar.
    pub cost: [i32; MOVES],
    /// The blows `a b c` it has too little ki for.
    pub poor: [bool; 3],
    /// How full its power bar is, and whether it is being charged.
    pub power: f32,
    pub charging: bool,
    /// The same of the bar for its ultimate (1: ready), if it has one.
    pub ultimate: Option<f32>,
    /// It could change its form now.
    pub form: bool,
    /// The items it took along.
    pub items: [Option<ItemView>; 2],
    /// A takes a thing that stands near ([`crate::props`]), or throws the one
    /// it holds.
    pub takes: bool,
    pub throws: bool,
    /// There is another enemy to ask for ([`crate::foes`]).
    pub foes: bool,
}

/// An item on a button.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemView {
    /// Its number in [`crate::perks`].
    pub id: u8,
    /// Not used up yet, and of use right now.
    pub left: bool,
    pub ready: bool,
}

impl World {
    /// Do the players' buttons mean what this module says?
    pub fn arena_keys(&self) -> bool {
        self.free.keys && self.in_free()
    }

    pub fn pad_view(&mut self, i: usize) -> Option<PadView> {
        if !self.arena_keys() || i >= self.players.len() {
            return None;
        }
        let w = self.walker(i).pad;
        let skills = self.pad_skills(i);
        let (ult, bonus) = (crate::skills::ultimate(&skills), self.pad_bonus(i));
        let blows = self.pad_blows(i);
        let p = &self.players[self.power_owner(i)];
        let (power, max) = (p.power, p.power_max.max(1));
        let bar = power as f32 / max as f32;
        Some(PadView {
            charges: w.charges,
            filling: w.refill as f32 / refill_of(bonus) as f32,
            skills: std::array::from_fn(|k| {
                let cost = cost_of(k as u8, bonus, max).max(1);
                Self::pad_has(&skills, k as u8).then(|| (power as f32 / cost as f32).min(1.0))
            }),
            cost: std::array::from_fn(|k| cost_of(k as u8, bonus, 100)),
            poor: blows.map(|n| power < n),
            power: bar,
            charging: w.fill && Self::pad_charges(&self.players[i]),
            ultimate: ult.map(|_| bar),
            form: w.form > 0,
            items: self.item_view(i),
            takes: self.prop_near(i).is_some(),
            foes: self.foes_many(i),
            throws: self.prop_held(i).is_some(),
        })
    }

    /// Is move `k` on a button of its own? (Not the one that is its ultimate.)
    fn pad_has(skills: &Skills, k: u8) -> bool {
        k < ULT && skills[usize::from(k)].is_some() && Some(k) != crate::skills::ultimate(skills)
    }

    /// The move of [`Skills`] one of its buttons began and `i` is still at.
    pub(crate) fn pad_move(&mut self, i: usize) -> Option<u8> {
        let k = self.walker(i).pad.on.checked_sub(1)?;
        if k == ULT {
            crate::skills::ultimate(&self.pad_skills(i))
        } else {
            Some(k)
        }
    }

    /// What the player of `i`, or of whose helper it is, took to the arena.
    pub(crate) fn pad_build(&self, i: usize) -> Build {
        let p = &self.players[i];
        let i = if p.helper_index > 0 { p.root } else { i };
        let own = self.free.builds.get(i).copied().flatten();
        own.filter(|_| self.pad_rules(i)).unwrap_or_default()
    }

    pub(crate) fn pad_bonus(&self, i: usize) -> Bonus {
        self.pad_build(i).bonus
    }

    /// The item `i` asks for, 0 or 1; `done`: it had it.
    pub(crate) fn pad_item(&mut self, i: usize, done: bool) -> Option<usize> {
        if self.walker(i).pad.item_time <= 0 {
            return None;
        }
        let pad = &mut self.walker_mut(i).pad;
        pad.item_time = if done { 0 } else { pad.item_time - 1 };
        Some(usize::from(pad.item.saturating_sub(1)))
    }

    /// A hit by `c` took `d` from `g`.
    pub(crate) fn arena_drains(&mut self, c: usize, g: usize, d: i32) {
        if self.pad_bonus(c) != Bonus::Drain || self.players[g].helper_index > 0 {
            return;
        }
        let d = d.min(self.players[g].life);
        let p = &self.players[c];
        let i = if p.helper_index > 0 { p.root } else { c };
        let p = &mut self.players[i];
        if p.alive() && d > 0 {
            p.life = (p.life + (d * DRAIN + 50) / 100).min(p.life_max);
        }
    }

    /// `i` has no life left: the last breath leaves it some.
    pub(crate) fn pad_lives(&mut self, i: usize) {
        let p = &self.players[i];
        if p.life > 0 || !p.alive() || p.helper_index > 0 || self.pad_bonus(i) != Bonus::Last {
            return;
        }
        let last = self.walker(i).pad.last;
        if last < 0 {
            return;
        }
        let p = &mut self.players[i];
        p.life = 1;
        if last == 0 {
            p.palfx = crate::fx::PalFx {
                time: LAST,
                add: [120, 30, 30],
                ..Default::default()
            };
            let side = usize::from(p.team);
            self.walker_mut(i).pad.last = LAST;
            self.events.push(crate::world::Event::Announce {
                side,
                kind: crate::stun::Announce::LastBreath,
            });
        }
    }

    /// What `v` more ki is to `i`.
    pub(crate) fn arena_ki(&self, i: usize, v: i32) -> i32 {
        if v > 0 && self.pad_bonus(i) == Bonus::Energy {
            v.saturating_mul(ENERGY) / 100
        } else {
            v
        }
    }

    /// May a rule of `i`'s own files fill the bar now? Only while it hits, is
    /// hit or charges (a blow in the air, a stance or a taunt gives nothing).
    pub(crate) fn arena_earns(&self, i: usize) -> bool {
        let earns = |i: usize| {
            let p = &self.players[i];
            p.move_type == MoveType::H
                || matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded)
                || (p.move_type == MoveType::I && !p.ctrl)
        };
        let p = &self.players[i];
        !self.arena_keys() || earns(i) || (p.helper_index > 0 && earns(p.root))
    }

    /// Is the power bar of `i` full?
    fn pad_full(&self, i: usize) -> bool {
        let p = &self.players[self.power_owner(i)];
        p.power_max > 0 && p.power >= p.power_max
    }

    /// Do the moves of `i` keep an arena's rules? (Players and computers.)
    fn pad_rules(&self, i: usize) -> bool {
        self.arena_keys() && self.players[i].helper_index == 0
    }

    /// Controller `ci` of state `no` is about to be asked: when it begins one
    /// of the moves, power is no question, and a full bar is an awakening.
    /// What to put back afterwards.
    pub(crate) fn pad_door(&mut self, i: usize, (data, no): (usize, i32), ci: usize) -> Door {
        if !(-3..0).contains(&no) || !self.pad_rules(i) || self.players[i].data != data {
            return Door::default();
        }
        self.pad_skills(i);
        let known = self.free.doors.iter().find(|(k, _)| *k == data);
        if !known.is_some_and(|(_, d)| d.contains(&(no, ci))) {
            return Door::default();
        }
        self.free.rich = true;
        let pad = self.walker(i).pad;
        let ask = self.players[i].ai_level > 0 || (pad.want_time > 0 && pad.want == ULT);
        let mark = (ask && self.pad_full(i))
            .then(|| {
                let is = |h: &crate::player::Player| {
                    !h.removed && h.helper_index > 0 && h.root == i && h.helper_id == AWAKE.0
                };
                self.players.iter().position(is)
            })
            .flatten()
            .map(|h| {
                (
                    h,
                    std::mem::replace(&mut self.players[h].fvars[AWAKE.1], 1.0),
                )
            });
        Door { open: true, mark }
    }

    pub(crate) fn pad_shut(&mut self, door: &Door) {
        self.free.rich = false;
        if let Some((h, was)) = door.mark {
            self.players[h].fvars[AWAKE.1] = was;
        }
    }

    /// Has `i` the ki for move `k`?
    fn pad_affords(&self, i: usize, k: u8) -> bool {
        let p = &self.players[self.power_owner(i)];
        p.power >= cost_of(k, self.pad_bonus(i), p.power_max)
    }

    fn pad_pays(&mut self, i: usize, cost: i32) {
        // (what is on is paid for: [`World::pad_paid`])
        self.walker_mut(i).pad.on = 0;
        self.power_add_pub(i, -cost);
    }

    /// `i` is about to begin state `no`: may it, if that is one of its moves?
    /// It is on from here, and paid for.
    pub(crate) fn pad_begins(&mut self, i: usize, no: i32, door: bool) -> bool {
        if self.players[i].minus >= 0 || !self.pad_rules(i) {
            return true;
        }
        let (skills, bonus) = (self.pad_skills(i), self.pad_bonus(i));
        let mut pad = self.walker(i).pad;
        let ai = self.players[i].ai_level > 0;
        let is = |k: u8| {
            skills[usize::from(k)]
                .as_ref()
                .is_some_and(|s| s.states.contains(&no))
        };
        let asked = !ai && door && pad.want_time > 0 && pad.want <= ULT;
        let slot = if asked {
            // (its button says which, whatever its files call the state)
            Some(pad.want)
        } else {
            (0..ULT)
                .find(|&k| Self::pad_has(&skills, k) && is(k))
                .or_else(|| {
                    crate::skills::ultimate(&skills)
                        .filter(|&k| is(k))
                        .map(|_| ULT)
                })
        };
        let Some(slot) = slot else {
            return !(0..skills.len()).any(|k| is(k as u8));
        };
        if pad.on == slot + 1 {
            return true;
        }
        if slot == ULT {
            if !self.pad_full(i) {
                return false;
            }
            let owner = self.power_owner(i);
            self.pad_pays(i, self.players[owner].power);
        } else {
            if !self.pad_affords(i, slot) {
                return false;
            }
            let max = self.players[self.power_owner(i)].power_max;
            self.pad_pays(i, cost_of(slot, bonus, max));
        }
        (pad.on, pad.want_time) = (slot + 1, 0);
        self.walker_mut(i).pad = pad;
        true
    }

    /// `i` begins blow `no` because its player pressed a button: one more of
    /// its chain. (What a blow goes on to by itself is still that one.)
    pub(crate) fn pad_links(&mut self, i: usize, no: i32) {
        let p = &self.players[i];
        let from = (200..1000).contains(&p.state_no) && !p.ctrl;
        if !self.pad_rules(i) || p.ai_level > 0 || !(200..1000).contains(&no) {
            return;
        }
        let pad = &mut self.walker_mut(i).pad;
        pad.chain = if from { pad.chain.saturating_add(1) } else { 1 };
        pad.tap = 0;
    }

    /// Does controller `c` wait for a button?
    pub(crate) fn pad_asks(&self, c: &crate::chardata::Ctrl) -> bool {
        if !self.arena_keys() {
            return false;
        }
        let mut names = Vec::new();
        let codes = c.triggerall.iter().chain(c.triggers.iter().flatten());
        codes.for_each(|t| crate::skills::asks(t, &mut names));
        !names.is_empty()
    }

    /// What a hit of `d` by `c` takes from `g`, with the bonus of each.
    pub(crate) fn arena_hit(&self, c: usize, g: usize, d: i32) -> i32 {
        if d <= 0 || !self.arena_keys() {
            return d;
        }
        let mut d = self.arena_worn(c, d);
        let p = &self.players[c];
        let root = if p.helper_index > 0 { p.root } else { c };
        let blow = (200..1000).contains(&self.players[root].state_no);
        if blow && self.pad_bonus(c) == Bonus::Power {
            d = d * POWER / 100;
        }
        let p = &self.players[root];
        if self.pad_bonus(c) == Bonus::Fury && p.life * 100 <= p.life_max * FURY_AT {
            d = d * FURY / 100;
        }
        if self.pad_bonus(g) == Bonus::Guard {
            d = d * GUARD / 100;
        }
        d.max(1)
    }

    /// Damage `d` of a blow by `c`: from the fourth of a chain on they do less
    /// and less.
    fn arena_worn(&self, c: usize, d: i32) -> i32 {
        let p = &self.players[c];
        let i = if p.helper_index > 0 { p.root } else { c };
        if d <= 0 || !self.pad_rules(i) || self.players[i].ai_level > 0 {
            return d;
        }
        let pad = self.walker(i).pad;
        let more = usize::from(pad.chain).saturating_sub(WHOLE);
        let blow = (200..1000).contains(&self.players[i].state_no);
        match more.checked_sub(1).filter(|_| blow) {
            Some(k) => (d * WORN[k.min(WORN.len() - 1)] / 100).max(1),
            None => d,
        }
    }

    /// Is `i` in one of its moves, whose price it paid as that began? (What its
    /// own files ask for it is not taken again.)
    pub(crate) fn pad_paid(&self, i: usize) -> bool {
        self.pad_rules(i) && self.walker(i).pad.on > 0
    }

    /// Is it standing there to charge, not hit, down or in the middle of
    /// something else?
    fn pad_charges(p: &crate::player::Player) -> bool {
        !p.ctrl && p.move_type == MoveType::I && p.state_no < 200
    }

    /// Whoever charges has a full bar in [`FILL`] ticks at the latest: a
    /// fighter may be ten times as slow as the others.
    fn pad_fills(&mut self, i: usize) {
        let mut pad = self.walker(i).pad;
        let p = &self.players[i];
        if !pad.fill || !Self::pad_charges(p) || p.ai_level > 0 {
            return;
        }
        pad.fill_time += 1;
        self.walker_mut(i).pad = pad;
        let p = &self.players[self.power_owner(i)];
        let due = pad.fill_from + p.power_max * pad.fill_time / FILL;
        let short = due.min(p.power_max) - p.power;
        if short > 0 {
            self.power_add_pub(i, short);
        }
    }

    /// The move that is on ends.
    fn pad_ends(&mut self, i: usize) {
        let mut pad = self.walker(i).pad;
        let p = &self.players[i];
        if pad.on > 0 && (p.ctrl || p.move_type == MoveType::H || p.state_no < 200) {
            pad.on = 0;
        }
        self.walker_mut(i).pad = pad;
    }

    pub(crate) fn pad_skills(&mut self, i: usize) -> Arc<Skills> {
        let d = self.players[i].data;
        if let Some((_, s)) = self.free.skills.iter().find(|(k, _)| *k == d) {
            return s.clone();
        }
        let s = Arc::new(crate::skills::read(&self.data[d]));
        let doors = crate::skills::doors(&self.data[d], &s);
        self.free.doors.push((d, Arc::new(doors)));
        let forms = crate::skills::forms(&self.data[d]);
        self.free.forms.push((d, Arc::new(forms)));
        let blows = crate::skills::blows(&self.data[d]);
        self.free.blows.push((d, blows));
        self.free.skills.push((d, s.clone()));
        s
    }

    /// The ki its files ask for its blows `a b c`.
    fn pad_blows(&self, i: usize) -> [i32; 3] {
        let d = self.players[i].data;
        let known = self.free.blows.iter().find(|(k, _)| *k == d);
        known.map(|k| k.1).unwrap_or_default()
    }

    /// Is `i` ready for another form? Asked of its own rules while it stands;
    /// until it stands again only its awakening may end that. (The way back is
    /// not offered.)
    fn pad_forms(&mut self, i: usize) {
        if !self.pad_rules(i) || self.players[i].ai_level > 0 {
            return;
        }
        self.pad_skills(i);
        let p = &self.players[i];
        let (d, at) = (p.data, p.state_no);
        let stands = p.ctrl && p.state_type != StateType::A;
        let was = self.walker(i).pad.form;
        let ready = self.players.iter().position(|h| {
            !h.removed
                && h.helper_index > 0
                && h.root == i
                && h.helper_id == AWAKE.0
                && h.fvars[AWAKE.1] == 1.0
        });
        let form = match ready {
            Some(h) if (was == 0 || was != at) && self.players[i].state_owner == d => {
                if stands {
                    self.pad_form(i, h).unwrap_or(0)
                } else {
                    was
                }
            }
            _ => 0,
        };
        let pad = &mut self.walker_mut(i).pad;
        pad.form = form;
        if form == 0 && pad.want == FORM {
            pad.want_time = 0;
        }
    }

    /// The state `i` would change its form in now; `h` is the helper that
    /// knows.
    fn pad_form(&mut self, i: usize, h: usize) -> Option<i32> {
        let d = self.players[i].data;
        let forms = self.free.forms.iter().find(|(k, _)| *k == d)?.1.clone();
        if forms.is_empty() {
            return None;
        }
        let data = self.data[d].clone();
        // (asking leaves no trace)
        let (rng, cmds) = (self.rng.clone(), self.players[i].cmds.clone());
        self.players[i].cmds.force(crate::skills::FORM, 1);
        let mut to = None;
        for (no, k) in forms.iter() {
            let Some(c) = data.states.get(no).and_then(|s| s.ctrls.get(*k)) else {
                continue;
            };
            let Sctrl::ChangeState { value, .. } = &c.op else {
                continue;
            };
            if c.triggerall.iter().all(|t| self.eval(i, t).to_b())
                && c.triggers
                    .iter()
                    .any(|g| g.iter().all(|t| self.eval(i, t).to_b()))
            {
                to = Some(self.eval(i, value).to_i());
                break;
            }
        }
        (self.rng, self.players[i].cmds) = (rng, cmds);
        let back = self.players[h].vars[FORM_BACK];
        let changed = self.players[i].vars[FORM_ON] != 0;
        to.filter(|v| *v > 0 && data.states.contains_key(v) && !(changed && *v == back))
    }

    /// What a guarded blow of `d` takes: less in an arena, else all of it.
    pub(crate) fn arena_chip(&self, d: i32) -> i32 {
        if d > 0 && self.in_free() {
            (d / CHIP).max(1)
        } else {
            d
        }
    }

    /// Is `i` guarding with the button?
    pub(crate) fn pad_guards(&self, i: usize) -> bool {
        self.free.keys && self.in_free() && self.walker(i).pad.guard
    }

    /// Read a player's buttons; what is left in `b` is for its commands
    /// (and TAG for the jump).
    pub(crate) fn pad_read(&mut self, i: usize, w: &mut Walker, b: &mut Buttons) {
        let full = self.pad_full(i);
        let power = self.players[self.power_owner(i)].power;
        let p = &self.players[i];
        let was = Buttons::from_bits(w.pad.held);
        let now = *b;
        let pad = &mut w.pad;
        pad.held = now.bits();
        pad.guard = false;
        pad.stick_taps(now, was, p.move_type == MoveType::H);
        (b.a, b.b, b.c) = (false, false, false);
        (b.x, b.y, b.z) = (false, false, false);
        if p.move_type != MoveType::A {
            pad.leap = 0;
        } else if now.t && !was.t && !now.y {
            pad.leap = KEEP;
        }
        // the chain goes on once the last blow came out ([`World::pad_links`])
        let blow = (200..1000).contains(&p.state_no) && !p.ctrl;
        if !blow {
            pad.chain = 0;
        }
        // (a full bar ends the charge: the ultimate asks for a new press)
        (b.s, pad.fill) = (false, pad.fill && now.s && !full);
        let new = |now: bool, before: bool| now && !before;
        let letters = |b: Buttons| [b.a, b.b, b.c];
        let (on, before) = (letters(now), letters(was));
        // (a guard held on goes on after the move)
        let guard = now.y && !now.z;
        // (Z with KI or with the dash is an item's button)
        let item = |b: Buttons| match (b.z && letters(b) == [false; 3], b.x, b.s) {
            (true, true, _) => 2,
            (true, _, true) => 1,
            _ => 0,
        };
        let asks = item(now);
        if asks > 0 && asks != item(was) {
            (pad.item, pad.item_time) = (asks, KEEP);
        }
        if asks == 0 && new(now.s, was.s) {
            if now.y && pad.form > 0 {
                (pad.want, pad.want_time) = (FORM, FORM_KEEP);
                (pad.tap, pad.leap) = (0, 0);
            } else if !full {
                (pad.fill, pad.fill_from, pad.fill_time) = (true, power, 0);
            } else {
                (pad.want, pad.want_time, pad.tap) = (ULT, KEEP, 0);
            }
        } else if let Some(k) = (0..on.len()).find(|&k| new(on[k], before[k])) {
            if now.z {
                (pad.want, pad.want_time) = (k as u8 * 2 + u8::from(now.y), KEEP);
                pad.tap = 0;
            } else if !guard {
                (pad.blow, pad.tap) = (k as u8, KEEP);
            }
        }
        // (some charge a while at each press: held, it is pressed again)
        b.s = pad.fill && !(p.ctrl && p.state_time % 8 >= 4);
        if new(now.x, was.x) && asks == 0 {
            pad.ask = KEEP;
        }
        if pad.want == FORM && pad.want_time > 0 {
            (b.s, pad.fill) = (false, false);
            return;
        }
        // (a blow out of the guard is a throw)
        b.y = guard && now.a;
        pad.guard = guard && !now.a;
        if b.y {
            return;
        }
        if pad.guard {
            (b.u, b.d, b.l, b.r, b.s) = (false, false, false, false, false);
            let right = p.facing < 0.0;
            (b.l, b.r) = (!right, right);
            return;
        }
        if pad.tap > 0 && !(p.hit_pause_time > 0 || p.pause_bool) {
            // (one press, one blow: [`World::pad_links`] ends it)
            let age = KEEP - pad.tap;
            pad.tap -= 1;
            if age < TAP || (blow && age % AGAIN < TAP) {
                match pad.blow {
                    0 => b.a = true,
                    1 => b.b = true,
                    _ => b.c = true,
                }
            }
        }
    }

    /// The jump out of a blow that touched: the fighter's own rules say which
    /// (BEYOND JUMP: on the ground with the enemy in the air, in the air
    /// once). A press is over before the blow's pause is, so it is kept.
    fn pad_leap(&mut self, i: usize) {
        let leap = self.walker(i).pad.leap;
        let p = &mut self.players[i];
        if leap <= 0 || p.move_type != MoveType::A {
            return;
        }
        if (200..1000).contains(&p.state_no)
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded)
        {
            p.cmds.force("holdup", 1);
            p.cmds.force("up", 1);
        }
        if p.hit_pause_time <= 0 && !p.pause_bool {
            self.walker_mut(i).pad.leap -= 1;
        }
    }

    /// The special asked for counts as drawn on the stick.
    pub(crate) fn pad_force(&mut self, i: usize) {
        if !self.arena_keys() || self.players[i].ai_level > 0 {
            return;
        }
        self.pad_leap(i);
        let pad = self.walker(i).pad;
        if pad.want_time <= 0 {
            return;
        }
        if pad.want == FORM {
            self.players[i].cmds.force(crate::skills::FORM, 1);
            self.walker_mut(i).pad.want_time -= 1;
            return;
        }
        let skills = self.pad_skills(i);
        let (pick, ready) = if pad.want == ULT {
            (crate::skills::ultimate(&skills), self.pad_full(i))
        } else {
            let has = Self::pad_has(&skills, pad.want);
            (has.then_some(pad.want), self.pad_affords(i, pad.want))
        };
        let skill = pick.and_then(|k| skills[usize::from(k)].as_ref());
        let p = &mut self.players[i];
        // (one asked for in the middle of a blow comes when that is over)
        let blow = (200..1000).contains(&p.state_no) && !p.ctrl && p.move_type != MoveType::H;
        let hold = blow || p.hit_pause_time > 0 || p.pause_bool;
        if let Some(s) = skill.filter(|_| ready) {
            p.cmds.force(&s.command, 1);
        }
        if !hold {
            self.walker_mut(i).pad.want_time -= 1;
        }
    }

    /// Before the states run: dashes begin and fill.
    pub(crate) fn pad_step(&mut self, i: usize) {
        if !self.arena_keys() {
            return;
        }
        self.pad_ends(i);
        self.pad_forms(i);
        self.pad_fills(i);
        self.pad_let_go(i);
        self.pad_peace(i);
        let mut w = self.walker(i);
        let p = &self.players[i];
        if w.pad.charges < DASHES {
            w.pad.refill += 1;
            if w.pad.refill >= refill_of(self.pad_bonus(i)) {
                (w.pad.charges, w.pad.refill) = (w.pad.charges + 1, 0);
            }
        }
        w.pad.ask = (w.pad.ask - 1).max(0);
        if w.pad.last > 0 {
            w.pad.last = if w.pad.last > 1 { w.pad.last - 1 } else { -1 };
        }
        let u = self.depth_unit();
        let enemy = self.nearest_enemy(i);
        let mut to = w.stick;
        if p.ai_level > 0
            && w.pad.charges > 0
            && w.pad.dash == 0
            && let Some(e) = enemy
        {
            let far = self.free_dist(i, e) / u;
            let level = p.ai_level;
            if p.ctrl && far > AI_FAR && self.rng.below(480) < level as u32 {
                let a = self.toward(i, e);
                to = [libm::cosf(a), libm::sinf(a)];
                w.pad.ask = 1;
            }
        }
        let p = &self.players[i];
        let touched = p.move_type == MoveType::A
            && p.state_no < 3000
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded);
        let free = p.move_type == MoveType::I && (p.ctrl || p.in_guard_state());
        if w.pad.ask > 0
            && w.pad.charges > 0
            && w.pad.dash == 0
            && (free || touched)
            && p.alive()
            && p.bind.is_none()
            && p.state_owner == p.data
            && self.round.round_state() == 2
        {
            if to == [0.0; 2] {
                let a = self.heading(i);
                to = [libm::cosf(a), libm::sinf(a)];
            }
            w.pad.charges -= 1;
            (w.pad.ask, w.pad.dash, w.pad.to) = (0, DASH, to);
            w.stick = to;
            let air = p.state_type == StateType::A;
            let calm = p.ctrl && !p.in_guard_state() && p.state_type != StateType::C;
            *self.walker_mut(i) = w;
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(SAFE);
            p.palfx = crate::fx::PalFx {
                time: DASH,
                add: [40, 70, 120],
                ..Default::default()
            };
            if !calm {
                p.hitdef = None;
                p.move_type = MoveType::I;
                p.vel = [0.0; 2];
                self.change_state(i, if air { 50 } else { 0 }, None, Some(true));
            }
            return;
        }
        *self.walker_mut(i) = w;
        let p = &self.players[i];
        if p.state_no == 140
            && p.helper_index == 0
            && !w.pad.guard
            && self.data[p.anim_owner]
                .air
                .get(p.anim.action)
                .is_none_or(|a| p.anim.anim_time(a) >= 0)
        {
            // the guard is down (common1: "implemented within engine")
            let no = match p.state_type {
                StateType::C => 11,
                StateType::A => 51,
                _ => 0,
            };
            self.change_state(i, no, None, None);
        }
        if w.pad.guard
            && self.players[i].in_guard_state()
            && let Some(e) = enemy
        {
            // whoever comes round is still in front of it
            self.face(i, self.toward(i, e));
        }
    }

    /// Does computer `i` wait for its enemy to get up again?
    pub(crate) fn cpu_waits(&self, i: usize) -> bool {
        self.arena_keys()
            && self.players[i].ai_level > 0
            && self.players[i].helper_index == 0
            && self.round.round_state() == 2
            && self.nearest_enemy(i).is_some_and(|e| {
                let w = self.walker(e).pad;
                w.rising || w.clear || w.peace > 0
            })
    }

    /// Hit for too long: out of it.
    fn pad_let_go(&mut self, i: usize) {
        let mut w = self.walker(i).pad;
        let p = &self.players[i];
        if p.move_type != MoveType::H || !p.alive() {
            w.stun = 0;
            w.clear &= (5000..5300).contains(&p.state_no) && p.alive();
            self.walker_mut(i).pad = w;
            return;
        }
        w.stun += 1;
        let foe = self.nearest_enemy(i);
        let held = p.bind.is_some()
            || self.free.scene > 0
            || self.supertime > 0
            || foe.is_some_and(|e| {
                // (another form's has a number of its own: its button says so)
                (3000..5000).contains(&self.players[e].state_no)
                    || usize::from(self.walker(e).pad.on) > SPECIALS
            });
        let go = w.stun >= LONG && !w.clear && !held;
        let falling = (5050..5120).contains(&p.state_no);
        w.clear |= go;
        self.walker_mut(i).pad = w;
        if go && !falling {
            if let Some(e) = foe {
                self.face(i, self.toward(i, e));
            }
            self.release(i, 5050, false);
            let k = self.depth_unit() / self.local_scale(i);
            let p = &mut self.players[i];
            p.state_type = StateType::A;
            p.ghv.fallflag = true;
            p.vel = [-3.0 * k, -5.0 * k];
        }
        if w.clear {
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(2);
        }
    }

    /// Who got up is left alone for a moment.
    fn pad_peace(&mut self, i: usize) {
        let mut w = self.walker(i).pad;
        let p = &mut self.players[i];
        w.calm = (w.calm - 1).max(0);
        // (some get up with a roll of their own, 5200 and on)
        if p.state_no == LYING {
            w.rising = true;
        } else if w.rising && (5120..5300).contains(&p.state_no) {
            // (so that nothing comes in on its very last tick)
            p.unhittable_time = p.unhittable_time.max(2);
        } else if w.rising && !(5000..5300).contains(&p.state_no) {
            w.rising = false;
            w.falls = if w.calm > 0 { (w.falls + 1).min(2) } else { 0 };
            w.calm = CALM;
            w.peace = RISE + AGAIN_UP * i32::from(w.falls);
            p.unhittable_time = p.unhittable_time.max(w.peace);
            p.palfx = crate::fx::PalFx {
                time: w.peace,
                add: [30, 30, 40],
                sinadd: [40, 40, 60],
                cycletime: [10; 4],
                ..Default::default()
            };
        } else if w.peace > 0 {
            w.peace -= 1;
            if p.move_type == MoveType::A && p.unhittable_time <= w.peace + 1 {
                // whoever attacks can be hit
                (w.peace, p.unhittable_time) = (0, 0);
                p.palfx = Default::default();
            }
        }
        self.walker_mut(i).pad = w;
    }

    /// Player `i` begins a blow at `e`: does it take a step to reach?
    pub(crate) fn pad_lunge(&mut self, i: usize, e: usize) {
        self.walker_mut(i).pad.lunge_time = 0;
        let (p, u) = (&self.players[i], self.depth_unit());
        let foe = &self.players[e];
        if p.ai_level > 0
            || !(200..3000).contains(&p.state_no)
            || p.state_type == StateType::A
            || !foe.alive()
            || foe.unhittable_time > 0
            || (self.walker(i).y - self.walker(e).y).abs() > 40.0 * u
        {
            return;
        }
        // where its first blow ends, and when that comes
        let data = &self.data[p.anim_owner];
        let Some(anim) = data.air.get(p.anim.action) else {
            return;
        };
        let k = self.data_scale(p.anim_owner) * data.konst("size.xscale").unwrap_or(1.0);
        let (mut wait, mut reach) = (0, None);
        for f in &anim.frames {
            if !f.clsn1.is_empty() {
                let far = f.clsn1.iter().map(|b| b[0].max(b[2])).max();
                reach = far.map(|x| x as f32 * k);
                break;
            }
            wait += f.time.max(0);
        }
        // (a blow without one is a shot)
        let Some(reach) = reach.filter(|r| *r > 0.0) else {
            return;
        };
        let (mut back, mut front) = (0.0f32, 0.0f32);
        for b in crate::collision::clsn_world(self, e, 2) {
            (back, front) = (back.max(-b[0].min(b[2])), front.max(b[0].max(b[2])));
        }
        let near = reach + back.min(front) - LUNGE_INTO * u;
        let [ahead, _] = self.free_rel(i, e);
        let ahead = ahead * self.players[i].facing;
        let most = LUNGE[usize::from(self.players[i].state_no >= 1000)];
        if ahead > near && ahead <= near + most * u {
            let w = self.walker_mut(i);
            (w.pad.lunge, w.pad.lunge_time) = (near, wait.clamp(4, LUNGE_TIME));
        }
    }

    /// A move whose blow has yet to come out keeps its enemy in front: some
    /// take a second to begin, and on a floor to walk about on nobody waits in
    /// line for them. What was thrown goes its own way.
    pub(crate) fn pad_follow(&mut self, i: usize) {
        let p = &self.players[i];
        if !self.pad_rules(i)
            || p.ai_level > 0
            || self.soft(i)
            || self.free.scene != 0
            || self.walker(i).pad.on == 0
            || !matches!(p.move_type, MoveType::I | MoveType::A)
            || p.mctype != MoveContact::None
            || p.bind.is_some()
        {
            return;
        }
        let struck = |w: &World, k: usize| !crate::collision::clsn_world(w, k, 1).is_empty();
        let thrown = self.players.iter().enumerate().any(|(k, h)| {
            !h.removed
                && h.helper_index > 0
                && h.root == i
                && h.move_type == MoveType::A
                && struck(self, k)
        });
        if thrown || struck(self, i) || self.projs.iter().any(|s| s.owner == i) {
            return;
        }
        let Some(e) = self.nearest_enemy(i).filter(|e| {
            let foe = &self.players[*e];
            foe.alive() && self.free_dist(i, *e) > 8.0 * self.depth_unit()
        }) else {
            return;
        };
        let now = self.heading(i);
        let d = crate::free::wrap(self.toward(i, e) - now);
        if d.abs() <= FOLLOWED {
            self.face(i, now + d.clamp(-FOLLOW, FOLLOW));
        }
    }

    /// The step of such a blow; never over an edge or through a wall.
    fn pad_step_in(&mut self, i: usize) {
        let w = self.walker(i).pad;
        let p = &self.players[i];
        if w.lunge_time <= 0 || !p.acted {
            return;
        }
        let u = self.depth_unit();
        let enemy = self.nearest_enemy(i).filter(|_| {
            p.move_type == MoveType::A
                && p.state_type != StateType::A
                && p.bind.is_none()
                && p.mctype == MoveContact::None
        });
        let left = enemy.map_or(0.0, |e| self.free_dist(i, e) - w.lunge);
        let Some(e) = enemy.filter(|_| left > 0.0) else {
            self.walker_mut(i).pad.lunge_time = 0;
            return;
        };
        let by = (left / w.lunge_time as f32).max(2.0 * u).min(left);
        let by = by.min(LUNGE_SPEED * u);
        let (at, a) = (self.free_spot(i), self.toward(i, e));
        let to = [at.x + libm::cosf(a) * by, at.z + libm::sinf(a) * by];
        let level = |y: f32| (y - self.walker(i).y).abs() <= crate::ground::STEP * u;
        if self.ground_at(to).is_some_and(level) {
            self.free_put(i, to[0], to[1]);
            self.walker_mut(i).pad.lunge_time -= 1;
        } else {
            self.walker_mut(i).pad.lunge_time = 0;
        }
    }

    /// Player `i` moved: a dash in the air carries it (on the ground it is
    /// a fast walk).
    pub(crate) fn pad_carry(&mut self, i: usize) {
        self.pad_step_in(i);
        let w = self.walker(i);
        if w.pad.dash <= 0 || !self.players[i].acted {
            return;
        }
        let p = &mut self.players[i];
        if p.move_type != MoveType::I || p.bind.is_some() {
            self.walker_mut(i).pad.dash = 0;
            return;
        }
        if p.state_type == StateType::A {
            p.vel = [0.0; 2];
            let (at, by) = (self.free_spot(i), DASH_SPEED * self.depth_unit());
            self.free_put(i, at.x + w.pad.to[0] * by, at.z + w.pad.to[1] * by);
        }
        self.walker_mut(i).pad.dash -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free::Free;
    use crate::{CharData, Stage};

    /// KFM with a scene of his own: 3900 stands him left of the middle of
    /// the screen, high up and down again.
    fn world(brawl: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let d = d
            .with_states(
                "test.cns",
                "[Statedef 3900]\ntype = A\nmovetype = A\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 3900, p]\ntype = PosSet\ntrigger1 = 1\nx = -100\ny = -(time % 40)\n\
                 [State 3900, e]\ntype = ChangeState\ntrigger1 = time = 300\nvalue = 0\nctrl = 1\n\
                 [Statedef 250]\ntype = S\nmovetype = A\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 250, j]\ntype = ChangeState\ntrigger1 = movecontact && command = \"holdup\"\n\
                 value = 41\n\
                 [State 250, e]\ntype = ChangeState\ntrigger1 = time = 60\nvalue = 0\nctrl = 1\n\
                 [Statedef 41]\ntype = S\nmovetype = I\nphysics = N\nctrl = 0\nanim = 0\n\
                 [State 41, e]\ntype = ChangeState\ntrigger1 = time = 200\nvalue = 0\nctrl = 1\n",
            )
            .expect("states");
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.free = if brawl {
            Free::brawl(None)
        } else {
            Free::new(true)
        };
        for _ in 0..600 {
            w.step(&[]);
            if w.round.round_state() == 2 {
                break;
            }
        }
        w.step(&[]);
        assert!(w.arena_keys());
        Some(w)
    }

    fn keys(s: &str) -> Buttons {
        let has = |c| s.contains(c);
        Buttons {
            u: has('U'),
            d: has('D'),
            l: has('L'),
            r: has('R'),
            a: has('a'),
            b: has('b'),
            c: has('c'),
            x: has('x'),
            y: has('y'),
            z: has('z'),
            s: has('s'),
            t: has('t'),
            f: false,
            v: 0,
        }
    }

    fn run(w: &mut World, n: usize, s: &str) {
        for _ in 0..n {
            w.step(&[keys(s), Buttons::default()]);
        }
    }

    /// The states `keys` begin within a press, from `power`.
    fn begins(w: &World, keys: &str, power: i32) -> Vec<i32> {
        let mut w = w.clone();
        w.players[0].power = power;
        let mut out = Vec::new();
        for t in 0..KEEP + 2 {
            run(&mut w, 1, if t < 2 { keys } else { "" });
            let no = w.players[0].state_no;
            if no >= 1000 && out.last() != Some(&no) {
                out.push(no);
            }
        }
        out
    }

    #[test]
    fn each_move_has_its_button_and_its_price() {
        let Some(w) = world(false) else { return };
        let full = w.players[0].power_max;
        let skills = w.clone().pad_skills(0);
        for (keys, k) in [("za", 0), ("zya", 1), ("zb", 2), ("zyb", 3), ("zc", 4)] {
            let Some(states) = skills[k].as_ref().map(|s| &s.states) else {
                continue;
            };
            for stick in ["", "U", "L"] {
                let keys = format!("{keys}{stick}");
                let cost = cost_of(k as u8, Bonus::None, full);
                assert!(begins(&w, &keys, cost - 20).is_empty(), "{keys}");
                let no = begins(&w, &keys, cost);
                assert!(
                    no.first().is_some_and(|n| states.contains(n)),
                    "{keys} {no:?} {states:?}"
                );
            }
        }
        // the ultimate: with a full bar only
        let ult = begins(&w, "s", full);
        assert!(
            ult.first().is_some_and(|n| (3050..3100).contains(n)),
            "{ult:?}"
        );
        assert!(begins(&w, "s", full - 1).is_empty());
    }

    #[test]
    fn a_move_takes_its_price_and_an_ultimate_the_bar() {
        let Some(mut w) = world(false) else { return };
        let full = w.players[0].power_max;
        let cost = cost_of(4, Bonus::None, full);
        assert_eq!(cost, full / 2);
        w.players[0].power = cost;
        let v = w.pad_view(0).unwrap();
        assert_eq!((v.skills[4], v.cost[4], v.cost[0]), (Some(1.0), 50, 25));
        run(&mut w, 2, "zc");
        run(&mut w, 2, "");
        assert_eq!(w.players[0].state_no, 3000);
        assert!(w.players[0].power < full / 20, "{}", w.players[0].power);
        assert!(w.pad_view(0).unwrap().skills[0].unwrap() < 0.2);
        for _ in 0..600 {
            run(&mut w, 1, "");
            if w.players[0].ctrl {
                break;
            }
        }
        // no time brings it back, only ki
        w.players[0].power = cost - 1;
        for t in 0..1000 {
            run(&mut w, 1, if t % 4 < 2 { "zc" } else { "" });
            assert_ne!(w.players[0].state_no, 3000, "{t}");
        }
        w.players[0].power = cost;
        run(&mut w, 2, "zc");
        run(&mut w, 2, "");
        assert_eq!(w.players[0].state_no, 3000);
        let Some(mut w) = world(false) else { return };
        w.players[0].power = w.players[0].power_max;
        assert_eq!(w.pad_view(0).unwrap().ultimate, Some(1.0));
        run(&mut w, 3, "s");
        assert!(w.players[0].state_no >= 3050 && w.players[0].power < 100);
    }

    #[test]
    fn a_blow_that_costs_ki_says_so() {
        let Some(mut w) = world(false) else { return };
        assert_eq!(w.pad_view(0).unwrap().poor, [false; 3]);
        let more = "[Statedef -2]\n\
             [State -2, c]\ntype = ChangeState\ntriggerall = command = \"c\"\n\
             triggerall = power >= 200\ntrigger1 = ctrl\nvalue = 200\n";
        w.data[0] = w.data[0].with_states("c.cns", more).unwrap();
        w.free.skills.clear();
        w.free.blows.clear();
        w.players[0].power = 199;
        assert_eq!(w.pad_view(0).unwrap().poor, [false, false, true]);
        w.players[0].power = 200;
        assert_eq!(w.pad_view(0).unwrap().poor, [false; 3]);
    }

    #[test]
    fn the_computer_pays_the_same() {
        let Some(mut w) = world(false) else { return };
        w.players[1].ai_level = 8;
        // (as its own state -1 would)
        let begin = |w: &mut World, no: i32| {
            w.players[1].minus = -1;
            let may = w.pad_begins(1, no, false);
            w.players[1].minus = 0;
            may
        };
        let cost = cost_of(0, Bonus::None, w.players[1].power_max);
        w.players[1].power = cost * 2;
        assert!(begin(&mut w, 1000));
        assert_eq!(w.players[1].power, cost);
        assert!(begin(&mut w, 1000), "still the same one");
        assert_eq!(w.players[1].power, cost);
        w.walker_mut(1).pad.on = 0;
        assert!(begin(&mut w, 1010));
        w.walker_mut(1).pad.on = 0;
        assert!(!begin(&mut w, 1020), "nothing left");
        assert!(begin(&mut w, 200), "a blow is no move");
        w.players[1].power = 0;
        assert!(!begin(&mut w, 3050));
        w.players[1].power = w.players[1].power_max;
        assert!(begin(&mut w, 3050));
        assert_eq!(w.players[1].power, 0);
        // a fight with the usual buttons has none of this
        w.free.keys = false;
        assert!(begin(&mut w, 1000) && begin(&mut w, 1000));
    }

    #[test]
    fn a_move_asked_for_in_a_blow_comes_after_it() {
        let Some(mut w) = world(false) else { return };
        w.players[0].power = w.players[0].power_max / 2;
        let mut asked = false;
        for t in 0..200 {
            let p = &w.players[0];
            let blow = (200..1000).contains(&p.state_no) && !p.ctrl;
            // (its button is up again)
            let slide = blow && p.state_time == 5 && !asked;
            asked |= slide;
            run(
                &mut w,
                1,
                if t < 2 {
                    "a"
                } else if slide {
                    "za"
                } else {
                    ""
                },
            );
            if asked && w.players[0].state_no >= 1000 {
                return;
            }
        }
        panic!("lost: asked {asked}");
    }

    #[test]
    fn a_move_follows_its_enemy_until_it_strikes() {
        let Some(mut w) = world(true) else { return };
        let u = w.depth_unit();
        let off = |w: &World| {
            crate::free::wrap(w.toward(0, 1) - w.heading(0)).abs() * 180.0 / std::f32::consts::PI
        };
        let set = |w: &mut World| {
            let at = w.free_spot(0);
            w.free_put(1, at.x + 90.0 * u, at.z + 60.0 * u);
            w.walker_mut(0).ang = 0.0;
            w.players[0].facing = 1.0;
            w.walker_mut(0).pad.on = 1;
            let p = &mut w.players[0];
            (p.move_type, p.ctrl, p.mctype) = (MoveType::I, false, MoveContact::None);
        };
        set(&mut w);
        let began = off(&w);
        assert!(began > 30.0, "{began}");
        for _ in 0..5 {
            w.pad_follow(0);
        }
        assert!((off(&w) - (began - 15.0)).abs() < 0.5, "{}", off(&w));
        for _ in 0..30 {
            w.pad_follow(0);
        }
        assert!(off(&w) < 0.5);
        // not once it touched, nor out of a move, nor the computer's
        for k in 0..3 {
            set(&mut w);
            match k {
                0 => w.players[0].mctype = MoveContact::Hit,
                1 => w.walker_mut(0).pad.on = 0,
                _ => w.players[0].ai_level = 5,
            }
            w.pad_follow(0);
            assert!((off(&w) - began).abs() < 0.01, "{k}");
        }
    }

    /// Winter is an armour for both: it takes blows, not a move that holds.
    #[test]
    fn a_season_does_not_undo_a_move_that_holds() {
        let Some(mut w) = world(false) else { return };
        w.perks.season.kind = 4;
        run(&mut w, 2, "a");
        let blow = (0..30).find_map(|_| {
            run(&mut w, 1, "");
            w.players[0].hitdef.clone()
        });
        let blow = blow.expect("his jab");
        let mut hold = blow.clone();
        hold.p2stateno = 1505;
        assert!(w.clone().arts_absorb(0, 1, &blow, true).is_some());
        assert_eq!(w.clone().arts_absorb(0, 1, &hold, true), None);
        w.free = Free::default();
        assert_eq!(w.arts_absorb(0, 1, &hold, true), Some(0), "elsewhere");
    }

    #[test]
    fn a_full_bar_waits_for_a_new_press() {
        let Some(mut w) = world(false) else { return };
        w.players[0].power = w.players[0].power_max - 1;
        run(&mut w, 4, "s");
        w.players[0].power = w.players[0].power_max;
        for _ in 0..60 {
            run(&mut w, 1, "s");
            assert!(w.players[0].state_no < 3000, "held on");
        }
        assert!(!w.pad_view(0).unwrap().charging);
        run(&mut w, 60, "");
        run(&mut w, 3, "s");
        assert!(w.players[0].state_no >= 3050);
    }

    #[test]
    fn a_bar_fills_by_blows_and_charging_only() {
        let Some(mut w) = world(false) else { return };
        let p = &mut w.players[0];
        (p.move_type, p.mctype, p.ctrl) = (MoveType::A, MoveContact::None, false);
        assert!(!w.arena_earns(0), "a blow in the air");
        w.players[0].mctype = MoveContact::Hit;
        assert!(w.arena_earns(0));
        (w.players[0].mctype, w.players[0].move_type) = (MoveContact::None, MoveType::H);
        assert!(w.arena_earns(0));
        w.players[0].move_type = MoveType::I;
        assert!(w.arena_earns(0), "it charges");
        w.players[0].ctrl = true;
        assert!(!w.arena_earns(0), "it stands");
        w.free.keys = false;
        assert!(w.arena_earns(0), "elsewhere its own rules");
    }

    /// One with another form: state 700, and 701 leads back.
    #[test]
    fn another_form_is_offered_while_it_is_ready() {
        let Some(mut w) = world(false) else { return };
        assert!(crate::skills::forms(&w.data[0]).is_empty());
        let more = "[Statedef -2]\n\
             [State -2, h]\ntype = Helper\ntrigger1 = !NumHelper(30990)\n\
             id = 30990\nstateno = 30990\n\
             [State -2, f]\ntype = ChangeState\ntriggerall = RoundState = 2 && ctrl\n\
             triggerall = NumHelper(30990)\ntriggerall = (Helper(30990), FVar(8) = 1)\n\
             triggerall = StateType != A\ntrigger1 = command = \"down_x\"\n\
             value = cond(var(2) != 0, 701, 700)\n\
             [Statedef 30990]\ntype = U\nanim = 0\n\
             [State 30990, v]\ntype = VarSet\ntrigger1 = 1\nv = 4\nvalue = 701\n\
             [Statedef 700]\ntype = S\nmovetype = I\nphysics = S\nctrl = 0\nanim = 0\n\
             [State 700, v]\ntype = VarSet\ntrigger1 = 1\nv = 2\nvalue = 1\n\
             [State 700, e]\ntype = ChangeState\ntrigger1 = time = 20\nvalue = 0\nctrl = 1\n\
             [Statedef 701]\ntype = S\nmovetype = I\nphysics = S\nctrl = 0\nanim = 0\n\
             [State 701, e]\ntype = ChangeState\ntrigger1 = time = 20\nvalue = 0\nctrl = 1\n";
        let d = w.data[0].with_states("form.cns", more).unwrap();
        let mut d = (*d).clone();
        let mut x = d.cmd.commands[0].clone();
        x.name = crate::skills::FORM.into();
        d.cmd.commands.push(x);
        w.data[0] = Arc::new(d);
        w.players[0].cmds = crate::command::CommandList::compile(&w.data[0].cmd);
        w.free.skills.clear();
        w.free.forms.clear();
        run(&mut w, 3, "");
        let form = |w: &mut World| w.pad_view(0).unwrap().form;
        assert!(!form(&mut w), "not awake yet");
        let is = |p: &crate::player::Player| p.helper_id == AWAKE.0 && p.root == 0;
        let h = w.players.iter().position(is);
        let h = h.expect("its helper");
        w.players[h].fvars[AWAKE.1] = 1.0;
        run(&mut w, 2, "");
        assert!(form(&mut w));
        // it stays through a blow and a jump, and waits for the ground
        for t in 0..30 {
            run(&mut w, 1, if t < 2 { "a" } else { "" });
            assert!(form(&mut w), "{t}");
        }
        run(&mut w, 2, "ys");
        let mut seen = false;
        for _ in 0..FORM_KEEP {
            seen |= w.players[0].state_no == 700;
            run(&mut w, 1, "");
        }
        assert!(seen && w.players[0].vars[FORM_ON] == 1);
        // the way back is not offered
        assert!(!form(&mut w));
        run(&mut w, 4, "ys");
        assert_ne!(w.players[0].state_no, 701);
    }

    #[test]
    fn a_charge_is_never_slower_than_the_rest() {
        let Some(mut w) = world(false) else { return };
        w.players[0].power = 0;
        let mut pad = w.walker(0);
        let mut b = keys("s");
        w.pad_read(0, &mut pad, &mut b);
        *w.walker_mut(0) = pad;
        for _ in 0..FILL + 2 {
            // (as one that fills nothing by itself)
            (w.players[0].ctrl, w.players[0].state_no) = (false, 115);
            w.players[0].move_type = MoveType::I;
            w.pad_fills(0);
        }
        assert_eq!(w.players[0].power, w.players[0].power_max);
    }

    #[test]
    fn a_blow_out_of_the_guard_is_a_throw() {
        let Some(mut w) = world(false) else { return };
        let mut pad = w.walker(0);
        let mut b = keys("y");
        w.pad_read(0, &mut pad, &mut b);
        assert!(pad.pad.guard && !b.y && (b.l || b.r));
        let mut b = keys("ya");
        w.pad_read(0, &mut pad, &mut b);
        assert!(!pad.pad.guard && b.y && !b.a && !b.l && !b.r);
        // back and a letter is a move, not one of them
        let mut b = keys("");
        w.pad_read(0, &mut pad, &mut b);
        let mut b = keys("zya");
        w.pad_read(0, &mut pad, &mut b);
        assert!(!pad.pad.guard && !b.y && !b.a);
        assert_eq!((pad.pad.want, pad.pad.want_time), (1, KEEP));
    }

    /// Every press is one blow, whatever its letter and however long it is.
    #[test]
    fn a_press_is_one_blow() {
        for (k, key) in ["a", "b", "c"].into_iter().enumerate() {
            // (his c is no blow)
            for held in [1, 3, 90].into_iter().filter(|_| k < 2) {
                let Some(mut w) = world(false) else { return };
                let (mut blows, mut was) = (0, 0);
                for t in 0..90 {
                    run(&mut w, 1, if t < held { key } else { "" });
                    let p = &w.players[0];
                    let on = (200..1000).contains(&p.state_no) && !p.ctrl;
                    let no = if on { p.state_no } else { 0 };
                    blows += i32::from(no != 0 && no != was);
                    was = no;
                }
                assert_eq!(blows, 1, "{key} {held}");
            }
            // which of them went to the fighter
            let Some(mut w) = world(false) else { return };
            let (mut pad, mut b) = (w.walker(0), keys(key));
            w.pad_read(0, &mut pad, &mut b);
            assert_eq!([b.a, b.b, b.c], std::array::from_fn(|n| n == k));
        }
    }

    /// Pressed a little early, in the middle of a blow, it still counts; the
    /// next blow ends that.
    #[test]
    fn a_blow_pressed_early_is_kept() {
        let Some(mut w) = world(false) else { return };
        let mut pad = w.walker(0);
        let p = &mut w.players[0];
        (p.move_type, p.state_no, p.ctrl) = (MoveType::A, 200, false);
        let mut sent = 0;
        for t in 0..KEEP + 6 {
            let mut b = keys(if t == 0 { "b" } else { "" });
            w.pad_read(0, &mut pad, &mut b);
            sent += i32::from(b.b);
        }
        assert_eq!(sent, KEEP / AGAIN * TAP);
        let mut b = keys("");
        w.pad_read(0, &mut pad, &mut b);
        let mut b = keys("b");
        w.pad_read(0, &mut pad, &mut b);
        *w.walker_mut(0) = pad;
        w.pad_links(0, 210);
        assert_eq!(w.walker(0).pad.tap, 0);
    }

    #[test]
    fn blows_added_to_a_chain_do_less() {
        let Some(mut w) = world(false) else { return };
        let done = |w: &mut World, chain: u8, no: i32| {
            w.walker_mut(0).pad.chain = chain;
            w.players[0].state_no = no;
            w.arena_worn(0, 50)
        };
        assert_eq!(done(&mut w, 3, 200), 50);
        assert_eq!(done(&mut w, 4, 200), 40);
        assert_eq!(done(&mut w, 5, 200), 32);
        assert_eq!(done(&mut w, 5, 1000), 50, "a move does all of it");
        w.players[0].ai_level = 4;
        assert_eq!(done(&mut w, 5, 200), 50);
    }

    #[test]
    fn a_blow_that_touched_goes_into_a_jump() {
        // the press falls into the blow's pause and is over before it is
        let jumps = |brawl: bool, touch: MoveContact, press: &str| {
            let mut w = world(brawl)?;
            run(&mut w, 1, "");
            w.change_state(0, 250, None, None);
            run(&mut w, 2, "");
            (w.players[0].mctype, w.players[0].mctime) = (touch, 1);
            w.players[0].hit_pause_time = 10;
            run(&mut w, 2, press);
            run(&mut w, 14, "");
            Some(w.players[0].state_no == 41)
        };
        for brawl in [false, true] {
            let Some(hit) = jumps(brawl, MoveContact::Hit, "t") else {
                return;
            };
            assert!(hit);
            assert_eq!(jumps(brawl, MoveContact::Guarded, "t"), Some(true));
            // not one that touched nothing, nor without the button, nor by
            // the stick or a guard's TAG
            assert_eq!(jumps(brawl, MoveContact::None, "t"), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, ""), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, "U"), Some(false));
            assert_eq!(jumps(brawl, MoveContact::Hit, "yt"), Some(false));
        }
    }

    #[test]
    fn a_guard_costs_less_in_an_arena_only() {
        for brawl in [false, true] {
            let Some(mut w) = world(brawl) else { return };
            assert_eq!(
                [40, 5, 1, 0, -8].map(|d| w.arena_chip(d)),
                [10, 1, 1, 0, -8]
            );
            w.free.on = false;
            assert_eq!(
                [40, 5, 1, 0, -8].map(|d| w.arena_chip(d)),
                [40, 5, 1, 0, -8]
            );
            w.depth.on = true;
            assert_eq!(w.arena_chip(40), 40);
        }
    }

    #[test]
    fn a_guard_holds_from_any_side() {
        let Some(w) = world(false) else { return };
        let u = w.depth_unit();
        for (x, z) in [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)] {
            let mut w = w.clone();
            w.free_put(0, 0.0, 0.0);
            w.free_put(1, x * u, z * u);
            run(&mut w, 20, "y");
            assert!(w.players[0].in_guard_state(), "{}", w.players[0].state_no);
            let at = w.free_spot(0);
            assert!((at.x.abs() + at.z.abs()) < 0.1, "it stays where it is");
            let (life, foe) = (w.players[0].life, w.players[1].life);
            for k in 0..40 {
                let b = Buttons {
                    a: k == 0,
                    ..Default::default()
                };
                w.step(&[keys("y"), b]);
            }
            assert_eq!(w.players[0].life, life, "from {x} {z}");
            assert_eq!(w.players[1].life, foe);
            // let go: free again
            run(&mut w, 60, "");
            assert_eq!(w.players[0].state_no, 0);
        }
    }

    #[test]
    fn two_taps_run_any_way() {
        for brawl in [false, true] {
            for way in ["R", "L", "U", "D", "UR", "DL"] {
                let gone = |twice: bool| {
                    let mut w = world(brawl)?;
                    // (out of the other's way)
                    let u = w.depth_unit();
                    w.free_put(0, 0.0, 0.0);
                    w.free_put(1, -90.0 * u, -90.0 * u);
                    run(&mut w, 4, if twice { way } else { "" });
                    run(&mut w, 4, "");
                    let from = w.free_spot(0);
                    run(&mut w, 15, way);
                    let to = w.free_spot(0);
                    let runs = w.walker(0).pad.run > 0;
                    // on while it is held, whichever way; over once let go
                    run(&mut w, 3, "");
                    run(&mut w, 3, "D");
                    assert_eq!(w.walker(0).pad.run > 0, runs, "{way}");
                    run(&mut w, 8, "");
                    assert_eq!(w.walker(0).pad.run, 0);
                    assert_eq!(w.players[0].state_no, 0, "{way}");
                    let (x, z) = (to.x - from.x, to.z - from.z);
                    Some((libm::sqrtf(x * x + z * z) / u, runs))
                };
                let Some(walk) = gone(false) else { return };
                let run = gone(true).unwrap();
                assert!(!walk.1 && run.1, "{way}");
                assert!(run.0 > walk.0 * 1.7, "{way}: {} {}", run.0, walk.0);
            }
        }
    }

    #[test]
    fn three_dashes_and_then_a_wait() {
        let Some(mut w) = world(true) else { return };
        for left in [2, 1, 0] {
            let from = w.free_spot(0).z;
            run(&mut w, 1, "Ux");
            run(&mut w, DASH as usize, "U");
            let gone = from - w.free_spot(0).z;
            assert!(gone > 90.0 * w.depth_unit(), "{gone}");
            run(&mut w, 4, "D");
            assert_eq!(w.walker(0).pad.charges, left);
        }
        let from = w.free_spot(0).z;
        run(&mut w, 1, "Dx");
        run(&mut w, 11, "D");
        assert!(w.free_spot(0).z - from < 70.0 * w.depth_unit());
        run(&mut w, REFILL as usize * 3, "");
        assert_eq!(w.walker(0).pad.charges, DASHES);
    }

    /// Where a fighter is on a phone's screen around the aim: its middle,
    /// its head and its feet.
    fn seen(w: &World, i: usize) -> [f32; 3] {
        let (s, u) = (w.free_spot(i), w.depth_unit());
        let y = s.y - w.players[i].pos[1].min(0.0) * w.local_scale(i);
        let [x, y, k, _] = w.free_point([s.x, s.z, y]);
        [(x - w.free.cam.x) / u, y / u - 60.0 * k, y / u]
    }

    /// The first fighter `gap` before the second, out of the turn of either.
    fn facing_off(brawl: bool, gap: f32) -> Option<World> {
        let mut w = world(brawl)?;
        let u = w.depth_unit();
        let at = w.free_spot(1);
        w.free_put(0, at.x - gap * u, at.z);
        Some(w)
    }

    #[test]
    fn a_blow_a_little_short_steps_in() {
        for brawl in [false, true] {
            // (his jab without it reaches this far)
            let reach = |ai: i32, gap: f32| -> Option<(bool, f32)> {
                let mut w = facing_off(brawl, gap)?;
                w.players[0].ai_level = ai;
                let (life, x) = (w.players[1].life, w.free_spot(0).x);
                if ai > 0 {
                    w.change_state(0, 200, None, Some(false));
                }
                for t in 0..12 {
                    run(&mut w, 1, if t < 2 && ai == 0 { "a" } else { "" });
                }
                let went = (w.free_spot(0).x - x) / w.depth_unit();
                Some((w.players[1].life < life, went))
            };
            let Some(near) = reach(0, 45.0) else { return };
            assert!(near.0, "{near:?}");
            let short = reach(0, 85.0).unwrap();
            assert!(short.0 && short.1 > 5.0, "{short:?}");
            assert!(short.1 <= LUNGE[0], "{short:?}");
            let further = reach(0, 110.0).unwrap();
            assert!(further.0 && further.1 <= LUNGE[0], "{further:?}");
            // too far is too far, and the computer walks
            let far = reach(0, 160.0).unwrap();
            assert!(!far.0 && far.1.abs() < 5.0, "{far:?}");
            let cpu = reach(8, 85.0).unwrap();
            assert!(!cpu.0 && cpu.1.abs() < 5.0, "{cpu:?}");
        }
    }

    #[test]
    fn who_gets_up_has_a_moment() {
        let up = |w: &mut World| {
            w.change_state(1, LYING, None, Some(false));
            run(w, 2, "");
            w.change_state(1, GETTING_UP, None, Some(false));
            for _ in 0..200 {
                run(w, 1, "");
                if w.players[1].state_no != GETTING_UP {
                    break;
                }
            }
            run(w, 1, "");
            w.players[1].unhittable_time
        };
        let Some(mut w) = facing_off(true, 40.0) else {
            return;
        };
        let first = up(&mut w);
        assert!((RISE - 3..=RISE).contains(&first), "{first}");
        let life = w.players[1].life;
        run(&mut w, 2, "a");
        run(&mut w, 20, "");
        assert_eq!(w.players[1].life, life, "left alone");
        // down again at once: longer; and it ends with a blow of its own
        let second = up(&mut w);
        assert!(second > first + AGAIN_UP - 4, "{second}");
        w.change_state(1, 200, None, Some(false));
        run(&mut w, 2, "");
        assert_eq!(w.players[1].unhittable_time, 0);
        run(&mut w, CALM as usize + 100, "");
        let third = up(&mut w);
        assert!(third <= RISE, "{third}");
    }

    #[test]
    fn hit_for_too_long_is_let_go() {
        let Some(mut w) = facing_off(true, 40.0) else {
            return;
        };
        let mut free = 0;
        for t in 0..900 {
            // hit again and again, whatever it does
            if t % 10 == 0 && w.players[1].unhittable_time == 0 {
                w.players[1].ghv.hittime = 20;
                w.change_state(1, 5001, None, Some(false));
                w.players[1].move_type = MoveType::H;
            }
            run(&mut w, 1, "");
            if t > 20 && w.players[1].ctrl {
                free = t;
                break;
            }
        }
        assert!(free > LONG && free < LONG + 200, "{free}");
        run(&mut w, 1, "");
        let p = &w.players[1];
        assert!(p.unhittable_time > 0, "and left alone");
        assert_eq!(w.walker(1).pad.stun, 0);
    }

    /// A super's last blow still finds who it has held all along, whatever
    /// its state's number; a special does not hold anybody that long.
    #[test]
    fn a_long_super_is_not_cut() {
        for (on, let_go) in [(1, true), (SPECIALS as u8 + 1, false), (ULT + 1, false)] {
            let Some(mut w) = facing_off(true, 40.0) else {
                return;
            };
            let mut cleared = false;
            for t in 0..LONG + 60 {
                if t % 10 == 0 && w.players[1].unhittable_time == 0 {
                    w.players[1].ghv.hittime = 20;
                    w.change_state(1, 5001, None, Some(false));
                    w.players[1].move_type = MoveType::H;
                }
                if t % 50 == 0 {
                    w.change_state(0, 250, None, Some(false));
                    w.players[0].ctrl = false;
                }
                if t == 2 {
                    w.walker_mut(0).pad.on = on;
                }
                run(&mut w, 1, "");
                cleared |= w.walker(1).pad.clear;
            }
            assert_eq!(w.walker(0).pad.on, on, "still at it");
            assert_eq!(cleared, let_go, "{on}");
        }
    }

    #[test]
    fn the_computer_waits_for_who_is_down() {
        let Some(mut w) = facing_off(true, 60.0) else {
            return;
        };
        w.players[0].ai_level = 8;
        w.change_state(1, LYING, None, Some(false));
        run(&mut w, 3, "");
        assert!(w.cpu_waits(0) && !w.cpu_waits(1));
        let (near, mut blows) = (w.free_dist(0, 1), 0);
        for _ in 0..200 {
            if !w.cpu_waits(0) {
                break;
            }
            blows += i32::from(w.players[0].move_type == MoveType::A);
            run(&mut w, 1, "");
        }
        assert!(blows == 0 && w.free_dist(0, 1) > near, "{blows}");
        assert!(!w.cpu_waits(0), "then it fights");
    }

    #[test]
    fn nobody_leaves_the_picture() {
        for brawl in [false, true] {
            let Some(mut w) = world(brawl) else { return };
            for p in &mut w.players {
                (p.ai_level, p.power) = (8, 3000);
            }
            for t in 0..2400 {
                w.step(&[]);
                if t % 300 == 0 {
                    // thrown as far as it goes
                    w.players[1].ghv.fallflag = true;
                    w.change_state(1, 5050, None, Some(false));
                    let p = &mut w.players[1];
                    (p.move_type, p.vel) = (MoveType::H, [-9.0, -9.0]);
                }
                for i in 0..2 {
                    let [x, top, y] = seen(&w, i);
                    assert!(x.abs() < 135.0, "{brawl} {t}: P{} at {x}", i + 1);
                    assert!(
                        top > -109.0 && y < 19.0,
                        "{brawl} {t}: P{} {top} {y}",
                        i + 1
                    );
                }
            }
        }
    }

    #[test]
    fn a_super_stays_in_its_place_whatever_the_camera_looks_at() {
        for yaw in [0.0f32, 1.3, 2.6, -2.0] {
            let Some(mut w) = world(true) else { return };
            w.free.cam.yaw = yaw;
            run(&mut w, 2, "");
            let from = w.free.cam;
            w.change_state(0, 3900, None, None);
            for t in 0..280 {
                run(&mut w, 1, "");
                let [x, top, y] = seen(&w, 0);
                assert!(x.abs() < 150.0, "{yaw} {t}: {x}");
                assert!(top > -109.0 && y < 19.0, "{yaw} {t}: {top} {y}");
            }
            let to = w.free.cam;
            let gone = libm::hypotf(to.x - from.x, to.z - from.z);
            assert!(gone < 30.0 * w.depth_unit(), "the camera ran {gone}");
            run(&mut w, 60, "");
            let s = w.free_spot(0);
            assert!(w.ground_at([s.x, s.z]).is_some(), "{s:?}");
        }
    }

    #[test]
    fn a_build_does_one_thing_better() {
        let Some(mut w) = world(false) else { return };
        assert_eq!(w.pad_build(0), Build::default());
        let with = |w: &mut World, bonus| {
            w.free.builds[0] = Some(Build {
                bonus,
                ..Default::default()
            });
        };
        w.players[0].state_no = 200;
        // the numbers of each, next to those of none
        let look = |w: &mut World, bonus| {
            with(w, bonus);
            w.walker_mut(0).pad.chain = 1;
            let hit = w.arena_hit(0, 1, 100);
            (hit, w.arena_hit(1, 0, 100), w.arena_ki(0, 100))
        };
        assert_eq!(look(&mut w, Bonus::None), (100, 100, 100));
        assert_eq!(look(&mut w, Bonus::Power), (POWER, 100, 100));
        assert_eq!(look(&mut w, Bonus::Guard), (100, GUARD, 100));
        assert_eq!(look(&mut w, Bonus::Energy), (100, 100, ENERGY));
        assert_eq!(w.arena_ki(0, -100), -100, "it pays the same");
        assert_eq!(look(&mut w, Bonus::Focus), (100, 100, 100));
        assert_eq!(cost_of(0, Bonus::Focus, 1000), COST[0] * FOCUS / 10);
        // a move does not do more
        with(&mut w, Bonus::Power);
        w.players[0].state_no = 1000;
        assert_eq!(w.arena_hit(0, 1, 100), 100);
        // a dash is back sooner
        w.players[0].state_no = 0;
        let back = |w: &mut World, bonus| {
            with(w, bonus);
            (w.walker_mut(0).pad.charges, w.walker_mut(0).pad.refill) = (0, 0);
            (1..).find(|_| {
                w.step(&[]);
                w.walker(0).pad.charges > 0
            })
        };
        assert_eq!(back(&mut w, Bonus::Speed), Some(REFILL * SPEED / 100));
        assert_eq!(back(&mut w, Bonus::None), Some(REFILL));
        // out of the arena nothing counts
        with(&mut w, Bonus::Guard);
        w.free.keys = false;
        assert_eq!(w.arena_hit(1, 0, 100), 100);
    }
    #[test]
    fn a_fury_a_drain_and_a_last_breath() {
        let Some(mut w) = world(false) else { return };
        let with = |w: &mut World, bonus| {
            w.free.builds[0] = Some(Build {
                bonus,
                ..Default::default()
            });
        };
        let full = w.players[0].life_max;
        with(&mut w, Bonus::Fury);
        assert_eq!(w.arena_hit(0, 1, 100), 100);
        w.players[0].life = full * FURY_AT / 100;
        assert_eq!(w.arena_hit(0, 1, 100), FURY);
        with(&mut w, Bonus::Drain);
        w.players[0].life = 500;
        w.arena_drains(0, 1, 100);
        w.arena_drains(1, 0, 100);
        assert_eq!(w.players[0].life, 500 + DRAIN);
        w.players[1].life = 20;
        w.arena_drains(0, 1, 100);
        assert_eq!(w.players[0].life, 501 + DRAIN, "of what there was");
        // once, and for a while nothing ends it
        with(&mut w, Bonus::Last);
        for t in 0..LAST - 1 {
            w.players[0].life = 0;
            w.step(&[]);
            assert_eq!(w.players[0].life, 1, "{t}");
        }
        run(&mut w, 5, "");
        assert!(w.players[0].alive());
        w.players[0].life = 0;
        run(&mut w, 5, "");
        assert!(!w.players[0].alive());
    }

    #[test]
    fn an_item_has_a_button_and_works_once() {
        let Some(mut w) = world(false) else { return };
        w.free.builds[0] = Some(Build {
            items: [Some(0), Some(1)],
            ..Default::default()
        });
        w.combat.items = true;
        w.items_again(0);
        let view = |w: &mut World| w.pad_view(0).unwrap().items.map(|v| v.unwrap());
        let full = w.players[0].life_max;
        // of no use yet: it stays
        run(&mut w, 2, "zs");
        run(&mut w, 30, "");
        assert!(view(&mut w)[0].left && !view(&mut w)[0].ready);
        w.players[0].life = full / 2;
        assert!(view(&mut w)[0].ready);
        w.players[0].power = 0;
        run(&mut w, 2, "zs");
        run(&mut w, 20, "");
        assert_eq!(w.players[0].life, full * 3 / 4);
        assert!(!view(&mut w)[0].left && view(&mut w)[1].left);
        assert!(w.players[0].power < 200, "it did not charge");
        run(&mut w, 2, "zs");
        run(&mut w, 20, "");
        assert_eq!(w.players[0].life, full * 3 / 4, "once");
        run(&mut w, 2, "zx");
        assert!(w.players[0].power >= 1000);
        assert_eq!(w.walker(0).pad.dash, 0, "and no dash");
        assert_eq!(w.pad_view(1).unwrap().items, [None; 2]);
    }

    #[test]
    fn a_berry_goes_through_a_guard() {
        for (berry, kept) in [(0, true), (5, false)] {
            let Some(mut w) = world(false) else { return };
            w.combat.items = true;
            let u = w.depth_unit();
            w.free_put(0, 0.0, 0.0);
            w.free_put(1, 30.0 * u, 0.0);
            let life = w.players[1].life;
            w.perk_mut(0).berry = berry;
            let mut kept_it = false;
            for t in 0..40 {
                let blow = keys(if (10..12).contains(&t) { "a" } else { "" });
                w.step(&[blow, keys("y")]);
                kept_it |= w.players[1].ghv.guarded;
            }
            assert_eq!(w.players[1].life == life, kept, "{berry}: the life");
            assert_eq!(kept_it, kept, "{berry}");
        }
    }

    /// The two that move somebody know the floor's two ways.
    #[test]
    fn a_topaz_brings_the_enemy_and_a_bomb_reaches_round() {
        for turn in [0.0, 1.2, -2.2] {
            let Some(mut w) = world(false) else { return };
            let u = w.depth_unit();
            w.combat.items = true;
            w.free_put(0, 0.0, 0.0);
            w.free_put(
                1,
                libm::cosf(turn) * 120.0 * u,
                libm::sinf(turn) * 120.0 * u,
            );
            run(&mut w, 10, "");
            assert!(w.near_enemy(0).is_none(), "{turn}: too far for a bomb");
            assert!(w.use_item(0, 16));
            let far = w.free_dist(0, 1) / u;
            assert!(far < 60.0, "{turn}: {far}");
            assert_eq!(w.near_enemy(0), Some(1));
            assert_eq!(w.players[1].move_type, MoveType::H);
            // (its state is on from the next tick)
            run(&mut w, 2, "");
            w.arts_burst(0, 1);
            let life = w.players[1].life;
            run(&mut w, 40, "");
            assert!(w.free_dist(0, 1) / u > far + 5.0, "{turn}: thrown off");
            assert!(w.players[1].life <= life);
        }
    }
}
