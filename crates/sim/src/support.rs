//! Support fighters: in Single and Turns each side may bring one more
//! fighter that is not on the team. DOWN + TAG calls it: it runs on, does
//! one move ([`World::assist_move`], as a Tag assist does) and leaves. Out
//! of a call it is removed from the match, and while on screen it is never
//! the side's fighter: no KO, no win pose, no camera, nobody's opponent.

use std::sync::Arc;

use crate::chardata::CharData;
use crate::team::{TagPhase, TeamMode};
use crate::world::World;

/// Ticks of the fight before the next call (the first one waits too).
pub const WAIT: i32 = 900;
/// The same in Training.
pub const WAIT_TRAINING: i32 = 30;
/// A support that has not finished its move by then leaves anyway.
const MOVE_MAX: i32 = 300;
/// Nothing (a hold, a script of the opponent's) keeps it longer than this.
const STAY_MAX: i32 = 900;
/// How far above or below the opponent the computer still calls (240p).
const AI_REACH_Y: f32 = 20.0;

/// One side's support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    /// Player index.
    pub who: usize,
    /// On screen, or on its way in or out.
    pub on: bool,
    /// The state it attacks with.
    pub(crate) state: i32,
    /// Ticks on screen since it arrived.
    time: i32,
    /// Ticks before it can be called.
    pub cool: i32,
    /// What `cool` starts from.
    pub wait: i32,
}

impl Support {
    /// How ready it is, 0 to 1.
    pub fn ready(&self) -> f32 {
        if self.on {
            return 0.0;
        }
        1.0 - self.cool as f32 / self.wait.max(1) as f32
    }
}

impl World {
    /// Give `side` a support. Call after the teams and before the first
    /// round. Arenas have none: there is no edge to run on from.
    pub fn add_support(&mut self, data: Arc<CharData>, side: u8, pal_no: i32) {
        let s = usize::from(side).min(1);
        let a = &self.stage.arena;
        if a.floor.is_some()
            || a.blastzone.is_some()
            || !matches!(self.team_mode(s), TeamMode::Single | TeamMode::Turns)
        {
            return;
        }
        let who = self.add_player(data, side, pal_no);
        self.players[who].removed = true;
        self.supports[s] = Some(Support {
            who,
            on: false,
            state: 0,
            time: 0,
            cool: WAIT,
            wait: WAIT,
        });
    }

    /// Training: the supports are ready again almost at once.
    pub fn quick_supports(&mut self) {
        for s in self.supports.iter_mut().flatten() {
            s.wait = WAIT_TRAINING;
            s.cool = s.cool.min(WAIT_TRAINING);
        }
    }

    /// Player `i` is a side's support (never one of its fighters).
    pub fn is_support(&self, i: usize) -> bool {
        self.supports.iter().flatten().any(|s| s.who == i)
    }

    /// Between rounds: whoever is on screen is gone.
    pub(crate) fn supports_reset(&mut self) {
        for side in 0..2 {
            if self.supports[side].is_some_and(|s| s.on) {
                self.support_gone(side);
            }
        }
    }

    fn support_gone(&mut self, side: usize) {
        let Some(s) = self.supports[side].as_mut() else {
            return;
        };
        s.on = false;
        s.cool = s.wait;
        let who = s.who;
        for (i, p) in self.players.iter_mut().enumerate() {
            if i == who || (p.helper_index > 0 && p.root == who) {
                p.removed = true;
            }
        }
        let p = &mut self.players[who];
        p.tag = TagPhase::None;
        p.standby = false;
        p.life = p.life_max;
    }

    /// Once a tick before the states run, ahead of the items and the bursts
    /// that share the TAG button.
    pub(crate) fn support_step(&mut self) {
        let fight = self.round.round_state() == 2;
        for side in 0..2 {
            let Some(mut s) = self.supports[side] else {
                continue;
            };
            if s.on {
                self.support_stay(side, s, fight);
                continue;
            }
            if fight && self.pausetime <= 0 && self.supertime <= 0 {
                s.cool = (s.cool - 1).max(0);
                self.supports[side] = Some(s);
            }
            if fight {
                self.support_call(side, s);
            }
        }
    }

    fn support_stay(&mut self, side: usize, mut s: Support, fight: bool) {
        let p = &mut self.players[s.who];
        if p.broken {
            return self.support_gone(side);
        }
        // it is never knocked out: a hit only costs it its move
        p.no_ko = true;
        p.life = p.life_max;
        match p.tag {
            TagPhase::Waiting => return self.support_gone(side),
            TagPhase::None => {}
            _ => return,
        }
        s.time += 1;
        self.supports[side] = Some(s);
        if s.time > STAY_MAX {
            return self.support_gone(side);
        }
        let p = &self.players[s.who];
        let own = p.state_owner == p.data;
        let done = !fight || (s.time > 1 && (p.ctrl || p.state_no == 0)) || s.time > MOVE_MAX;
        let down = p.state_no == 0 || p.pos[1] >= p.ground;
        if own && done && down && !self.being_hit(s.who) {
            self.tag_out(s.who);
        }
    }

    fn support_call(&mut self, side: usize, mut s: Support) {
        let Some(leader) = self.side_leader(side) else {
            return;
        };
        let ready = s.cool == 0;
        if self.players[leader].ai_level > 0 {
            if !ready || !self.support_wise(leader) {
                return;
            }
        } else {
            let p = &mut self.players[leader];
            let straight = p.input.db > 0 && p.input.bb <= 0 && p.input.fb <= 0;
            if !p.tag_press || !straight {
                return;
            }
            // (the button is the support's, not the Mega Burst's)
            p.tag_press = false;
        }
        let p = &self.players[leader];
        // mid-move is fine: that is how combos go on
        if !ready
            || !p.alive()
            || p.pause_bool
            || self.being_hit(leader)
            || p.stun.phase != crate::stun::StunPhase::None
            || (3000..4000).contains(&p.state_no)
        {
            return;
        }
        let (lx, lf) = (p.pos[0] * self.local_scale(leader), p.facing);
        self.players[s.who].removed = false;
        self.reset_root(s.who, false);
        let Some(state) = self.assist_move(s.who, true) else {
            return self.support_gone(side);
        };
        s.on = true;
        s.state = state;
        s.time = 0;
        self.supports[side] = Some(s);
        self.tag_enter(s.who, lx, lf);
        self.events.push(crate::world::Event::Announce {
            side,
            kind: crate::stun::Announce::Assist,
        });
    }

    /// The computer calls more on an opponent already being hit, never on
    /// one it cannot reach.
    fn support_wise(&mut self, i: usize) -> bool {
        use rugen_cns::state::{MoveType, StateType};
        let Some(e) = self.nearest_enemy(i) else {
            return false;
        };
        let (p, o) = (&self.players[i], &self.players[e]);
        let dy = p.pos[1] * self.local_scale(i) - o.pos[1] * self.local_scale(e);
        if p.pause_bool
            || !o.alive()
            || o.state_type == StateType::L
            || o.state_owner != o.data
            || o.bind.is_some()
            || dy.abs() > AI_REACH_Y * self.s240()
        {
            return false;
        }
        let odds = if o.move_type == MoveType::H { 100 } else { 50 };
        let level = p.ai_level.clamp(0, 8) as u32;
        self.rng.below(1000) < odds * level / 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Buttons;
    use crate::headless::{MatchSpec, TeamSpec, build_supported_world};
    use std::path::PathBuf;

    fn call_key() -> Buttons {
        Buttons {
            d: true,
            t: true,
            ..Default::default()
        }
    }

    /// KFM against KFM, P1 with a support (None when the reference is absent).
    fn fight(ai: [i32; 2], turns: bool, both: bool) -> Option<World> {
        let kfm = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        fight_with(ai, turns, [Some(kfm.clone()), both.then_some(kfm)])
    }

    fn fight_with(ai: [i32; 2], turns: bool, supports: [Option<PathBuf>; 2]) -> Option<World> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let spec = MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: Some(&root.join("stages/kfm.def")),
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: crate::headless::ONLINE_ZOOM,
            movement: Default::default(),
            round_time: None,
            ai,
            fighter_size: Default::default(),
            seed: crate::headless::LEGACY_SEED,
        };
        let team = TeamSpec {
            mode: [TeamMode::Turns, TeamMode::Single],
            partners: [vec![&kfm], vec![]],
            partner_ai: [4, 4],
        };
        let supports = [0, 1].map(|s| supports[s].as_deref());
        let mut w = build_supported_world(&spec, turns.then_some(&team), supports).unwrap();
        w.quick_supports();
        until(&mut w, 1500, |w| {
            w.round.round_state() == 2 && w.players[0].ctrl
        });
        Some(w)
    }

    fn until(w: &mut World, max: u32, f: impl Fn(&World) -> bool) {
        for _ in 0..max {
            if f(w) {
                return;
            }
            w.step(&[]);
        }
        panic!("did not happen in {max} ticks");
    }

    /// Hold nothing until the support can be called, then call it.
    fn call(w: &mut World) {
        until(w, 200, |w| w.supports[0].unwrap().cool == 0);
        w.step(&[call_key()]);
        assert!(w.supports[0].unwrap().on, "called");
    }

    #[test]
    fn a_support_does_one_move_and_leaves() {
        let Some(mut w) = fight([0, 0], false, false) else {
            return;
        };
        let s = w.supports[0].expect("a support");
        assert!(w.players[s.who].removed, "out of the match until called");
        assert!(!w.teams.active(), "still a classic match");
        call(&mut w);
        let state = w.supports[0].unwrap().state;
        assert!((200..3000).contains(&state), "{state}");
        let mut attacked = false;
        for _ in 0..900 {
            w.step(&[]);
            attacked |= w.players[s.who].state_no == state;
            assert_eq!(w.nearest_enemy(1), Some(0), "P2 fights P1");
            assert_eq!(w.enemy_roots(1), [0]);
            assert_eq!(w.side_leader(0), Some(0));
            if !w.supports[0].unwrap().on {
                break;
            }
        }
        assert!(attacked, "it did its move");
        assert!(w.players[s.who].removed, "and left");
        assert!(w.supports[0].unwrap().cool > 0, "the next one waits");
    }

    /// The call is DOWN + TAG alone, once ready, and eats the button.
    #[test]
    fn a_call_waits_and_takes_the_button() {
        let Some(mut w) = fight([0, 0], false, false) else {
            return;
        };
        w.supports[0].as_mut().unwrap().cool = 20;
        w.step(&[call_key()]);
        assert!(!w.supports[0].unwrap().on, "not ready yet");
        assert!(!w.players[0].tag_press, "the press is spent all the same");
        until(&mut w, 200, |w| w.supports[0].unwrap().cool == 0);
        w.step(&[Buttons {
            r: true,
            ..call_key()
        }]);
        assert!(!w.supports[0].unwrap().on, "a diagonal is an item's");
        w.step(&[]);
        w.step(&[Buttons {
            d: false,
            ..call_key()
        }]);
        assert!(!w.supports[0].unwrap().on, "TAG alone is the Mega Burst's");
    }

    /// The fighter falls: the round is lost, whoever helps it.
    #[test]
    fn a_support_never_keeps_a_round_open() {
        let Some(mut w) = fight([0, 0], false, false) else {
            return;
        };
        let who = w.supports[0].unwrap().who;
        call(&mut w);
        until(&mut w, 200, |w| w.players[who].tag == TagPhase::None);
        w.players[0].life = 0;
        until(&mut w, 60, |w| {
            w.round.finish != crate::round::Finish::NotYet
        });
        assert_eq!(w.round.win_team, 1);
        until(&mut w, 900, |w| w.players[who].removed);
        until(&mut w, 3000, |w| {
            w.round.round_no == 2 && w.round.round_state() == 2
        });
        assert!(w.players[who].removed && !w.supports[0].unwrap().on);
    }

    /// It cannot be knocked out, only knocked out of its move.
    #[test]
    fn a_support_is_hit_but_not_beaten() {
        let Some(mut w) = fight([0, 0], false, false) else {
            return;
        };
        let who = w.supports[0].unwrap().who;
        call(&mut w);
        until(&mut w, 200, |w| w.players[who].tag == TagPhase::None);
        w.players[who].life = 0;
        w.step(&[]);
        assert!(w.players[who].alive());
        assert_eq!(w.round.finish, crate::round::Finish::NotYet);
        until(&mut w, 1200, |w| !w.supports[0].unwrap().on);
    }

    #[test]
    fn turns_brings_one_too() {
        let Some(mut w) = fight([0, 0], true, false) else {
            return;
        };
        let who = w.supports[0].expect("a support").who;
        assert!(!w.teams.members[0].contains(&who));
        call(&mut w);
        until(&mut w, 1200, |w| w.players[who].removed);
    }

    /// The computer calls its own, and the match plays the same twice.
    #[test]
    fn the_computer_calls_and_the_match_repeats() {
        let run = || {
            let mut w = fight([8, 8], false, true)?;
            let mut seen = [false; 2];
            for _ in 0..2400 {
                w.step(&[]);
                for (side, seen) in seen.iter_mut().enumerate() {
                    *seen |= w.supports[side].unwrap().on;
                }
            }
            Some((w.checksum(), seen))
        };
        let Some(a) = run() else { return };
        assert_eq!(a.1, [true, true], "both sides call");
        assert_eq!(Some(a), run());
    }

    /// Every installed fighter answers a call, also those whose specials
    /// open with a wind-up state, and none stays for good.
    #[test]
    fn installed_fighters_all_come() {
        let chars = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../chars");
        for name in ["GokuSSB", "Yuta", "Arale", "Labrys"] {
            let def = chars.join(format!("{name}.rgc/{name}.def"));
            if !chars.join(format!("{name}.rgc")).exists() {
                continue;
            }
            let Some(mut w) = fight_with([0, 0], false, [Some(def), None]) else {
                return;
            };
            call(&mut w);
            until(&mut w, 1200, |w| !w.supports[0].unwrap().on);
        }
    }

    /// Simul and Tag have partners instead.
    #[test]
    fn only_single_and_turns_have_supports() {
        let Some(mut w) = fight([0, 0], false, false) else {
            return;
        };
        let data = w.data[0].clone();
        w.supports = [None; 2];
        w.set_teams([TeamMode::Tag, TeamMode::Single]);
        w.add_support(data.clone(), 0, 1);
        w.add_support(data, 1, 1);
        assert!(w.supports[0].is_none() && w.supports[1].is_some());
    }
}
