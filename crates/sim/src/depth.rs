//! Depth Versus: a fight on a strip of floor instead of a line. BEYOND JUMP's
//! `Versus25D` module (`versus25d.zss`), with its rules and its numbers.
//!
//! The fighters stay flat pictures and the fight stays the 2D one: the only
//! new thing is each fighter's *lane*, how far into the screen it stands
//! (negative) or out of it (positive). Up and down walk along it, so TAG's
//! button jumps and, with down, crouches, as in a Free Arena. A blow lands only on somebody close enough in depth;
//! one thrown at an enemy a little off slides the attacker onto its lane,
//! and a super always finds it.
//!
//! Lanes live beside the players, not in them: off (the default) nothing
//! here runs and a match is, bit for bit, the one without this module.
//! Distances are in 320x240 units whatever the stage's or fighter's scale.

use crate::hit::attr;
use crate::input::Buttons;
use crate::player::Player;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

/// How far in and out of the screen the floor goes.
pub const BACK: f32 = 14.0;
pub const FRONT: f32 = 12.0;
/// Size of a fighter at the far and the near end (1 in the middle).
const SCALE_BACK: f32 = 0.93;
const SCALE_FRONT: f32 = 1.03;
/// Units a tick, for a player and for the computer.
const SPEED: f32 = 1.1;
const AI_SPEED: f32 = 1.0;
/// Blows and bodies meet up to this far apart in depth.
pub const HIT: f32 = 6.0;
/// An attack begun this close (half as much again for the computer) lines
/// up with its target, this fast, during its first ticks.
const ALIGN: f32 = 12.0;
const ALIGN_SPEED: f32 = 2.0;
const ALIGN_TICKS: i32 = 20;
const AI_REACH: f32 = 1.5;
/// A super closes this share of the distance a tick, at least `HOME_STEP`.
const HOME_SHARE: f32 = 0.35;
const HOME_STEP: f32 = 8.0;
/// Chance (of 1000, each tick) that the computer steps aside of an attack
/// closer than `DODGE_NEAR`, and for how long it keeps away.
const DODGE: u32 = 25;
const DODGE_NEAR: f32 = 80.0;
const DODGE_TICKS: i32 = 30;
/// Off by less than this the computer stays where it is.
const NEAR_ENOUGH: f32 = 2.0;

/// Lanes of a match.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Depth {
    pub on: bool,
    /// By player index; one whose `id` is not the player's is a former
    /// owner's of the slot.
    lanes: Vec<Lane>,
    /// By projectile index.
    shots: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lane {
    id: i32,
    z: f32,
    /// The way it walks (-1 in, 1 out).
    dir: i8,
    /// TAG's button and down are held.
    crouch: bool,
    /// The attack last looked at (`None`: not attacking) and its time then.
    attack: Option<(i32, i32)>,
    align: bool,
    /// A helper that has attacked keeps to its own lane from then on.
    loose: bool,
    /// In a super that goes for the enemy's lane.
    homing: bool,
    /// The computer: ticks to its next idea, strolling or following, where
    /// to, and ticks left stepping aside.
    wait: i32,
    stroll: bool,
    goal: f32,
    dodge: i32,
}

impl Depth {
    /// The rule on or off, everybody in the middle.
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Default::default()
        }
    }

    /// A round begins: everybody back in the middle.
    pub(crate) fn clear(&mut self) {
        self.lanes.clear();
        self.shots.clear();
    }

    /// Projectile `k` was removed for every `gone(k)`.
    pub(crate) fn drop_shots(&mut self, gone: impl Fn(usize) -> bool) {
        let mut k = 0;
        self.shots.retain(|_| {
            k += 1;
            !gone(k - 1)
        });
    }

    pub(crate) fn hash(&self) -> u64 {
        let zs = self
            .lanes
            .iter()
            .map(|l| l.z)
            .chain(self.shots.iter().copied());
        zs.fold(1, |h: u64, z| {
            (h ^ u64::from(z.to_bits())).wrapping_mul(0x0100_0000_01b3)
        })
    }
}

/// How large something on lane `z` is drawn.
pub fn scale_at(z: f32) -> f32 {
    if z < 0.0 {
        1.0 + (SCALE_BACK - 1.0) * (-z / BACK).min(1.0)
    } else {
        1.0 + (SCALE_FRONT - 1.0) * (z / FRONT).min(1.0)
    }
}

/// One tick of going for lane `to`, as a super does.
fn homed(z: f32, to: f32) -> f32 {
    let d = to - z;
    if d.abs() <= HOME_STEP {
        to
    } else {
        z + d.signum() * (d.abs() * HOME_SHARE).max(HOME_STEP)
    }
}

/// In a super: its blow is out, or it is on its way (3000-3999 are the
/// supers' states). Waiting for the blow, as the module does, let one that
/// lunges first run past an enemy on another lane.
fn hyper(p: &Player) -> bool {
    p.hitdef.as_ref().is_some_and(|h| h.attr & attr::AT_AH != 0)
        || (p.helper_index == 0 && p.move_type == MoveType::A && (3000..4000).contains(&p.state_no))
}

impl World {
    /// Is this fight played in depth? (Never on an `[Arena]` stage, whose
    /// floor is a ledge.)
    pub fn in_depth(&self) -> bool {
        let a = &self.stage.arena;
        self.depth.on && !self.free.on && a.walls && a.stocks == 0 && a.blastzone.is_none()
    }

    /// Player `i`'s lane, in 320x240 units.
    pub fn lane(&self, i: usize) -> f32 {
        if !self.in_depth() {
            return 0.0;
        }
        let of = |i: usize| {
            let l = self.depth.lanes.get(i)?;
            (l.id == self.players.get(i)?.id).then_some(l.z)
        };
        // (a helper born this tick has none yet)
        of(i)
            .or_else(|| of(self.players.get(i)?.root))
            .unwrap_or(0.0)
    }

    /// Projectile `k`'s lane.
    pub fn shot_lane(&self, k: usize) -> f32 {
        if !self.in_depth() {
            return 0.0;
        }
        self.depth.shots.get(k).copied().unwrap_or(0.0)
    }

    /// Stage units per 320x240 unit of depth.
    pub fn depth_unit(&self) -> f32 {
        self.stage.width / 320.0
    }

    /// Can `a` and `b` touch, as far as depth goes?
    pub(crate) fn lanes_meet(&self, a: usize, b: usize) -> bool {
        if self.in_free() {
            return self.free_meet(a, b);
        }
        (self.lane(a) - self.lane(b)).abs() <= HIT
    }

    /// Is an attack of `a` something `b` should mind (it may line up)?
    pub(crate) fn lanes_threaten(&self, a: usize, b: usize) -> bool {
        if self.in_free() {
            return self.free_threaten(a, b);
        }
        (self.lane(a) - self.lane(b)).abs() <= ALIGN * AI_REACH
    }

    /// Player `i` fired a projectile.
    pub(crate) fn depth_shot(&mut self, i: usize) {
        if self.in_depth() {
            let z = self.lane(i);
            self.depth.shots.resize(self.projs.len(), 0.0);
            self.depth.shots.push(z);
        }
    }

    /// Up and down walk, TAG jumps; what is left in a player's buttons is
    /// what the fighter's commands get.
    pub(crate) fn depth_input(&mut self, i: usize, mut b: Buttons) -> Buttons {
        if !self.in_depth() || self.players[i].ai_level > 0 {
            return b;
        }
        self.depth_lanes();
        let fighting = self.round.round_state() == 2;
        let l = &mut self.depth.lanes[i];
        l.crouch = fighting && b.t && b.d;
        l.dir = if fighting && !l.crouch {
            i8::from(b.d) - i8::from(b.u)
        } else {
            0
        };
        // (down stays in the commands: a fireball still needs it)
        b.u = fighting && b.t && !b.d;
        b.t = false;
        b
    }

    /// The down key as the hardcoded crouch reads it: only with the jump
    /// button.
    pub(crate) fn depth_down(&self, i: usize, db: i32) -> i32 {
        let root = self.players[i].root;
        let walks = self.in_depth()
            && self.players[root].ai_level <= 0
            && !self.depth.lanes.get(root).is_some_and(|l| l.crouch);
        if walks { db.min(0) } else { db }
    }

    /// Is `i` walking in or out (its state is the walk's, with no forward or
    /// back held)?
    pub(crate) fn depth_walks(&self, i: usize) -> bool {
        self.in_depth()
            && self.depth.lanes.get(i).is_some_and(|l| {
                l.dir != 0 && l.id == self.players[i].id && self.round.round_state() == 2
            })
    }

    /// Every player has its lane; a new helper is born on its root's.
    fn depth_lanes(&mut self) {
        let n = self.players.len();
        self.depth.lanes.resize(n, Lane::default());
        for i in 0..n {
            let p = &self.players[i];
            if self.depth.lanes[i].id != p.id {
                let z = if p.helper_index > 0 {
                    self.lane(p.root)
                } else {
                    0.0
                };
                self.depth.lanes[i] = Lane {
                    id: p.id,
                    z,
                    ..Default::default()
                };
            }
        }
    }

    /// Before the states run: who walks, lines up or goes for the enemy.
    pub(crate) fn depth_step(&mut self) {
        if !self.in_depth() {
            return;
        }
        self.depth_lanes();
        self.depth.shots.resize(self.projs.len(), 0.0);
        for k in 0..self.projs.len() {
            let p = &self.projs[k];
            if p.hitdef.attr & attr::AT_AH != 0
                && p.is_active()
                && let Some(e) = self.nearest_enemy(p.owner)
            {
                self.depth.shots[k] = homed(self.depth.shots[k], self.lane(e));
            }
        }
        for i in 0..self.players.len() {
            if !self.players[i].removed {
                self.depth_player(i);
            }
        }
    }

    fn depth_player(&mut self, i: usize) {
        let mut l = self.depth.lanes[i];
        let p = &self.players[i];
        let root = p.root;
        // held by somebody, or a partner waiting for its turn
        let with = match p.bind {
            Some(b) => self.player_by_id(b.to),
            None if p.helper_index == 0 && (p.standby || p.tag != crate::team::TagPhase::None) => {
                self.side_leader(usize::from(p.team)).filter(|&o| o != i)
            }
            None => None,
        };
        if let Some(o) = with {
            l.z = self.lane(o);
            l.homing = false;
            self.depth.lanes[i] = l;
            return;
        }
        let enemy = self.nearest_enemy(i).map(|e| (e, self.lane(e)));
        // supers, pauses included
        let beam = p.helper_index == 0
            && p.move_type == MoveType::A
            && self
                .projs
                .iter()
                .any(|s| s.owner == i && !s.removed && s.hitdef.attr & attr::AT_AH != 0);
        if hyper(p) || beam {
            l.homing = true;
        } else if (p.ctrl && p.helper_index == 0) || p.move_type == MoveType::H || !p.alive() {
            l.homing = false;
        }
        let attacks = p.move_type == MoveType::A;
        let homing = l.homing || (p.helper_index > 0 && attacks && self.depth.lanes[root].homing);
        if p.helper_index > 0 {
            l.loose |= attacks;
            if let (true, Some((_, ez))) = (homing, enemy) {
                l.z = homed(l.z, ez);
            } else if !l.loose {
                l.z = self.lane(root);
            }
            self.depth.lanes[i] = l;
            return;
        }
        if let (true, Some((_, ez))) = (homing, enemy) {
            l.z = homed(l.z, ez);
        }
        if p.pause_bool || p.hit_pause_time > 0 {
            self.depth.lanes[i] = l;
            return;
        }
        // an attack begins: does it reach the enemy's lane?
        if attacks {
            let fresh = l
                .attack
                .is_none_or(|(no, t)| no != p.state_no || p.state_time < t);
            l.attack = Some((p.state_no, p.state_time));
            if let Some((_, ez)) = enemy {
                let d = ez - l.z;
                if fresh {
                    let reach = if p.ai_level > 0 { AI_REACH } else { 1.0 };
                    l.align = d.abs() <= ALIGN * reach;
                }
                if l.align && !homing && p.state_time < ALIGN_TICKS {
                    if d.abs() <= HIT {
                        l.z = ez;
                    } else {
                        l.z += d.signum() * ALIGN_SPEED;
                    }
                }
            }
        } else {
            l.attack = None;
        }
        let speed = if p.ai_level > 0 {
            l.dir = self.depth_ai(i, &mut l, enemy);
            AI_SPEED
        } else {
            SPEED
        };
        self.depth.lanes[i] = l;
        if l.dir == 0 || self.round.round_state() != 2 {
            return;
        }
        let p = &self.players[i];
        let no = p.state_no;
        let walks = p.ctrl && p.state_type == StateType::S && matches!(no, 0 | 20);
        let drifts =
            matches!(no, 40..=52 | 60 | 100..=111) || (p.ctrl && p.state_type != StateType::L);
        if !(walks || drifts) || !p.alive() || p.move_type == MoveType::H {
            return;
        }
        self.depth.lanes[i].z = (l.z + f32::from(l.dir) * speed).clamp(-BACK, FRONT);
        if walks {
            if no == 0 {
                self.change_state(i, 20, None, None);
            }
            // (forward or back, the state picks its own)
            let p = &self.players[i];
            if p.vel[0] == 0.0 && p.anim.action != 20 && self.data[p.data].air.get(20).is_some() {
                self.change_anim(i, 20, None);
            }
        }
    }

    /// The way the computer walks: after the enemy's lane, somewhere of its
    /// own when far, or aside of an attack.
    fn depth_ai(&mut self, i: usize, l: &mut Lane, enemy: Option<(usize, f32)>) -> i8 {
        let Some((e, ez)) = enemy.filter(|_| self.round.round_state() == 2) else {
            return 0;
        };
        let far = self.rel_pos(i, e)[0].abs() * self.local_scale(i) / self.depth_unit();
        let p = &self.players[i];
        let threat = p.ctrl
            && self.players[e].move_type == MoveType::A
            && (ez - l.z).abs() <= ALIGN
            && far < DODGE_NEAR;
        if threat && self.rng.below(1000) < DODGE {
            let side = if l.z >= ez { 1.0 } else { -1.0 };
            let to = |s: f32| (ez + s * (ALIGN + 4.0)).clamp(-BACK, FRONT);
            // (no room on that side: the other)
            l.goal = if (to(side) - ez).abs() >= (to(-side) - ez).abs() {
                to(side)
            } else {
                to(-side)
            };
            l.dodge = DODGE_TICKS;
        } else if l.dodge > 0 {
            l.dodge -= 1;
        } else {
            l.wait -= 1;
            if l.wait <= 0 {
                l.wait = 45 + self.rng.below(75) as i32;
                l.stroll = far > 70.0 && self.rng.below(100) < 45;
                if l.stroll {
                    l.goal = self.rng.below(1000) as f32 / 1000.0 * (BACK + FRONT) - BACK;
                }
            }
            if !l.stroll {
                l.goal = ez;
            }
        }
        let d = l.goal - l.z;
        if d.abs() <= NEAR_ENOUGH {
            0
        } else if d < 0.0 {
            -1
        } else {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharData, Stage};

    fn world(on: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.depth.on = on;
        w.step(&[]);
        Some(w)
    }

    fn keys(s: &str) -> Buttons {
        Buttons {
            u: s.contains('U'),
            d: s.contains('D'),
            r: s.contains('R'),
            x: s.contains('x'),
            t: s.contains('t'),
            ..Default::default()
        }
    }

    fn run(w: &mut World, n: usize, s: &str) {
        for _ in 0..n {
            w.step(&[keys(s), Buttons::default()]);
        }
    }

    /// Side by side, P2 `z` away in depth.
    fn close(w: &mut World, z: f32) {
        w.players[0].pos[0] = 0.0;
        w.players[1].pos[0] = 40.0;
        w.depth.lanes[1].z = z;
    }

    #[test]
    fn up_and_down_walk_and_tag_jumps() {
        let Some(mut w) = world(true) else { return };
        run(&mut w, 5, "U");
        assert!((w.lane(0) + 5.0 * SPEED).abs() < 0.01, "{}", w.lane(0));
        let p = &w.players[0];
        assert_eq!((p.state_no, p.anim.action), (20, 20));
        assert!(p.state_time > 1, "one walk, not a new one every tick");
        run(&mut w, 40, "U");
        assert_eq!(w.lane(0), -BACK);
        run(&mut w, 2, "");
        assert_eq!(w.players[0].state_no, 0);
        run(&mut w, 60, "D");
        assert_eq!(w.lane(0), FRONT);
        assert_eq!(w.players[0].pos[1], 0.0);
        assert_eq!(w.players[0].state_type, StateType::S, "down walks");
        // the button jumps, and with down it crouches on the spot
        run(&mut w, 2, "");
        run(&mut w, 15, "tD");
        assert_eq!(w.players[0].state_type, StateType::C);
        assert_eq!(w.lane(0), FRONT);
        run(&mut w, 15, "");
        run(&mut w, 12, "t");
        assert!(w.players[0].pos[1] < 0.0);
        assert!(!w.players[0].tag_press);
    }

    /// Down is out of the screen, so a low blow is blocked standing.
    #[test]
    fn standing_guards_a_low_blow() {
        let Some(mut w) = world(true) else { return };
        close(&mut w, 0.0);
        let life = w.players[0].life;
        let mut guarded = false;
        // KFM's crouching kick
        w.players[1].ctrl = false;
        w.change_state(1, 430, None, Some(false));
        for _ in 0..30 {
            let back = Buttons {
                l: true,
                ..Default::default()
            };
            w.step(&[back, Buttons::default()]);
            guarded |= w.players[0].ghv.guarded;
        }
        assert!(guarded);
        assert!(life - w.players[0].life <= 5);
    }

    #[test]
    fn off_the_button_does_nothing() {
        let Some(mut w) = world(false) else { return };
        run(&mut w, 3, "tU");
        assert_eq!(w.lane(0), 0.0);
        assert_eq!(w.players[0].state_no, 40, "up jumps");
    }

    #[test]
    fn a_blow_reaches_a_near_lane_and_misses_a_far_one() {
        for (z, lands) in [(0.0, true), (-10.0, true), (-14.0, false)] {
            let Some(mut w) = world(true) else { return };
            close(&mut w, z);
            let life = w.players[1].life;
            run(&mut w, 1, "x");
            run(&mut w, 25, "");
            assert_eq!(w.players[1].life < life, lands, "at {z}");
            assert_eq!(w.lane(0) == z, lands, "lined up only when it reaches");
        }
    }

    #[test]
    fn fighters_walk_past_each_other_on_different_lanes() {
        for (z, past) in [(0.0, false), (-14.0, true)] {
            let Some(mut w) = world(true) else { return };
            close(&mut w, z);
            run(&mut w, 25, "R");
            let (a, b) = (w.players[0].pos[0], w.players[1].pos[0]);
            assert_eq!(a > b, past, "{a} {b}");
        }
    }

    #[test]
    fn a_super_finds_the_lane() {
        let Some(mut w) = world(true) else { return };
        close(&mut w, -14.0);
        w.depth.lanes[0].z = FRONT;
        let life = w.players[1].life;
        w.players[0].power = 3000;
        w.change_state(0, 3000, None, Some(false));
        run(&mut w, 120, "");
        assert!(w.players[1].life < life, "the super landed");
    }

    #[test]
    fn the_computer_walks_and_every_run_is_the_same() {
        let Some(mut w) = world(true) else { return };
        for p in &mut w.players {
            p.ai_level = 8;
        }
        let mut twin = w.clone();
        let mut seen = [0.0f32; 2];
        for _ in 0..1500 {
            w.step(&[]);
            twin.step(&[]);
            for (i, s) in seen.iter_mut().enumerate() {
                let z = w.lane(i);
                assert!((-BACK..=FRONT).contains(&z));
                *s = s.max(z.abs());
            }
        }
        assert!(seen.iter().all(|&z| z > 5.0), "{seen:?}");
        assert_eq!(w.checksum(), twin.checksum());
        assert_eq!(w.deep_checksum(), twin.deep_checksum());
    }
}
