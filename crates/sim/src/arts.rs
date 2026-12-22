//! The extra fight mechanics of the BEYOND JUMP build (its `add004_zss`
//! modules by V-Nix, Phantom.of.the.Server and others), built into the
//! engine with the modules' own numbers:
//!
//! - **Dash gauge** (`VP_RushCancel`): 0 to 1000, fills by itself (half as
//!   fast while being hit, twice when walking in). Empty, it is burnt out
//!   until full again, and dizzy / guard points stop coming back.
//! - **Combo breaker** (`VP_ComboBreaker`): 5 hits into a combo, any fresh
//!   button press spends 600 of the gauge and throws the attacker off.
//! - **Mega Burst** (same module; Single and Turns): once a round, from half
//!   life on, TAG blows the opponent away. Hit: +25 % life. Free: full power.
//! - **Clash** (`VP_Clash`): two attacks that meet cancel each other.
//! - **Wall hit / wall break** (`VP_WallHit`): thrown into the stage's end, a
//!   fighter slams against it; a KO that does it stops the show.
//! - **Critical hit** (`VP_CriticalHit`): 12 % of hits do half as much more
//!   damage and hold the target 5 ticks longer.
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
    MegaBurst,
    /// Against the wall, standing.
    Wall,
    WallAir,
    /// Bouncing off it.
    WallBounce,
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
    cool: i32,
    /// Ticks in the hold.
    time: i32,
    /// Hits taken when it hit the wall.
    wall_hits: i32,
    walls: u8,
    broke_wall: bool,
}

impl Default for Art {
    fn default() -> Self {
        Self {
            gauge: GAUGE_MAX,
            burnout: false,
            hold: Hold::None,
            mega: false,
            mega_given: false,
            cool: 0,
            time: 0,
            wall_hits: 0,
            walls: 0,
            broke_wall: false,
        }
    }
}

/// Every fighter's [`Art`]; empty while no rule needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arts {
    list: Vec<Art>,
    /// Bursts that land in this tick's collision step: (who, whom, mega).
    blows: Vec<(usize, usize, bool)>,
}

impl Arts {
    pub fn get(&self, i: usize) -> Art {
        self.list.get(i).copied().unwrap_or_default()
    }

    fn at(&mut self, i: usize) -> &mut Art {
        if self.list.len() <= i {
            self.list.resize(i + 1, Art::default());
        }
        &mut self.list[i]
    }
}

impl World {
    fn art_say(&mut self, i: usize, kind: Announce) {
        let side = self.players[i].team as usize;
        self.events.push(Event::Announce { side, kind });
    }

    /// 320x240 units in fighter `i`'s own.
    fn k320(&self, i: usize) -> f32 {
        self.s240() / self.local_scale(i)
    }

    fn art_shake(&mut self, time: i32, freq: f32, ampl: f32) {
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
    fn art_sound(&mut self, i: usize, group: i32, number: i32) {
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
    fn art_zoom(&mut self, x: f32, scale: f32, time: i32, lag: f32) {
        self.view_zoom.time = time;
        self.view_zoom.scale = scale;
        self.view_zoom.lag = lag;
        self.view_zoom.pos = [(x - self.cam_x) / scale, 0.0];
    }

    /// Fighter `i` in the fight, free of every other hold of the engine.
    fn art_free(&self, i: usize) -> bool {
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
        let rs = self.round.round_state();
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.helper_index != 0 || p.team > 1 {
                continue;
            }
            if c.wall_hit && rs >= 2 && !p.pause_bool {
                self.wall_step(i);
            }
            if rs != 2 || self.players[i].pause_bool {
                continue;
            }
            if c.burst {
                self.gauge_step(i);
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

    /// The nearest opponent, when it stands within reach of a burst.
    fn near_enemy(&self, i: usize) -> Option<usize> {
        let e = self.nearest_enemy(i)?;
        let s = self.local_scale(i) / self.s240();
        let d = self.rel_pos(i, e);
        // body distance, roughly: the two half widths off
        let gap = d[0].abs() * s - 30.0;
        (gap < k::NEAR[0] && d[1].abs() * s <= k::NEAR[1]).then_some(e)
    }

    /// `random < per_mille * AILevel / 8`, for computer fighters.
    fn ai_roll(&mut self, i: usize, per_mille: i32) -> bool {
        let lv = self.players[i].ai_level;
        lv > 0 && (self.rng.below(1000) as i32) < per_mille * lv / 8
    }

    fn breaker_step(&mut self, i: usize) {
        let p = &self.players[i];
        let a = self.arts.get(i);
        if !self.art_free(i)
            || p.move_type != MoveType::H
            || p.state_type == StateType::L
            || p.received_hits < k::BREAK_HITS
            || p.ghv.attr & attr::AT_AH != 0
            || matches!(a.hold, Hold::Breaker | Hold::MegaBurst)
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
            p.ghv.frame && self.ai_roll(i, 150)
        } else {
            let b = &p.input;
            [b.ab, b.btb, b.cb, b.xb, b.yb, b.zb].contains(&1)
        };
        if wants && self.art_spend(i, k::BREAK_COST) {
            self.begin_burst(i, e, false);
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
            || matches!(a.hold, Hold::Breaker | Hold::MegaBurst)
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
                p.ghv.frame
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
        } else {
            p.power = p.power_max;
        }
        let e = self.nearest_enemy(i).unwrap_or(i);
        self.begin_burst(i, e, true);
    }

    fn begin_burst(&mut self, i: usize, e: usize, mega: bool) {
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
        let a = self.arts.at(i);
        a.hold = if mega { Hold::MegaBurst } else { Hold::Breaker };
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
        if side != 0.0 && !mega {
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
            if mega {
                Announce::MegaBurst
            } else {
                Announce::Breaker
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
        if dx != 0.0 {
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
            Hold::Breaker | Hold::MegaBurst => self.burst_hold(i, t, hold == Hold::MegaBurst),
            Hold::Wall => self.wall_ground_hold(i, t),
            Hold::WallAir => self.wall_air_hold(i, t),
            Hold::WallBounce => self.wall_bounce_hold(i),
        }
        true
    }

    /// A new hit ends the hold (the get-hit states take over).
    pub(crate) fn arts_hit(&mut self, i: usize) {
        if self.combat.arts() {
            self.arts.at(i).hold = Hold::None;
        }
    }

    fn release(&mut self, i: usize, state: i32, ctrl: bool) {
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
                        && d[0].abs() * s < k::NEAR[0] + 40.0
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
        let l = (lo + (st.bound_left - here + st.screen_left) / s).max(st.left_bound / s);
        let r = (hi + (st.bound_right + here - st.screen_right) / s).min(st.right_bound / s);
        let eps = 0.5 * self.k320(i);
        if p.pos[0] <= l + eps {
            1.0
        } else if p.pos[0] >= r - eps {
            -1.0
        } else {
            0.0
        }
    }

    fn wall_step(&mut self, i: usize) {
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

    /// Before hits are looked for: bursts land, attacks that meet cancel
    /// each other.
    pub(crate) fn arts_collide(&mut self) {
        for (i, e, mega) in std::mem::take(&mut self.arts.blows) {
            self.burst_blow(i, e, mega);
        }
        self.clash_step();
    }

    fn clash_step(&mut self) {
        if !self.combat.clash || self.round.round_state() != 2 {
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
        if !self.combat.critical
            || damage < 10
            || self.players[c].helper_index != 0
            || self.players[g].helper_index != 0
            || !self.players[g].alive()
            || self.rng.below(100) >= k::CRIT_CHANCE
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
