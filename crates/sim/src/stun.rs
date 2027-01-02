//! Ikemen GO's dizzy (stun), guard break and Just Defend, built into the
//! engine. Its `data/dizzy.zss`, `data/guardbreak.zss` and the Just Defend
//! check of `data/functions.zss` are the spec (the BEYOND JUMP build runs
//! them), with Ikemen's `common.const` numbers.
//!
//! - **Dizzy**: hits take dizzy points (1.8 per point of damage, none for
//!   hyper attacks). At 0 the fighter falls, gets up dizzy and stands
//!   helpless for 1 to 5 seconds (button mashing shortens it), once per
//!   combo. Points come back 3 a tick after a second without being hit.
//! - **Guard break**: blocked hits take guard points (1.5 per point of the
//!   hit's damage, 0.33 for hyper attacks). At 0 the guard shatters: a
//!   second open to any attack. Points come back 2 a tick after a second
//!   without blocking.
//! - **Just Defend**: a block within 3 ticks of starting to hold back takes
//!   no chip damage and no guard points, and the guard stun is halved (Ikemen
//!   only shows the message; the bonus is ours, Garou style).
//!
//! All three are off in a plain [`World`] ([`Combat::default`]): replays
//! recorded before them, the golden tests and online matches (the server
//! re-simulates them) play as they always did. The game turns them on for
//! offline fights.
//!
//! While dizzy or guard-broken the engine runs the fighter (like the Tag
//! movements in `team.rs`): its own states wait until it is back.

use crate::hit::attr;
use crate::world::{Event, World};
use rugen_cns::state::{MoveType, StateType};

/// Which of the systems a match plays with (a match rule: replays record it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Combat {
    pub dizzy: bool,
    pub guard_break: bool,
    pub just_defend: bool,
    /// Tag: DOWN + TAG calls a partner in for one move (`crate::team`).
    pub assist: bool,
    /// Assists of fighters whose specials open with a wind-up state (a
    /// recording made before it: the call did nothing).
    pub assist_wide: bool,
    /// `BindToTarget` and `AttackDist` work. They change the fight, and the
    /// engine that older recordings and the online server play with
    /// ignores them.
    pub more_ctrls: bool,
    /// A helper spends, wins and reads its root's power, as in Ikemen GO
    /// (`powerOwner`). The engine of older recordings and of the online
    /// server gives it an empty bar of its own, so a super whose cost a
    /// helper charges is free there.
    pub root_power: bool,
    /// The fighters of a Tag side share one power bar, as BEYOND JUMP plays
    /// (Ikemen GO's `Team.PowerShare`). Recordings made before it: no.
    pub power_share: bool,
    /// Combo breaker and Mega Burst, with the dash gauge ([`crate::arts`]).
    pub burst: bool,
    /// Counter and Psychic Breaker, with `burst`.
    pub counter: bool,
    pub clash: bool,
    /// Wall hits and wall break KOs.
    pub wall_hit: bool,
    pub critical: bool,
    /// Dash and Roman Cancels (they spend the dash gauge).
    pub dash_cancel: bool,
    /// A held attack and two taps to a side ([`crate::sprint`]).
    pub rush_dash: bool,
    /// Forward with Z + C ([`crate::impact`]).
    pub rush_impact: bool,
    /// The meter between the sides ([`crate::flow`]).
    pub flow_grid: bool,
    pub roman_cancel: bool,
    pub heat_drive: bool,
    /// The better Heat Drive that a Mega Burst out of a combo is worth.
    pub excel_drive: bool,
    /// Blood Rage, Critical Art and the comeback's full power.
    pub fury: bool,
    /// Slow motion when both, nearly out of life, attack at once.
    pub dramatic_zoom: bool,
    /// START in the last round's intro.
    pub duel: bool,
    /// START held in the first round's intro ([`crate::vow`]).
    pub vow: bool,
    /// The parry stance (B + Z).
    pub parry: bool,
    pub throw_escape: bool,
    /// Tag: a fighter with a super dash of its own switches in with it.
    pub tag_dash: bool,
    /// Hurt legs and arms ([`crate::perks`]).
    pub limbs: bool,
    /// Shadow Strike and Shadow Counter.
    pub shadow: bool,
    /// Two items a round (Single and Turns).
    pub items: bool,
    pub meta: bool,
    pub seasons: bool,
    /// A combo of a third of the life holds the victim's power.
    pub power_break: bool,
    /// Turns: the winner of a round picks a bonus.
    pub turns_bonus: bool,
    /// What the order of a combo's hits pays ([`crate::links`]).
    pub chain_limit: bool,
    pub chain_beat: bool,
    pub reverse_beat: bool,
    pub chain_link: bool,
    pub wild_counter: bool,
    pub recovery: bool,
    /// Cancels, the run and the last half of the life ([`crate::rush`]).
    pub super_cancel: bool,
    pub rush_chain: bool,
    pub lethal_hit: bool,
    pub baroque: bool,
    pub dramatic_dodge: bool,
    /// Three breaks in a match, and what the third opens
    /// ([`crate::breaks`]).
    pub break_system: bool,
    pub critical_blow: bool,
    /// The longer a combo, the less each hit of it takes, past the first
    /// quarter of the life (the balanced servers), and scenes take so much.
    pub combo_ease: bool,
    /// The two limits of `combo_ease`, of 1000 life: where the hits start to
    /// weaken, and the most of the scenes. 0: the usual, `u16::MAX`: none.
    pub ease_from: u16,
    pub scene_most: u16,
    /// Every round opens with the camera back between the fighters, and the
    /// ones after the first give their ROUND n time before FIGHT.
    pub round_ready: bool,
    /// Survival with a character sheet ([`World::rpg_begin`] sets it).
    ///
    /// [`World::rpg_begin`]: crate::World::rpg_begin
    pub rpg: bool,
}

impl Combat {
    /// A rule that needs the points and timers of [`Stun`].
    pub fn any(&self) -> bool {
        self.dizzy || self.guard_break || self.just_defend
    }

    /// A rule of [`crate::arts`].
    pub fn arts(&self) -> bool {
        self.gauge()
            || self.clash
            || self.wall_hit
            || self.critical
            || self.heat_drive
            || self.fury
            || self.dramatic_zoom
            || self.duel
            || self.throw_escape
            || self.links()
            || self.rush()
            || self.break_system
            || self.combo_ease
            || self.perks()
    }

    /// A rule that spends the dash gauge.
    pub fn gauge(&self) -> bool {
        self.burst
            || self.dash_cancel
            || self.rush_dash
            || self.rush_impact
            || self.flow_grid
            || self.vow
            || self.roman_cancel
            || self.parry
            || self.dramatic_dodge
            || self.shadow
            || self.items
            || self.meta
            || self.rpg
    }

    /// A rule of [`crate::links`].
    pub fn links(&self) -> bool {
        self.chain_limit
            || self.chain_beat
            || self.reverse_beat
            || self.chain_link
            || self.wild_counter
            || self.recovery
    }

    /// A rule of [`crate::rush`].
    pub fn rush(&self) -> bool {
        self.super_cancel
            || self.rush_chain
            || self.lethal_hit
            || self.baroque
            || self.dramatic_dodge
    }

    /// A rule of [`crate::perks`].
    pub fn perks(&self) -> bool {
        self.limbs
            || self.shadow
            || self.items
            || self.meta
            || self.seasons
            || self.power_break
            || self.turns_bonus
            || self.rpg
    }
}

/// The engine's hold on a fighter, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StunPhase {
    #[default]
    None,
    /// `StateDizzy`: standing helpless.
    Dizzy,
    /// `StateGuardBreakHit` / `StateGuardBreakRecover`.
    GuardBreak,
}

/// What the fight screen announces for a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Announce {
    Dizzy,
    GuardBreak,
    JustDefend,
    /// A Tag partner was called in for an assist.
    Assist,
    /// Combo breaker.
    Breaker,
    CounterBreaker,
    PsychicBreaker,
    MegaReady,
    MegaBurst,
    Clash,
    WallHit,
    WallBreak,
    Critical,
    /// The dash gauge ran out / is full again.
    Burnout,
    GaugeReady,
    DashCancel,
    /// The same out of a hyper, and out of a block.
    DashCancelEx,
    DashCounter,
    Dash,
    /// A dash in a Blood Rage.
    HeatDash,
    /// A Rush Impact begins, shrugs off a hit, lands, and lands on one that
    /// was done.
    ImpactStart,
    ImpactArmor,
    RushImpact,
    RushPunish,
    /// Three parries in a row.
    ImpactCounter,
    /// The Flow Grid is this side's to take, it took it, it is over.
    FlowReady,
    /// It declared that it wins.
    Vow,
    FlowState,
    FlowOver,
    RomanCancel,
    HeatDrive,
    HeatOver,
    ExcelDrive,
    BloodRage,
    CriticalArt,
    Comeback,
    DuelAccepted,
    SuddenDeath,
    Parry,
    PerfectParry,
    ThrowEscape,
    LegHurt,
    LegBroken,
    ArmHurt,
    ArmBroken,
    PowerBreak,
    ShadowStrike,
    ShadowCounter,
    /// An item was used (18: the flow feather).
    Item(u8),
    Dice(u8),
    World(u8),
    WorldOver,
    /// 0: the year is over.
    Season(u8),
    ArmorBreak,
    ShieldOver,
    Dodge,
    ClassSkill,
    ChainLimit,
    ChainBeat,
    ReverseBeat,
    ChainLink,
    WildCounter,
    SuperCancel,
    HyperCancel,
    DreamCancel,
    MeteorCancel,
    RushChain,
    LethalHit,
    Baroque,
    DramaticDodge,
    BreakSystem,
    CriticalBlow,
    /// It lived through what should have ended it.
    LastBreath,
}

/// A fighter's points and timers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stun {
    pub phase: StunPhase,
    pub dizzy_points: i32,
    /// 0 until the first tick of a round sets it (`[Data] dizzypoints`,
    /// else LifeMax).
    pub dizzy_max: i32,
    pub guard_points: i32,
    pub guard_max: i32,
    /// `dizzy`: the fighter is going (or is) dizzy.
    pub dizzy: bool,
    /// `guardBreak`.
    pub guard_break: bool,
    dizzy_cool: i32,
    guard_cool: i32,
    /// Already dizzy once in this combo (`_iksys_dizzyLimit`).
    dizzy_limit: bool,
    /// Ticks of dizziness left (`_iksys_dizzyRecoveryTime`).
    recovery: i32,
    /// Engine ticks in the current phase.
    time: i32,
    /// Just Defend: blocks before this frame count (0: not holding back).
    jd_until: u32,
}

impl Stun {
    /// The points stay where they are (the dash gauge is burnt out).
    pub(crate) fn freeze_recovery(&mut self) {
        self.dizzy_cool = k::COOLDOWN;
        self.guard_cool = k::COOLDOWN;
    }
}

/// Ikemen `common.const` and the .zss numbers.
mod k {
    pub const DIZZY_MUL: f32 = 1.8;
    pub const DIZZY_MUL_SUPER: f32 = 0.0;
    pub const GUARD_MUL: f32 = 1.5;
    pub const GUARD_MUL_SUPER: f32 = 0.33;
    /// Ticks without being hit (blocking) before the points come back.
    pub const COOLDOWN: i32 = 60;
    pub const DIZZY_REGEN: i32 = 3;
    pub const GUARD_REGEN: i32 = 2;
    /// Dizzy: base length, the least and the most.
    pub const DIZZY_TIME: i32 = 180;
    pub const DIZZY_MIN: i32 = 60;
    pub const DIZZY_MAX: i32 = 300;
    /// A fresh press takes this much off.
    pub const DIZZY_MASH: i32 = 3;
    /// Guard break: shattered, then recovering, back at the end.
    pub const BREAK_HIT: i32 = 20;
    pub const BREAK_ANIM: i32 = 45;
    pub const BREAK_END: i32 = 60;
    /// Just Defend window after starting to hold back.
    pub const JD_TICKS: u32 = 3;
    /// Engine state numbers (Ikemen's), for StateNo checks in content.
    pub const STATE_DIZZY: i32 = 6565300;
    pub const STATE_BREAK: i32 = 6565400;
    pub const STATE_BREAK_RECOVER: i32 = 6565401;
}

/// A fighter's hyper attack: dizzy and guard points use the super rates.
fn is_super(hd_attr: u32) -> bool {
    hd_attr & attr::AT_AH != 0
}

impl World {
    /// Points lost to a hit (`result == 1`) or a block (`result == 2`) of
    /// `damage` (the hit's, after attack / defence), called from
    /// `collision::hit_result`.
    pub(crate) fn stun_on_hit(&mut self, g: usize, hd_attr: u32, damage: i32, guarded: bool) {
        let c = self.combat;
        let p = &mut self.players[g];
        if p.helper_index != 0 || damage <= 0 {
            return;
        }
        let s = &mut p.stun;
        if !guarded && c.dizzy && !s.dizzy && !s.dizzy_limit && s.dizzy_max > 0 {
            let mul = if is_super(hd_attr) {
                k::DIZZY_MUL_SUPER
            } else {
                k::DIZZY_MUL
            };
            let lost = libm::roundf(damage as f32 * mul) as i32;
            s.dizzy_points = (s.dizzy_points - lost).max(0);
        }
        if guarded && c.guard_break && !s.guard_break && s.guard_max > 0 {
            let mul = if is_super(hd_attr) {
                k::GUARD_MUL_SUPER
            } else {
                k::GUARD_MUL
            };
            let lost = libm::roundf(damage as f32 * mul) as i32;
            s.guard_points = (s.guard_points - lost).max(0);
        }
    }

    /// A block now is a Just Defend.
    pub(crate) fn just_defend(&self, g: usize) -> bool {
        let p = &self.players[g];
        self.combat.just_defend
            && p.helper_index == 0
            && p.stun.jd_until > 0
            && self.frame < p.stun.jd_until
    }

    /// Ikemen's `[StateDef -2]` of dizzy.zss and guardbreak.zss and the Just
    /// Defend timer, for every fighter once a tick before the states run.
    pub(crate) fn stun_step(&mut self) {
        if !self.combat.any() {
            return;
        }
        let rs = self.round.round_state();
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.helper_index != 0 || p.pause_bool {
                continue;
            }
            self.stun_init(i);
            if rs != 2 {
                continue;
            }
            if !self.players[i].alive() {
                let s = &mut self.players[i].stun;
                s.dizzy = false;
                s.guard_break = false;
                s.dizzy_points = s.dizzy_points.max(1);
                s.guard_points = s.guard_points.max(1);
                continue;
            }
            if self.combat.just_defend {
                self.jd_step(i);
            }
            if self.combat.dizzy {
                self.dizzy_step(i);
            }
            if self.combat.guard_break {
                self.guard_step(i);
            }
        }
    }

    /// The round's first ticks: full points.
    pub(crate) fn stun_init(&mut self, i: usize) {
        if !self.combat.any() {
            return;
        }
        if self.players[i].stun.dizzy_max > 0 {
            return;
        }
        let d = &self.data[self.players[i].data];
        let life = self.players[i].life_max.max(1);
        let pick = |key: &str| d.konst(key).filter(|v| *v > 0.0).map_or(life, |v| v as i32);
        let (dm, gm) = (pick("data.dizzypoints"), pick("data.guardpoints"));
        let s = &mut self.players[i].stun;
        *s = crate::stun::Stun {
            dizzy_max: dm,
            dizzy_points: dm,
            guard_max: gm,
            guard_points: gm,
            ..Default::default()
        };
    }

    /// `IkSys_JustDefend`: the window opens when back starts being held (or
    /// a guard state starts) and stays shut until both stop.
    fn jd_step(&mut self, i: usize) {
        let frame = self.frame;
        let p = &mut self.players[i];
        let guarding = p.input.bb > 0 || (120..=155).contains(&p.state_no);
        if guarding {
            if p.stun.jd_until == 0 {
                p.stun.jd_until = frame + k::JD_TICKS;
            }
        } else {
            p.stun.jd_until = 0;
        }
    }

    fn dizzy_step(&mut self, i: usize) {
        let custom = {
            let p = &self.players[i];
            p.state_owner != p.data
        };
        let p = &mut self.players[i];
        let s = &mut p.stun;
        if s.dizzy_cool > 0 {
            s.dizzy_cool -= 1;
        }
        let hit = p.move_type == MoveType::H && !p.ghv.guarded;
        if s.dizzy || hit || p.state_no == 5120 {
            s.dizzy_cool = k::COOLDOWN;
        }
        // once dizzy in this combo: no more dizzy points lost until free
        if s.dizzy_limit && s.phase != StunPhase::Dizzy {
            s.dizzy_points = s.dizzy_max;
            s.dizzy = false;
        }
        let mut announce = false;
        if !s.dizzy
            && !s.dizzy_limit
            && s.dizzy_points == 0
            && !p.ghv.guarded
            && (p.move_type == MoveType::H || p.state_no == 5120)
            && !custom
        {
            // knocked down, no recovery: it gets up dizzy
            s.dizzy = true;
            p.ghv.fall_recover = false;
            p.ghv.down_recovertime = 30;
            p.ghv.fallflag = true;
            announce = true;
        }
        let s = &mut p.stun;
        if s.dizzy && s.phase == StunPhase::None && !s.dizzy_limit && !custom {
            // out of reach until it stands dizzy
            p.unhittable_time = p.unhittable_time.max(1);
            let stand = (0..=140).contains(&p.state_no) && p.move_type != MoveType::H;
            let settled = matches!(p.state_type, StateType::S | StateType::C)
                && p.move_type == MoveType::H
                && p.ghv.hitshaketime <= 0
                && p.ghv.hittime <= 0
                && !p.ghv.fallflag;
            let up = p.state_no == 5120 && self.anim_done(i);
            if stand || settled || up {
                self.begin_dizzy(i);
            }
        }
        let p = &mut self.players[i];
        let s = &mut p.stun;
        // no longer hit and not dizzy yet: it got away
        if s.dizzy
            && s.phase != StunPhase::Dizzy
            && p.move_type != MoveType::H
            && p.state_type != StateType::L
            && p.tag == crate::team::TagPhase::None
            && p.state_no != 5120
        {
            s.dizzy_points = s.dizzy_max;
            s.dizzy = false;
        }
        if !s.dizzy && s.dizzy_points < s.dizzy_max && s.dizzy_cool == 0 {
            s.dizzy_points = (s.dizzy_points + k::DIZZY_REGEN).min(s.dizzy_max);
        }
        if s.dizzy_limit && s.phase == StunPhase::None && (p.ctrl || p.move_type == MoveType::A) {
            s.dizzy_limit = false;
        }
        if announce {
            self.announce(i, Announce::Dizzy);
            // the red flash of dizzy.zss
            self.bgpalfx = crate::fx::PalFx {
                time: 30,
                sinmul: [0, -255, -255],
                cycletime: [0, 60, 0, 0],
                ..Default::default()
            };
        }
    }

    fn guard_step(&mut self, i: usize) {
        let p = &mut self.players[i];
        let s = &mut p.stun;
        if s.guard_cool > 0 {
            s.guard_cool -= 1;
        }
        let mut broke = false;
        if matches!(p.state_no, 150 | 152 | 154) {
            s.guard_cool = k::COOLDOWN;
            // a warning flash when the guard is about to go
            if p.ghv.frame && s.guard_points <= (s.guard_max / 2).min(333) {
                p.palfx = crate::fx::PalFx {
                    time: 20,
                    add: [64, 0, 0],
                    sinadd: [64, 0, 0],
                    cycletime: [4, 0, 0, 0],
                    ..Default::default()
                };
            }
            if !s.guard_break && s.guard_points == 0 {
                broke = true;
            }
        }
        let s = &mut p.stun;
        if s.guard_break && s.phase != StunPhase::GuardBreak {
            s.guard_points = s.guard_max;
            s.guard_break = false;
        }
        if !s.guard_break && s.guard_points < s.guard_max && s.guard_cool <= 0 {
            s.guard_points = (s.guard_points + k::GUARD_REGEN).min(s.guard_max);
        }
        if broke {
            self.begin_guard_break(i);
        }
    }

    /// The current animation has played to its end (`AnimTime = 0`).
    fn anim_done(&self, i: usize) -> bool {
        let p = &self.players[i];
        self.data[p.anim_owner]
            .air
            .get(p.anim.action)
            .is_none_or(|a| p.anim.anim_time(a) >= 0)
    }

    /// The first of `anims` the fighter has (0 when none).
    pub(crate) fn stun_anim(&self, i: usize, anims: &[i32]) -> i32 {
        let d = &self.data[self.players[i].data];
        anims
            .iter()
            .copied()
            .find(|&a| d.air.get(a).is_some())
            .unwrap_or(0)
    }

    fn announce(&mut self, i: usize, kind: Announce) {
        let side = self.players[i].team as usize;
        self.events.push(Event::Announce { side, kind });
    }

    /// `StateDizzy`, time = 0.
    pub(crate) fn begin_dizzy(&mut self, i: usize) {
        let anim = self.stun_anim(i, &[5300, 5001, 0]);
        let p = &mut self.players[i];
        p.stun.phase = StunPhase::Dizzy;
        p.stun.dizzy_limit = true;
        p.stun.recovery = k::DIZZY_TIME;
        p.stun.time = 0;
        p.state_no = k::STATE_DIZZY;
        p.state_time = 0;
        p.state_type = StateType::S;
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.hitdef = None;
        p.vel = [0.0, 0.0];
        p.pos[1] = p.ground;
        p.ghv.fallflag = false;
        self.change_anim(i, anim, None);
    }

    /// `StateGuardBreakHit`, time = 0.
    fn begin_guard_break(&mut self, i: usize) {
        let crouch = self.players[i].state_type == StateType::C;
        let anim = if crouch {
            self.stun_anim(i, &[5022, 5021, 5002, 0])
        } else {
            self.stun_anim(i, &[5002, 5001, 0])
        };
        let p = &mut self.players[i];
        p.stun.guard_break = true;
        p.stun.phase = StunPhase::GuardBreak;
        p.stun.time = 0;
        p.state_no = k::STATE_BREAK;
        p.state_time = 0;
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.hitdef = None;
        p.vel[0] = 0.0;
        if p.pos[1] < p.ground {
            p.state_type = StateType::A;
        }
        self.change_anim(i, anim, None);
        self.announce(i, Announce::GuardBreak);
        // the blue flash of guardbreak.zss
        self.bgpalfx = crate::fx::PalFx {
            time: 30,
            sinmul: [-255, -255, 0],
            cycletime: [0, 60, 0, 0],
            ..Default::default()
        };
    }

    /// One tick of a fighter the engine holds (instead of its states).
    pub(crate) fn stun_phase_step(&mut self, i: usize) {
        if self.players[i].pause_bool {
            return;
        }
        {
            let p = &mut self.players[i];
            p.stun.time += 1;
            p.state_time += 1;
            p.ctrl = false;
            p.move_type = MoveType::I;
        }
        match self.players[i].stun.phase {
            StunPhase::None => {}
            StunPhase::Dizzy => self.dizzy_phase(i),
            StunPhase::GuardBreak => self.guard_break_phase(i),
        }
    }

    fn dizzy_phase(&mut self, i: usize) {
        let rs = self.round.round_state();
        let mash = {
            let p = &self.players[i];
            if p.ai_level == 0 {
                let b = &p.input;
                [b.ub, b.db, b.bb, b.fb, b.ab, b.btb, b.cb, b.xb, b.yb, b.zb].contains(&1)
            } else {
                // 33 % to 67 % a tick, by level
                (p.ai_level.max(4) as u32) > self.rng.below(12)
            }
        };
        let p = &mut self.players[i];
        p.stun.recovery -= 1;
        if mash {
            p.stun.recovery -= k::DIZZY_MASH;
            p.palfx = crate::fx::PalFx {
                time: 1,
                add: [32, 32, 32],
                ..Default::default()
            };
        }
        let t = p.stun.time;
        if (t >= k::DIZZY_MIN && (p.stun.recovery <= 0 || rs > 2)) || t > k::DIZZY_MAX {
            p.stun.dizzy = false;
            p.stun.dizzy_points = p.stun.dizzy_max;
            p.stun.phase = StunPhase::None;
            self.self_state(i, 0, None, Some(true));
            self.run_current_pub(i);
        }
    }

    fn guard_break_phase(&mut self, i: usize) {
        let k240 = self.s240() / self.local_scale(i);
        let recover_anim = if self.players[i].state_type == StateType::C {
            self.stun_anim(i, &[5027, 5026, 5007, 0])
        } else {
            self.stun_anim(i, &[5007, 5006, 0])
        };
        let p = &mut self.players[i];
        let t = p.stun.time;
        // airborne: down fast, whatever its own gravity
        if p.pos[1] < p.ground {
            if t >= k::BREAK_HIT {
                p.vel[1] += k240;
            }
            p.pos[1] = (p.pos[1] + p.vel[1]).min(p.ground);
            if p.pos[1] >= p.ground {
                p.vel = [0.0, 0.0];
                p.state_type = StateType::S;
            }
            return;
        }
        if p.state_no == k::STATE_BREAK && t >= k::BREAK_HIT {
            p.state_no = k::STATE_BREAK_RECOVER;
            p.state_time = 0;
        }
        if t == k::BREAK_ANIM {
            self.change_anim(i, recover_anim, None);
        }
        let p = &mut self.players[i];
        if t >= k::BREAK_END {
            let crouch = p.state_type == StateType::C;
            p.stun.phase = StunPhase::None;
            p.stun.guard_break = false;
            p.stun.guard_points = p.stun.guard_max;
            self.self_state(i, if crouch { 11 } else { 0 }, None, Some(true));
            self.run_current_pub(i);
        }
    }

    /// A hit ends the engine's hold (the get-hit states take over).
    pub(crate) fn stun_hit(&mut self, i: usize) {
        let s = &mut self.players[i].stun;
        if s.phase == StunPhase::GuardBreak {
            s.guard_break = false;
            s.guard_points = s.guard_max;
        }
        s.phase = StunPhase::None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_attacks_use_the_super_rates() {
        assert!(is_super(attr::AT_HA));
        assert!(!is_super(attr::AT_NA | attr::AT_SA));
    }
}
