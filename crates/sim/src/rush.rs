//! The second set of BEYOND JUMP's rules around a combo (`VP_ZoomCancel`,
//! `VP_RushCancel`, `VP_Blood`, `VP_Roman` and `VP_Dramatic.zss` by V-Nix,
//! with their numbers where nothing else is said).
//!
//! - **Super / Hyper / Dream / Meteor Cancel**: a special or hyper turns into
//!   a hyper while the opponent is still in its hits. The cancel is the
//!   fighter's own; the engine names it by what was cancelled and paid.
//! - **Rush Chain**: a hit straight out of a run: 200 power.
//! - **Lethal Hit**: at half life or less a hit now and then does its damage
//!   twice, more often the more hits its fighter has taken.
//! - **Baroque** (Tag): START held + TAG in a hit that landed: out of the
//!   move, and hits do more for as long as the red life burns.
//! - **Dramatic Dodge**: Y + C right before a normal or a special lands.
//!
//! Match rules like the ones in [`crate::arts`], which steps them.

use crate::arts::Hold;
use crate::fx::PalFx;
use crate::hit::{MoveContact, attr};
use crate::stun::Announce;
use crate::team::TeamMode;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

/// Power gone in one tick that is the price of a hyper.
const PAID: i32 = 500;
const DREAM: i32 = 2000;
const METEOR: i32 = 3000;
const RUSH_POWER: i32 = 200;
/// Of 1000: the chance of a Lethal Hit, what a hit taken adds, and how much
/// that can add.
const LETHAL: u32 = 50;
const LETHAL_HIT: u32 = 20;
const LETHAL_MORE: u32 = 450;
const LETHAL_WAIT: i32 = 180;
const LETHAL_PAUSE: i32 = 10;
/// A hit counts towards it this many ticks after the last one that did.
const WOUND_WAIT: i32 = 10;
/// Share of the damage added per point of red life (of 1000).
const BAROQUE: f32 = 0.005;
/// (ours: the module has no end to it)
const BAROQUE_MAX: f32 = 1.0;
const BAROQUE_HITS: i32 = 5;
const BAROQUE_PAUSE: i32 = 50;
const BAROQUE_AI: i32 = 900;
/// Ticks of the dodge, one less for every one done in a row.
const DODGE: i32 = 20;
const DODGE_LEAST: i32 = 8;
const DODGE_GAUGE: f32 = 200.0;
const DODGE_SAFE: i32 = 30;
const DODGE_PAUSE: i32 = 15;
/// Ticks two buttons may be apart (ours: thumbs on glass).
const DODGE_KEYS: i32 = 4;
/// Ours: the wait after a dodge of nothing, or it would be held for ever.
const DODGE_WAIT: i32 = 30;
/// Ticks after which the next dodge is the first again.
const DODGE_KEEP: i32 = 120;

/// One fighter's share of these rules.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rush {
    /// Power a tick ago.
    power: i32,
    rushed: bool,
    /// Hits taken this round, and the ticks until the next one counts.
    wounds: u32,
    wound_wait: i32,
    lethal_wait: i32,
    /// What Baroque adds to the damage; 0: it is off.
    pub baroque: f32,
    baroque_ai: i32,
    dodges: i32,
    dodge_keep: i32,
    dodge_wait: i32,
}

impl World {
    /// An unblocked hit of `c` lands on `g`: the damage it does on top.
    pub(crate) fn rush_hit(&mut self, c: usize, g: usize, hit: u32, damage: i32) -> i32 {
        let r = self.combat;
        if !r.rush() || self.round.round_state() != 2 || self.players[g].helper_index != 0 {
            return 0;
        }
        let i = if self.players[c].helper_index == 0 {
            c
        } else {
            self.players[c].root
        };
        if self.players[i].team == self.players[g].team {
            return 0;
        }
        let o = self.rush_of(g);
        if o.wound_wait == 0 {
            (o.wounds, o.wound_wait) = (o.wounds + 1, WOUND_WAIT);
        }
        if !self.art_free(i) {
            return 0;
        }
        if r.rush_chain
            && c == i
            && (100..=119).contains(&self.players[i].prev_state_no)
            && !self.rush_of(i).rushed
        {
            self.rush_of(i).rushed = true;
            self.perk_power(i, RUSH_POWER);
            self.art_say(i, Announce::RushChain);
        }
        let left = {
            let p = &self.players[g];
            p.life - p.ghv.damage - damage
        };
        let mut more = 0;
        let bonus = self.rush_of(i).baroque;
        if bonus > 0.0
            && hit & (attr::AT_AH | attr::AT_AT) == 0
            && self.players[g].received_hits < BAROQUE_HITS
        {
            // never the finishing blow by itself
            more = ((damage as f32 * bonus) as i32).min(left - 1).max(0);
        }
        let p = &self.players[i];
        if r.lethal_hit
            && damage > 0
            && left > 0
            && hit & (attr::AT_NA | attr::AT_SA | attr::AT_HA) != 0
            && p.life * 2 <= p.life_max
            && self.rush_of(i).lethal_wait == 0
        {
            let chance = LETHAL + (self.rush_of(i).wounds * LETHAL_HIT).min(LETHAL_MORE);
            if self.rng.below(1000) < chance {
                self.rush_of(i).lethal_wait = LETHAL_WAIT;
                // this one may finish, unless the hit itself must not
                let floor = i32::from(!self.players[g].ghv.kill);
                more += damage.min(left - more - floor).max(0);
                self.set_pause_time(i, LETHAL_PAUSE, 0);
                self.art_shake(10, 90.0, 2.0);
                self.bgpalfx = PalFx {
                    time: 20,
                    add: [0, -155, -155],
                    ..Default::default()
                };
                self.art_say(i, Announce::LethalHit);
            }
        }
        more
    }

    /// Once a tick of the fight, before the states run.
    pub(crate) fn rush_step(&mut self, i: usize) {
        let p = &self.players[i];
        let (power, prev) = (p.power, p.prev_state_no);
        let s = self.rush_of(i);
        let paid = s.power - power;
        s.power = power;
        for t in [
            &mut s.wound_wait,
            &mut s.lethal_wait,
            &mut s.baroque_ai,
            &mut s.dodge_wait,
            &mut s.dodge_keep,
        ] {
            *t -= i32::from(*t > 0);
        }
        s.rushed &= (100..=119).contains(&prev);
        if s.dodge_keep == 0 {
            s.dodges = 0;
        }
        let r = self.combat;
        if r.super_cancel && paid >= PAID {
            self.super_step(i, paid);
        }
        if r.baroque {
            self.baroque_step(i);
        }
        if r.dramatic_dodge {
            self.dodge_step(i);
        }
    }

    fn super_step(&mut self, i: usize, paid: i32) {
        let p = &self.players[i];
        if !(2000..5000).contains(&p.state_no)
            || !(1000..5000).contains(&p.prev_state_no)
            || p.move_type != MoveType::A
            || p.mctype != MoveContact::None
            || !self.art_free(i)
        {
            return;
        }
        let Some(e) = self.hit_target(i) else { return };
        let hit = self.players[e].ghv.attr;
        let kind = if hit & (attr::AT_SA | attr::AT_ST | attr::AT_SP) != 0 {
            if paid >= METEOR {
                Announce::MeteorCancel
            } else {
                Announce::SuperCancel
            }
        } else if hit & attr::AT_AH != 0 {
            if paid >= DREAM {
                Announce::DreamCancel
            } else {
                Announce::HyperCancel
            }
        } else {
            return;
        };
        self.art_shake(20, 90.0, 2.0);
        self.rush_glow(i);
        self.art_say(i, kind);
    }

    fn baroque_step(&mut self, i: usize) {
        if self.rush_of(i).baroque > 0.0 {
            let p = &mut self.players[i];
            let hurt = p.move_type == MoveType::H;
            if hurt || p.standby || p.red_life <= p.life {
                p.red_life = p.red_life.min(p.life);
                self.rush_of(i).baroque = 0.0;
                self.rush_glow(i);
                return;
            }
            p.red_life -= 1;
            p.palfx = PalFx {
                time: 2,
                add: [0, 0, 60 + 12 * (p.red_life % 10)],
                ..Default::default()
            };
            return;
        }
        let p = &self.players[i];
        let red = p.red_life - p.life;
        if self.team_mode(p.team as usize) != TeamMode::Tag
            || red <= 0
            || p.move_type != MoveType::A
            || !(200..5000).contains(&p.state_no)
            || !self.art_free(i)
            || self.arts.get(i).hold != Hold::None
        {
            return;
        }
        let Some(e) = self.hit_target(i) else { return };
        let o = &self.players[e];
        if o.bind.is_some() || o.state_owner != o.data {
            return;
        }
        let wants = if p.ai_level > 0 {
            self.rush_of(i).baroque_ai == 0 && self.near_enemy(i).is_some() && self.ai_roll(i, 10)
        } else {
            p.tag_press && p.input.sb > 0
        };
        if !wants {
            return;
        }
        let share = red as f32 * 1000.0 / self.players[i].life_max.max(1) as f32;
        let s = self.rush_of(i);
        s.baroque = (share * BAROQUE).min(BAROQUE_MAX);
        s.baroque_ai = BAROQUE_AI;
        self.players[i].tag_press = false;
        self.cancel_flash(i);
        let air = self.players[i].state_type == StateType::A;
        self.players[i].move_type = MoveType::I;
        self.self_state(i, if air { 50 } else { 0 }, None, Some(true));
        self.set_pause_time(i, BAROQUE_PAUSE, BAROQUE_PAUSE);
        self.rush_dark();
        self.art_say(i, Announce::Baroque);
    }

    fn dodge_step(&mut self, i: usize) {
        let p = &self.players[i];
        let s = self.arts.get(i).rush;
        // the first of the two buttons may have started a normal already
        let begun = (200..700).contains(&p.state_no)
            && p.state_time <= DODGE_KEYS
            && p.mctype == MoveContact::None;
        if s.dodge_wait > 0
            || self.arts.get(i).hold != Hold::None
            || !matches!(p.state_type, StateType::S | StateType::C)
            || !(p.move_type == MoveType::I && (p.ctrl || p.state_no < 200) || begun)
            || !self.art_free(i)
        {
            return;
        }
        let wants = if p.ai_level > 0 {
            p.move_type == MoveType::I
                && self
                    .near_enemy(i)
                    .is_some_and(|e| self.players[e].move_type == MoveType::A)
                && self.ai_roll(i, 15)
        } else {
            let near = 1..=DODGE_KEYS;
            near.contains(&p.input.yb) && near.contains(&p.input.cb)
        };
        if !wants {
            return;
        }
        let anim = self.stun_anim(i, &[21, 0]);
        self.arts.begin(i, Hold::Dodge);
        let p = &mut self.players[i];
        p.cmds.reset();
        p.hitdef = None;
        p.state_type = StateType::S;
        p.move_type = MoveType::I;
        p.ctrl = false;
        p.vel = [0.0, 0.0];
        self.rush_glow(i);
        self.change_anim(i, anim, None);
    }

    /// The stance, tick `t`.
    pub(crate) fn dodge_hold(&mut self, i: usize, t: i32) {
        if t >= DODGE {
            self.rush_of(i).dodge_wait = DODGE_WAIT;
            self.release(i, 0, true);
        }
    }

    /// A hit is about to land on a fighter in the stance.
    pub(crate) fn dodged(&mut self, g: usize, hit: u32, t: i32) -> bool {
        let n = self.rush_of(g).dodges;
        if hit & (attr::AT_NA | attr::AT_SA) == 0 || t >= (DODGE - n).max(DODGE_LEAST) {
            return false;
        }
        let s = self.rush_of(g);
        (s.dodges, s.dodge_keep) = (n + 1, DODGE_KEEP);
        self.arts_gain(g, DODGE_GAUGE);
        self.release(g, 0, true);
        let p = &mut self.players[g];
        p.unhittable_time = p.unhittable_time.max(DODGE_SAFE);
        let pause = (DODGE_PAUSE - n).max(1);
        self.set_pause_time(g, pause, pause);
        self.rush_dark();
        self.rush_glow(g);
        self.art_say(g, Announce::DramaticDodge);
        true
    }

    fn rush_glow(&mut self, i: usize) {
        self.players[i].palfx = PalFx {
            time: 15,
            add: [255; 3],
            sinadd: [-255; 3],
            cycletime: [60, 0, 0, 0],
            ..Default::default()
        };
    }

    fn rush_dark(&mut self) {
        self.bgpalfx = PalFx {
            time: 30,
            add: [-128; 3],
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{MatchSpec, build_world};
    use crate::world::Event;

    fn world() -> Option<World> {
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
        let c = &mut w.combat;
        (c.super_cancel, c.rush_chain, c.lethal_hit) = (true, true, true);
        (c.baroque, c.dramatic_dodge) = (true, true);
        w.players[0].power = 0;
        w.arts_gauge_set(0, 0.0);
        w.events.clear();
        Some(w)
    }

    fn said(w: &mut World) -> Vec<Announce> {
        let out = w
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Announce { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        w.events.clear();
        out
    }

    /// P2 in the hits of P1's move of this attribute.
    fn caught(w: &mut World, hit: u32) {
        let id = w.players[0].id;
        let o = &mut w.players[1];
        (o.move_type, o.ghv.guarded, o.ghv.attr) = (MoveType::H, false, hit);
        o.ghv.playerid = id;
    }

    #[test]
    fn a_hyper_out_of_a_move_that_hit_is_named_by_its_price() {
        for (hit, price, name) in [
            (attr::AT_SA, 1000, Some(Announce::SuperCancel)),
            (attr::AT_SA, 3000, Some(Announce::MeteorCancel)),
            (attr::AT_HA, 1000, Some(Announce::HyperCancel)),
            (attr::AT_HA, 2000, Some(Announce::DreamCancel)),
            (attr::AT_NA, 1000, None),
            (attr::AT_SA, 0, None),
        ] {
            let Some(mut w) = world() else { return };
            w.players[0].power = 3000;
            w.rush_step(0);
            caught(&mut w, hit);
            let p = &mut w.players[0];
            (p.prev_state_no, p.state_no, p.move_type) = (1000, 3000, MoveType::A);
            p.power -= price;
            w.rush_step(0);
            assert_eq!(said(&mut w), name.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_hit_out_of_a_run_pays_power_once() {
        let Some(mut w) = world() else { return };
        w.players[0].prev_state_no = 100;
        w.rush_hit(0, 1, attr::AT_NA, 20);
        w.rush_hit(0, 1, attr::AT_NA, 20);
        assert_eq!(
            (w.players[0].power, said(&mut w)),
            (200, vec![Announce::RushChain])
        );
        w.players[0].prev_state_no = 0;
        w.rush_step(0);
        w.rush_hit(0, 1, attr::AT_NA, 20);
        assert_eq!(w.players[0].power, 200);
    }

    #[test]
    fn a_lethal_hit_needs_half_the_life_and_a_wait() {
        let Some(mut w) = world() else { return };
        for _ in 0..500 {
            assert_eq!(w.rush_hit(0, 1, attr::AT_NA, 30), 0);
        }
        w.players[0].life = w.players[0].life_max / 2;
        let hits = (0..500)
            .filter(|_| w.rush_hit(0, 1, attr::AT_NA, 30) == 30)
            .count();
        assert_eq!(hits, 1, "the wait goes by ticks");
        for _ in 0..LETHAL_WAIT {
            w.rush_step(0);
        }
        // no more than what is left, and nothing if the hit must not finish
        w.players[1].life = 40;
        w.players[1].ghv.kill = false;
        let more: Vec<i32> = (0..500)
            .map(|_| w.rush_hit(0, 1, attr::AT_NA, 30))
            .collect();
        assert_eq!(more.iter().max(), Some(&9));
    }

    #[test]
    fn baroque_burns_the_red_life_for_damage() {
        let Some(mut w) = world() else { return };
        w.teams.mode[0] = TeamMode::Tag;
        caught(&mut w, attr::AT_NA);
        let p = &mut w.players[0];
        (p.life, p.life_max, p.red_life) = (500, 1000, 600);
        w.change_state(0, 200, None, Some(false));
        w.players[0].move_type = MoveType::A;
        w.players[0].tag_press = true;
        w.rush_step(0);
        assert!(said(&mut w).is_empty(), "TAG alone is a switch");
        w.players[0].input.sb = 5;
        w.rush_step(0);
        assert_eq!(said(&mut w), [Announce::Baroque]);
        assert!(w.players[0].ctrl && w.players[0].state_no == 0 && !w.players[0].tag_press);
        assert_eq!(w.rush_hit(0, 1, attr::AT_NA, 40), 20);
        assert_eq!(w.rush_hit(0, 1, attr::AT_HA, 40), 0);
        for _ in 0..101 {
            w.rush_step(0);
        }
        assert_eq!(w.players[0].red_life, 500);
        assert_eq!(w.rush_hit(0, 1, attr::AT_NA, 40), 0);
    }

    /// Through the real ticks: P2's punch against P1's two buttons.
    #[test]
    fn a_dodge_lets_a_punch_go_by() {
        use crate::input::Buttons;
        for press in [true, false] {
            let Some(mut w) = world() else { return };
            w.players[0].pos[0] = w.players[1].pos[0] - 40.0;
            let life = w.players[0].life;
            w.change_state(1, 200, None, Some(false));
            let mut got = Vec::new();
            for _ in 0..40 {
                let b = Buttons {
                    y: press,
                    c: press,
                    ..Default::default()
                };
                w.step(&[b]);
                got.extend(said(&mut w));
            }
            assert_eq!(got.contains(&Announce::DramaticDodge), press);
            assert_eq!(w.players[0].life == life, press);
            assert_eq!(w.arts.get(0).gauge > 195.0, press);
        }
    }

    /// Of nothing: over soon, and not again at once.
    #[test]
    fn a_dodge_of_nothing_has_an_end_and_a_wait() {
        let Some(mut w) = world() else { return };
        (w.players[0].input.yb, w.players[0].input.cb) = (1, 3);
        w.rush_step(0);
        assert_eq!(w.arts.get(0).hold, Hold::Dodge);
        assert!(!w.dodged(0, attr::AT_HA, 2), "a hyper hits");
        assert!(!w.dodged(0, attr::AT_NA, DODGE), "too late");
        for _ in 0..DODGE {
            w.arts_hold_step(0);
        }
        assert_eq!(w.arts.get(0).hold, Hold::None);
        assert!(w.players[0].ctrl);
        w.rush_step(0);
        assert_eq!(w.arts.get(0).hold, Hold::None);
    }

    /// Through the real ticks: a special lands and turns into the hyper,
    /// which takes its power when it wants to.
    #[test]
    fn a_super_cancel_happens_in_a_real_fight() {
        let Some(mut w) = world() else { return };
        w.arts_gauge_set(0, 500.0);
        w.players[0].power = 1000;
        w.players[0].pos[0] = w.players[1].pos[0] - 45.0;
        w.change_state(0, 1000, None, Some(false));
        let mut got = Vec::new();
        let mut hyper = false;
        for _ in 0..120 {
            w.step(&[]);
            got.extend(said(&mut w));
            if !hyper && w.players[0].mctype == MoveContact::Hit {
                hyper = true;
                w.change_state(0, 3000, None, Some(false));
            }
        }
        assert!(hyper && w.players[0].power < 1000);
        assert_eq!(got, [Announce::SuperCancel]);
    }
}
