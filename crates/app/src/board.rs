//! The score board over the end of a fight (the idea and the numbers are
//! Stardust Edge's, by Nighter): what each side did is worth up to 100
//! points and a rank from D to SS, the loser's by the same rows. A theme's
//! `ui/hud.toml` draws it ([`crate::hud`], `board`); it only looks at the
//! fight.

use rugen_sim::World;
use rugen_sim::player::MoveType;
use rugen_sim::stun::Announce;
use serde_json::{Value, json};

use crate::lang::t;

/// Points a row is worth at most: life left, damage, best combo, time, bonus.
const MOST: [f32; 5] = [20.0, 35.0, 20.0, 10.0, 15.0];
/// Life left of a round on average, and hits, for all points.
const LIFE: f32 = 0.8;
const COMBO: f32 = 20.0;
/// Seconds a round: the winner's best, and what the loser holds out at best.
const FAST: f32 = 20.0;
const SLOW: f32 = 99.0;
const RANKS: [(i32, &str); 6] = [
    (90, "SS"),
    (80, "S"),
    (65, "A"),
    (50, "B"),
    (35, "C"),
    (0, "D"),
];
/// Points and words of the bonuses, the best first.
const BONUS: [(f32, &str); 4] = [
    (15.0, "result.board_perfect"),
    (12.0, "result.board_super"),
    (10.0, "result.board_clutch"),
    (5.0, "result.board_first"),
];
const PERFECT: usize = 0;
const SUPER: usize = 1;
const CLUTCH: usize = 2;
const FIRST: usize = 3;

/// Ticks: the win pose alone, sliding in, the first row, from row to row, a
/// row filling up, the total, the rank coming down and landing.
const DELAY: i32 = 30;
const SLIDE: f32 = 14.0;
const ROWS: i32 = 12;
const STEP: i32 = 6;
const FILL: f32 = 14.0;
const TOTAL: i32 = 44;
const STAMP: i32 = 62;
pub const LAND: i32 = 70;
/// Members of a side with a colour of their own.
const MEMBERS: usize = 4;

/// What one fighter did in the match.
#[derive(Clone, Debug, Default)]
struct Tally {
    side: usize,
    name: String,
    /// It fought in the running round.
    on: bool,
    last: i32,
    max: i32,
    /// Shares of life left, summed up, in so many rounds.
    life: f32,
    rounds: i32,
    damage: i32,
    combo: i32,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    who: Vec<Tally>,
    /// Life there was to take from the other side.
    full: [i32; 2],
    bonus: [[bool; 4]; 2],
    ticks: i32,
    rounds: i32,
    round: i32,
    closed: bool,
    hit: bool,
    winner: Option<usize>,
    /// Ticks since the match was decided and the winner poses.
    age: i32,
}

/// One side's score.
#[derive(Clone, Debug, PartialEq)]
struct Score {
    life: f32,
    damage: i32,
    combo: i32,
    bonus: Option<usize>,
    /// How much of each row's points, 0..1.
    part: [f32; 5],
    total: i32,
    rank: &'static str,
}

impl Board {
    /// Look at the world after a step of the fight.
    pub fn observe(&mut self, w: &World) {
        let r = &w.round;
        if r.round_no != self.round {
            (self.round, self.closed) = (r.round_no, false);
            for t in &mut self.who {
                t.on = false;
            }
        }
        let state = r.round_state();
        if state >= 2 && !self.closed {
            self.ticks += i32::from(state == 2);
            self.watch(w);
            if r.wins_counted {
                self.close(w);
            }
        }
        let won = (0..2).any(|s| r.wins[s] >= w.wins_needed(s));
        if self.closed && (won || r.match_over) && state == 4 {
            self.age += 1;
        }
    }

    fn watch(&mut self, w: &World) {
        self.who
            .resize(w.players.len().max(self.who.len()), Tally::default());
        for (i, p) in w.players.iter().enumerate() {
            let side = p.team as usize;
            if p.helper_index != 0 || p.removed || p.standby || side > 1 {
                continue;
            }
            if !self.who[i].on {
                let me = &mut self.who[i];
                me.on = true;
                (me.side, me.last, me.max) = (side, p.life, p.life_max);
                me.name = crate::panel::fight_name(&w.data[p.data]).to_uppercase();
                self.full[1 - side] += p.life.max(1);
            }
            let lost = self.who[i].last - p.life;
            (self.who[i].last, self.who[i].max) = (p.life, p.life_max);
            // whose blow it is; life that burns by itself is nobody's
            let by = w.players.iter().position(|o| o.id == p.ghv.playerid);
            let by = by.map(|k| match w.players[k].helper_index {
                0 => k,
                _ => w.players[k].root,
            });
            let Some(by) = by.filter(|&k| k < self.who.len() && w.players[k].team != p.team) else {
                continue;
            };
            if p.move_type == MoveType::H || !p.alive() {
                self.who[by].damage += lost.max(0);
                self.who[by].combo = self.who[by].combo.max(p.received_hits);
                if lost > 0 && !self.hit {
                    self.hit = true;
                    self.bonus[w.players[by].team as usize][FIRST] = true;
                }
            }
        }
    }

    fn close(&mut self, w: &World) {
        self.closed = true;
        self.rounds += 1;
        for t in self.who.iter_mut().filter(|t| t.on) {
            t.life += (t.last.max(0) as f32 / t.max.max(1) as f32).min(1.0);
            t.rounds += 1;
        }
        let side = w.round.win_team;
        self.winner = usize::try_from(side).ok().filter(|s| *s < 2);
        let Some(s) = self.winner else { return };
        let kind = w.round.win_kinds[s].last().map_or("", String::as_str);
        self.bonus[s][PERFECT] |= kind == "perfect";
        self.bonus[s][SUPER] |= kind == "h";
        self.bonus[s][CLUTCH] |= w.side_leader(s).is_some_and(|i| {
            let p = &w.players[i];
            p.alive() && p.life * 10 <= p.life_max
        });
    }

    fn score(&self, side: usize) -> Score {
        let mine = || self.who.iter().filter(|t| t.side == side && t.rounds > 0);
        let rounds: i32 = mine().map(|t| t.rounds).sum();
        let life = mine().map(|t| t.life).sum::<f32>() / rounds.max(1) as f32;
        let damage = mine().map(|t| t.damage).sum();
        let combo = mine().map(|t| t.combo).max().unwrap_or(0);
        let secs = self.ticks as f32 / 60.0 / self.rounds.max(1) as f32;
        let long = ((secs - FAST) / (SLOW - FAST)).clamp(0.0, 1.0);
        let lost = self.winner.is_some_and(|s| s != side);
        let got = self.bonus[side];
        let points: f32 = (0..4).filter(|&k| got[k]).map(|k| BONUS[k].0).sum();
        let part = [
            life / LIFE,
            damage as f32 / self.full[side].max(1) as f32,
            combo as f32 / COMBO,
            if lost { long } else { 1.0 - long },
            points / MOST[4],
        ]
        .map(|v| v.clamp(0.0, 1.0));
        let total: f32 = part.iter().zip(MOST).map(|(p, m)| p * m).sum();
        let total = libm::roundf(total) as i32;
        let rank = RANKS.iter().find(|(from, _)| total >= *from);
        Score {
            life,
            damage,
            combo,
            bonus: (0..4).find(|&k| got[k]),
            part,
            total,
            rank: rank.map_or("D", |r| r.1),
        }
    }

    /// Ticks the board has been up (0: it is not).
    pub fn up(&self) -> i32 {
        (self.age - DELAY).max(0)
    }

    /// For the HUD screen: `null` while it is not up. `k` 0..1 how far it is
    /// in, `p1` / `p2`: `x` (slides), `name`, `won draw`, `r0`..`r4` `{text
    /// shown w0..w3 x0..x3}` (percent, a colour per member), `total`, `rank`
    /// and how it lands (`stamp stamp_in two` and one of `gold own white
    /// dim`), `team`, `who[] {name c0..c3}`.
    pub fn data(&self) -> Value {
        let t = self.up();
        if t <= 0 {
            return Value::Null;
        }
        let k = (t as f32 / SLIDE).min(1.0);
        let k = 1.0 - (1.0 - k) * (1.0 - k);
        json!({
            "on": true,
            "k": k,
            "p1": self.side_data(0, t, -560.0 * (1.0 - k)),
            "p2": self.side_data(1, t, 780.0 + 560.0 * (1.0 - k)),
        })
    }

    fn side_data(&self, side: usize, now: i32, x: f32) -> Value {
        let s = self.score(side);
        let who: Vec<&Tally> = self
            .who
            .iter()
            .filter(|t| t.side == side && t.rounds > 0)
            .take(MEMBERS)
            .collect();
        let part = |from: i32, len: f32| ((now - from) as f32 / len).clamp(0.0, 1.0);
        let secs = self.ticks / 60;
        let row = |n: usize| {
            let e = part(ROWS + n as i32 * STEP, FILL);
            let e = 1.0 - (1.0 - e) * (1.0 - e);
            let count = |v: f32| libm::roundf(v * e) as i32;
            let text = match n {
                0 => format!("{}%", count(s.life * 100.0)),
                1 => count(s.damage as f32).to_string(),
                2 => count(s.combo as f32).to_string(),
                3 => {
                    let n = count(secs as f32);
                    format!("{}:{:02}", n / 60, n % 60)
                }
                _ => s.bonus.map_or("-", |b| t(BONUS[b].1)).to_string(),
            };
            // life and damage in the colours of who kept and dealt it
            let share: Vec<f32> = match n {
                0 => who.iter().map(|t| t.life).collect(),
                1 => who.iter().map(|t| t.damage as f32).collect(),
                _ => vec![1.0],
            };
            let sum: f32 = share.iter().sum();
            let mut out = json!({ "text": text, "shown": e });
            let mut at = 0.0;
            for m in 0..MEMBERS {
                let w = match share.get(m) {
                    Some(v) if sum > 0.0 => s.part[n] * e * 100.0 * v / sum,
                    _ => 0.0,
                };
                out[format!("w{m}")] = json!(w);
                out[format!("x{m}")] = json!(at);
                out[format!("on{m}")] = json!(w > 0.2);
                at += w;
            }
            out
        };
        let e = part(STAMP, (LAND - STAMP) as f32);
        let counted = part(TOTAL, FILL);
        let names: Vec<&str> = who.iter().map(|t| t.name.as_str()).collect();
        let team = who.len() > 1;
        json!({
            "x": x,
            "name": names.join(" + "),
            "won": self.winner == Some(side),
            "draw": self.winner.is_none(),
            "r0": row(0), "r1": row(1), "r2": row(2), "r3": row(3), "r4": row(4),
            "total": libm::roundf(s.total as f32 * (1.0 - (1.0 - counted) * (1.0 - counted))) as i32,
            "total_in": counted.min(0.2) * 5.0,
            "rank": s.rank,
            "two": s.rank.len() > 1,
            "one": s.rank.len() == 1,
            "gold": s.total >= 80,
            "own": (65..80).contains(&s.total),
            "white": (35..65).contains(&s.total),
            "dim": s.total < 35,
            "stamp": 1.0 + 1.8 * (1.0 - e * e),
            "stamp_in": e,
            "team": team,
            "alone": !team,
            "who": if team {
                who.iter().enumerate().map(|(k, t)| json!({
                    "name": t.name, "c0": k == 0, "c1": k == 1, "c2": k == 2, "c3": k == 3,
                })).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
        })
    }

    /// The rank of the better side lands in this tick.
    pub fn lands(&self) -> bool {
        self.up() == LAND
    }

    /// (the sound of it)
    pub const SOUND: Announce = Announce::GaugeReady;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fought(life: [f32; 2], damage: [i32; 2], combo: [i32; 2]) -> Board {
        let who = (0..2)
            .map(|side| Tally {
                side,
                life: life[side],
                rounds: 1,
                damage: damage[side],
                combo: combo[side],
                ..Default::default()
            })
            .collect();
        Board {
            who,
            full: [1000, 1000],
            ticks: 20 * 60,
            rounds: 1,
            closed: true,
            winner: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn a_perfect_round_is_ss_and_doing_nothing_is_d() {
        let mut b = fought([1.0, 0.0], [1000, 0], [20, 0]);
        b.bonus[0][PERFECT] = true;
        let (a, z) = (b.score(0), b.score(1));
        assert_eq!((a.total, a.rank), (100, "SS"));
        assert_eq!((z.total, z.rank), (0, "D"));
    }

    #[test]
    fn the_loser_can_score_too() {
        let mut b = fought([0.1, 0.0], [1000, 900], [4, 18]);
        b.ticks = 99 * 60;
        let (a, z) = (b.score(0), b.score(1));
        assert!(z.total > a.total, "{a:?} {z:?}");
        assert_eq!(z.part[3], 1.0, "it held out long");
    }

    #[test]
    fn it_comes_up_after_the_pose_and_the_rank_lands() {
        let mut b = fought([1.0, 0.0], [1000, 0], [20, 0]);
        assert!(b.data().is_null());
        b.age = DELAY + 1;
        assert_eq!(b.data()["p1"]["stamp_in"], 0.0);
        b.age = DELAY + LAND;
        assert!(b.lands());
        let d = b.data();
        assert_eq!(d["p1"]["stamp"], 1.0);
        assert_eq!(d["p1"]["r1"]["text"], "1000");
        assert_eq!(d["p1"]["r1"]["w0"], 100.0);
    }

    #[test]
    fn a_team_shares_the_bar() {
        let mut b = fought([1.0, 0.0], [750, 0], [5, 0]);
        b.who.push(Tally {
            damage: 250,
            life: 1.0,
            rounds: 1,
            ..Default::default()
        });
        b.age = DELAY + 200;
        let r = &b.data()["p1"]["r1"];
        assert_eq!((&r["w0"], &r["w1"]), (&json!(75.0), &json!(25.0)));
        assert_eq!(r["x1"], 75.0);
    }
}
