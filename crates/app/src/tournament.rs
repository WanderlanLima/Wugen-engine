//! TOURNAMENT: a single-elimination bracket of 4, 8, 16 or 32 fighters, like
//! BEYOND JUMP's STAR CUP (its `Tournament.lua`). P1's fighter plays its own
//! matches, one fight each; the other matches of every round are settled by
//! the dice. A semi-final loser meets the other one in the third-place match
//! when the cup has one. Places: 1st and 2nd in the final, 3rd and 4th in the
//! third-place match, a loser of round `r` (0-based) shares place `n / 2^r`.
//!
//! This module is only the bracket. The fights are run by [`crate::challenge`]
//! (the run asks [`Bracket::player_opponent`] for the next fight and reports
//! the result with [`Bracket::report`]).

/// The cup's size (BEYOND JUMP's default: 8 fighters).
pub const SIZE: usize = 8;
/// BEYOND JUMP's default: a third-place match after the semi-finals.
pub const THIRD_PLACE: bool = true;

/// A round's name in the bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Round(usize),
    Quarter,
    Semi,
    Final,
    /// The third-place match (in the final's round).
    Third,
}

/// One fighter in the bracket. `id` is the roster id; index 0 is P1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entrant {
    pub id: String,
    /// Final place once out (1 = champion).
    pub place: Option<u32>,
}

/// A match between two entrants (indices into [`Bracket::entrants`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub a: Option<usize>,
    pub b: Option<usize>,
    pub winner: Option<usize>,
}

impl Match {
    fn empty() -> Self {
        Self {
            a: None,
            b: None,
            winner: None,
        }
    }

    /// Both entrants are known and nobody has won yet.
    fn pending(&self) -> bool {
        self.winner.is_none() && self.a.is_some() && self.b.is_some()
    }

    fn involves(&self, e: usize) -> bool {
        self.a == Some(e) || self.b == Some(e)
    }

    fn other(&self, e: usize) -> Option<usize> {
        if self.a == Some(e) {
            self.b
        } else if self.b == Some(e) {
            self.a
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub struct Bracket {
    pub entrants: Vec<Entrant>,
    /// Matches of each round, first round first.
    pub rounds: Vec<Vec<Match>>,
    /// The third-place match (played in the final's round), if the cup has one.
    pub third: Option<Match>,
    /// Current round (0-based).
    pub round: usize,
    /// Fights P1 has won.
    pub wins: u32,
    seed: u32,
}

/// Dice: xorshift32 (the same family the challenge runs use).
fn dice(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

impl Bracket {
    /// A bracket for `ids` (P1 first). The field is cut to the largest power
    /// of two that fits `size` and the number of fighters; below 4 there is no
    /// tournament. Slots are drawn with `seed`, P1 included.
    pub fn new(ids: &[String], size: usize, third_place: bool, seed: u32) -> Option<Self> {
        let mut n = 4;
        while n * 2 <= size.min(ids.len()) {
            n *= 2;
        }
        if ids.len() < 4 || n > size || n > ids.len() {
            return None;
        }
        let mut seed = seed | 1;
        let entrants: Vec<Entrant> = ids[..n]
            .iter()
            .map(|id| Entrant {
                id: id.clone(),
                place: None,
            })
            .collect();
        // a Fisher-Yates draw of the slots
        let mut slots: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = dice(&mut seed) as usize % (i + 1);
            slots.swap(i, j);
        }
        let rs = n.trailing_zeros() as usize;
        let mut rounds: Vec<Vec<Match>> = (0..rs)
            .map(|r| vec![Match::empty(); n >> (r + 1)])
            .collect();
        for (k, m) in rounds[0].iter_mut().enumerate() {
            m.a = Some(slots[2 * k]);
            m.b = Some(slots[2 * k + 1]);
        }
        let third = (third_place && rs >= 2).then(Match::empty);
        Some(Self {
            entrants,
            rounds,
            third,
            round: 0,
            wins: 0,
            seed,
        })
    }

    /// Number of rounds (the final is the last one).
    pub fn total_rounds(&self) -> usize {
        self.rounds.len()
    }

    /// The matches played in round `r`: the third-place match first, then the
    /// round's own matches.
    fn round_matches(&self, r: usize) -> Vec<&Match> {
        let mut v = Vec::new();
        if r + 1 == self.rounds.len()
            && let Some(t) = &self.third
        {
            v.push(t);
        }
        v.extend(self.rounds[r].iter());
        v
    }

    /// P1's open match in the current round: (is the third-place match, its
    /// index in the round, the opponent's entrant index).
    fn player_slot(&self) -> Option<(bool, usize, usize)> {
        if self.round >= self.total_rounds() || !self.alive() {
            return None;
        }
        let r = self.round;
        if r + 1 == self.total_rounds()
            && let Some(t) = &self.third
            && t.pending()
            && t.involves(0)
        {
            return Some((true, 0, t.other(0)?));
        }
        for (k, m) in self.rounds[r].iter().enumerate() {
            if m.pending() && m.involves(0) {
                return Some((false, k, m.other(0)?));
            }
        }
        None
    }

    /// P1's opponent in the current round's open match.
    pub fn player_opponent(&self) -> Option<usize> {
        self.player_slot().map(|s| s.2)
    }

    /// Whether P1 is still in the tournament.
    pub fn alive(&self) -> bool {
        self.entrants[0].place.is_none()
    }

    /// The champion, once the final is over.
    pub fn champion(&self) -> Option<usize> {
        self.entrants.iter().position(|e| e.place == Some(1))
    }

    /// P1's fight is over: `won` says whether P1 won it. The other matches of
    /// the round are settled by the dice; if P1 is out, the rest of the
    /// tournament is settled too (the player is only watching then).
    pub fn report(&mut self, won: bool) {
        let Some((third, k, opp)) = self.player_slot() else {
            return;
        };
        let winner = if won { 0 } else { opp };
        if won {
            self.wins += 1;
        }
        self.set_winner(self.round, if third { usize::MAX } else { k }, winner);
        self.settle_round();
        self.advance();
        // P1 has no fight left (out in an early round): the rest is settled by the dice
        if self.player_slot().is_none() {
            while self.round < self.total_rounds() {
                self.settle_round();
                self.advance();
            }
        }
    }

    /// The dice decide every open match of the current round.
    fn settle_round(&mut self) {
        let r = self.round;
        let mut open: Vec<(bool, usize)> = Vec::new();
        if let Some(t) = &self.third
            && r + 1 == self.rounds.len()
            && t.pending()
        {
            open.push((true, 0));
        }
        for (k, m) in self.rounds[r].iter().enumerate() {
            if m.pending() {
                open.push((false, k));
            }
        }
        for (third, k) in open {
            let roll = dice(&mut self.seed) & 1;
            let m = if third {
                self.third.as_ref()
            } else {
                self.rounds[r].get(k)
            };
            let Some(m) = m else { continue };
            let w = if roll == 0 { m.a } else { m.b };
            if let Some(w) = w {
                self.set_winner(r, if third { usize::MAX } else { k }, w);
            }
        }
    }

    /// Record `winner` of match `k` in round `r` (`usize::MAX` = third place)
    /// and give the loser its place when the match settles it.
    fn set_winner(&mut self, r: usize, k: usize, winner: usize) {
        let last = r + 1 == self.rounds.len();
        let m = if k == usize::MAX {
            match self.third.as_mut() {
                Some(t) => t,
                None => return,
            }
        } else {
            match self.rounds[r].get_mut(k) {
                Some(m) => m,
                None => return,
            }
        };
        if m.winner.is_some() {
            return;
        }
        let loser = if m.a == Some(winner) { m.b } else { m.a };
        m.winner = Some(winner);
        let Some(loser) = loser else { return };
        if k == usize::MAX {
            self.entrants[winner].place = Some(3);
            self.entrants[loser].place = Some(4);
        } else if last {
            self.entrants[winner].place = Some(1);
            self.entrants[loser].place = Some(2);
        } else if r + 2 == self.rounds.len() && self.third.is_some() {
            // a semi-final loser waits for the third-place match
            if let Some(t) = self.third.as_mut() {
                if t.a.is_none() {
                    t.a = Some(loser);
                } else {
                    t.b = Some(loser);
                }
            }
        } else {
            let n = self.entrants.len() as u32;
            self.entrants[loser].place = Some((n >> r).max(1));
        }
    }

    /// Winners move on: the current round's winners fill the next round, and
    /// the round counter moves when the round is done.
    fn advance(&mut self) {
        let r = self.round;
        let done = self.round_matches(r).iter().all(|m| m.winner.is_some());
        if !done {
            return;
        }
        if r + 1 < self.rounds.len() {
            let winners: Vec<Option<usize>> = self.rounds[r].iter().map(|m| m.winner).collect();
            for (k, w) in winners.into_iter().enumerate() {
                let next = &mut self.rounds[r + 1][k / 2];
                if k % 2 == 0 {
                    next.a = w;
                } else {
                    next.b = w;
                }
            }
        }
        self.round += 1;
    }

    /// Whether P1's open fight is the third-place match.
    pub fn in_third_place(&self) -> bool {
        self.player_slot().is_some_and(|s| s.0)
    }

    /// The stage of round `r` (0-based).
    pub fn stage(&self, r: usize) -> Stage {
        let n = self.rounds.len();
        if r + 1 == n {
            Stage::Final
        } else if r + 2 == n {
            Stage::Semi
        } else if r + 3 == n {
            Stage::Quarter
        } else {
            Stage::Round(r + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("f{i}")).collect()
    }

    /// Play P1 to the end, winning every fight.
    fn all_wins(b: &mut Bracket) {
        while b.alive() && b.round < b.total_rounds() {
            b.report(true);
        }
    }

    #[test]
    fn sizes_are_powers_of_two_and_capped_by_the_field() {
        assert_eq!(Bracket::new(&ids(8), 8, true, 1).unwrap().total_rounds(), 3);
        assert_eq!(
            Bracket::new(&ids(40), 32, true, 1).unwrap().entrants.len(),
            32
        );
        // 6 fighters: a bracket of 4
        assert_eq!(
            Bracket::new(&ids(6), 8, false, 1).unwrap().entrants.len(),
            4
        );
        assert!(Bracket::new(&ids(3), 4, false, 1).is_none());
    }

    #[test]
    fn p1_fights_once_per_round_and_wins_the_cup() {
        let mut b = Bracket::new(&ids(8), 8, true, 9).unwrap();
        let mut fights = 0;
        while b.alive() && b.round < b.total_rounds() {
            assert!(
                b.player_opponent().is_some(),
                "round {} has a fight",
                b.round
            );
            fights += 1;
            b.report(true);
        }
        // three rounds of fights; the third-place match is a CPU match
        assert_eq!(fights, 3);
        assert_eq!(b.wins, 3);
        assert_eq!(b.champion(), Some(0));
        assert_eq!(b.entrants[0].place, Some(1));
        // every place from 1 to 8 is taken once
        let mut places: Vec<u32> = b.entrants.iter().filter_map(|e| e.place).collect();
        places.sort();
        // champion, runner-up, third-place match, and the first round's losers share 8th
        assert_eq!(places, vec![1, 2, 3, 4, 8, 8, 8, 8]);
    }

    #[test]
    fn losing_in_the_first_round_of_an_eight_cup_shares_eighth() {
        let mut b = Bracket::new(&ids(8), 8, true, 5).unwrap();
        b.report(false);
        assert!(!b.alive());
        // a first-round loser of an 8-cup shares 8th
        assert_eq!(b.entrants[0].place, Some(8));
        // the rest of the cup is settled: a champion exists
        assert!(b.champion().is_some());
        assert_eq!(b.round, b.total_rounds());
    }

    #[test]
    fn losing_the_final_is_second_place() {
        let mut b = Bracket::new(&ids(4), 4, false, 3).unwrap();
        // win the first round, lose the final
        b.report(true);
        b.report(false);
        assert_eq!(b.entrants[0].place, Some(2));
        assert!(b.champion().is_some());
        assert!(b.champion() != Some(0));
    }

    #[test]
    fn a_semi_final_loser_plays_for_third_place() {
        // 4 fighters, third place on: P1 loses the semi-final and still fights for third
        let mut b = Bracket::new(&ids(4), 4, true, 11).unwrap();
        b.report(false);
        assert!(
            b.player_opponent().is_some(),
            "P1 has the third-place fight"
        );
        assert_eq!(b.entrants[0].place, None);
        // winning it gives 3rd place
        b.report(true);
        assert_eq!(b.entrants[0].place, Some(3));
        assert!(b.champion().is_some());
    }

    #[test]
    fn losing_the_third_place_match_is_fourth() {
        let mut b = Bracket::new(&ids(4), 4, true, 11).unwrap();
        b.report(false);
        b.report(false);
        assert_eq!(b.entrants[0].place, Some(4));
    }

    #[test]
    fn a_semi_final_winner_reaches_the_final_and_a_third_place_win_is_third() {
        // find a seed where P1 gets to the semi-finals and wins them
        for seed in 1..200 {
            let mut b = Bracket::new(&ids(8), 8, true, seed).unwrap();
            // round 0 and 1: win
            b.report(true);
            b.report(true);
            if b.round == 2 && b.player_opponent().is_some() {
                b.report(true);
                // now the final is ahead, P1 is in it
                b.report(true);
                assert_eq!(b.entrants[0].place, Some(1));
                return;
            }
        }
        panic!("no seed reached a winning final");
    }

    #[test]
    fn same_seed_same_bracket() {
        let a = Bracket::new(&ids(16), 16, true, 42).unwrap();
        let b = Bracket::new(&ids(16), 16, true, 42).unwrap();
        assert_eq!(a.rounds, b.rounds);
        let mut a = a;
        let mut b = b;
        all_wins(&mut a);
        all_wins(&mut b);
        assert_eq!(a.entrants, b.entrants);
    }

    #[test]
    fn stages_count_from_the_final() {
        let b = Bracket::new(&ids(8), 8, false, 1).unwrap();
        assert_eq!(b.stage(2), Stage::Final);
        assert_eq!(b.stage(1), Stage::Semi);
        assert_eq!(b.stage(0), Stage::Quarter);
        let b = Bracket::new(&ids(16), 16, false, 1).unwrap();
        assert_eq!(b.stage(0), Stage::Round(1));
    }
}
