//! BEYOND JUMP's Rush Impact (`VP_RushCancel`, states 420700 to 420710, with
//! its numbers).
//!
//! - **Rush Impact**: forward with Z + C standing free, for 200 of the dash
//!   gauge: a slow, heavy blow that shrugs off two hits on its way. Whoever
//!   stands in it unguarded crumples and can be hit before going down; a
//!   guard breaks (with guard breaks on).
//! - Against another one the first blow only takes the other's armour: that
//!   one goes on and meets a fighter who is done (**Rush Punish**).
//!
//! - **Impact Counter** (`VP_Parry`, state 740750): the third parry in a row
//!   answers by itself with a blow nobody guards or stops, and the attacker
//!   crumples the same way. Without this rule it is a breaker's push.
//!
//! A match rule like the ones in [`crate::arts`], which steps it.

use crate::arts::Hold;
use crate::collision;
use crate::fx::PalFx;
use crate::hit::{HitDefSpec, HitType, MoveContact, Reaction, Trade, attr, hf};
use crate::stun::{Announce, StunPhase};
use crate::team::TagPhase;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

const COST: f32 = 200.0;
const ARMOR: i32 = 2;
const DAMAGE: i32 = 120;
/// Ticks between the two buttons (ours: thumbs on glass).
const KEYS: i32 = 4;
/// It winds up this long, its animation standing still.
const WIND_UP: i32 = 10;
/// The blow comes by now, whatever the animation does.
const LATE: i32 = 26;
/// Ticks it stays out at most, and ticks to get over it.
const ACTIVE: i32 = 8;
const OVER: i32 = 16;
/// Units a tick while it comes out.
const STEP: f32 = 3.0;
/// How far it reaches, and how far up and down.
const REACH: f32 = 91.0;
const TALL: [f32; 2] = [-107.0, 30.0];
/// An opponent this near may guard it.
const THREAT: f32 = 130.0;
const AI_WAIT: i32 = 600;
/// Ticks after its start one still counts as caught in its own.
const JUST_DONE: i32 = 80;
/// The crumple: it sways, folds, goes down.
const FOLD: i32 = 80;
const DOWN: i32 = 105;
const STATE: i32 = 420_700;
/// The Impact Counter lands and ends.
const COUNTER_HIT: i32 = 8;
const COUNTER_END: i32 = 28;
const COUNTER_REACH: f32 = 120.0;
const STATE_COUNTER: i32 = 740_750;
const STATE_CRUMPLE: i32 = 420_710;

/// One fighter's Rush Impact.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Impact {
    /// Hits it still takes.
    pub(crate) armor: i32,
    anim: i32,
    /// The tick the blow came out, and the one it was done; 0: not yet.
    out: i32,
    over: i32,
    wait: i32,
}

impl World {
    /// Before the states run.
    pub(crate) fn impact_step(&mut self, i: usize) {
        let m = &mut self.arts.at(i).impact;
        m.wait -= i32::from(m.wait > 0);
        let art = self.arts.get(i);
        let p = &self.players[i];
        // the first of the two buttons may have started a normal already
        let begun = (200..700).contains(&p.state_no)
            && p.state_time <= KEYS
            && p.mctype == MoveContact::None;
        if art.hold != Hold::None
            || art.burnout
            || art.gauge < COST
            || p.hit_pause_time > 0
            || p.state_type != StateType::S
            || p.bind.is_some()
            || !(p.move_type == MoveType::I && (p.ctrl || p.state_no < 200) || begun)
            || self.in_free()
            || !self.art_free(i)
        {
            return;
        }
        let wants = if p.ai_level > 0 {
            art.impact.wait == 0 && self.impact_idea(i)
        } else {
            let near = 1..=KEYS;
            p.input.fb > 0 && near.contains(&p.input.zb) && near.contains(&p.input.cb)
        };
        if !wants || !self.art_spend(i, COST) {
            return;
        }
        let anims: &[i32] = if self.rng.below(2) == 0 {
            &[220, 210, 200, 0]
        } else {
            &[250, 240, 230, 0]
        };
        let anim = self.stun_anim(i, anims);
        let side = self.nearest_enemy(i).map_or(0.0, |e| self.rel_pos(i, e)[0]);
        self.cancel_flash(i);
        self.arts.begin(i, Hold::Impact);
        self.arts.at(i).impact = Impact {
            armor: ARMOR,
            anim,
            out: 0,
            over: 0,
            wait: AI_WAIT,
        };
        let p = &mut self.players[i];
        p.pending_state = None;
        p.state_no = STATE;
        p.state_time = 0;
        p.move_type = MoveType::A;
        p.ctrl = false;
        p.vel = [0.0, 0.0];
        if side != 0.0 {
            p.facing = side.signum();
        }
        self.impact_flash(i, 10);
        self.change_anim(i, anim, None);
        self.leave_trail(i, &crate::sprint::IMPACT);
        self.art_say(i, Announce::ImpactStart);
    }

    /// The computer answers a guard or another Rush Impact with one, and
    /// tries it now and then.
    fn impact_idea(&mut self, i: usize) -> bool {
        let Some(e) = self.near_enemy(i) else {
            return false;
        };
        let o = &self.players[e];
        if matches!(o.state_type, StateType::A | StateType::L) {
            return false;
        }
        let odds = match self.arts.get(e).hold {
            Hold::Impact => 150,
            Hold::Crumple => return false,
            _ if (120..=155).contains(&o.state_no) => 40,
            _ => 5,
        };
        self.ai_roll(i, odds)
    }

    fn impact_flash(&mut self, i: usize, time: i32) {
        self.players[i].palfx = PalFx {
            time,
            add: [255; 3],
            sinadd: [-255; 3],
            cycletime: [120, 0, 0, 0],
            ..Default::default()
        };
    }

    /// Tick `t` of a Rush Impact.
    pub(crate) fn impact_hold(&mut self, i: usize, t: i32) {
        let u = self.k320(i);
        let m = self.arts.get(i).impact;
        if t <= WIND_UP {
            self.change_anim(i, m.anim, None);
        }
        let strikes = !collision::clsn_world(self, i, 1).is_empty();
        let m = &mut self.arts.at(i).impact;
        if m.out == 0 && t > WIND_UP && (strikes || t >= LATE) {
            m.out = t;
        } else if m.out > 0 && m.over == 0 && t >= m.out + ACTIVE {
            (m.over, m.armor) = (t, 0);
        }
        let m = *m;
        if m.out > 0 && m.over == 0 {
            let p = &mut self.players[i];
            p.pos[0] += STEP * u * p.facing;
        }
        if (m.over > 0 && t >= m.over + OVER) || self.round.round_state() != 2 {
            self.arts.at(i).impact.armor = 0;
            self.players[i].move_type = MoveType::I;
            self.release(i, 0, true);
        }
    }

    /// Before hits are looked for: who a Rush Impact threatens may guard,
    /// who it reaches takes it.
    pub(crate) fn impact_collide(&mut self) {
        let mut lands = Vec::new();
        for i in 0..self.players.len() {
            let a = self.arts.get(i);
            if a.hold != Hold::Impact || a.impact.over > 0 || self.players[i].pause_bool {
                continue;
            }
            let s = self.local_scale(i) / self.s240();
            for e in self.enemy_roots(i) {
                let d = self.rel_pos(i, e);
                let o = &self.players[e];
                let ahead = d[0] * self.players[i].facing * s;
                if o.standby
                    || !o.alive()
                    || o.tag != TagPhase::None
                    || !self.lanes_meet(i, e)
                    || !(-20.0..THREAT).contains(&ahead)
                {
                    continue;
                }
                let reached = a.impact.out > 0
                    && ahead < REACH
                    && (TALL[0]..TALL[1]).contains(&(d[1] * s))
                    && o.state_type != StateType::L
                    && o.unhittable_time == 0
                    && o.bind.is_none()
                    && o.ledge.is_none();
                self.players[e].inguarddist = true;
                if reached && !lands.iter().any(|&(who, _)| who == i) {
                    lands.push((i, e));
                }
            }
        }
        for (i, e) in lands {
            self.impact_lands(i, e);
        }
    }

    /// A hit about to land on `g` in the middle of its own: true when the
    /// armour takes it.
    pub(crate) fn impact_armor(&mut self, c: usize, g: usize, throw: bool) -> bool {
        let a = self.arts.get(g);
        if a.hold != Hold::Impact || a.impact.armor <= 0 || throw {
            return false;
        }
        // (another one takes it all)
        let all = self.arts.get(c).hold == Hold::Impact;
        self.arts.at(g).impact.armor = if all { 0 } else { a.impact.armor - 1 };
        self.impact_flash(g, 20);
        self.art_say(g, Announce::ImpactArmor);
        true
    }

    fn impact_lands(&mut self, i: usize, e: usize) {
        // (its own blow may have been stopped by the other's in this tick)
        let u = self.k320(i);
        let t = self.arts.get(i).time;
        let foe = self.arts.get(e);
        let other = foe.hold == Hold::Impact || foe.impact.wait > AI_WAIT - JUST_DONE;
        let meets = foe.hold == Hold::Impact && foe.impact.armor > 0;
        let spec = HitDefSpec {
            attr: attr::ST_S | attr::AT_SA,
            reversal_attr: 0,
            hitflag: hf::H | hf::L | hf::A | hf::F,
            guardflag: hf::H | hf::L | hf::A,
            affectteam: 1,
            animtype: Reaction::Hard,
            air_animtype: None,
            fall_animtype: None,
            ground_type: HitType::High,
            air_type: None,
            trade: Trade::Hit,
            exprs: Default::default(),
        };
        let mut hd = collision::eval_hitdef(self, i, &spec);
        hd.damage = DAMAGE;
        hd.ground_velocity = [-5.0 * u, -4.0 * u];
        hd.air_velocity = hd.ground_velocity;
        hd.guard_velocity = -6.0 * u;
        (hd.ground_slidetime, hd.ground_hittime) = (15, 15);
        (hd.guard_slidetime, hd.guard_hittime) = (15, 15);
        hd.pausetime = [0, 20];
        hd.guard_pausetime = [0, 12];
        (hd.ground_fall, hd.air_fall, hd.fall_recover) = (true, true, false);
        hd.sparkxy = [-10.0 * u, -60.0 * u];
        hd.hitsound = [5, 3];
        hd.guardsound = [6, 0];
        (hd.hit_getpower, hd.hit_givepower) = (0, 0);
        let on_floor = self.players[e].state_type != StateType::A;
        let result = collision::hit_result(self, i, e, &hd, collision::HitSrc::Body);
        if result == 0 {
            return;
        }
        let m = &mut self.arts.at(i).impact;
        (m.over, m.armor) = (t.max(1), 0);
        if meets {
            self.art_shake(20, 160.0, -3.0);
            self.set_pause_time(i, 10, 0);
            return;
        }
        if result == 2 {
            if self.combat.guard_break && self.players[e].stun.phase == StunPhase::None {
                self.players[e].stun.guard_points = 0;
            }
            self.art_shake(20, 160.0, -2.0);
            self.set_pause_time(i, 12, 0);
            return;
        }
        // a parry, a dodge or an item's armour took it
        if !self.players[e].gethit {
            return;
        }
        let a = self.arts.at(e);
        a.gauge = (a.gauge - COST).max(0.0);
        self.arts_cool(e, 120);
        let p = &self.players[e];
        if on_floor && p.ghv.damage < p.life && p.state_owner == p.data {
            self.begin_crumple(e);
        }
        let x = (self.players[i].pos[0] * self.local_scale(i)
            + self.players[e].pos[0] * self.local_scale(e))
            / 2.0;
        self.art_zoom(x, if other { 1.33 } else { 1.15 }, 40, 0.85);
        self.art_shake(if other { 40 } else { 20 }, 160.0, -2.0);
        if other {
            self.bgpalfx = PalFx {
                time: 40,
                add: [-128; 3],
                ..Default::default()
            };
        }
        self.art_say(
            i,
            if other {
                Announce::RushPunish
            } else {
                Announce::RushImpact
            },
        );
        self.set_pause_time(i, 20, 0);
    }

    /// The third parry in a row.
    pub(crate) fn impact_counter(&mut self, i: usize) {
        let air = self.players[i].state_type == StateType::A;
        let anims: &[i32] = if air {
            &[610, 600, 640, 630, 41, 0]
        } else {
            &[220, 210, 200, 250, 240, 230, 0]
        };
        let anim = self.stun_anim(i, anims);
        let side = self.nearest_enemy(i).map_or(0.0, |e| self.rel_pos(i, e)[0]);
        self.cancel_flash(i);
        self.arts.begin(i, Hold::ImpactCounter);
        let p = &mut self.players[i];
        p.pending_state = None;
        p.state_no = STATE_COUNTER;
        p.state_time = 0;
        p.state_type = if air { StateType::A } else { StateType::S };
        p.move_type = MoveType::A;
        p.ctrl = false;
        p.vel = [0.0, 0.0];
        p.unhittable_time = p.unhittable_time.max(2);
        if side != 0.0 {
            p.facing = side.signum();
        }
        self.change_anim(i, anim, None);
        self.impact_flash(i, 20);
        self.bgpalfx = PalFx {
            time: 30,
            mul: [100, 20, 0],
            add: [30, 32, 0],
            ..Default::default()
        };
        self.art_say(i, Announce::ImpactCounter);
        self.set_pause_time(i, 20, 0);
    }

    /// Tick `t` of an Impact Counter.
    pub(crate) fn counter_hold(&mut self, i: usize, t: i32) {
        let p = &mut self.players[i];
        p.unhittable_time = p.unhittable_time.max(2);
        if t == COUNTER_HIT {
            let s = self.local_scale(i) / self.s240();
            let foes = self.enemy_roots(i).into_iter().filter(|&e| {
                let (o, d) = (&self.players[e], self.rel_pos(i, e));
                !o.standby
                    && o.alive()
                    && o.tag == TagPhase::None
                    && o.state_type != StateType::L
                    && o.bind.is_none()
                    && o.ledge.is_none()
                    && o.stun.phase == StunPhase::None
                    && self.lanes_meet(i, e)
                    && d[0].abs() * s < COUNTER_REACH
                    && d[1].abs() * s < COUNTER_REACH
            });
            for e in foes.collect::<Vec<_>>() {
                let o = &self.players[e];
                if o.state_type == StateType::A || o.state_owner != o.data {
                    self.arts_blow(i, e);
                } else {
                    self.begin_crumple(e);
                }
            }
            self.art_shake(40, 160.0, 2.0);
            self.set_pause_time(i, 10, 0);
        }
        if t >= COUNTER_END || self.round.round_state() != 2 {
            let air = self.players[i].state_type == StateType::A;
            self.players[i].move_type = MoveType::I;
            self.release(i, if air { 50 } else { 0 }, true);
        }
    }

    fn begin_crumple(&mut self, e: usize) {
        let anim = self.stun_anim(e, &[5012, 5011, 5010, 5002, 0]);
        self.arts.begin(e, Hold::Crumple);
        let p = &mut self.players[e];
        p.life = (p.life - p.ghv.damage).max(1);
        p.ghv.damage = 0;
        p.ghv.hitshaketime = 0;
        p.ghv.hittime = 0;
        p.ghv.fallflag = false;
        p.gethit = false;
        p.pending_state = None;
        p.hit_pause_time = 0;
        p.state_no = STATE_CRUMPLE;
        p.state_time = 0;
        p.state_type = StateType::S;
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.hitdef = None;
        p.vel = [0.0, 0.0];
        p.pos[1] = p.ground;
        self.change_anim(e, anim, None);
    }

    /// Tick `t` of a crumple: open to everything until it lies down.
    pub(crate) fn crumple_hold(&mut self, i: usize, t: i32) {
        self.players[i].vel = [0.0, 0.0];
        if t == FOLD {
            let anim = self.stun_anim(i, &[5022, 5021, 5020, 11, 0]);
            self.change_anim(i, anim, None);
        }
        if t >= DOWN {
            self.release(i, 5110, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{MatchSpec, build_world};
    use crate::input::Buttons;
    use crate::world::Event;

    /// Two fighters `gap` apart (320x240 units).
    fn world(gap: f32) -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let mut w = build_world(&MatchSpec {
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
            seed: crate::headless::LEGACY_SEED,
        })
        .expect("world");
        while w.round.round_state() != 2 {
            w.step(&[]);
        }
        w.combat.rush_impact = true;
        w.step(&[]);
        let u = w.k320(0);
        w.players[1].pos[0] = w.players[0].pos[0] + gap * u;
        Some(w)
    }

    /// A letter a tick for each side: `i` forward with Z + C, `b` back, `x`.
    fn play(w: &mut World, one: &str, two: &str) -> Vec<(usize, Announce)> {
        let mut said = Vec::new();
        for (a, b) in one.chars().zip(two.chars()) {
            let keys = |k: char, right: bool| Buttons {
                r: (k == 'i') == right && k != '.' && k != 'x',
                l: (k == 'i') != right && k != '.' && k != 'x',
                z: k == 'i',
                c: k == 'i',
                x: k == 'x',
                ..Default::default()
            };
            w.step(&[keys(a, true), keys(b, false)]);
            said.extend(w.events.iter().filter_map(|e| match e {
                Event::Announce { side, kind } => Some((*side, *kind)),
                _ => None,
            }));
        }
        said
    }

    fn rest(n: usize) -> String {
        ".".repeat(n)
    }

    #[test]
    fn it_crumples_and_the_crumpled_goes_down() {
        let Some(mut w) = world(60.0) else { return };
        let (life, gauge) = (w.players[1].life, w.arts.get(0).gauge);
        let mut said = play(&mut w, "i", ".");
        assert_eq!(w.arts.get(0).hold, Hold::Impact);
        assert!(w.arts.get(0).gauge < gauge);
        let mut crumpled = false;
        for _ in 0..90 {
            said.extend(play(&mut w, ".", "."));
            crumpled |= w.arts.get(1).hold == Hold::Crumple;
        }
        assert!(crumpled);
        assert!(said.contains(&(0, Announce::RushImpact)), "{said:?}");
        assert!(w.players[1].life < life);
        assert!(w.players[0].ctrl && w.players[0].state_no == 0);
        let mut lay = false;
        for _ in 0..200 {
            play(&mut w, ".", ".");
            lay |= w.players[1].state_type == StateType::L;
        }
        assert!(lay && w.players[1].ctrl && w.arts.get(1).hold == Hold::None);
    }

    #[test]
    fn a_punch_does_not_stop_it() {
        let Some(mut w) = world(45.0) else { return };
        let life = w.players[0].life;
        let said = play(
            &mut w,
            &format!("i{}", rest(80)),
            &format!(".x{}", rest(79)),
        );
        assert!(said.contains(&(0, Announce::ImpactArmor)), "{said:?}");
        assert!(said.contains(&(0, Announce::RushImpact)), "{said:?}");
        assert_eq!(w.players[0].life, life);
    }

    #[test]
    fn it_breaks_a_guard() {
        let Some(mut w) = world(60.0) else { return };
        w.combat.guard_break = true;
        w.step(&[]);
        let life = w.players[1].life;
        let said = play(&mut w, &format!("i{}", rest(70)), &"b".repeat(71));
        assert!(said.contains(&(1, Announce::GuardBreak)), "{said:?}");
        assert!(life - w.players[1].life < 20);
    }

    /// The one that came second wins.
    #[test]
    fn an_answer_to_it_punishes() {
        let Some(mut w) = world(60.0) else { return };
        let said = play(
            &mut w,
            &format!("i{}", rest(110)),
            &format!("{}i{}", rest(8), rest(102)),
        );
        assert!(said.contains(&(1, Announce::RushPunish)), "{said:?}");
        assert!(!said.contains(&(0, Announce::RushImpact)), "{said:?}");
    }

    #[test]
    fn three_parries_answer_with_a_crumple() {
        let Some(mut w) = world(45.0) else { return };
        w.combat.parry = true;
        let mut said = Vec::new();
        let mut crumpled = false;
        for t in 0..400 {
            let hold = Buttons {
                z: true,
                b: true,
                ..Default::default()
            };
            let hit = Buttons {
                x: t % 30 < 2,
                ..Default::default()
            };
            w.step(&[hold, hit]);
            said.extend(w.events.iter().filter_map(|e| match e {
                Event::Announce { side: 0, kind } => Some(*kind),
                _ => None,
            }));
            crumpled |= w.arts.get(1).hold == Hold::Crumple;
        }
        assert!(said.contains(&Announce::ImpactCounter), "{said:?}");
        assert!(crumpled);
        assert!(!said.contains(&Announce::Breaker), "{said:?}");
    }

    #[test]
    fn it_misses_far_away_and_needs_the_gauge_and_the_rule() {
        let Some(mut w) = world(200.0) else { return };
        let said = play(&mut w, &format!("i{}", rest(80)), &rest(81));
        assert_eq!(said, [(0, Announce::ImpactStart)]);
        assert!(w.players[0].ctrl && w.arts.get(0).hold == Hold::None);
        for off in [false, true] {
            let Some(mut w) = world(60.0) else { return };
            if off {
                w.combat.rush_impact = false;
            } else {
                w.arts_gauge_set(0, 100.0);
            }
            play(&mut w, "i", ".");
            assert_eq!(w.arts.get(0).hold, Hold::None);
        }
    }
}
