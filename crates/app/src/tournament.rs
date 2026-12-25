//! TOURNAMENT: a single-elimination bracket of 4, 8, 16 or 32 fighters, like
//! BEYOND JUMP's STAR CUP (its `Tournament.lua`). P1's fighter plays its own
//! matches, one fight each; the other matches of every round are settled by
//! the dice. A semi-final loser meets the other one in the third-place match
//! when the cup has one. Places: 1st and 2nd in the final, 3rd and 4th in the
//! third-place match, a loser of round `r` (0-based) shares place `n / 2^r`.
//!
//! A match is best of [`WINS`] fights for P1 (BEYOND JUMP's `wins`); the CPU
//! matches are settled by a draw weighted by each fighter's power, or a coin
//! toss when the power is unknown.
//!
//! This module is only the bracket. The fights are run by [`crate::challenge`]
//! (the run asks [`Bracket::player_opponent`] for the next fight and reports
//! the result with [`Bracket::report`]).

use serde::{Deserialize, Serialize};

/// Fights a match takes to win (BEYOND JUMP's default: 2).
pub const WINS: u32 = 2;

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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entrant {
    pub id: String,
    /// Final place once out (1 = champion).
    pub place: Option<u32>,
    /// Balance strength (`power_score`); 0 when unknown.
    pub power: f32,
}

/// A match between two entrants (indices into [`Bracket::entrants`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub a: Option<usize>,
    pub b: Option<usize>,
    pub winner: Option<usize>,
    /// Fights won in this match, by side (P1's fights only count for P1's side).
    pub a_wins: u32,
    pub b_wins: u32,
}

impl Match {
    fn empty() -> Self {
        Self {
            a: None,
            b: None,
            winner: None,
            a_wins: 0,
            b_wins: 0,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Fights a match takes to win.
    pub to_win: u32,
    /// The CPU matches wait for [`Bracket::report_cpu`] (watched) or
    /// [`Bracket::settle_quick`] (the dice) instead of being settled the
    /// moment P1's match is (the cup screen's choice).
    pub defer: bool,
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
                power: 0.0,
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
            to_win: WINS,
            defer: false,
            seed,
        })
    }

    /// The CPU matches wait for the cup screen (see [`Bracket::defer`]).
    pub fn with_defer(mut self, defer: bool) -> Self {
        self.defer = defer;
        self
    }

    /// Fights a match takes to win (at least one).
    pub fn with_wins(mut self, n: u32) -> Self {
        self.to_win = n.max(1);
        self
    }

    /// Each entrant's balance strength, in the order of the ids given to `new`.
    pub fn with_powers(mut self, powers: &[f32]) -> Self {
        for (e, p) in self.entrants.iter_mut().zip(powers) {
            e.power = p.max(0.0);
        }
        self
    }

    /// The strongest apart: the two best can only meet in the final, the four
    /// best in the semi-finals... (equals keep the dice's order).
    pub fn with_seeding(mut self) -> Self {
        let drawn = self.rounds[0].iter().flat_map(|m| [m.a, m.b]);
        let mut rank: Vec<usize> = drawn.flatten().collect();
        rank.sort_by(|&x, &y| self.entrants[y].power.total_cmp(&self.entrants[x].power));
        // places by rank: 1 | 1 2 | 1 4 2 3 | 1 8 4 5 2 7 3 6 ...
        let mut order = vec![0];
        while order.len() < rank.len() {
            let last = order.len() * 2 - 1;
            order = order.into_iter().flat_map(|s| [s, last - s]).collect();
        }
        for (m, pair) in self.rounds[0].iter_mut().zip(order.chunks(2)) {
            m.a = Some(rank[pair[0]]);
            m.b = Some(rank[pair[1]]);
        }
        self
    }

    /// Nothing was fought yet.
    pub fn untouched(&self) -> bool {
        let new = |m: &Match| m.winner.is_none() && m.a_wins + m.b_wins == 0;
        self.round == 0 && self.rounds[0].iter().all(new)
    }

    /// The same field, drawn again.
    pub fn redrawn(&self, seed: u32) -> Option<Self> {
        let ids: Vec<String> = self.entrants.iter().map(|e| e.id.clone()).collect();
        let powers: Vec<f32> = self.entrants.iter().map(|e| e.power).collect();
        let b = Self::new(&ids, ids.len(), self.third.is_some(), seed)?;
        Some(
            b.with_powers(&powers)
                .with_wins(self.to_win)
                .with_defer(self.defer),
        )
    }

    /// A bracket read from a file holds together: its rounds halve, and every
    /// side and winner is an entrant.
    pub fn sound(&self) -> bool {
        let n = self.entrants.len();
        let halves = |(r, round): (usize, &Vec<Match>)| round.len() == n >> (r + 1);
        let known = |e: Option<usize>| e.is_none_or(|e| e < n);
        let fits = |m: &Match| {
            known(m.a) && known(m.b) && (m.winner.is_none() || m.winner == m.a || m.winner == m.b)
        };
        (4..=32).contains(&n)
            && n.is_power_of_two()
            && self.rounds.len() == n.trailing_zeros() as usize
            && self.rounds.iter().enumerate().all(halves)
            && self.rounds.iter().flatten().chain(&self.third).all(fits)
            && self.round <= self.rounds.len()
            && self.to_win > 0
            && self.seed != 0
    }

    /// P1's next match, or the watched one, is the final itself.
    pub fn at_final(&self, third: bool) -> bool {
        self.round + 1 == self.total_rounds() && !third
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
        if won {
            self.wins += 1;
        }
        let to_win = self.to_win;
        let Some(m) = self.slot_mut(third, k) else {
            return;
        };
        // P1 is entrant 0: its side is `a` or `b` of the match
        let (mine, theirs) = if m.a == Some(0) {
            (&mut m.a_wins, &mut m.b_wins)
        } else {
            (&mut m.b_wins, &mut m.a_wins)
        };
        if won {
            *mine += 1;
        } else {
            *theirs += 1;
        }
        if *mine < to_win && *theirs < to_win {
            // the match goes on: the same opponent, another fight
            return;
        }
        let winner = if *mine >= to_win { 0 } else { opp };
        self.set_winner(self.round, if third { usize::MAX } else { k }, winner);
        if self.defer {
            // the other matches wait: watched or settled by the dice
            self.advance();
            return;
        }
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

    /// The cup is over: every round has its winners.
    pub fn finished(&self) -> bool {
        self.round >= self.total_rounds()
    }

    /// The next CPU match of the current round still to settle, once P1 has
    /// no open match in it: (is the third-place match, its index, a, b).
    pub fn cpu_next(&self) -> Option<(bool, usize, usize, usize)> {
        if self.finished() || self.player_slot().is_some() {
            return None;
        }
        let r = self.round;
        if r + 1 == self.total_rounds()
            && let Some(t) = &self.third
            && t.pending()
        {
            return Some((true, 0, t.a?, t.b?));
        }
        self.rounds[r]
            .iter()
            .enumerate()
            .find(|(_, m)| m.pending())
            .and_then(|(k, m)| Some((false, k, m.a?, m.b?)))
    }

    /// A watched CPU match is over: `a_won` says which side won it.
    pub fn report_cpu(&mut self, third: bool, k: usize, a_won: bool) {
        let m = if third {
            self.third.as_ref()
        } else {
            self.rounds.get(self.round).and_then(|r| r.get(k))
        };
        let Some((a, b)) = m.filter(|m| m.pending()).and_then(|m| Some((m.a?, m.b?))) else {
            return;
        };
        let w = if a_won { a } else { b };
        self.set_winner(self.round, if third { usize::MAX } else { k }, w);
        self.advance();
    }

    /// SKIP: the dice settle the rest of the current round, and with P1 out
    /// the rest of the cup. Nothing while P1 still has a fight this round.
    pub fn settle_quick(&mut self) {
        if self.finished() || self.player_slot().is_some() {
            return;
        }
        self.settle_round();
        self.advance();
        if !self.alive() {
            while !self.finished() {
                self.settle_round();
                self.advance();
            }
        }
    }

    /// The open match of the current round: the third-place match or round
    /// match `k`.
    fn slot_mut(&mut self, third: bool, k: usize) -> Option<&mut Match> {
        if third {
            self.third.as_mut()
        } else {
            let r = self.round;
            self.rounds[r].get_mut(k)
        }
    }

    /// Who wins a CPU match between `a` and `b`: a draw weighted by power
    /// (`a` wins with `pa / (pa + pb)`), or a coin toss when neither is known.
    fn cpu_winner(&mut self, a: usize, b: usize) -> usize {
        let r = dice(&mut self.seed);
        let pa = self.entrants[a].power;
        let pb = self.entrants[b].power;
        if pa + pb > 0.0 {
            let x = r as f32 / u32::MAX as f32;
            if x < pa / (pa + pb) { a } else { b }
        } else if r & 1 == 0 {
            a
        } else {
            b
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
            let m = if third {
                self.third.as_ref()
            } else {
                self.rounds[r].get(k)
            };
            let Some((a, b)) = m.and_then(|m| Some((m.a?, m.b?))) else {
                continue;
            };
            let w = self.cpu_winner(a, b);
            self.set_winner(r, if third { usize::MAX } else { k }, w);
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

    /// The settled matches of round `r` as (a, b, winner) entrant indices,
    /// the third-place match first when it is in that round.
    pub fn results(&self, r: usize) -> Vec<(usize, usize, usize)> {
        self.round_matches(r)
            .into_iter()
            .filter_map(|m| Some((m.a?, m.b?, m.winner?)))
            .collect()
    }

    /// A bracket run somewhere else (an online room's, by the server) as it
    /// stands: its entrants (P1 first when P1 is in it), the matches with
    /// their winners, no third-place match. The round is the first one with
    /// a match still open; places follow from the losses (the final's loser
    /// 2nd, a semi-final loser 4th like a cup without third place).
    pub fn from_parts(entrants: Vec<Entrant>, rounds: Vec<Vec<Match>>, to_win: u32) -> Self {
        let mut b = Self {
            entrants,
            round: rounds
                .iter()
                .position(|r| r.iter().any(|m| m.winner.is_none()))
                .unwrap_or(rounds.len()),
            rounds,
            third: None,
            wins: 0,
            to_win: to_win.max(1),
            defer: false,
            seed: 1,
        };
        let n = b.rounds.len();
        let field = 1u32 << n.min(31);
        for e in &mut b.entrants {
            e.place = None;
        }
        for (r, round) in b.rounds.iter().enumerate() {
            for m in round {
                let Some(w) = m.winner else { continue };
                let loser = if m.a == Some(w) { m.b } else { m.a };
                if let Some(l) = loser.and_then(|l| b.entrants.get_mut(l)) {
                    l.place = Some(if r + 1 == n { 2 } else { (field >> r).max(1) });
                }
                if r + 1 == n
                    && let Some(e) = b.entrants.get_mut(w)
                {
                    e.place = Some(1);
                }
            }
        }
        b
    }

    /// The entrants placed 1st to 4th, in order (`None` where nobody took
    /// that place, e.g. the third-place match of a cup without one).
    pub fn podium(&self) -> [Option<usize>; 4] {
        std::array::from_fn(|i| {
            self.entrants
                .iter()
                .position(|e| e.place == Some(i as u32 + 1))
        })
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

    /// Seeding keeps the two strongest apart until the final, whatever the
    /// draw; a new draw keeps the field.
    #[test]
    fn the_strongest_meet_last() {
        for seed in 1..20 {
            let ids: Vec<String> = (0..16).map(|i| format!("f{i}")).collect();
            let powers: Vec<f32> = (0..16).map(|i| i as f32).collect();
            let b = Bracket::new(&ids, 16, true, seed).unwrap();
            let b = b.with_powers(&powers).with_seeding();
            let at = |e: usize| b.rounds[0].iter().position(|m| m.involves(e)).unwrap();
            assert_ne!(at(15) / 4, at(14) / 4, "halves");
            let mut quarters: Vec<usize> = (12..16).map(|e| at(e) / 2).collect();
            quarters.sort_unstable();
            assert_eq!(quarters, [0, 1, 2, 3]);
            let mut all: Vec<_> = b.rounds[0].iter().flat_map(|m| [m.a, m.b]).collect();
            all.sort_unstable();
            assert_eq!(all, (0..16).map(Some).collect::<Vec<_>>());
            assert!(b.untouched());
            let mut again = b.redrawn(seed + 7).unwrap();
            assert_eq!(again.entrants, b.entrants);
            again.report(true);
            assert!(!again.untouched());
        }
    }

    #[test]
    fn a_bracket_from_parts_places_the_losers() {
        let m = |a: usize, b: Option<usize>, w: Option<usize>| Match {
            a: Some(a),
            b,
            winner: w,
            a_wins: 0,
            b_wins: 0,
        };
        let entrants = (0..4)
            .map(|i| Entrant {
                id: i.to_string(),
                place: None,
                power: 0.0,
            })
            .collect();
        // 3 got a bye; 0 beat 1; the final 0 v 3 is still open
        let rounds = vec![
            vec![m(0, Some(1), Some(0)), m(3, None, Some(3))],
            vec![m(0, Some(3), None)],
        ];
        let b = Bracket::from_parts(entrants, rounds.clone(), 2);
        assert_eq!(b.round, 1);
        assert_eq!(b.player_opponent(), Some(3));
        assert_eq!(b.entrants[1].place, Some(4));
        assert!(!b.finished());
        let mut done = rounds;
        done[1][0].winner = Some(3);
        let b = Bracket::from_parts(b.entrants.clone(), done, 2);
        assert!(b.finished());
        assert_eq!(b.champion(), Some(3));
        assert_eq!(b.entrants[0].place, Some(2));
    }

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
        let mut b = Bracket::new(&ids(8), 8, true, 9).unwrap().with_wins(1);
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
        let mut b = Bracket::new(&ids(8), 8, true, 5).unwrap().with_wins(1);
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
        let mut b = Bracket::new(&ids(4), 4, false, 3).unwrap().with_wins(1);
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
        let mut b = Bracket::new(&ids(4), 4, true, 11).unwrap().with_wins(1);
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
        let mut b = Bracket::new(&ids(4), 4, true, 11).unwrap().with_wins(1);
        b.report(false);
        b.report(false);
        assert_eq!(b.entrants[0].place, Some(4));
    }

    #[test]
    fn a_semi_final_winner_reaches_the_final_and_a_third_place_win_is_third() {
        // find a seed where P1 gets to the semi-finals and wins them
        for seed in 1..200 {
            let mut b = Bracket::new(&ids(8), 8, true, seed).unwrap().with_wins(1);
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
    fn a_best_of_two_match_needs_two_wins() {
        let mut b = Bracket::new(&ids(4), 4, false, 3).unwrap();
        assert_eq!(b.to_win, WINS);
        let opp = b.player_opponent().unwrap();
        b.report(true);
        // one fight won: still P1's match, same opponent, round not over
        assert_eq!(b.player_opponent(), Some(opp));
        assert_eq!(b.round, 0);
        assert!(b.alive());
        b.report(true);
        // two won: the match is P1's, the round moves on
        assert_eq!(b.rounds[0][0].winner, Some(0));
        assert_eq!(b.round, 1);
        assert_eq!(b.wins, 2);
    }

    #[test]
    fn a_lost_fight_does_not_end_a_best_of_two_match() {
        let mut b = Bracket::new(&ids(4), 4, false, 3).unwrap();
        let opp = b.player_opponent().unwrap();
        b.report(false);
        assert!(b.alive(), "one lost fight of two");
        assert_eq!(b.player_opponent(), Some(opp));
        b.report(true);
        assert!(b.alive(), "one won, one lost");
        b.report(false);
        // two lost in the first round of a 4-cup: a loser of round 0 shares 4 (n / 2^0)
        assert!(!b.alive());
        assert_eq!(b.entrants[0].place, Some(4));
    }

    #[test]
    fn the_cup_takes_as_many_fights_as_its_matches_need() {
        let mut b = Bracket::new(&ids(8), 8, true, 9).unwrap();
        let mut fights = 0;
        while b.alive() && b.round < b.total_rounds() {
            fights += 1;
            b.report(true);
        }
        // three matches for P1, two fights each
        assert_eq!(fights, 6);
        assert_eq!(b.champion(), Some(0));
    }

    #[test]
    fn cpu_matches_follow_power() {
        let mut b = Bracket::new(&ids(4), 4, false, 7)
            .unwrap()
            .with_powers(&[0.0, 0.0, 0.0, 1.0]);
        for _ in 0..200 {
            assert_eq!(b.cpu_winner(3, 0), 3, "the only strong fighter always wins");
            assert_eq!(b.cpu_winner(0, 3), 3);
        }
        // no power known: both sides win sometimes
        let mut b = Bracket::new(&ids(4), 4, false, 7).unwrap();
        let wins: usize = (0..200).filter(|_| b.cpu_winner(1, 2) == 1).count();
        assert!(wins > 60 && wins < 140, "a coin toss, got {wins}");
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

    #[test]
    fn results_and_podium_of_a_finished_cup() {
        let mut b = Bracket::new(&ids(4), 4, true, 11).unwrap().with_wins(1);
        // round 0: P1 wins; the other semi-final is the dice's
        b.report(true);
        let r0 = b.results(0);
        assert_eq!(r0.len(), 2, "both semi-finals have a winner");
        assert!(r0.iter().all(|&(a, c, w)| w == a || w == c));
        // P1 wins the final and the third place is settled too
        all_wins(&mut b);
        let p = b.podium();
        assert_eq!(p[0], Some(0), "P1 is the champion");
        assert!(p[1].is_some() && p[2].is_some() && p[3].is_some());
        let mut all = p.to_vec();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 4, "four different fighters on the podium");
    }

    #[test]
    fn deferred_cpu_matches_wait_for_the_cup_screen() {
        let mut b = Bracket::new(&ids(8), 8, true, 9)
            .unwrap()
            .with_wins(1)
            .with_defer(true);
        assert!(b.cpu_next().is_none(), "P1 fights first");
        b.report(true);
        // P1's match is settled, the other three wait
        assert_eq!(b.round, 0);
        assert!(b.player_opponent().is_none());
        let mut watched = 0;
        while let Some((third, k, a, c)) = b.cpu_next() {
            assert!(a != 0 && c != 0, "a CPU match");
            assert!(!third);
            b.report_cpu(third, k, true);
            watched += 1;
            assert!(b.rounds[0][k].winner == Some(a));
        }
        assert_eq!(watched, 3);
        // the round is over: P1's semi-final is next
        assert_eq!(b.round, 1);
        assert!(b.player_opponent().is_some());
    }

    #[test]
    fn skip_settles_the_round_and_with_p1_out_the_cup() {
        let mut b = Bracket::new(&ids(8), 8, false, 5)
            .unwrap()
            .with_wins(1)
            .with_defer(true);
        // settle_quick does nothing while P1 has its fight
        b.settle_quick();
        assert_eq!(b.round, 0);
        b.report(true);
        b.settle_quick();
        assert_eq!(b.round, 1, "the round is settled");
        assert!(b.alive());
        // P1 loses the semi-final: skipping settles everything left
        b.report(false);
        assert!(!b.alive());
        assert!(!b.finished(), "the other semi-final and the final wait");
        b.settle_quick();
        assert!(b.finished());
        assert!(b.champion().is_some());
    }
}
