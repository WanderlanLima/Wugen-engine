//! The extra fight mechanics of the BEYOND JUMP build (its `add004_zss`
//! modules by V-Nix, Phantom.of.the.Server and others), built into the
//! engine with the modules' own numbers:
//!
//! - **Dash gauge** (`VP_RushCancel`): 0 to 1000, fills by itself (half as
//!   fast while being hit, twice when walking in). Empty, it is burnt out
//!   until full again, and dizzy / guard points stop coming back.
//! - **Combo breaker** (`VP_ComboBreaker`): 5 hits into a combo, any fresh
//!   button press spends 600 of the gauge and throws the attacker off.
//! - **Counter / Psychic Breaker** (same module): whoever a combo breaker
//!   throws off answers it with a button for the same 600. That is answered
//!   once more, by a breaker done with a full gauge, for all that is left of
//!   it (ours: the module asks for a boss's bonus instead).
//! - **Mega Burst** (same module; Single and Turns): once a round, from half
//!   life on, TAG blows the opponent away. Hit: +25 % life. Free: full power.
//! - **Clash** (`VP_Clash`): two attacks that meet cancel each other.
//! - **Wall hit / wall break** (`VP_WallHit`): thrown into the stage's end, a
//!   fighter slams against it; a KO that does it stops the show.
//! - **Critical hit** (`VP_CriticalHit`): 12 % of hits do half as much more
//!   damage and hold the target 5 ticks longer.
//! - **Dash cancel** (`VP_RushCancel`): forward, forward as an attack
//!   connects runs out of it for 200 (400 from a hyper); while blocking it
//!   breaks out of the block. Green, yellow or blue trail. **Roman cancel** (`VP_Roman`): forward and
//!   START ends the attack on the spot for 500 while the target hangs. A
//!   combo stretched with either does less and less damage.
//! - **Heat Drive** (`VP_HeatDrive`): hold back and START with a quarter of
//!   the life or more. Quicker, and stronger below half life, but the life
//!   burns away until a hit under a quarter ends it.
//! - **Fury** (`VP_ComeBack`): 30 hits taken without catching a breath
//!   bring a Blood Rage (10 % more damage for 7 seconds); a hyper that
//!   lands with a quarter of the life left is a Critical Art; and a round
//!   won from under a quarter against more than half starts the next one
//!   with full power.
//! - **Dramatic zoom** (`VP_Dramatic`): both under a quarter of life and
//!   attacking each other: the fight slows down until one lands.
//! - **Duel** (`VP_Duel`): START in the deciding round's intro. One side:
//!   full power and 5 hits of armour for both. Both sides: sudden death.
//! - **Parry** (`VP_Parry`): hold B + Z. Hits do nothing; one right at the
//!   start is perfect and freezes the attacker; the third in a row blows
//!   it away. **Throw escape**: B + Z as the throw starts.
//!
//! Match rules like the ones in [`crate::stun`]: off in a plain [`World`],
//! never on online. The state lives in [`Arts`], outside the players, so a
//! match without them is the same to the last bit.

use crate::collision;
use crate::hit::{HitDefSpec, HitType, MoveContact, Reaction, Trade, attr, hf};
use crate::stun::{Announce, StunPhase};
use crate::team::{TagPhase, TeamMode};
use crate::world::{Event, World};
use rugen_cns::state::{MoveType, StateType};

/// A full dash gauge.
pub const GAUGE_MAX: f32 = 1000.0;

/// The modules' numbers (ticks, gauge units, 320x240 units).
mod k {
    /// Ticks after spending before the gauge fills again.
    pub const COOLDOWN: i32 = 120;
    pub const BREAK_COST: f32 = 600.0;
    pub const BREAK_HITS: i32 = 5;
    /// The opponent must be this near.
    pub const NEAR: [f32; 2] = [60.0, 40.0];
    pub const BREAK_HIT: i32 = 4;
    pub const BREAK_END: i32 = 20;
    /// Ticks a button may have been down to answer a breaker.
    pub const ANSWER_KEYS: i32 = 20;
    pub const MEGA_HIT: i32 = 10;
    pub const MEGA_END: i32 = 30;
    pub const CLASH_PAUSE: i32 = 30;
    /// Speed into the wall that counts, and for a wall break.
    pub const WALL_SPEED: f32 = 2.0;
    pub const BREAK_SPEED: f32 = 5.0;
    /// Height off the ground an airborne wall hit needs.
    pub const WALL_HEIGHT: f32 = 20.0;
    /// Wall hits in one combo (ours: a long life must not mean an endless
    /// corner combo; the module stops at a third of the life instead).
    pub const WALL_MAX: u8 = 2;
    /// A double tap: the ticks between, and how long it waits for a hit.
    pub const TAP: i32 = 12;
    pub const TAP_KEEP: i32 = 10;
    /// Ticks after contact a dash cancel is open.
    pub const CONTACT: i32 = 15;
    pub const DASH_COST: f32 = 200.0;
    pub const DASH_COST_SUPER: f32 = 400.0;
    pub const DASH_SAFE: i32 = 30;
    pub const ROMAN_COST: f32 = 500.0;
    pub const ROMAN_PAUSE: i32 = 50;
    /// Combo damage (of 1000 life) at which a cancelled combo does half.
    pub const SCALING: f32 = 500.0;
    /// `combo_ease`: what a combo takes (of 1000 life) before its hits
    /// weaken, and how much more until they do half.
    pub const EASE_FROM: f32 = 250.0;
    pub const EASE_HALF: f32 = 250.0;
    /// `combo_ease`: the most the scenes of a combo take without a hit. (A
    /// few points a tick for seconds kill as well as one blow.)
    /// The hits of the combo count in it, but this much is always left.
    pub const SCENE_MOST: f32 = 450.0;
    pub const SCENE_LEAST: f32 = 100.0;
    pub const AI_DASH_WAIT: i32 = 300;
    pub const AI_ROMAN_WAIT: i32 = 900;
    /// Ticks back + START are held for the Heat Drive.
    pub const HEAT_HOLD: i32 = 12;
    pub const RAGE_HITS: i32 = 30;
    pub const RAGE_TIME: i32 = 420;
    pub const RAGE_WAIT: i32 = 600;
    pub const ART_PAUSE: i32 = 60;
    /// Slow motion: ticks held between two of the fight, how many of these
    /// at most (ours: the module has no end) and the wait for the next.
    pub const SLOW: i32 = 8;
    pub const SLOW_MAX: i32 = 15;
    pub const SLOW_WAIT: i32 = 90;
    pub const ARMOR: i32 = 5;
    pub const PARRY_COST: f32 = 100.0;
    /// Ticks into the stance a parry is still perfect.
    pub const PERFECT: i32 = 3;
    pub const PARRY_KEEP: i32 = 120;
    pub const PARRY_PAUSE: i32 = 30;
    pub const THROW_KEYS: i32 = 5;
    pub const THROW_OUT: i32 = 26;
    pub const STATE_PARRY: i32 = 740_740;
    pub const STATE_THROW_OUT: i32 = 820_895;
    pub const CRIT_CHANCE: u32 = 12;
    pub const CRIT_STUN: i32 = 5;
    /// Engine state numbers (the modules').
    pub const STATE_BREAK: i32 = 1_915_201_910;
    pub const STATE_MEGA: i32 = 1_915_202_910;
    pub const STATE_WALL: i32 = 301_027;
    pub const STATE_WALL_AIR: i32 = 301_028;
    pub const STATE_WALL_BOUNCE: i32 = 301_029;
}

/// The engine's hold on a fighter (instead of its own states), if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    Breaker,
    /// The answer to a breaker, and the answer to that.
    CounterBreaker,
    PsychicBreaker,
    MegaBurst,
    /// Against the wall, standing.
    Wall,
    WallAir,
    /// Bouncing off it.
    WallBounce,
    /// The parry stance, and just after a hit it took.
    Parry,
    Parried,
    /// Stepping back from an escaped throw.
    ThrowOut,
    /// The Dramatic Dodge ([`crate::rush`]).
    Dodge,
    /// The Critical Blow ([`crate::breaks`]).
    Blow,
    /// The Dash, forward and back ([`crate::sprint`]).
    Dash,
    BackDash,
    /// The Rush Impact, and who it folded ([`crate::impact`]).
    Impact,
    Crumple,
    /// What a third parry in a row gives.
    ImpactCounter,
}

impl Hold {
    /// Blowing the opponent away.
    fn burst(self) -> bool {
        matches!(
            self,
            Hold::Breaker | Hold::CounterBreaker | Hold::PsychicBreaker | Hold::MegaBurst
        )
    }
}

/// One fighter's gauge and holds (by player index; helpers' go unused).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Art {
    pub gauge: f32,
    /// Ran empty: nothing can be spent until it is full.
    pub burnout: bool,
    pub hold: Hold,
    /// The Mega Burst is ready.
    pub mega: bool,
    mega_given: bool,
    /// The last breaker was done with a full gauge.
    full: bool,
    cool: i32,
    /// Ticks in the hold.
    pub(crate) time: i32,
    /// Hits taken when it hit the wall.
    wall_hits: i32,
    pub(crate) walls: u8,
    broke_wall: bool,
    /// The Heat Drive is on.
    pub heat: bool,
    /// ... and it is the Excel Drive, which a Mega Burst out of a combo is
    /// the way to: a quarter more damage, no life burnt.
    pub excel: bool,
    pub(crate) excel_ready: bool,
    heat_hold: i32,
    /// Ticks left for the second tap forward / a double tap to be used.
    tap: i32,
    dash_cmd: i32,
    contact: i32,
    ai_dash: i32,
    ai_roman: i32,
    /// This combo was stretched with a cancel.
    cancelled: bool,
    /// Damage taken in the running combo.
    taken: i32,
    /// The part of it no hit took ([`World::eased_loss`]).
    scene: i32,
    /// Hits it takes without flinching.
    pub armor: i32,
    rage_hits: i32,
    /// Ticks of Blood Rage left.
    pub rage: i32,
    rage_wait: i32,
    crit_art: bool,
    comeback: bool,
    /// Won the round from behind.
    came_back: bool,
    /// Ticks B + Z have been held.
    parry_keys: i32,
    parries: i32,
    parry_keep: i32,
    ai_parry: i32,
    perfect: bool,
    /// Its running combo ([`crate::links`]).
    pub(crate) links: crate::links::Links,
    pub(crate) rush: crate::rush::Rush,
    pub breaks: crate::breaks::Breaks,
    pub(crate) sprint: crate::sprint::Sprint,
    pub(crate) impact: crate::impact::Impact,
}

impl Art {
    /// A dash cancel waits for the hit pause.
    pub(crate) fn dash_pending(&self) -> bool {
        self.dash_cmd > 0 && self.contact > 0
    }
}

impl Default for Art {
    fn default() -> Self {
        Self {
            gauge: GAUGE_MAX,
            burnout: false,
            hold: Hold::None,
            mega: false,
            mega_given: false,
            full: false,
            cool: 0,
            time: 0,
            wall_hits: 0,
            walls: 0,
            broke_wall: false,
            heat: false,
            excel: false,
            excel_ready: false,
            heat_hold: 0,
            tap: 0,
            dash_cmd: 0,
            contact: 0,
            ai_dash: 0,
            ai_roman: 0,
            cancelled: false,
            taken: 0,
            scene: 0,
            armor: 0,
            rage_hits: 0,
            rage: 0,
            rage_wait: 0,
            crit_art: false,
            comeback: false,
            came_back: false,
            parry_keys: 0,
            parries: 0,
            parry_keep: 0,
            ai_parry: 0,
            perfect: false,
            links: Default::default(),
            rush: Default::default(),
            breaks: Default::default(),
            sprint: Default::default(),
            impact: Default::default(),
        }
    }
}

/// Every fighter's [`Art`]; empty while no rule needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arts {
    list: Vec<Art>,
    /// Bursts that land in this tick's collision step: (who, whom, mega).
    blows: Vec<(usize, usize, bool)>,
    /// Which side asked for a duel, and whether it was settled.
    duel: [bool; 2],
    duel_done: bool,
    /// The Flow Grid ([`crate::flow`]).
    pub(crate) flow: crate::flow::Flow,
    /// Who said it would win ([`crate::vow`]).
    pub(crate) vows: crate::vow::Vows,
    /// Slow motion: ticks shown (above 0) or the wait for the next.
    slow: i32,
}

impl Arts {
    pub fn get(&self, i: usize) -> Art {
        self.list.get(i).copied().unwrap_or_default()
    }

    pub(crate) fn begin(&mut self, i: usize, hold: Hold) {
        let a = self.at(i);
        (a.hold, a.time) = (hold, 0);
    }

    pub(crate) fn at(&mut self, i: usize) -> &mut Art {
        if self.list.len() <= i {
            self.list.resize(i + 1, Art::default());
        }
        &mut self.list[i]
    }
}

impl World {
    pub(crate) fn art_say(&mut self, i: usize, kind: Announce) {
        let side = self.players[i].team as usize;
        self.events.push(Event::Announce { side, kind });
    }

    /// 320x240 units in fighter `i`'s own.
    pub(crate) fn k320(&self, i: usize) -> f32 {
        self.s240() / self.local_scale(i)
    }

    pub(crate) fn art_shake(&mut self, time: i32, freq: f32, ampl: f32) {
        let mut e = crate::fx::EnvShake {
            time,
            freq,
            ampl: ampl * self.s240(),
            ..Default::default()
        };
        e.start();
        self.envshake = e;
    }

    /// A sound of the engine's common.snd / fight.snd set.
    pub(crate) fn art_sound(&mut self, i: usize, group: i32, number: i32) {
        self.events.push(Event::Sound {
            player: i,
            own: false,
            group,
            number,
            channel: -1,
            volume: 100,
        });
    }

    /// The camera closes in on stage point `x` (the picture only).
    pub(crate) fn art_zoom(&mut self, x: f32, scale: f32, time: i32, lag: f32) {
        // (two a side the picture stays the player's)
        if self.free_team() {
            return;
        }
        self.view_zoom.time = time;
        self.view_zoom.scale = scale;
        self.view_zoom.lag = lag;
        self.view_zoom.pos = [(x - self.cam_x) / scale, 0.0];
    }

    /// Fighter `i` in the fight, free of every other hold of the engine.
    pub(crate) fn art_free(&self, i: usize) -> bool {
        let p = &self.players[i];
        !p.removed
            && !p.standby
            && !p.broken
            && p.helper_index == 0
            && p.team < 2
            && p.alive()
            && p.tag == TagPhase::None
            && p.stun.phase == StunPhase::None
            && p.ledge.is_none()
            && p.state_owner == p.data
            && !self.assisting(i)
    }

    /// The combo breaker's blow, for free.
    pub(crate) fn arts_burst(&mut self, i: usize, e: usize) {
        self.arts.at(i).full = false;
        self.begin_burst(i, e, Hold::Breaker);
    }

    /// The same blow from a fighter that goes on with what it was doing.
    pub(crate) fn arts_blow(&mut self, i: usize, e: usize) {
        self.arts.blows.push((i, e, false));
    }

    pub(crate) fn arts_give_armor(&mut self, i: usize, hits: i32) {
        self.arts.at(i).armor = hits;
    }

    pub(crate) fn arts_gauge_set(&mut self, i: usize, gauge: f32) {
        self.arts.at(i).gauge = gauge;
    }

    pub(crate) fn arts_gain(&mut self, i: usize, gauge: f32) {
        let a = self.arts.at(i);
        a.gauge = (a.gauge + gauge).min(GAUGE_MAX);
    }

    pub(crate) fn rush_of(&mut self, i: usize) -> &mut crate::rush::Rush {
        &mut self.arts.at(i).rush
    }

    pub(crate) fn breaks_of(&mut self, i: usize) -> &mut crate::breaks::Breaks {
        &mut self.arts.at(i).breaks
    }

    pub(crate) fn links_of(&mut self, i: usize) -> &mut crate::links::Links {
        &mut self.arts.at(i).links
    }

    /// Summer's dry face: no gauge, and nothing gets burnt out by it.
    pub(crate) fn arts_gauge_drain(&mut self, i: usize) {
        let a = self.arts.at(i);
        a.gauge = a.gauge.min(1.0);
    }

    /// Ticks before the gauge fills again.
    pub(crate) fn arts_cool(&mut self, i: usize, ticks: i32) {
        self.arts.at(i).cool = ticks;
    }

    /// Damage taken in the running combo.
    pub(crate) fn arts_taken(&self, i: usize) -> i32 {
        self.arts.get(i).taken
    }

    /// Spend `cost` of the gauge; false when there is not enough.
    pub(crate) fn art_spend(&mut self, i: usize, cost: f32) -> bool {
        let a = self.arts.at(i);
        if a.burnout || a.gauge < cost {
            return false;
        }
        a.gauge -= cost;
        a.cool = k::COOLDOWN;
        true
    }

    /// Once a tick before the states run.
    pub(crate) fn arts_step(&mut self) {
        let c = self.combat;
        if !c.arts() {
            return;
        }
        if c.perks() {
            self.perks_step();
        }
        let rs = self.round.round_state();
        if c.duel {
            self.duel_step();
        }
        if c.vow {
            self.vow_step();
        }
        if c.dramatic_zoom {
            self.slow_step();
        }
        if c.flow_grid && rs == 2 {
            self.flow_step();
        }
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.helper_index != 0 || p.team > 1 {
                continue;
            }
            if c.fury && rs >= 3 && p.alive() && self.round.win_team == i32::from(p.team) {
                let a = self.arts.at(i);
                a.came_back |= a.comeback;
            }
            if c.wall_hit && rs >= 2 && !p.pause_bool {
                self.wall_step(i);
            }
            // the round is decided, or it is down: the heat is out
            if (rs != 2 || !self.players[i].alive()) && self.arts.get(i).heat {
                let a = self.arts.at(i);
                (a.heat, a.excel) = (false, false);
            }
            if rs != 2 || self.players[i].pause_bool {
                continue;
            }
            if self.players[i].move_type != MoveType::H {
                let a = self.arts.at(i);
                (a.cancelled, a.taken, a.scene) = (false, 0, 0);
            }
            if c.gauge() {
                self.gauge_step(i);
            }
            if c.links() {
                self.link_step(i);
            }
            if c.rush() {
                self.rush_step(i);
            }
            if c.break_system {
                self.break_step(i);
            }
            if c.dash_cancel {
                self.dash_step(i);
            }
            if c.rush_dash {
                self.sprint_step(i);
            }
            if c.rush_impact {
                self.impact_step(i);
            }
            if c.flow_grid || c.vow || c.excel_drive {
                self.quick_blow(i);
            }
            let took = c.flow_grid && self.flow_take(i);
            if c.roman_cancel && !took {
                self.roman_step(i);
            }
            if c.heat_drive {
                self.heat_step(i);
            }
            if c.fury {
                self.fury_step(i);
            }
            if c.throw_escape {
                self.throw_escape_step(i);
            }
            if c.parry {
                self.parry_step(i);
            }
            if c.burst {
                if c.counter {
                    self.answer_step(i);
                }
                self.breaker_step(i);
                self.mega_step(i);
            }
        }
    }

    fn gauge_step(&mut self, i: usize) {
        let p = &self.players[i];
        let hurt = p.move_type == MoveType::H || p.stun.phase != StunPhase::None;
        let toward = p.vel[0] > 0.0
            && self
                .nearest_enemy(i)
                .is_some_and(|e| self.rel_pos(i, e)[0] * p.facing > 0.0);
        let a = self.arts.at(i);
        let (mut out, mut back) = (false, false);
        if a.gauge <= 0.0 && !a.burnout {
            a.burnout = true;
            out = true;
        }
        if a.cool > 0 {
            a.cool -= 1;
        } else if a.gauge < GAUGE_MAX {
            let rate = match (hurt, toward) {
                (true, _) => 0.5,
                (_, true) => 2.0,
                _ => 1.0,
            };
            a.gauge = (a.gauge + rate).min(GAUGE_MAX);
        }
        if a.burnout && a.gauge >= GAUGE_MAX {
            a.burnout = false;
            back = true;
        }
        if a.burnout {
            self.players[i].stun.freeze_recovery();
        }
        if out {
            self.art_say(i, Announce::Burnout);
        }
        if back {
            self.art_say(i, Announce::GaugeReady);
        }
    }

    /// How far `e` is from `i` along the ground (320x240 units), to the side
    /// too on a 3D floor.
    fn apart(&self, i: usize, e: usize) -> f32 {
        if self.in_free() {
            self.free_dist(i, e) / self.s240()
        } else {
            self.rel_pos(i, e)[0].abs() * self.local_scale(i) / self.s240()
        }
    }

    /// The nearest opponent, when it stands within reach of a burst.
    pub(crate) fn near_enemy(&self, i: usize) -> Option<usize> {
        let e = self.nearest_enemy(i)?;
        let s = self.local_scale(i) / self.s240();
        let d = self.rel_pos(i, e);
        // body distance, roughly: the two half widths off
        let gap = self.apart(i, e) - 30.0;
        (gap < k::NEAR[0] && d[1].abs() * s <= k::NEAR[1]).then_some(e)
    }

    /// `random < per_mille * AILevel / 8`, for computer fighters.
    pub(crate) fn ai_roll(&mut self, i: usize, per_mille: i32) -> bool {
        let lv = self.players[i].ai_level;
        lv > 0 && (self.rng.below(1000) as i32) < per_mille * lv / 8
    }

    /// Thrown off by a breaker: a button throws the other one off instead.
    fn answer_step(&mut self, i: usize) {
        let p = &self.players[i];
        let a = self.arts.get(i);
        if !self.art_free(i)
            || p.move_type != MoveType::H
            || p.state_type == StateType::L
            || a.hold != Hold::None
            || a.burnout
        {
            return;
        }
        let Some(e) = self.near_enemy(i) else { return };
        let theirs = self.arts.get(e);
        if theirs.time < k::BREAK_HIT {
            return;
        }
        let (kind, cost, dice) = match theirs.hold {
            Hold::Breaker => (Hold::CounterBreaker, k::BREAK_COST, 150),
            Hold::CounterBreaker if a.full => (Hold::PsychicBreaker, a.gauge, 330),
            _ => return,
        };
        let p = &self.players[i];
        let wants = if p.ai_level > 0 {
            p.gethit && self.ai_roll(i, dice)
        } else {
            let b = &p.input;
            [b.ab, b.btb, b.cb, b.xb, b.yb, b.zb]
                .iter()
                .any(|held| (1..=k::ANSWER_KEYS).contains(held))
        };
        if wants && self.art_spend(i, cost) {
            self.arts.at(i).full = false;
            self.begin_burst(i, e, kind);
        }
    }

    fn breaker_step(&mut self, i: usize) {
        let p = &self.players[i];
        let a = self.arts.get(i);
        if !self.art_free(i)
            || p.move_type != MoveType::H
            || p.state_type == StateType::L
            || p.received_hits < k::BREAK_HITS
            || p.ghv.attr & attr::AT_AH != 0
            || a.hold.burst()
            || a.burnout
            || a.gauge < k::BREAK_COST
        {
            return;
        }
        let Some(e) = self.near_enemy(i) else { return };
        if self.players[e].move_type != MoveType::A {
            return;
        }
        let p = &self.players[i];
        let wants = if p.ai_level > 0 {
            // (`gethit`: the tick of a hit; `ghv.frame` stays on until it recovers)
            p.gethit && self.ai_roll(i, 150)
        } else {
            let b = &p.input;
            [b.ab, b.btb, b.cb, b.xb, b.yb, b.zb].contains(&1)
        };
        if wants && self.art_spend(i, k::BREAK_COST) {
            self.arts.at(i).full = a.gauge >= GAUGE_MAX;
            self.begin_burst(i, e, Hold::Breaker);
        }
    }

    fn mega_step(&mut self, i: usize) {
        // (with Tag teams the TAG button is taken)
        let mode = self.team_mode(self.players[i].team as usize);
        if !matches!(mode, TeamMode::Single | TeamMode::Turns) {
            return;
        }
        let p = &self.players[i];
        let half = p.alive() && p.life * 2 <= p.life_max;
        let a = self.arts.at(i);
        if half && !a.mega_given {
            a.mega_given = true;
            a.mega = true;
            self.art_say(i, Announce::MegaReady);
        }
        let a = self.arts.get(i);
        let p = &self.players[i];
        if !a.mega
            || !self.art_free(i)
            || p.state_type == StateType::L
            || p.bind.is_some()
            || a.hold.burst()
        {
            return;
        }
        let hurt = p.move_type == MoveType::H;
        if !(hurt || p.move_type == MoveType::I)
            || (hurt && !p.ghv.guarded && p.ghv.attr & attr::AT_AH != 0)
        {
            return;
        }
        let low = p.life * 3 <= p.life_max;
        let wants = if p.ai_level > 0 {
            if hurt {
                p.gethit
                    && self.near_enemy(i).is_some()
                    && self.ai_roll(i, if low { 450 } else { 150 })
            } else {
                // (asked every tick, where the module's dice are for a
                // much shorter moment)
                low && p.power < p.power_max && self.near_enemy(i).is_some() && self.ai_roll(i, 15)
            }
        } else {
            p.tag_press
        };
        if !wants {
            return;
        }
        let a = self.arts.at(i);
        a.mega = false;
        a.burnout = false;
        a.gauge = 1.0;
        a.cool = k::COOLDOWN;
        let p = &mut self.players[i];
        if hurt {
            p.life = (p.life + p.life_max / 4).min(p.life_max);
            self.arts.at(i).excel_ready = true;
        } else {
            p.power = p.power_max;
        }
        let e = self.nearest_enemy(i).unwrap_or(i);
        self.begin_burst(i, e, Hold::MegaBurst);
    }

    fn begin_burst(&mut self, i: usize, e: usize, kind: Hold) {
        let mega = kind == Hold::MegaBurst;
        let air = self.players[i].pos[1] < self.players[i].ground
            || self.players[i].state_type == StateType::A;
        let anim = if mega {
            self.stun_anim(i, &[41, 40, 0])
        } else if air {
            self.stun_anim(i, &[610, 600, 640, 630, 0])
        } else {
            self.stun_anim(i, &[220, 210, 200, 250, 240, 230, 0])
        };
        let side = self.rel_pos(i, e)[0];
        let free = self.in_free();
        if free {
            self.face(i, self.toward(i, e));
        }
        let a = self.arts.at(i);
        a.hold = kind;
        a.time = 0;
        let p = &mut self.players[i];
        p.state_no = if mega { k::STATE_MEGA } else { k::STATE_BREAK };
        p.state_time = 0;
        p.pending_state = None;
        p.state_type = if air { StateType::A } else { StateType::S };
        p.move_type = MoveType::A;
        p.ctrl = false;
        p.hitdef = None;
        p.vel = [0.0, 0.0];
        p.hit_pause_time = 0;
        p.received_hits = 0;
        p.ghv.hitshaketime = 0;
        p.ghv.hittime = 0;
        p.ghv.fallflag = false;
        p.unhittable_time = p.unhittable_time.max(2);
        if side != 0.0 && !mega && !free {
            p.facing = side.signum();
        }
        p.palfx = crate::fx::PalFx {
            time: 20,
            add: [132, 132, 132],
            ..Default::default()
        };
        self.change_anim(i, anim, None);
        self.art_say(
            i,
            match kind {
                Hold::MegaBurst => Announce::MegaBurst,
                Hold::CounterBreaker => Announce::CounterBreaker,
                Hold::PsychicBreaker => Announce::PsychicBreaker,
                _ => Announce::Breaker,
            },
        );
        let x = self.players[i].pos[0] * self.local_scale(i);
        self.art_zoom(x, 1.25, 30, 0.85);
        // everybody else waits a moment
        self.set_pause_time(i, 10, 10);
    }

    /// The push of a burst: no damage, down it goes.
    fn burst_blow(&mut self, i: usize, e: usize, mega: bool) {
        let spec = HitDefSpec {
            attr: attr::ST_S | attr::AT_SA,
            reversal_attr: 0,
            hitflag: hf::H | hf::L | hf::A | hf::F | hf::D,
            guardflag: 0,
            affectteam: 1,
            animtype: Reaction::Hard,
            air_animtype: None,
            fall_animtype: None,
            ground_type: HitType::Low,
            air_type: None,
            trade: Trade::Hit,
            exprs: Default::default(),
        };
        let u = self.k320(i);
        let mut hd = collision::eval_hitdef(self, i, &spec);
        let v = if mega { [-7.0, -3.0] } else { [-8.0, -3.5] };
        hd.ground_velocity = v.map(|n| n * u);
        hd.air_velocity = if mega { v } else { [-5.0, -3.0] }.map(|n| n * u);
        hd.down_velocity = hd.air_velocity;
        (hd.ground_slidetime, hd.ground_hittime) = (12, 17);
        hd.pausetime = [0, 12];
        (hd.ground_fall, hd.air_fall, hd.fall_recover) = (true, true, false);
        hd.kill = false;
        hd.fall_kill = false;
        hd.sparkxy = [-10.0 * u, -60.0 * u];
        hd.hitsound = [5, 3];
        (hd.hit_getpower, hd.hit_givepower) = (0, 0);
        // blown away from the fighter, whichever way it faces
        let dx = self.rel_pos(i, e)[0];
        if self.in_free() {
            self.face(i, self.toward(i, e));
            self.free_struck(e, self.free_line(i));
        } else if dx != 0.0 {
            self.players[i].facing = dx.signum();
        }
        self.players[e].hitdef = None;
        self.players[e].bind = None;
        // (the burst's own pause holds it: a frozen fighter takes no hit)
        self.players[e].pause_bool = false;
        self.players[e].unhittable_time = 0;
        if collision::hit_result(self, i, e, &hd, collision::HitSrc::Body) == 0 {
            return;
        }
        self.art_shake(20, 160.0, -4.0);
        self.bgpalfx = crate::fx::PalFx {
            time: 30,
            add: if mega { [30, 0, 32] } else { [-64, -64, -64] },
            ..Default::default()
        };
    }

    /// One tick of a fighter the engine holds. True when it did.
    pub(crate) fn arts_hold_step(&mut self, i: usize) -> bool {
        let hold = self.arts.get(i).hold;
        if hold == Hold::None {
            return false;
        }
        if self.players[i].pause_bool {
            return true;
        }
        let t = {
            let a = self.arts.at(i);
            a.time += 1;
            a.time
        };
        self.players[i].state_time += 1;
        self.players[i].ctrl = false;
        match hold {
            Hold::None => {}
            Hold::Breaker | Hold::CounterBreaker | Hold::PsychicBreaker | Hold::MegaBurst => {
                self.burst_hold(i, t, hold == Hold::MegaBurst);
            }
            Hold::Wall => self.wall_ground_hold(i, t),
            Hold::WallAir => self.wall_air_hold(i, t),
            Hold::WallBounce => self.wall_bounce_hold(i),
            Hold::Parry | Hold::Parried => self.parry_hold(i, t, hold == Hold::Parried),
            Hold::ThrowOut => self.throw_out_hold(i, t),
            Hold::Dodge => self.dodge_hold(i, t),
            Hold::Blow => self.blow_hold(i, t),
            Hold::Dash | Hold::BackDash => self.sprint_hold(i, t, hold == Hold::BackDash),
            Hold::Impact => self.impact_hold(i, t),
            Hold::Crumple => self.crumple_hold(i, t),
            Hold::ImpactCounter => self.counter_hold(i, t),
        }
        true
    }

    /// A new hit ends the hold (the get-hit states take over).
    pub(crate) fn arts_hit(&mut self, i: usize) {
        if self.combat.arts() {
            self.arts.at(i).hold = Hold::None;
        }
    }

    pub(crate) fn release(&mut self, i: usize, state: i32, ctrl: bool) {
        self.arts.at(i).hold = Hold::None;
        self.self_state(i, state, None, Some(ctrl));
        self.run_current_pub(i);
    }

    fn burst_hold(&mut self, i: usize, t: i32, mega: bool) {
        let u = self.k320(i);
        let p = &mut self.players[i];
        p.unhittable_time = p.unhittable_time.max(2);
        if mega && t < k::MEGA_HIT {
            p.state_type = StateType::A;
            p.pos[1] -= 2.0 * u;
        }
        let (hit, end) = if mega {
            (k::MEGA_HIT, k::MEGA_END)
        } else {
            (k::BREAK_HIT, k::BREAK_END)
        };
        if t == hit {
            let near: Vec<usize> = self
                .enemy_roots(i)
                .into_iter()
                .filter(|&e| {
                    let s = self.local_scale(i) / self.s240();
                    let d = self.rel_pos(i, e);
                    let o = &self.players[e];
                    !o.standby
                        && o.alive()
                        && o.tag == TagPhase::None
                        && o.state_type != StateType::L
                        && self.apart(i, e) < k::NEAR[0] + 40.0
                        && d[1].abs() * s < 70.0
                })
                .collect();
            self.arts.blows.extend(near.iter().map(|&e| (i, e, mega)));
            if mega && !near.is_empty() {
                self.arts.at(i).gauge = GAUGE_MAX;
            }
        }
        if t >= end || self.round.round_state() != 2 {
            let p = &mut self.players[i];
            let air = p.pos[1] < p.ground;
            p.move_type = MoveType::I;
            self.release(i, if air { 50 } else { 0 }, true);
        }
    }

    /// Which end of the stage fighter `i` is held against: the way out of
    /// it (1: the left end, -1: the right one, 0: neither).
    fn stage_wall(&self, i: usize) -> f32 {
        let st = &self.stage;
        if !st.arena.walls || st.bound_left <= -9000.0 || st.bound_right >= 9000.0 {
            return 0.0;
        }
        let s = self.local_scale(i);
        let p = &self.players[i];
        let here = st.width / (2.0 * self.cam_zoom.max(0.05));
        let (mut lo, mut hi) = (p.width_edge[0], -p.width_edge[1]);
        if p.facing > 0.0 {
            (lo, hi) = (-hi, -lo);
        }
        let (end_l, end_r) = self
            .picture_ends()
            .unwrap_or((st.bound_left - here, st.bound_right + here));
        let l = (lo + (end_l + st.screen_left) / s).max(st.left_bound / s);
        let r = (hi + (end_r - st.screen_right) / s).min(st.right_bound / s);
        let eps = 0.5 * self.k320(i);
        if p.pos[0] <= l + eps {
            1.0
        } else if p.pos[0] >= r - eps {
            -1.0
        } else {
            0.0
        }
    }

    pub(crate) fn wall_step(&mut self, i: usize) {
        // (a 3D floor has walls of its own, not the picture's two ends)
        if self.in_free() {
            return;
        }
        let p = &self.players[i];
        if p.move_type != MoveType::H {
            let hold = self.arts.get(i).hold;
            if hold == Hold::None && self.arts.get(i).walls > 0 {
                self.arts.at(i).walls = 0;
            }
            return;
        }
        if p.standby
            || p.tag != TagPhase::None
            || p.stun.phase != StunPhase::None
            || p.ledge.is_some()
            || p.state_type == StateType::L
            || p.ghv.guarded
            || p.ghv.hitshaketime > 2
            || p.bind.is_some()
            || self.arts.get(i).hold != Hold::None
        {
            return;
        }
        let out = self.stage_wall(i);
        // speed into the wall, 320x240 units
        let u = self.k320(i);
        let speed = -p.vel[0] * p.facing * out / u;
        if out == 0.0 || speed <= k::WALL_SPEED {
            return;
        }
        let high = p.ground - p.pos[1] > k::WALL_HEIGHT * u;
        if !p.alive() {
            if high && speed > k::BREAK_SPEED && !self.arts.get(i).broke_wall {
                self.arts.at(i).broke_wall = true;
                self.wall_break(i, out);
            }
            return;
        }
        if p.state_owner != p.data
            || self.round.round_state() != 2
            || self.arts.get(i).walls >= k::WALL_MAX
        {
            return;
        }
        match p.state_type {
            StateType::S | StateType::C => self.begin_wall(i, out, true),
            StateType::A if high => self.begin_wall(i, out, false),
            _ => {}
        }
    }

    fn wall_spark(&mut self, i: usize) {
        let s = self.local_scale(i);
        let mid = self.data[self.players[i].data]
            .konst("size.mid.pos.y")
            .unwrap_or(-60.0);
        let p = &self.players[i];
        let (at, f) = ([p.pos[0] * s, (p.pos[1] + mid) * s], p.facing);
        self.spawn_spark(i, false, 3, at, f);
        self.art_sound(i, 5, 3);
    }

    fn begin_wall(&mut self, i: usize, out: f32, ground: bool) {
        let hits = self.players[i].received_hits;
        let anim = if ground {
            self.stun_anim(i, &[5010, 5000, 0])
        } else {
            self.stun_anim(i, &[5030, 5000, 0])
        };
        let a = self.arts.at(i);
        a.hold = if ground { Hold::Wall } else { Hold::WallAir };
        a.time = 0;
        a.walls += 1;
        a.wall_hits = hits;
        let p = &mut self.players[i];
        p.state_no = if ground {
            k::STATE_WALL
        } else {
            k::STATE_WALL_AIR
        };
        p.state_time = 0;
        p.pending_state = None;
        p.facing = out;
        p.vel = [0.0, 0.0];
        p.ghv.hitshaketime = 0;
        p.state_type = if ground { StateType::S } else { StateType::A };
        if ground {
            p.pos[1] = p.ground;
        }
        p.life = (p.life - 1).max(1);
        self.change_anim(i, anim, None);
        self.wall_spark(i);
        self.art_shake(5, 30.0, 2.0);
        self.art_say(i, Announce::WallHit);
    }

    fn wall_ground_hold(&mut self, i: usize, t: i32) {
        // the length of the module's animations 301026 / 301027 / 301028
        let (len, up) = match self.arts.get(i).wall_hits {
            ..4 => (21, true),
            4..8 => (31, false),
            _ => (15, false),
        };
        if t >= len {
            if up {
                self.players[i].move_type = MoveType::I;
                self.release(i, 0, true);
            } else {
                self.players[i].vel = [0.0, 0.0];
                self.release(i, 5110, false);
            }
        }
    }

    fn wall_air_hold(&mut self, i: usize, t: i32) {
        let u = self.k320(i);
        let hits = self.arts.get(i).wall_hits;
        let p = &mut self.players[i];
        if t > 5 && p.ground - p.pos[1] > 50.0 * u {
            // off the wall, tumbling
            p.vel = [u, -3.0 * u];
            p.state_no = k::STATE_WALL_BOUNCE;
            p.state_time = 0;
            let anim = self.stun_anim(i, &[5052, 5050, 5030, 0]);
            self.arts.at(i).hold = Hold::WallBounce;
            self.change_anim(i, anim, None);
            return;
        }
        if t >= 10 {
            p.vel[1] += if hits < 8 { 0.7 } else { 1.5 } * u;
        }
        p.pos[1] += p.vel[1];
        if p.pos[1] >= p.ground {
            p.pos[1] = p.ground;
            p.vel = [0.0, 0.0];
            if hits < 4 {
                p.move_type = MoveType::I;
                self.release(i, 52, true);
            } else {
                let anim = self.stun_anim(i, &[5010, 5000, 0]);
                self.players[i].state_type = StateType::S;
                self.players[i].state_no = k::STATE_WALL;
                let a = self.arts.at(i);
                (a.hold, a.time) = (Hold::Wall, 0);
                self.change_anim(i, anim, None);
            }
        }
    }

    fn wall_bounce_hold(&mut self, i: usize) {
        let u = self.k320(i);
        let fall = self.stun_anim(i, &[5062, 5060, 0]);
        let p = &mut self.players[i];
        p.pos[0] += p.vel[0] * p.facing;
        p.pos[1] += p.vel[1];
        let rising = p.vel[1] <= 0.0;
        p.vel[1] += 0.35 * u;
        if rising && p.vel[1] > 0.0 && fall != 0 {
            self.change_anim(i, fall, None);
        }
        let p = &mut self.players[i];
        if p.vel[1] > 0.0 && p.pos[1] >= p.ground {
            p.pos[1] = p.ground;
            p.ghv.fallflag = true;
            self.release(i, 5100, false);
        }
    }

    /// The KO that throws a fighter into the wall.
    fn wall_break(&mut self, i: usize, out: f32) {
        self.players[i].facing = out;
        let x = self.players[i].pos[0] * self.local_scale(i);
        self.players[i].vel[0] = self.players[i].vel[0].abs() * 0.5;
        self.wall_spark(i);
        self.art_shake(40, 60.0, 4.0);
        self.art_zoom(x, 1.2, 60, 0.5);
        self.bgpalfx = crate::fx::PalFx {
            time: 15,
            add: [200, 200, 200],
            ..Default::default()
        };
        self.set_pause_time(i, 40, 0);
        let by = 1 - usize::from(self.players[i].team.min(1));
        self.events.push(Event::Announce {
            side: by,
            kind: Announce::WallBreak,
        });
    }

    /// Which opponent the attack of `i` has just hit, if any.
    pub(crate) fn hit_target(&self, i: usize) -> Option<usize> {
        let p = &self.players[i];
        self.enemy_roots(i).into_iter().find(|&e| {
            let o = &self.players[e];
            o.move_type == MoveType::H && !o.ghv.guarded && o.ghv.playerid == p.id
        })
    }

    /// Out of the running move, free to act.
    pub(crate) fn cancel_flash(&mut self, i: usize) {
        // (the buttons that asked for it ask for nothing else)
        self.players[i].cmds.reset();
        self.players[i].hitdef = None;
        self.players[i].hit_pause_time = 0;
        self.players[i].palfx = crate::fx::PalFx {
            time: 15,
            add: [128, 128, 128],
            sinadd: [-128, -128, -128],
            cycletime: [60, 0, 0, 0],
            ..Default::default()
        };
        if let Some(e) = self.hit_target(i) {
            self.arts.at(e).cancelled = true;
        }
    }

    fn dash_step(&mut self, i: usize) {
        let p = &self.players[i];
        let press = p.input.fb == 1 && p.ai_level == 0;
        let contact = p.move_type == MoveType::A
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded)
            && p.mctime.abs() == 1;
        let a = self.arts.at(i);
        a.tap -= i32::from(a.tap > 0);
        a.dash_cmd -= i32::from(a.dash_cmd > 0);
        a.ai_dash -= i32::from(a.ai_dash > 0);
        if press {
            if a.tap > 0 {
                (a.tap, a.dash_cmd) = (0, k::TAP_KEEP);
            } else {
                a.tap = k::TAP;
            }
        }
        if contact {
            a.contact = k::CONTACT;
        }
        let p = &self.players[i];
        if p.hit_pause_time > 0 {
            // (the command and the window both wait for the hit pause)
            let a = self.arts.at(i);
            a.dash_cmd += i32::from(a.dash_cmd > 0);
            return;
        }
        let a = self.arts.at(i);
        a.contact -= i32::from(a.contact > 0);
        let a = self.arts.get(i);
        let block = (150..=152).contains(&p.state_no) && p.move_type == MoveType::H;
        let open = a.contact > 0 && p.move_type != MoveType::H && !p.ctrl;
        if !(open || block) || a.burnout || a.gauge <= 0.0 || !self.art_free(i) {
            return;
        }
        if a.hold != Hold::None || (100..=119).contains(&p.state_no) || p.state_time == 0 {
            return;
        }
        // not out of a throw
        if self.hit_target(i).is_some_and(|e| {
            self.players[e].bind.is_some() || self.players[e].state_owner != self.players[e].data
        }) {
            return;
        }
        let wants = if p.ai_level > 0 {
            a.ai_dash == 0 && self.ai_roll(i, if a.gauge <= 500.0 { 25 } else { 50 })
        } else {
            a.dash_cmd > 0
        };
        if !wants {
            return;
        }
        let p = &self.players[i];
        let hyper = !block
            && ((3000..5000).contains(&p.state_no)
                || p.hitdef.as_ref().is_some_and(|h| h.attr & attr::AT_AH != 0));
        let cost = if hyper {
            k::DASH_COST_SUPER
        } else {
            k::DASH_COST
        };
        let a = self.arts.at(i);
        // the last of the gauge is enough, and then it is burnt out
        a.gauge = (a.gauge - cost).max(0.0);
        (a.cool, a.dash_cmd, a.contact) = (k::COOLDOWN, 0, 0);
        a.ai_dash = k::AI_DASH_WAIT;
        a.sprint.forget();
        self.cancel_flash(i);
        // (forward is still held: a run needs to know)
        let input = self.players[i].input.clone();
        self.players[i].cmds.step(&input);
        if block {
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(k::DASH_SAFE);
            p.ghv.hitshaketime = 0;
            p.ghv.hittime = 0;
        }
        let d = self.data[self.players[i].data].clone();
        let run = d.konst("velocity.run.fwd.x").unwrap_or(0.0);
        let walk = d.konst("velocity.walk.fwd.x").unwrap_or(0.0);
        let air = self.players[i].state_type == StateType::A;
        self.players[i].move_type = MoveType::I;
        let runs = !air && run > 0.0 && d.air.get(100).is_some() && d.states.contains_key(&100);
        self.self_state(
            i,
            if air {
                50
            } else if runs {
                100
            } else {
                0
            },
            None,
            Some(true),
        );
        let p = &mut self.players[i];
        p.vel[0] = run.max(1.5 * walk);
        if air {
            p.vel[1] = p.vel[1].min(0.0);
        }
        let (trail, said) = if block {
            (&crate::sprint::COUNTER, Announce::DashCounter)
        } else if hyper {
            (&crate::sprint::CANCEL_EX, Announce::DashCancelEx)
        } else {
            (&crate::sprint::CANCEL, Announce::DashCancel)
        };
        self.leave_trail(i, trail);
        self.art_say(i, said);
    }

    fn roman_step(&mut self, i: usize) {
        let a = self.arts.at(i);
        a.ai_roman -= i32::from(a.ai_roman > 0);
        let a = self.arts.get(i);
        let p = &self.players[i];
        if a.burnout
            || a.gauge < k::ROMAN_COST
            || a.hold != Hold::None
            || p.move_type != MoveType::A
            || !(200..5000).contains(&p.state_no)
            || !self.art_free(i)
        {
            return;
        }
        let Some(e) = self.hit_target(i) else { return };
        let o = &self.players[e];
        if o.bind.is_some() || o.state_owner != o.data {
            return;
        }
        let wants = if p.ai_level > 0 {
            a.ai_roman == 0 && o.ghv.frame && self.near_enemy(i).is_some() && self.ai_roll(i, 60)
        } else {
            p.input.sb == 1 && p.input.fb > 0
        };
        if !wants || !self.art_spend(i, k::ROMAN_COST) {
            return;
        }
        self.arts.at(i).ai_roman = k::AI_ROMAN_WAIT;
        self.cancel_flash(i);
        let both_up = self.players[i].state_type == StateType::A
            && self.players[e].state_type == StateType::A;
        if both_up {
            let y = self.players[e].pos[1] * self.local_scale(e) / self.local_scale(i);
            self.players[i].pos[1] = y.min(self.players[i].ground);
        }
        let air = self.players[i].state_type == StateType::A;
        self.players[i].move_type = MoveType::I;
        self.self_state(i, if air { 50 } else { 0 }, None, Some(true));
        self.players[i].vel = self.players[i].vel.map(|v| v * 0.5);
        self.set_pause_time(i, k::ROMAN_PAUSE, k::ROMAN_PAUSE);
        self.bgpalfx = crate::fx::PalFx {
            time: 30,
            add: [-128, -128, -128],
            ..Default::default()
        };
        self.art_say(i, Announce::RomanCancel);
    }

    fn heat_step(&mut self, i: usize) {
        let a = self.arts.get(i);
        let p = &self.players[i];
        let enough = p.life * 4 >= p.life_max;
        if !a.heat {
            let still = p.move_type == MoveType::I
                && matches!(p.state_type, StateType::S | StateType::C)
                && enough
                && self.art_free(i)
                && a.hold == Hold::None;
            let (level, keys) = (p.ai_level, p.input.sb > 0 && p.input.bb > 0);
            let mid = p.life * 2 >= p.life_max && p.life * 5 <= p.life_max * 4;
            let wants = if level > 0 {
                still && mid && self.rng.below(600) == 0
            } else {
                let a = self.arts.at(i);
                a.heat_hold = if keys && still { a.heat_hold + 1 } else { 0 };
                a.heat_hold >= k::HEAT_HOLD
            };
            if wants {
                let excel = self.combat.excel_drive && a.excel_ready;
                let a = self.arts.at(i);
                (a.heat, a.heat_hold) = (true, 0);
                a.excel = excel;
                self.art_say(
                    i,
                    if excel {
                        Announce::ExcelDrive
                    } else {
                        Announce::HeatDrive
                    },
                );
                self.bgpalfx = crate::fx::PalFx {
                    time: 30,
                    add: [if excel { 128 } else { -128 }; 3],
                    ..Default::default()
                };
                self.set_pause_time(i, 30, 0);
                let x = self.players[i].pos[0] * self.local_scale(i);
                self.art_zoom(x, 1.25, 30, 0.5);
            }
            return;
        }
        if !enough && p.move_type == MoveType::H && !p.ghv.guarded {
            let a = self.arts.at(i);
            (a.heat, a.excel) = (false, false);
            self.art_say(i, Announce::HeatOver);
            return;
        }
        // the life burns while nothing happens
        if enough && !a.excel && p.move_type == MoveType::I && self.frame % 4 == 0 {
            let burn = (p.life_max / 1000).max(1);
            let p = &mut self.players[i];
            p.life = (p.life - burn).max(1);
        }
        let p = &mut self.players[i];
        if p.palfx.time <= 0 {
            p.palfx = crate::fx::PalFx {
                time: 1,
                mul: if a.excel {
                    [200, 256, 256]
                } else {
                    [256, 200, 180]
                },
                add: if a.excel { [0, 40, 50] } else { [40, 0, 0] },
                ..Default::default()
            };
        }
        if p.hit_pause_time > 0 || p.bind.is_some() || p.state_owner != p.data {
            return;
        }
        if matches!(p.state_no, 20 | 50 | 100) {
            p.pos[0] += p.vel[0] * 0.8 * p.facing;
        }
        // normal attacks play half as fast again; never past the first or
        // the last tick of an element, where content looks for them
        let normal = p.move_type == MoveType::A
            && p.hitdef.as_ref().is_some_and(|h| h.attr & attr::AT_NA != 0);
        if (normal || p.state_no == 20)
            && self.frame % 2 == 0
            && let Some(a) = self.data[p.anim_owner].air.get(p.anim.action)
            && let Some(f) = p.anim.frame(a)
            && p.anim.elem_time > 0
            && p.anim.elem_time + 2 < f.time
        {
            p.anim.step(a);
        }
    }

    /// A new round: gauges full again, what was won from behind paid out.
    pub(crate) fn arts_new_round(&mut self) {
        self.perks_new_round();
        let old = std::mem::take(&mut self.arts);
        if self.round.round_no > 1 {
            self.arts.vows = old.vows;
        }
        for (i, a) in old.list.iter().enumerate() {
            if self.combat.break_system {
                *self.breaks_of(i) = a.breaks.kept();
            }
            if a.came_back
                && self.combat.fury
                && let Some(p) = self.players.get_mut(i)
            {
                p.power = p.power_max;
            }
        }
    }

    fn fury_step(&mut self, i: usize) {
        let p = &self.players[i];
        if !p.alive() || p.standby {
            return;
        }
        let (hit, hurt, idle) = (
            p.gethit && p.move_type == MoveType::H && !p.ghv.guarded,
            p.move_type == MoveType::H,
            p.move_type == MoveType::I,
        );
        let low = p.life * 4 <= p.life_max;
        let second = self.frame % 60 == 0;
        // Blood Rage
        let a = self.arts.at(i);
        if a.rage > 0 {
            a.rage -= i32::from(idle);
            if a.rage == 0 {
                a.rage_wait = k::RAGE_WAIT;
            }
        } else if a.rage_wait > 0 {
            a.rage_wait -= 1;
        } else if hit {
            a.rage_hits += 1;
        } else if second && !hurt && a.rage_hits > 0 {
            a.rage_hits -= 1;
        }
        if a.rage_hits >= k::RAGE_HITS {
            (a.rage_hits, a.rage) = (0, k::RAGE_TIME);
            self.art_say(i, Announce::BloodRage);
            self.set_pause_time(i, 10, 0);
            self.bgpalfx = crate::fx::PalFx {
                time: 10,
                add: [0, -155, -155],
                ..Default::default()
            };
        }
        if self.arts.get(i).rage > 0 && self.players[i].palfx.time <= 0 {
            self.players[i].palfx = crate::fx::PalFx {
                time: 1,
                add: [100, 0, 0],
                ..Default::default()
            };
        }
        // the comeback
        let Some(e) = self.nearest_enemy(i) else {
            return;
        };
        let o = &self.players[e];
        if low && !self.arts.get(i).comeback && o.life * 2 >= o.life_max {
            self.arts.at(i).comeback = true;
            self.art_say(i, Announce::Comeback);
        }
        let o = &self.players[e];
        // Critical Art: a hyper lands
        let art = low
            && o.move_type == MoveType::H
            && !o.ghv.guarded
            && o.ghv.attr & attr::AT_AH != 0
            && !matches!(o.state_no, 5110 | 5150);
        if !art {
            self.arts.at(i).crit_art = false;
            return;
        }
        self.bgpalfx = crate::fx::PalFx {
            time: 2,
            add: [-100, -100, -100],
            ..Default::default()
        };
        let x = o.pos[0] * self.local_scale(e);
        self.art_zoom(x, 1.25, 2, 0.92);
        if !self.arts.get(i).crit_art {
            self.arts.at(i).crit_art = true;
            self.art_say(i, Announce::CriticalArt);
            self.art_shake(20, 90.0, 4.0);
            self.set_pause_time(i, k::ART_PAUSE, 0);
        }
    }

    /// Attacks thrown at each other with both nearly out of life.
    fn slow_step(&mut self) {
        if self.pausetime > 0 || self.supertime > 0 {
            return;
        }
        let pair = self.side_leader(0).zip(self.side_leader(1));
        let on = pair.filter(|&(a, b)| {
            let ready = |i: usize| {
                let p = &self.players[i];
                self.art_free(i)
                    && p.move_type == MoveType::A
                    && p.mctype == MoveContact::None
                    && p.life * 4 <= p.life_max
                    && self.arts.get(i).hold == Hold::None
            };
            let s = self.local_scale(a) / self.s240();
            let d = self.rel_pos(a, b);
            self.round.round_state() == 2
                && ready(a)
                && ready(b)
                && d[0].abs() * s <= 110.0
                && d[1].abs() * s <= 80.0
        });
        let slow = &mut self.arts.slow;
        match on {
            Some((a, b)) if (0..k::SLOW_MAX).contains(slow) => {
                *slow += 1;
                let first = *slow == 1;
                self.set_pause_time(a, k::SLOW, 0);
                let mid = |i: usize| self.players[i].pos[0] * self.local_scale(i);
                let x = (mid(a) + mid(b)) / 2.0;
                self.art_zoom(x, 1.33, k::SLOW + 4, 0.75);
                self.bgpalfx = crate::fx::PalFx {
                    time: if first { 15 } else { 2 },
                    add: if first { [128; 3] } else { [64; 3] },
                    ..Default::default()
                };
            }
            _ if *slow > 0 => *slow = -k::SLOW_WAIT,
            _ if *slow < 0 => *slow += 1,
            _ => {}
        }
    }

    fn duel_step(&mut self) {
        let single = (0..2).all(|s| self.team_mode(s) == TeamMode::Single);
        let need = self.round.config.match_wins;
        // (from the second round on: START also picks things in the intros
        // of the first)
        let last = need > 1
            && self
                .round
                .wins
                .iter()
                .all(|w| i32::from(*w) + 1 == i32::from(need));
        if !single || !last || self.arts.duel_done {
            return;
        }
        let leaders = [0, 1].map(|s| self.side_leader(s));
        let [Some(a), Some(b)] = leaders else { return };
        match self.round.round_state() {
            1 => {
                for (s, i) in [a, b].into_iter().enumerate() {
                    let ask = if self.players[i].ai_level > 0 {
                        self.rng.below(2000) == 0
                    } else {
                        self.players[i].input.sb == 1
                    };
                    self.arts.duel[s] |= ask;
                }
            }
            2 => {
                self.arts.duel_done = true;
                let asked = self.arts.duel;
                if asked == [false, false] {
                    return;
                }
                let sudden = asked == [true, true];
                for i in [a, b] {
                    let p = &mut self.players[i];
                    if sudden {
                        p.life = (p.life_max / 100).max(1);
                        // no Mega Burst out of it
                        self.arts.at(i).mega_given = true;
                    } else {
                        p.power = p.power_max;
                        self.arts.at(i).armor = k::ARMOR;
                    }
                    self.art_say(
                        i,
                        if sudden {
                            Announce::SuddenDeath
                        } else {
                            Announce::DuelAccepted
                        },
                    );
                }
                self.set_pause_time(a, if sudden { 60 } else { 30 }, 0);
                self.bgpalfx = crate::fx::PalFx {
                    time: 30,
                    add: [-128, -128, -128],
                    ..Default::default()
                };
            }
            _ => {}
        }
    }

    /// B + Z in the first ticks of a throw: both step back.
    fn throw_escape_step(&mut self, i: usize) {
        let p = &self.players[i];
        if !p.alive()
            || p.standby
            || p.move_type != MoveType::H
            || p.ghv.attr & attr::AT_NT == 0
            || p.state_owner == p.data
            || p.pos[1] < p.ground
            || p.state_type == StateType::L
            || (5100..=5199).contains(&p.anim.action)
            || self.arts.get(i).hold != Hold::None
        {
            return;
        }
        let by = p.ghv.playerid;
        let Some(e) = self.players.iter().position(|o| o.id == by) else {
            return;
        };
        let o = &self.players[e];
        if o.helper_index != 0 || !o.alive() || o.state_time >= k::THROW_KEYS {
            return;
        }
        let wants = if p.ai_level > 0 {
            self.ai_roll(i, 60)
        } else {
            let keys = 1..=k::THROW_KEYS;
            keys.contains(&p.input.zb) && keys.contains(&p.input.btb)
        };
        if !wants {
            return;
        }
        let side = self.rel_pos(i, e)[0];
        for (me, look, anims) in [(i, side, [5940, 130, 0]), (e, -side, [5950, 130, 0])] {
            let anim = self.stun_anim(me, &anims);
            let a = self.arts.at(me);
            (a.hold, a.time) = (Hold::ThrowOut, 0);
            let p = &mut self.players[me];
            p.state_owner = p.data;
            p.pending_state = None;
            p.bind = None;
            p.hitdef = None;
            p.targets.clear();
            p.state_no = k::STATE_THROW_OUT;
            p.state_time = 0;
            p.state_type = StateType::S;
            p.move_type = MoveType::I;
            p.vel = [0.0, 0.0];
            p.pos[1] = p.ground;
            p.hit_pause_time = 0;
            p.ghv.hitshaketime = 0;
            p.ghv.hittime = 0;
            p.ghv.fallflag = false;
            if look != 0.0 {
                p.facing = look.signum();
            }
            self.change_anim(me, anim, None);
        }
        self.art_say(i, Announce::ThrowEscape);
        self.bgpalfx = crate::fx::PalFx {
            time: 30,
            add: [-64, -64, -64],
            ..Default::default()
        };
    }

    fn throw_out_hold(&mut self, i: usize, t: i32) {
        let u = self.k320(i);
        let p = &mut self.players[i];
        p.unhittable_time = p.unhittable_time.max(2);
        p.pos[0] -= 1.281 * u * p.facing;
        if t >= k::THROW_OUT {
            self.release(i, 0, true);
        }
    }

    fn parry_step(&mut self, i: usize) {
        let p = &self.players[i];
        let held = p.input.zb > 0 && p.input.btb > 0;
        let (ai, hurt) = (p.ai_level > 0, p.move_type == MoveType::H);
        let a = self.arts.at(i);
        a.ai_parry -= i32::from(a.ai_parry > 0);
        if a.parry_keep > 0 && a.hold != Hold::Parried {
            a.parry_keep -= 1;
        }
        if a.parry_keep == 0 || (hurt && a.hold == Hold::None) {
            a.parries = 0;
        }
        if !ai {
            a.parry_keys = if held { a.parry_keys + 1 } else { 0 };
        }
        let a = self.arts.get(i);
        if a.hold != Hold::None || a.burnout || a.gauge <= 0.0 || !self.art_free(i) {
            return;
        }
        let p = &self.players[i];
        if hurt || p.state_type == StateType::L || p.state_no >= 999 || p.state_no == 52 {
            return;
        }
        if ai {
            let threat = p.move_type == MoveType::I
                && a.ai_parry == 0
                && self
                    .near_enemy(i)
                    .is_some_and(|e| self.players[e].move_type == MoveType::A);
            if !(threat && self.ai_roll(i, 30)) {
                return;
            }
            let a = self.arts.at(i);
            (a.ai_parry, a.parry_keys) = (120, 1);
        } else if a.parry_keys == 0 {
            return;
        }
        let kind = self.players[i].state_type;
        let anim = match kind {
            StateType::C => self.stun_anim(i, &[131, 130, 11, 0]),
            StateType::A => self.stun_anim(i, &[132, 130, 41, 0]),
            _ => self.stun_anim(i, &[130, 0]),
        };
        let a = self.arts.at(i);
        (a.hold, a.time) = (Hold::Parry, 0);
        a.gauge = (a.gauge - k::PARRY_COST).max(0.0);
        a.cool = k::COOLDOWN;
        let p = &mut self.players[i];
        p.state_no = k::STATE_PARRY;
        p.state_time = 0;
        p.pending_state = None;
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.hitdef = None;
        if kind != StateType::A {
            p.vel = [0.0, 0.0];
        }
        self.change_anim(i, anim, None);
    }

    fn parry_hold(&mut self, i: usize, t: i32, parried: bool) {
        let (ai, kind) = (self.players[i].ai_level > 0, self.players[i].state_type);
        let a = self.arts.at(i);
        a.cool = k::COOLDOWN;
        let done = if parried {
            t >= if a.perfect { 10 } else { 5 }
        } else {
            a.gauge = (a.gauge - 1.0).max(0.0);
            if ai {
                a.parry_keys = if t < 24 { a.parry_keys + 1 } else { 0 };
            }
            a.parry_keys == 0 || a.gauge <= 0.0
        };
        let third = parried && done && a.parries >= 3;
        if third {
            (a.parries, a.parry_keep) = (0, 0);
        }
        let grav = self.data[self.players[i].data]
            .konst("movement.yaccel")
            .unwrap_or(0.44);
        let p = &mut self.players[i];
        if parried {
            // (a throw is the answer to a parry)
            p.palfx.add = [0, 0, 192];
        } else if kind == StateType::A {
            p.pos[0] += p.vel[0] * p.facing;
            p.pos[1] += p.vel[1];
            p.vel[1] += grav;
            if p.vel[1] > 0.0 && p.pos[1] >= p.ground {
                p.pos[1] = p.ground;
                p.vel = [0.0, 0.0];
                self.release(i, 52, false);
                return;
            }
        }
        if !done {
            return;
        }
        if third && let Some(e) = self.near_enemy(i) {
            if self.combat.rush_impact && !self.in_free() {
                self.impact_counter(i);
            } else {
                self.arts_burst(i, e);
            }
            return;
        }
        let back = match kind {
            StateType::A => 50,
            StateType::C => 11,
            _ => 0,
        };
        self.release(i, back, true);
    }

    /// A hit about to land on `g`: taken by a parry or by armour. `Some`:
    /// what the attacker is told (see `collision::hit_result`).
    pub(crate) fn arts_absorb(
        &mut self,
        c: usize,
        g: usize,
        hd: &crate::hit::HitDef,
        body: bool,
    ) -> Option<i32> {
        if self.players[g].helper_index != 0 || !self.players[g].alive() {
            return None;
        }
        let a = self.arts.get(g);
        let throw = hd.attr & attr::AT_AT != 0;
        let stance = matches!(a.hold, Hold::Parry | Hold::Parried);
        if body && !throw && a.hold == Hold::Dodge && self.dodged(g, hd.attr, a.time) {
            return Some(0);
        }
        if body && !stance && self.perk_dodge(g, hd.attr) {
            return Some(0);
        }
        let shell = self.perk_armor(g);
        if self.impact_armor(c, g, throw) {
            // (it goes on, unhurt)
        } else if stance && !throw {
            if a.hold == Hold::Parry {
                self.parried(c, g);
            }
        } else if (a.armor > 0 || shell.is_some())
            && !stance
            && self.players[g].move_type != MoveType::H
        {
            if throw || (body && hd.p2stateno >= 0) {
                // (in an arena, moves that take hold are most of a fighter's
                // buttons and its ultimate: a season must not undo them)
                return if a.armor <= 0 && self.in_free() {
                    None
                } else {
                    Some(0)
                };
            }
            let d = collision::compute_damage(self, g, c, hd.damage, hd.kill, true);
            let share = shell.unwrap_or_else(|| self.perk_soft(g));
            let d = (d as f32 * share) as i32;
            if d >= self.players[g].life {
                return None;
            }
            if shell.is_none() {
                self.arts.at(g).armor -= 1;
            }
            self.perk_armor_hit(g, self.arts.get(g).armor);
            let p = &mut self.players[g];
            p.life -= d;
            p.palfx = crate::fx::PalFx {
                time: 10,
                add: [160, 120, 0],
                ..Default::default()
            };
            self.art_shake(8, 90.0, 2.0);
        } else {
            return None;
        }
        if body {
            let id = self.players[g].id;
            self.players[c].hitdef_targets.push(id);
        }
        let s = self.local_scale(g);
        let mid = self.data[self.players[g].data]
            .konst("size.mid.pos.y")
            .unwrap_or(-60.0);
        let p = &self.players[g];
        let (at, f) = ([p.pos[0] * s, (p.pos[1] + mid) * s], p.facing);
        self.spawn_spark(g, false, 40, at, f);
        self.art_sound(g, 6, 0);
        Some(1)
    }

    fn parried(&mut self, c: usize, g: usize) {
        let kind = self.players[g].state_type;
        let anim = match kind {
            StateType::C => self.stun_anim(g, &[151, 150, 11, 0]),
            StateType::A => self.stun_anim(g, &[152, 150, 41, 0]),
            _ => self.stun_anim(g, &[150, 0]),
        };
        let a = self.arts.at(g);
        a.perfect = a.parry_keys <= k::PERFECT;
        (a.hold, a.time) = (Hold::Parried, 0);
        a.parries += 1;
        a.parry_keep = k::PARRY_KEEP;
        let perfect = a.perfect;
        if perfect {
            a.gauge = (a.gauge + k::PARRY_COST).min(GAUGE_MAX);
        }
        let p = &mut self.players[g];
        p.state_time = 0;
        p.vel = [0.0, 0.0];
        p.palfx = crate::fx::PalFx {
            time: 30,
            add: [0, 0, 192],
            ..Default::default()
        };
        self.change_anim(g, anim, None);
        if perfect {
            self.set_pause_time(g, k::PARRY_PAUSE, k::PARRY_PAUSE);
            self.bgpalfx = crate::fx::PalFx {
                time: 30,
                add: [-128, -128, -128],
                ..Default::default()
            };
            let x = self.players[c].pos[0] * self.local_scale(c);
            self.art_zoom(x, 1.1, k::PARRY_PAUSE, 0.8);
        }
        self.art_say(
            g,
            if perfect {
                Announce::PerfectParry
            } else {
                Announce::Parry
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn fury_check(&mut self, i: usize) {
        self.fury_step(i);
    }

    #[cfg(test)]
    pub(crate) fn arts_armor(&mut self, i: usize, hits: i32) {
        self.arts.at(i).armor = hits;
    }

    #[cfg(test)]
    pub(crate) fn heat_check(&mut self, i: usize) {
        self.heat_step(i);
    }

    /// What is left of a hit on `g` this far into the combo.
    fn combo_ease(&self, g: usize) -> f32 {
        let from = match self.combat.ease_from {
            0 => k::EASE_FROM,
            n => f32::from(n),
        };
        if !self.combat.combo_ease || self.combat.ease_from == u16::MAX {
            return 1.0;
        }
        let life = self.players[g].life_max.max(1) as f32 / 1000.0;
        let past = (self.arts.get(g).taken as f32 - from * life).max(0.0);
        k::EASE_HALF * life / (k::EASE_HALF * life + past)
    }

    /// Life `v` (negative) a move takes from `g` without a hit: it counts in
    /// the combo like one.
    pub(crate) fn eased_loss(&mut self, g: usize, v: i32) -> i32 {
        if v >= 0 || !self.combat.combo_ease || self.players[g].helper_index != 0 {
            return v;
        }
        let p = &self.players[g];
        let (life, unit) = (p.life.max(0), p.life_max.max(1) as f32 / 1000.0);
        // (what finishes someone with next to no life left still does)
        if -v >= life && life as f32 <= 50.0 * unit {
            return v;
        }
        let (scene, taken) = (self.arts.get(g).scene as f32, self.arts.get(g).taken as f32);
        let limit = match self.combat.scene_most {
            0 => k::SCENE_MOST,
            n => f32::from(n),
        };
        let (left, slow) = if self.combat.scene_most == u16::MAX {
            (life as f32, 1.0)
        } else {
            let most = (limit * unit - (taken - scene)).max(k::SCENE_LEAST * unit);
            let left = most - scene;
            let slow = left / ((k::SCENE_MOST - k::EASE_FROM) * unit);
            (left, slow.clamp(0.0, 1.0))
        };
        let lost = libm::ceilf(-(v as f32) * self.combo_ease(g) * slow);
        let lost = (lost.min(left.max(0.0)) as i32).min(life);
        let a = self.arts.at(g);
        a.taken = a.taken.saturating_add(lost);
        a.scene = a.scene.saturating_add(lost);
        -lost
    }

    /// The damage of a hit after the cancel scaling and the Heat Drive.
    pub(crate) fn arts_damage(&mut self, c: usize, g: usize, damage: i32) -> i32 {
        let r = self.combat;
        if damage <= 0 || self.players[g].helper_index != 0 || !r.arts() {
            return damage;
        }
        let root = if self.players[c].helper_index == 0 {
            c
        } else {
            self.players[c].root
        };
        let Some(mut d) = self.perk_damage(c, root, g, damage as f32) else {
            return 0;
        };
        let art = self.arts.get(g);
        if art.cancelled {
            let half = k::SCALING * self.players[g].life_max.max(1) as f32 / 1000.0;
            d *= half / (half + art.taken as f32);
        }
        d *= self.combo_ease(g);
        let p = &self.players[root];
        let hot = self.arts.get(root);
        if hot.heat && (hot.excel || p.life * 2 <= p.life_max) {
            d *= 1.25;
        }
        if self.arts.get(root).rage > 0 {
            d *= 1.1;
        }
        if r.flow_grid {
            d *= self.flow_damage(root);
        }
        if r.vow {
            d *= self.vow_damage(g);
        }
        d *= art.breaks.guts();
        // rounded, and a hit that did not finish still does not
        let mut d = (libm::roundf(d) as i32).max(1);
        let o = &self.players[g];
        let left = o.life - o.ghv.damage;
        if damage < left {
            d = d.min(left - 1).max(0);
        }
        self.arts.at(g).taken += d;
        if r.perks() {
            return self.perk_hit(c, root, g, d);
        }
        d
    }

    /// Before hits are looked for: bursts land, attacks that meet cancel
    /// each other.
    pub(crate) fn arts_collide(&mut self) {
        for (i, e, mega) in std::mem::take(&mut self.arts.blows) {
            self.burst_blow(i, e, mega);
        }
        if self.combat.rush_impact {
            self.impact_collide();
        }
        self.clash_step();
    }

    fn clash_step(&mut self) {
        let on = if self.in_brawl() {
            self.free.feel.wild.clash
        } else {
            self.combat.clash
        };
        if !on || self.round.round_state() != 2 {
            return;
        }
        let ready = |w: &World, i: usize| {
            w.art_free(i)
                && w.players[i].move_type == MoveType::A
                && w.players[i].mctype == MoveContact::None
                && w.players[i].hitdef.as_ref().is_some_and(|h| {
                    h.attr & (attr::AT_NA | attr::AT_SA | attr::AT_HA) != 0
                        && h.reversal_attr == 0
                        && h.hitonce >= 0
                })
        };
        for a in 0..self.players.len() {
            for b in a + 1..self.players.len() {
                if self.players[a].team == self.players[b].team
                    || !ready(self, a)
                    || !ready(self, b)
                {
                    continue;
                }
                let can = |w: &World, me: usize, other: usize| {
                    w.players[me]
                        .hitdef
                        .as_ref()
                        .is_some_and(|h| collision::attr_check(w, other, me, h))
                };
                if can(self, a, b) != can(self, b, a) {
                    continue;
                }
                if let Some(at) = collision::attacks_meet(self, a, b) {
                    self.clash(a, b, at);
                }
            }
        }
    }

    fn clash(&mut self, a: usize, b: usize, at: [f32; 2]) {
        for i in [a, b] {
            let p = &mut self.players[i];
            p.hitdef = None;
            // counts as blocked, so what cancels on contact still does
            p.mctype = MoveContact::Guarded;
            p.mctime = -1;
        }
        // a HitDef declared again every tick must not land after all
        let (ia, ib) = (self.players[a].id, self.players[b].id);
        self.players[a].unhittable_time = self.players[a].unhittable_time.max(4);
        self.players[b].unhittable_time = self.players[b].unhittable_time.max(4);
        self.players[a].hitdef_targets.push(ib);
        self.players[b].hitdef_targets.push(ia);
        self.set_pause_time(a, k::CLASH_PAUSE, 0);
        self.art_shake(20, 180.0, 4.0);
        self.art_zoom(at[0], 1.1, k::CLASH_PAUSE, 0.5);
        let f = self.players[a].facing;
        self.spawn_spark(a, false, 40, at, f);
        self.spawn_spark(a, false, 3, at, f);
        self.art_sound(a, 6, 0);
        self.art_sound(a, 5, 2);
        self.art_say(a, Announce::Clash);
        self.art_say(b, Announce::Clash);
    }

    /// A hit of `damage` lands on `g`: the extra damage if it is a critical.
    pub(crate) fn critical_roll(&mut self, c: usize, g: usize, hd_attr: u32, damage: i32) -> i32 {
        let berry = self.perks.get(c).berry > 0;
        if !(self.combat.critical || berry)
            || damage < 10
            || self.players[c].helper_index != 0
            || self.players[g].helper_index != 0
            || !self.players[g].alive()
            || !(berry && self.perk_berry(c)
                || self.combat.critical && self.rng.below(100) < k::CRIT_CHANCE)
        {
            return 0;
        }
        let p = &mut self.players[g];
        if hd_attr & attr::AT_AH == 0 {
            p.ghv.hitshaketime += if p.state_type == StateType::A {
                (k::CRIT_STUN + 1) / 2
            } else {
                k::CRIT_STUN
            };
        }
        p.palfx = crate::fx::PalFx {
            time: 20,
            add: [200, -128, -128],
            sinadd: [-200, 128, 128],
            cycletime: [60, 0, 0, 0],
            ..Default::default()
        };
        self.art_shake(10, 90.0, 2.0);
        self.art_say(c, Announce::Critical);
        // never the finishing blow by itself
        let p = &self.players[g];
        (damage / 2).min((p.life - p.ghv.damage - damage - 1).max(0))
    }
}
