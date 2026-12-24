//! The fight's call-outs (FIRST ATTACK, COUNTER HIT, TECHNICAL, REVERSAL,
//! DANGER ...) as Ikemen GO's `action.zss` / `functions.zss` make them: read
//! from the [`World`] after each step, never fed back into it, so they show
//! in every match (online, replays) without being a match rule.

use rugen_sim::World;
use rugen_sim::hit::MoveContact;
use rugen_sim::team::TeamMode;

/// Life share at or below which DANGER shows, once a round.
const DANGER: f32 = 0.25;
/// A round won with this share of life or less is a CLUTCH win. (Ikemen's
/// own number was not in the BEYOND JUMP files: this one is ours.)
const CLUTCH: f32 = 0.10;

/// `StateAirGetHit_fallRecoveryOnGround` / `InAir`.
const RECOVER: [i32; 2] = [5200, 5210];
/// `StateDownedGetHit_gettingUp`.
const GETTING_UP: i32 = 5120;

/// How a fighter stood in a tick, for REVERSAL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pose {
    #[default]
    Other,
    /// In a special or hyper of its own.
    Special,
    /// Being hit, blocking or getting up.
    Hit,
}

/// What was last seen of one fighter.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    received: i32,
    recovering: bool,
    /// This tick, the last one, the one before.
    poses: [Pose; 3],
    reversal: bool,
    parry: bool,
    danger: bool,
    down: bool,
}

/// Follows a match and says which call-outs are due.
#[derive(Debug, Default)]
pub struct FightMsgs {
    round: i32,
    seen: Vec<Seen>,
    first_attack: bool,
    /// Hits of the combo each side is taking.
    combo: [i32; 2],
    leader: [Option<usize>; 2],
    wins: [usize; 2],
}

/// The praise for a combo that ended at `hits`.
fn praise(hits: i32) -> Option<&'static str> {
    Some(match hits {
        25.. => "fight.combo_25",
        20.. => "fight.combo_20",
        15.. => "fight.combo_15",
        10.. => "fight.combo_10",
        5.. => "fight.combo_5",
        3.. => "fight.combo_3",
        _ => return None,
    })
}

impl FightMsgs {
    /// Call after every step: (side, language key) of what just happened.
    pub fn observe(&mut self, w: &World) -> Vec<(usize, &'static str)> {
        let mut out = Vec::new();
        let state = w.round.round_state();
        if self.round != w.round.round_no || state < 2 {
            *self = Self {
                round: w.round.round_no,
                wins: [0, 1].map(|s| w.round.win_kinds[s].len()),
                ..Self::default()
            };
            if state < 2 {
                return out;
            }
        }
        self.seen.resize(w.players.len(), Seen::default());
        let mut combo = [0; 2];
        // the side whose fighter opened a combo this tick
        let mut opened = [false; 2];
        for (i, p) in w.players.iter().enumerate() {
            if p.helper_index != 0 || p.removed || p.team > 1 {
                continue;
            }
            let side = p.team as usize;
            let s = &mut self.seen[i];
            combo[side] = combo[side].max(p.received_hits);
            if p.received_hits > 0 && s.received == 0 {
                opened[1 - side] = true;
            }
            s.received = p.received_hits;
            if state > 2 {
                continue;
            }
            // quick recovery from a fall
            let recovering = RECOVER.contains(&p.state_no);
            if recovering && !s.recovering {
                out.push((side, "fight.technical"));
            }
            s.recovering = recovering;
            // a special straight out of a hit, a block or getting up
            let own = p.state_owner == p.data;
            let hit = p.move_type == rugen_cns::state::MoveType::H;
            let pose = if hit || p.state_no == GETTING_UP {
                Pose::Hit
            } else if own && (1000..5000).contains(&p.state_no) {
                Pose::Special
            } else {
                Pose::Other
            };
            s.poses = [pose, s.poses[0], s.poses[1]];
            let fresh = s.poses[..2].contains(&Pose::Special);
            if fresh && s.poses[2] == Pose::Hit && !s.reversal {
                s.reversal = true;
                out.push((side, "fight.reversal"));
            } else if !fresh {
                s.reversal = false;
            }
            // its ReversalDef caught an attack
            let parry = own
                && p.mctype == MoveContact::Hit
                && p.hitdef.as_ref().is_some_and(|h| h.reversal_attr != 0);
            if parry && !s.parry {
                out.push((side, "fight.parry"));
            }
            s.parry = parry;
            let life = p.life as f32 / p.life_max.max(1) as f32;
            if p.life > 0 && life <= DANGER && !s.danger {
                s.danger = true;
                out.push((side, "fight.danger"));
            }
            if !p.alive() && !s.down {
                s.down = true;
                let left = w.players.iter().enumerate().any(|(i, o)| {
                    o.helper_index == 0
                        && !o.removed
                        && o.team == p.team
                        && o.alive()
                        && !w.is_support(i)
                });
                if left && w.team_mode(side) != TeamMode::Turns {
                    out.push((side, "fight.partner_down"));
                }
            }
        }
        for side in 0..2 {
            if state == 2 && opened[side] {
                if !self.first_attack {
                    self.first_attack = true;
                    out.push((side, "fight.first_attack"));
                }
                let countered = w.players.iter().any(|p| {
                    p.helper_index == 0
                        && p.team as usize == side
                        && p.counter_hit
                        && p.mctype == MoveContact::Hit
                });
                if countered {
                    out.push((side, "fight.counter_hit"));
                }
            }
            // the combo on `side` is over: praise for the other one
            if combo[side] < self.combo[side]
                && let Some(key) = praise(self.combo[side])
            {
                out.push((1 - side, key));
            }
            self.combo[side] = combo[side];
            // a switch (not the partner of a fallen leader)
            if w.team_mode(side) == TeamMode::Tag {
                let now = w.teams.leader[side];
                if let Some(old) = self.leader[side].replace(now)
                    && old != now
                    && w.players[old].alive()
                {
                    out.push((side, "fight.partner_change"));
                }
            }
            // how the round was won
            let kinds = &w.round.win_kinds[side];
            if kinds.len() > self.wins[side] {
                let key = match kinds.last().map(String::as_str) {
                    Some("perfect") => Some("fight.win_perfect"),
                    Some("t" | "suicide") => None,
                    _ if self.clutch(w, side) => Some("fight.win_clutch"),
                    Some("h") => Some("fight.win_hyper"),
                    Some("s") => Some("fight.win_special"),
                    _ => None,
                };
                out.extend(key.map(|k| (side, k)));
            }
            self.wins[side] = kinds.len();
        }
        out
    }

    /// The side won with hardly any life left.
    fn clutch(&self, w: &World, side: usize) -> bool {
        w.side_leader(side).is_some_and(|i| {
            let p = &w.players[i];
            p.life > 0 && p.life as f32 / p.life_max.max(1) as f32 <= CLUTCH
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rugen_sim::Buttons;

    /// KFM against KFM, the fight on (None without the reference files).
    fn fight() -> Option<(World, FightMsgs)> {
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
        let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
        let mut m = FightMsgs::default();
        while w.round.round_state() != 2 || !w.players[0].ctrl {
            assert!(run(&mut w, &mut m, 1, Buttons::default()).is_empty());
        }
        Some((w, m))
    }

    fn run(w: &mut World, m: &mut FightMsgs, n: u32, p1: Buttons) -> Vec<(usize, &'static str)> {
        let mut out = Vec::new();
        for _ in 0..n {
            w.step(&[p1, Buttons::default()]);
            out.extend(m.observe(w));
        }
        out
    }

    #[test]
    fn first_attack_danger_and_the_win_show_once() {
        let Some((mut w, mut m)) = fight() else {
            return;
        };
        let walk = Buttons {
            r: true,
            ..Default::default()
        };
        let punch = Buttons {
            x: true,
            ..Default::default()
        };
        run(&mut w, &mut m, 90, walk);
        let mut got = Vec::new();
        for _ in 0..4 {
            got.extend(run(&mut w, &mut m, 3, punch));
            got.extend(run(&mut w, &mut m, 60, Buttons::default()));
        }
        assert!(w.players[1].life < w.players[1].life_max, "the punch lands");
        let count = |v: &[(usize, &str)], k: &str| v.iter().filter(|x| x.1 == k).count();
        assert_eq!(count(&got, "fight.first_attack"), 1, "{got:?}");
        assert!(got.contains(&(0, "fight.first_attack")));
        assert_eq!(count(&got, "fight.danger"), 0);
        w.players[1].life = w.players[1].life_max / 5;
        let got = run(&mut w, &mut m, 30, Buttons::default());
        assert_eq!(got, [(1, "fight.danger")]);
        // untouched, P1 wins it: PERFECT
        w.players[1].life = 0;
        let got = run(&mut w, &mut m, 600, Buttons::default());
        assert_eq!(count(&got, "fight.win_perfect"), 1, "{got:?}");
        assert!(!got.iter().any(|g| g.1 == "fight.partner_down"));
    }

    #[test]
    fn a_punched_attack_is_a_counter_hit() {
        let Some((mut w, mut m)) = fight() else {
            return;
        };
        w.players[1].received_hits = 1;
        w.players[0].counter_hit = true;
        w.players[0].mctype = MoveContact::Hit;
        let got = m.observe(&w);
        assert!(got.contains(&(0, "fight.counter_hit")), "{got:?}");
        // the same combo goes on: nothing new
        w.players[1].received_hits = 6;
        assert!(m.observe(&w).is_empty());
        w.players[1].received_hits = 0;
        assert_eq!(m.observe(&w), [(0, "fight.combo_5")]);
    }

    #[test]
    fn a_special_out_of_a_hit_is_a_reversal() {
        let Some((mut w, mut m)) = fight() else {
            return;
        };
        w.players[0].state_no = GETTING_UP;
        m.observe(&w);
        w.players[0].state_no = 1000;
        let mut got = m.observe(&w);
        got.extend(m.observe(&w));
        got.extend(m.observe(&w));
        assert_eq!(got, [(0, "fight.reversal")]);
        w.players[0].state_no = 5200;
        assert_eq!(m.observe(&w), [(0, "fight.technical")]);
    }
}
