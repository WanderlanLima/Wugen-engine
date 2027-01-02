//! An arena with two a side ([`crate::team::TeamMode::Simul`] on a free
//! floor): who fights whom. Everybody has one enemy at a time, the nearest;
//! the player may ask for the other, and keeps it until it falls. A side is
//! beaten when all of it is down.

use crate::input::Buttons;
use crate::player::Player;
use crate::world::World;
use rugen_cns::state::MoveType;

/// Another enemy has to be this much nearer before the eye goes to it.
const NEARER: f32 = 0.7;
/// Partners begin this far beside each other (320x240 units).
pub(crate) const BESIDE: f32 = 70.0;

/// However dramatic, a blow holds nobody longer than this (ticks): with four
/// of them about there would always be one.
pub(crate) const SHORT: i32 = 8;

/// Whom a fighter is at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Aim {
    /// Its player index.
    foe: Option<u8>,
    /// The player asked for it.
    own: bool,
    /// The button is still down.
    held: bool,
}

/// A fighter itself, in the fight.
fn there(p: &Player) -> bool {
    !p.removed && !p.standby && p.helper_index == 0 && p.player_type
}

impl World {
    /// More than one a side on a free floor?
    pub fn free_team(&self) -> bool {
        self.in_free() && self.teams.active() && (0..2).any(|s| self.teams.members[s].len() > 1)
    }

    /// The enemies of `i` still on their feet.
    fn foes(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let team = self.players[i].team;
        let up = move |p: &Player| there(p) && p.alive() && p.team != team;
        (0..self.players.len()).filter(move |&k| up(&self.players[k]))
    }

    /// Has `i` a choice of enemies?
    pub(crate) fn foes_many(&self, i: usize) -> bool {
        self.free_team() && self.players[i].alive() && self.foes(i).nth(1).is_some()
    }

    /// The enemy of `i`, or of whose helper it is.
    pub fn free_foe(&self, i: usize) -> Option<usize> {
        if !self.free_team() {
            return None;
        }
        let root = self.players[i].root;
        let aim = self.walker(root).aim.foe.map(usize::from);
        aim.filter(|&e| self.foes(root).any(|k| k == e))
            .or_else(|| self.nearest_foe(root))
    }

    fn nearest_foe(&self, i: usize) -> Option<usize> {
        let far = |k: &usize| self.free_dist(i, *k);
        self.foes(i).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Once a tick: who is down is let go of, who came much nearer is next.
    pub(crate) fn foes_step(&mut self) {
        if !self.free_team() {
            return;
        }
        for i in 0..self.players.len() {
            if !there(&self.players[i]) {
                continue;
            }
            let mut aim = self.walker(i).aim;
            let now = aim.foe.map(usize::from);
            let now = now.filter(|&e| self.foes(i).any(|k| k == e));
            let near = self.nearest_foe(i);
            aim.own &= now.is_some();
            // (not in the middle of a blow)
            let busy = aim.own || self.players[i].move_type == MoveType::A;
            let next = match (now, near) {
                (Some(e), _) if busy => Some(e),
                (Some(e), Some(n)) if self.free_dist(i, n) > self.free_dist(i, e) * NEARER => {
                    Some(e)
                }
                _ => near,
            };
            aim.foe = next.map(|e| e as u8);
            self.walker_mut(i).aim = aim;
        }
    }

    /// The player of `i` asks for another enemy: with the button for it, or a
    /// jump out of a guard.
    pub(crate) fn foes_input(&mut self, i: usize, b: &mut Buttons) {
        let asks = std::mem::take(&mut b.f);
        if !self.foes_many(i) {
            return;
        }
        let w = self.walker(i);
        let mut aim = w.aim;
        let guards = b.t && (aim.held || (b.y && !w.pad.jumped()));
        let down = asks || guards;
        if guards {
            b.t = false;
        }
        if down && !aim.held {
            let all: Vec<usize> = self.foes(i).collect();
            let at = all.iter().position(|&k| Some(k) == self.free_foe(i));
            let next = all[at.map_or(0, |k| (k + 1) % all.len())];
            (aim.foe, aim.own) = (Some(next as u8), true);
        }
        aim.held = down;
        self.walker_mut(i).aim = aim;
    }

    /// A pause is on that stops all there is. Two a side it never does.
    pub(crate) fn halted(&self) -> bool {
        (self.pausetime > 0 || self.supertime > 0) && !self.free_team()
    }

    /// Does the pause that is on hold `i`? Two a side only who asked for it
    /// and the enemy it is at: the others fight on.
    pub(crate) fn halts(&self, i: usize) -> bool {
        if !self.free_team() {
            return true;
        }
        let by = if self.supertime > 0 {
            self.super_player
        } else {
            self.pause_player
        };
        usize::try_from(by).is_ok_and(|by| by < self.players.len() && self.foes_pair(by, i))
    }

    /// Is `i` (or whose helper it is) `by`, or the enemy that one is at?
    fn foes_pair(&self, by: usize, i: usize) -> bool {
        let (by, i) = (self.players[by].root, self.players[i].root);
        i == by || self.free_foe(by) == Some(i)
    }

    /// Is what `by` does between it and the player? (Always, but for two a
    /// side: there the picture is the player's.)
    pub fn foes_near(&self, by: usize) -> bool {
        self.foes_seen(by, None)
    }

    /// The same for the picture of who plays `me`.
    pub fn foes_seen(&self, by: usize, me: Option<usize>) -> bool {
        !self.free_team()
            || self.main_of(me).is_none_or(|main| {
                self.players[by].root == main
                    || (self.foes_pair(by, main)
                        && self.free_foe(main) == Some(self.players[by].root))
            })
    }

    /// The same of the pause that is on.
    pub(crate) fn pause_near(&self, me: Option<usize>) -> bool {
        let by = if self.supertime > 0 {
            self.super_player
        } else {
            self.pause_player
        };
        usize::try_from(by).is_ok_and(|by| by < self.players.len() && self.foes_seen(by, me))
    }

    /// The player's own fighter, two a side, while it stands.
    pub fn foes_own(&self) -> Option<usize> {
        self.free_main().filter(|&i| {
            let own = self
                .free
                .seat
                .map_or(self.players[i].ai_level == 0, |me| i == me);
            self.free_team() && own
        })
    }

    /// Whom the camera keeps in the picture, two a side with a player in it:
    /// its fighter and the enemy that one is at.
    pub(crate) fn foes_picture(&self, who: &mut Vec<usize>, main: usize) -> bool {
        if !self.free_team() || self.foes_side().is_none() {
            return false;
        }
        let Some(&main) = who.get(main) else {
            return false;
        };
        let foe = self.free_foe(main);
        who.retain(|&i| i == main || Some(i) == foe);
        true
    }

    /// Does the camera mind `i`? Not one that is down while its partner
    /// fights on.
    pub(crate) fn foes_shown(&self, i: usize) -> bool {
        let team = self.players[i].team;
        !self.free_team()
            || self.players[i].alive()
            || !self
                .players
                .iter()
                .any(|p| there(p) && p.team == team && p.alive())
    }

    /// The side the player is on, once it is down itself.
    pub(crate) fn foes_side(&self) -> Option<u8> {
        let own = |p: &&Player| p.helper_index == 0 && p.ai_level == 0;
        self.free_team()
            .then(|| self.players.iter().find(own).map(|p| p.team))?
    }

    /// Whose life the big bar of `side` shows: two a side, the player (its
    /// partner once it is down) and the enemy it is at.
    pub fn shown_leader(&self, side: usize) -> Option<usize> {
        let own = self.free_team().then(|| {
            let main = self.free_main()?;
            if usize::from(self.players[main].team) == side {
                Some(main)
            } else {
                self.free_foe(main)
            }
        });
        own.flatten().or_else(|| self.side_leader(side))
    }

    /// How far beside the middle of its side `i` begins.
    pub(crate) fn foes_beside(&self, i: usize) -> f32 {
        let p = &self.players[self.players[i].root];
        let n = self
            .teams
            .members
            .get(usize::from(p.team))
            .map_or(0, Vec::len);
        if !self.free_team() || n < 2 {
            return 0.0;
        }
        (f32::from(p.member) - (n - 1) as f32 / 2.0) * BESIDE * self.depth_unit()
    }
}

#[cfg(test)]
mod tests {
    use crate::input::Buttons;
    use crate::team::TeamMode;
    use crate::world::World;
    use crate::{CharData, Stage, free::Free};

    /// Two against two, the first one a player's.
    fn world(human: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d.clone(), 1, 2);
        w.set_teams([TeamMode::Simul; 2]);
        w.add_member(d.clone(), 0, 3);
        w.add_member(d, 1, 4);
        w.number_teams();
        w.free = Free::new(true);
        for i in usize::from(human)..4 {
            w.players[i].ai_level = 6;
        }
        for _ in 0..600 {
            if w.round.round_state() == 2 {
                break;
            }
            w.step(&[]);
        }
        w.step(&[]);
        assert_eq!(w.round.round_state(), 2);
        Some(w)
    }

    fn still(w: &mut World) {
        for p in &mut w.players {
            p.ai_level = 0;
        }
    }

    #[test]
    fn partners_begin_beside_each_other() {
        let Some(w) = world(true) else { return };
        for (a, b) in [(0, 2), (1, 3)] {
            let (p, q) = (w.free_spot(a), w.free_spot(b));
            assert!((p.z - q.z).abs() > 30.0 * w.depth_unit(), "{p:?} {q:?}");
        }
    }

    #[test]
    fn the_player_chooses_its_enemy_and_keeps_it() {
        let Some(mut w) = world(true) else { return };
        still(&mut w);
        let none = Buttons::default();
        let first = w.nearest_enemy(0).expect("an enemy");
        let other = if first == 1 { 3 } else { 1 };
        let ask = Buttons { f: true, ..none };
        // (held it asks once)
        for _ in 0..5 {
            w.step(&[ask]);
        }
        assert_eq!(w.nearest_enemy(0), Some(other));
        // the first one is nearer by far: it makes no difference
        let at = w.free_spot(0);
        w.free_put(first, at.x + 40.0, at.z);
        for _ in 0..5 {
            w.step(&[none]);
        }
        assert_eq!(w.nearest_enemy(0), Some(other));
        // a jump out of the guard asks as well, and does not jump
        let guard = Buttons { y: true, ..none };
        w.step(&[guard]);
        for _ in 0..3 {
            w.step(&[Buttons { t: true, ..guard }]);
        }
        assert_eq!(w.nearest_enemy(0), Some(first));
        assert!(w.players[0].pos[1] >= 0.0);
        // who is down is nobody's enemy any more
        w.players[first].life = 0;
        for _ in 0..30 {
            w.step(&[none]);
        }
        assert_eq!(w.nearest_enemy(0), Some(other));
        assert!(!w.foes_many(0));
    }

    #[test]
    fn a_side_fights_on_until_all_of_it_is_down() {
        let Some(mut w) = world(true) else { return };
        for i in 1..4 {
            w.players[i].ai_level = 1;
        }
        w.players[0].life = 0;
        for _ in 0..200 {
            w.step(&[]);
        }
        assert!(!w.players[0].alive());
        assert_eq!(w.round.round_state(), 2, "the partner is still there");
        assert_eq!(w.free_main(), Some(2), "and is the one to watch");
        assert_eq!(w.shown_leader(0), Some(2));
        assert_eq!(w.shown_leader(1), w.free_foe(2));
        w.players[2].life = 0;
        for _ in 0..200 {
            w.step(&[]);
        }
        assert!(w.round.round_state() != 2);
        assert_eq!(w.round.win_team, 1);
    }

    #[test]
    fn a_pause_is_between_two_and_short() {
        let Some(mut w) = world(true) else { return };
        still(&mut w);
        let foe = w.free_foe(0).expect("an enemy");
        let (mate, other) = (2, if foe == 1 { 3 } else { 1 });
        w.set_pause_time(0, 60, 0);
        w.step(&[]);
        assert!(w.pausetime > 0 && w.pausetime <= super::SHORT);
        assert!(w.players[0].pause_bool && w.players[foe].pause_bool);
        assert!(!w.players[mate].pause_bool && !w.players[other].pause_bool);
        for _ in 0..=super::SHORT {
            w.step(&[]);
        }
        assert!(w.pausetime <= 0);
        // one of the others: the player fights on
        w.set_pause_time(mate, 60, 0);
        w.step(&[]);
        assert!(w.pausetime > 0 && !w.players[0].pause_bool);
    }

    #[test]
    fn the_camera_stays_with_the_player() {
        let Some(mut w) = world(true) else { return };
        still(&mut w);
        let foe = w.free_foe(0).expect("an enemy");
        let other = if foe == 1 { 3 } else { 1 };
        let u = w.depth_unit();
        let at = w.free_spot(0);
        // everybody else far away
        for _ in 0..200 {
            w.free_put(foe, at.x + 600.0 * u, at.z);
            w.free_put(other, at.x + 700.0 * u, at.z);
            w.free_put(2, at.x - 500.0 * u, at.z);
            w.step(&[]);
        }
        let (at, cam) = (w.free_spot(0), w.free.cam);
        let far = libm::hypotf(cam.x - at.x, cam.z - at.z) / u;
        assert!(far < 60.0, "{far}");
        assert!(cam.zoom > 0.3, "{}", cam.zoom);
        // and a partner that goes about does not move it
        for k in 0..60 {
            w.free_put(2, at.x - (500.0 - k as f32 * 8.0) * u, at.z);
            w.step(&[]);
        }
        let d = libm::hypotf(w.free.cam.x - cam.x, w.free.cam.z - cam.z) / u;
        assert!(d < 10.0, "{d}");
    }

    #[test]
    fn nobody_hurts_a_partner() {
        let Some(mut w) = world(true) else { return };
        still(&mut w);
        let life: Vec<i32> = w.players.iter().map(|p| p.life).collect();
        let at = w.free_spot(0);
        for e in [1, 3] {
            w.free_put(e, at.x + 400.0, at.z);
        }
        for k in 0..240 {
            let s = w.free_spot(0);
            let h = w.heading(0);
            w.free_put(2, s.x + 25.0 * libm::cosf(h), s.z + 25.0 * libm::sinf(h));
            let a = k % 30 < 2;
            w.step(&[Buttons {
                a,
                ..Default::default()
            }]);
        }
        assert_eq!(w.players[2].life, life[2]);
    }

    #[test]
    fn four_computers_fight_it_out_the_same_way_twice() {
        let (Some(mut a), Some(mut b)) = (world(false), world(false)) else {
            return;
        };
        for t in 0..1500 {
            a.step(&[]);
            b.step(&[]);
            assert_eq!(a.checksum(), b.checksum(), "{t}");
        }
        let hurt = a.players.iter().take(4).filter(|p| p.life < p.life_max);
        assert!(hurt.count() >= 2 || a.round.round_no > 1);
    }
}
