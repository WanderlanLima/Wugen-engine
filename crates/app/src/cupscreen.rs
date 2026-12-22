//! The TOURNAMENT screens (`ui/cup.toml`), one page with four views:
//!
//! - SETUP, before the fighter select: the cup's size, the wins a match
//!   takes, the third-place match and how the CPU matches are settled
//!   (`[tournament]` in rugen.toml).
//! - ROUND, after P1's match is settled: the round's matches, with WATCH
//!   (the next CPU match as a fight), SKIP (the dice settle the rest) and
//!   LEAVE, like BEYOND JUMP's reveal of the other matches.
//! - BRACKET, before P1's fights: every round as a column, P1's matches
//!   marked; ZOOM shows P1's part of the bracket with the portraits.
//! - PODIUM, once the cup is over: 1st to 4th.
//!
//! The page holds a copy of the bracket: the run (`crate::challenge::Run`)
//! owns the real one and the game acts on it through the transitions.

use serde_json::{Value, json};

use crate::config::TournamentCfg;
use crate::game::Transition;
use crate::lang::{t, tf};
use crate::tournament::{Bracket, Match, Stage};

/// Which view the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Setup,
    /// The matches of that round (0-based).
    Round(usize),
    Bracket,
    Podium,
}

/// A fighter of the cup: its name and portrait (an image path, or empty).
#[derive(Clone, Debug, Default)]
pub struct Fighter {
    pub name: String,
    pub face: String,
}

/// The cup sizes SETUP offers.
const SIZES: [usize; 4] = [4, 8, 16, 32];
/// Height of the full bracket, in match slots (a 32-cup's first round).
const SLOTS: usize = 16;
/// Matches of one round the zoom shows at most.
const ZOOM_SLOTS: usize = 4;
/// Rounds the zoom shows at most.
const ZOOM_ROUNDS: usize = 3;

pub struct CupPage {
    pub view: View,
    pub cfg: TournamentCfg,
    pub bracket: Option<Bracket>,
    /// One per entrant of the bracket, in its order (P1 first).
    pub fighters: Vec<Fighter>,
    pub zoom: bool,
    /// SETUP: fighters ready on this device besides P1's (the rest of a big
    /// cup comes from the catalogue).
    pub have: Option<usize>,
    /// Fighters the catalogue brought to fill this cup.
    pub fillers: usize,
    /// The cups SETUP offers (the game's, then the player's `cups.json`).
    pub cups: Vec<crate::cups::Cup>,
    /// A boss cup: the boss after the final.
    pub boss: Option<Fighter>,
    /// P1 won the bracket: the boss fight is next.
    pub boss_next: bool,
    /// The boss fight's end (`Some(false)`: the boss took the title).
    pub boss_done: Option<bool>,
    /// Entrant 0 is the player (an online bracket watched from outside has
    /// no player in it).
    pub p1: bool,
}

impl CupPage {
    pub fn new(
        view: View,
        cfg: TournamentCfg,
        bracket: Option<Bracket>,
        fighters: Vec<Fighter>,
    ) -> Self {
        Self {
            view,
            cfg: cfg.clamped(),
            bracket,
            fighters,
            // P1's part of the bracket first: ZOOM OUT shows all of it
            zoom: true,
            have: None,
            fillers: 0,
            cups: crate::cups::built_in(),
            boss: None,
            boss_next: false,
            boss_done: None,
            p1: true,
        }
    }

    /// `cup:<what>[:<arg>]` without the prefix (and `back`). A transition
    /// for the game, or `None` when only the page changed.
    pub fn action(&mut self, a: &str) -> Option<Transition> {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let step: i32 = arg.parse().unwrap_or(1);
        match (self.view, what) {
            (View::Setup, "cup") => {
                let n = self.cups.len().max(1) as i32;
                let at = self
                    .cups
                    .iter()
                    .position(|c| c.id == self.cfg.cup)
                    .unwrap_or(0) as i32;
                if let Some(c) = self.cups.get((at + step).rem_euclid(n) as usize).cloned() {
                    self.cfg.cup = c.id.clone();
                    // the cup's own rules
                    self.cfg.size = c.size;
                    self.cfg.third_place = c.third_place;
                    if let Some(w) = c.wins {
                        self.cfg.wins = w;
                    }
                    if !c.teams.contains(&self.cfg.team) {
                        self.cfg.team = c.teams[0].clone();
                    }
                }
                None
            }
            (View::Setup, "size") => {
                let sizes = self.cup().map_or(SIZES.to_vec(), |c| c.sizes);
                let at = sizes.iter().position(|&n| n == self.cfg.size).unwrap_or(0) as i32;
                let at = (at + step).clamp(0, sizes.len() as i32 - 1) as usize;
                self.cfg.size = sizes[at];
                None
            }
            (View::Setup, "wins") => {
                self.cfg.wins = (self.cfg.wins as i32 + step).clamp(1, 5) as u32;
                None
            }
            (View::Setup, "third") => {
                self.cfg.third_place = !self.cfg.third_place;
                None
            }
            (View::Setup, "others") => {
                self.cfg.watch_others = !self.cfg.watch_others;
                None
            }
            (View::Setup, "team") => {
                // the team modes the cup allows
                let teams = self.cup().map_or_else(
                    || crate::config::CUP_TEAMS.map(String::from).to_vec(),
                    |c| c.teams,
                );
                let n = teams.len() as i32;
                let at = teams.iter().position(|t| *t == self.cfg.team).unwrap_or(0) as i32;
                self.cfg.team = teams[(at + step).rem_euclid(n) as usize].clone();
                None
            }
            (View::Setup, "tsize") => {
                self.cfg.team_size = (self.cfg.team_size as i32 + step)
                    .clamp(2, rugen_sim::team::MAX_MEMBERS as i32)
                    as usize;
                None
            }
            (View::Setup, "start") => Some(Transition::CupStart(self.cfg.clone())),
            (View::Setup, "back") => Some(Transition::Title),
            (View::Round(_), "watch") => Some(Transition::CupWatch),
            (View::Round(_), "skip") => Some(Transition::CupSkip),
            (View::Round(_), "continue") => Some(Transition::CupContinue),
            (View::Bracket, "fight") => Some(Transition::CupFight),
            (View::Bracket, "zoom") => {
                self.zoom = !self.zoom;
                None
            }
            (View::Round(_) | View::Bracket, "quit") => Some(Transition::CupQuit),
            (View::Podium, "done" | "back") => Some(Transition::CupDone),
            // BACK on a cup in progress does nothing: LEAVE says it
            _ => None,
        }
    }

    pub fn data(&self) -> Value {
        let mut d = json!({
            "title": t("cup.name"),
            "setup": self.view == View::Setup,
            "round": matches!(self.view, View::Round(_)),
            "bracket": self.view == View::Bracket,
            "podium": self.view == View::Podium,
        });
        let extra = match (self.view, self.bracket.as_ref()) {
            (View::Setup, _) => self.setup_json(),
            (View::Round(r), Some(b)) => self.round_json(b, r),
            (View::Bracket, Some(b)) => self.bracket_json(b),
            (View::Podium, Some(b)) => self.podium_json(b),
            _ => json!({}),
        };
        if let (Value::Object(d), Value::Object(e)) = (&mut d, extra) {
            d.extend(e);
        }
        d
    }

    /// An online room's bracket in the cup's look: the columns, the zoom and,
    /// once it is over, the podium (keys of the BRACKET and PODIUM views).
    pub fn online_data(&self) -> Value {
        let Some(b) = self.bracket.as_ref() else {
            return json!({});
        };
        let mut d = self.bracket_json(b);
        if let (Value::Object(d), Value::Object(e)) = (&mut d, self.podium_json(b)) {
            d.extend(e);
        }
        d
    }

    /// The cup picked on SETUP.
    fn cup(&self) -> Option<crate::cups::Cup> {
        crate::cups::find(&self.cups, &self.cfg.cup)
    }

    fn setup_json(&self) -> Value {
        let c = &self.cfg;
        let cup = self.cup();
        let on_off = |b: bool| t(if b { "common.on" } else { "common.off" }).to_string();
        let (team_mode, per) = c.team_of();
        let opts = [
            ("cup.size", c.size.to_string(), "cup:size:-1", "cup:size:1"),
            (
                "cup.team",
                team_mode.as_str().to_uppercase(),
                "cup:team:-1",
                "cup:team:1",
            ),
            (
                "cup.team_size",
                if per > 1 { per.to_string() } else { "-".into() },
                "cup:tsize:-1",
                "cup:tsize:1",
            ),
            ("cup.wins", c.wins.to_string(), "cup:wins:-1", "cup:wins:1"),
            ("cup.third", on_off(c.third_place), "cup:third", "cup:third"),
            (
                "cup.others_mode",
                t(if c.watch_others {
                    "cup.watch"
                } else {
                    "cup.quick"
                })
                .to_string(),
                "cup:others",
                "cup:others",
            ),
        ];
        let opts: Vec<Value> = opts
            .into_iter()
            .map(|(label, value, dec, inc)| {
                json!({ "label": t(label), "value": value, "dec": dec, "inc": inc })
            })
            .collect();
        // a cup bigger than the fighters here: the catalogue fills it
        let need = self.have.map_or(0, |h| (c.size * per).saturating_sub(h));
        json!({
            "cup_name": cup.as_ref().map_or(String::new(), |c| c.name.clone()),
            "cup_desc1": cup.as_ref().map_or(String::new(), |c| c.desc[0].clone()),
            "cup_desc2": cup.as_ref().map_or(String::new(), |c| c.desc[1].clone()),
            "cup_boss": cup.as_ref().is_some_and(|c| c.final_ != crate::cups::Final::Bracket),
            "cup_boss_line": t("cup.boss_final_note"),
            "subtitle": t("cup.setup"),
            "need": need > 0,
            "need_line": tf("cup.fill_setup", &[("have", &self.have.unwrap_or(0)), ("n", &need)]),
            "opts": opts,
            "note": if per > 1 {
                tf(
                    "cup.setup_note_team",
                    &[("n", &c.size), ("per", &per), ("wins", &c.wins)],
                )
            } else {
                tf("cup.setup_note", &[("n", &c.size), ("wins", &c.wins)])
            },
        })
    }

    fn name(&self, e: Option<usize>) -> String {
        e.and_then(|i| self.fighters.get(i))
            .map_or_else(|| "?".to_string(), |f| f.name.to_uppercase())
    }

    fn face(&self, e: Option<usize>) -> String {
        e.and_then(|i| self.fighters.get(i))
            .map(|f| f.face.clone())
            .unwrap_or_default()
    }

    /// One match: both sides with their state, P1's side marked.
    fn match_json(&self, b: &Bracket, m: &Match) -> Value {
        let decided = m.winner.is_some();
        let won = |e: Option<usize>| decided && e.is_some() && m.winner == e;
        let lost = |e: Option<usize>| decided && e.is_some() && m.winner != e;
        let me = |e: Option<usize>| self.p1 && e == Some(0);
        let mine = me(m.a) || me(m.b);
        let open = !decided && m.a.is_some() && m.b.is_some();
        let fa = self.face(m.a);
        let fb = self.face(m.b);
        // a decided match with an empty side: a bye (online brackets)
        let side = |e: Option<usize>| {
            if decided && e.is_none() {
                t("tournament.bye").to_string()
            } else {
                self.name(e)
            }
        };
        let score = if b.to_win > 1 && m.a_wins + m.b_wins > 0 {
            format!("{} - {}", m.a_wins, m.b_wins)
        } else {
            String::new()
        };
        json!({
            "mid": if score.is_empty() { "VS".to_string() } else { score.clone() },
            "card": true,
            "a": side(m.a),
            "b": side(m.b),
            "a_face": fa,
            "b_face": fb,
            "a_has_face": !fa.is_empty(),
            "b_has_face": !fb.is_empty(),
            "a_won": won(m.a),
            "b_won": won(m.b),
            "a_lost": lost(m.a),
            "b_lost": lost(m.b),
            "a_plain": !decided,
            "b_plain": !decided,
            "a_me": me(m.a),
            "b_me": me(m.b),
            "mine": mine,
            "now": mine && open && b.alive(),
            "other": !mine,
            "score": score,
        })
    }

    /// The matches of round `r` as the bracket plays them: the third-place
    /// match first in the final's round.
    fn round_matches(b: &Bracket, r: usize) -> Vec<(bool, &Match)> {
        let mut v = Vec::new();
        if r + 1 == b.total_rounds()
            && let Some(t) = &b.third
        {
            v.push((true, t));
        }
        v.extend(b.rounds.get(r).into_iter().flatten().map(|m| (false, m)));
        v
    }

    fn round_json(&self, b: &Bracket, r: usize) -> Value {
        let matches: Vec<Value> = Self::round_matches(b, r)
            .into_iter()
            .map(|(third, m)| {
                let mut v = self.match_json(b, m);
                v["third"] = json!(third);
                if third && v["score"] == json!("") {
                    v["mid"] = json!(tf("cup.place_n", &[("n", &3)]));
                }
                v
            })
            .collect();
        // the next CPU match of this round, if the dice have not settled it
        let next = b.cpu_next().filter(|_| b.round == r);
        let me = b.entrants[0].place;
        json!({
            "subtitle": stage_name(b, r, false),
            "matches": matches,
            "can_watch": next.is_some(),
            "done": next.is_none(),
            "watch_label": next.map_or(String::new(), |(_, _, a, c)| {
                tf("cup.watch_vs", &[("a", &self.name(Some(a))), ("b", &self.name(Some(c)))])
            }),
            "out": me.is_some() && me != Some(1),
            "out_line": me.map_or(String::new(), |p| {
                tf("cup.out_place", &[("place", &tf("cup.place_n", &[("n", &p)]))])
            }),
        })
    }

    fn bracket_json(&self, b: &Bracket) -> Value {
        let now = b.round.min(b.total_rounds().saturating_sub(1));
        let opp = b.player_opponent();
        json!({
            "subtitle": if self.boss_next {
                t("cup.boss_final").to_string()
            } else if b.in_third_place() {
                t("cup.stage_third").to_string()
            } else {
                stage_name(b, now, false)
            },
            "cols": self.columns(b, 0, b.total_rounds(), 0, b.rounds[0].len(), SLOTS, 2),
            "zcols": self.zoom_columns(b),
            "zoom": self.zoom,
            "full": !self.zoom,
            // zoomed: the button shows the whole bracket, and back
            "zoom_label": t(if self.zoom { "cup.zoom" } else { "cup.zoom_out" }),
            "fill": self.fillers > 0,
            "fill_line": tf("cup.fill_note", &[("n", &self.fillers)]),
            "can_fight": opp.is_some() || self.boss_next,
            "fight_label": match (&self.boss, self.boss_next) {
                (Some(boss), true) => tf("cup.fight_boss", &[("name", &boss.name.to_uppercase())]),
                _ => opp.map_or(String::new(), |o| {
                    tf("cup.fight_vs", &[("name", &self.name(Some(o)))])
                }),
            },
        })
    }

    /// Rounds `from..to` as columns, the matches `start..start + count` of
    /// round `from` (and the ones they feed in later rounds) spread over
    /// `slots` match slots: a match of round `r` sits centred between the
    /// two it comes from. Spacing is in half slots (`half` cells); the
    /// third-place match sits `third_gap` half slots under the final.
    #[allow(clippy::too_many_arguments)]
    fn columns(
        &self,
        b: &Bracket,
        from: usize,
        to: usize,
        start: usize,
        count: usize,
        slots: usize,
        third_gap: usize,
    ) -> Vec<Value> {
        let per = (slots / count.max(1)).max(1);
        let half = || json!({ "half": true });
        let mut cols = Vec::new();
        for r in from..to.min(b.total_rounds()) {
            let d = r - from;
            let span = per << d;
            let first = start >> d;
            let n = (count >> d).max(1);
            let mut cells: Vec<Value> = Vec::new();
            cells.extend((0..span - 1).map(|_| half()));
            for (i, m) in b.rounds[r].iter().skip(first).take(n).enumerate() {
                if i > 0 {
                    cells.extend((0..2 * (span - 1)).map(|_| half()));
                }
                cells.push(self.match_json(b, m));
            }
            // the third-place match under the final
            if r + 1 == b.total_rounds()
                && let Some(t3) = &b.third
            {
                cells.extend((0..third_gap).map(|_| half()));
                cells.push(json!({ "label": true, "text": t("cup.stage_third") }));
                cells.push(self.match_json(b, t3));
            }
            cols.push(json!({
                "label": stage_name(b, r, false),
                "now": r == b.round,
                "cells": cells,
            }));
        }
        cols
    }

    /// The zoom: P1's part of the bracket from the current round on (the
    /// last rounds once P1 is out), at most four matches a column.
    fn zoom_columns(&self, b: &Bracket) -> Vec<Value> {
        let total = b.total_rounds();
        let (from, focus) = if self.p1 && b.alive() && !b.finished() {
            let r = b.round.min(total - 1);
            let k = b.rounds[r]
                .iter()
                .position(|m| m.a == Some(0) || m.b == Some(0))
                .unwrap_or(0);
            (r, k)
        } else {
            (total.saturating_sub(ZOOM_ROUNDS), 0)
        };
        let count = b.rounds[from].len().min(ZOOM_SLOTS);
        let start = focus / count * count;
        // the big cards: the third-place match right under the final
        self.columns(b, from, from + ZOOM_ROUNDS, start, count, ZOOM_SLOTS, 0)
    }

    fn podium_json(&self, b: &Bracket) -> Value {
        // (name, face, P1, place)
        let mut podium: Vec<(String, String, bool, u32)> = b
            .podium()
            .iter()
            .zip(1..)
            .filter_map(|(e, place)| {
                let e = (*e)?;
                Some((
                    self.name(Some(e)),
                    self.face(Some(e)),
                    self.p1 && e == 0,
                    place,
                ))
            })
            .collect();
        // no third-place match: both semi-final losers share 3rd
        if b.third.is_none() && b.total_rounds() >= 2 {
            podium.retain(|p| p.3 <= 2);
            let semi = b.total_rounds() - 2;
            for m in &b.rounds[semi] {
                let loser = match m.winner {
                    Some(w) if m.a == Some(w) => m.b,
                    Some(_) => m.a,
                    None => None,
                };
                if let Some(e) = loser {
                    podium.push((self.name(Some(e)), self.face(Some(e)), self.p1 && e == 0, 3));
                }
            }
        }
        // the boss took the title: first, everyone else one place down
        let boss_won = self.boss_done == Some(false);
        if boss_won && let Some(boss) = &self.boss {
            for p in &mut podium {
                p.3 += 1;
            }
            podium.insert(0, (boss.name.to_uppercase(), boss.face.clone(), false, 1));
            podium.retain(|p| p.3 <= 4);
        }
        // P1's place as the podium shows it (a shared 3rd), else the bracket's
        let me = podium.iter().find(|p| p.2).map(|p| p.3).or_else(|| {
            let p = self.p1.then(|| b.entrants[0].place).flatten()?;
            Some(if boss_won { p + 1 } else { p })
        });
        let places: Vec<Value> = podium
            .into_iter()
            .enumerate()
            .map(|(i, (name, face, me, place))| {
                json!({
                    "place": tf("cup.place_n", &[("n", &place)]),
                    "name": name,
                    "has_face": !face.is_empty(),
                    "face": face,
                    "first": i == 0,
                    "rest": i != 0,
                    "me": me,
                })
            })
            .collect();
        json!({
            "subtitle": t("cup.podium"),
            "places": places,
            "line": match me {
                Some(1) if self.boss_done == Some(true) => t("cup.champion_boss").to_string(),
                Some(1) => t("cup.champion").to_string(),
                Some(p) => tf("cup.your_place", &[("place", &tf("cup.place_n", &[("n", &p)]))]),
                None => String::new(),
            },
        })
    }
}

/// A round's name: ROUND n, QUARTER-FINAL, SEMI-FINAL, FINAL (or 3RD PLACE).
fn stage_name(b: &Bracket, r: usize, third: bool) -> String {
    let stage = if third { Stage::Third } else { b.stage(r) };
    match stage {
        Stage::Round(n) => tf("cup.stage_round", &[("n", &n)]),
        Stage::Quarter => t("cup.stage_quarter").into(),
        Stage::Semi => t("cup.stage_semi").into(),
        Stage::Final => t("cup.stage_final").into(),
        Stage::Third => t("cup.stage_third").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(view: View, size: usize) -> CupPage {
        let ids: Vec<String> = (0..size).map(|i| format!("f{i}")).collect();
        let b = Bracket::new(&ids, size, true, 9)
            .unwrap()
            .with_wins(1)
            .with_defer(true);
        let fighters = (0..size)
            .map(|i| Fighter {
                name: format!("fighter {i}"),
                face: String::new(),
            })
            .collect();
        CupPage::new(view, TournamentCfg::default(), Some(b), fighters)
    }

    /// Cells of a column before its first match card, in half slots.
    fn lead(col: &Value) -> usize {
        col["cells"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|c| c["half"] == json!(true))
            .count()
    }

    #[test]
    fn setup_steps_through_the_sizes_and_wins() {
        let mut p = page(View::Setup, 8);
        assert!(p.action("size:1").is_none());
        assert_eq!(p.cfg.size, 16);
        p.action("size:1");
        p.action("size:1");
        assert_eq!(p.cfg.size, 32, "capped at 32");
        p.action("wins:-1");
        p.action("wins:-1");
        assert_eq!(p.cfg.wins, 1, "at least one");
        p.action("others");
        assert!(!p.cfg.watch_others);
        match p.action("start") {
            Some(Transition::CupStart(c)) => assert_eq!((c.size, c.wins), (32, 1)),
            other => panic!("START gives the setup: {other:?}"),
        }
        assert_eq!(p.data()["opts"].as_array().unwrap().len(), 6);
        p.action("team:1");
        p.action("tsize:1");
        p.action("tsize:1");
        assert_eq!(p.cfg.team_of(), (rugen_sim::team::TeamMode::Tag, 4));
    }

    #[test]
    fn the_bracket_is_a_tree_of_columns() {
        let p = page(View::Bracket, 32);
        let d = p.data();
        let cols = d["cols"].as_array().unwrap();
        assert_eq!(cols.len(), 5, "a 32-cup has five rounds");
        // round 0: 16 cards right away; round 1 starts half a slot lower...
        assert_eq!(lead(&cols[0]), 0);
        assert_eq!(lead(&cols[1]), 1);
        assert_eq!(lead(&cols[4]), 15, "the final sits in the middle");
        let cards = |c: &Value| {
            c["cells"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["card"] == json!(true))
                .count()
        };
        assert_eq!(cards(&cols[0]), 16);
        // the final's column also holds the third-place match
        assert_eq!(cards(&cols[4]), 2);
        assert_eq!(d["can_fight"], json!(true));
        // P1's open match is marked
        assert!(
            cols[0]["cells"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["now"] == json!(true))
        );
    }

    #[test]
    fn the_zoom_shows_p1s_part_of_the_bracket() {
        let mut p = page(View::Bracket, 32);
        let d = p.data();
        assert_eq!(d["zoom"], json!(true), "the zoom comes first");
        p.action("zoom");
        assert_eq!(p.data()["full"], json!(true));
        let z = d["zcols"].as_array().unwrap();
        assert_eq!(z.len(), 3, "three rounds from the current one");
        let mine = z[0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["card"] == json!(true))
            .collect::<Vec<_>>();
        assert_eq!(mine.len(), 4);
        assert!(
            mine.iter().any(|c| c["mine"] == json!(true)),
            "P1 is in the zoom"
        );
    }

    #[test]
    fn the_round_offers_watch_until_its_cpu_matches_are_settled() {
        let mut p = page(View::Round(0), 8);
        let b = p.bracket.as_mut().unwrap();
        b.report(true);
        let d = p.data();
        assert_eq!(d["can_watch"], json!(true));
        assert_eq!(d["matches"].as_array().unwrap().len(), 4);
        let b = p.bracket.as_mut().unwrap();
        b.settle_quick();
        let d = p.data();
        assert_eq!(d["can_watch"], json!(false));
        assert_eq!(d["done"], json!(true));
        assert!(matches!(
            p.action("continue"),
            Some(Transition::CupContinue)
        ));
    }

    #[test]
    fn without_third_place_both_semi_losers_are_third() {
        let mut p = page(View::Podium, 8);
        p.cfg.third_place = false;
        let ids: Vec<String> = (0..8).map(|i| format!("f{i}")).collect();
        let mut b = Bracket::new(&ids, 8, false, 7).unwrap();
        while !b.finished() {
            if b.player_opponent().is_some() {
                b.report(true);
            } else {
                b.settle_quick();
            }
        }
        p.bracket = Some(b);
        let d = p.data();
        let places: Vec<String> = d["places"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["place"].as_str().unwrap().to_string())
            .collect();
        let third = tf("cup.place_n", &[("n", &3)]);
        assert_eq!(places.len(), 4);
        assert_eq!(places[2], third);
        assert_eq!(places[3], third);
        // watched from outside: nobody is marked as the player
        p.p1 = false;
        p.view = View::Bracket;
        let d = p.online_data();
        assert!(d["cols"].to_string().contains("\"mine\":false"));
        assert!(!d["cols"].to_string().contains("\"mine\":true"));
        assert!(!d["places"].to_string().contains("\"me\":true"));
    }

    #[test]
    fn a_boss_that_wins_takes_the_title() {
        let mut p = page(View::Podium, 8);
        let b = p.bracket.as_mut().unwrap();
        while !b.finished() {
            if b.player_opponent().is_some() {
                b.report(true);
            } else {
                b.settle_quick();
            }
        }
        p.boss = Some(Fighter {
            name: "Big Boss".into(),
            face: String::new(),
        });
        p.boss_done = Some(false);
        let d = p.data();
        let places = d["places"].as_array().unwrap();
        assert_eq!(places.len(), 4);
        assert_eq!(places[0]["name"], json!("BIG BOSS"));
        assert_eq!(places[1]["me"], json!(true), "P1 is second");
        // the setup steps through the game's cups and their sizes
        let mut s = page(View::Setup, 8);
        s.action("cup:1");
        assert_eq!(s.cfg.cup, "flashcup");
        assert_eq!(s.cfg.size, 4);
        s.action("size:1");
        s.action("size:1");
        assert_eq!(s.cfg.size, 8, "the flash cup stops at 8");
        s.action("team:1");
        assert_eq!(
            s.cfg.team, "single",
            "the flash cup is single fighters only"
        );
    }

    #[test]
    fn the_podium_lists_four_places() {
        let mut p = page(View::Podium, 8);
        let b = p.bracket.as_mut().unwrap();
        while !b.finished() {
            if b.player_opponent().is_some() {
                b.report(true);
            } else {
                b.settle_quick();
            }
        }
        let d = p.data();
        let places = d["places"].as_array().unwrap();
        assert_eq!(places.len(), 4);
        assert_eq!(places[0]["me"], json!(true));
        assert_eq!(d["line"], json!(t("cup.champion")));
    }

    /// `RUGEN_CUP_PREVIEW=dir cargo test -p rugen cup_preview -- --ignored`:
    /// the ink page's four views as flat PNGs (boxes for text), to check
    /// the layout without a window.
    #[test]
    #[ignore]
    fn cup_preview() {
        use rugen_ui::{Nav, Painter, Rect, ScreenDef, Ui};
        struct Raster {
            px: Vec<u8>,
        }
        impl Raster {
            fn fill(&mut self, r: Rect, c: [f32; 4]) {
                let (x0, y0) = (r.x.max(0.0) as usize, r.y.max(0.0) as usize);
                let x1 = (r.x + r.w).clamp(0.0, 1280.0) as usize;
                let y1 = (r.y + r.h).clamp(0.0, 720.0) as usize;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * 1280 + x) * 3;
                        for k in 0..3 {
                            let d = self.px[i + k] as f32;
                            self.px[i + k] = (d + (c[k] * 255.0 - d) * c[3]) as u8;
                        }
                    }
                }
            }
        }
        impl Painter for Raster {
            fn image_size(&mut self, _: &str) -> Option<(u32, u32)> {
                Some((64, 64))
            }
            fn draw_image(
                &mut self,
                _: &str,
                _: Option<[u32; 4]>,
                d: Rect,
                _: f32,
                a: f32,
                _: Option<Rect>,
            ) {
                self.fill(d, [0.6, 0.6, 0.7, 0.3 * a]);
            }
            fn draw_rect(&mut self, d: Rect, c: [f32; 4], _: f32, _: Option<Rect>) {
                self.fill(d, c);
            }
            fn text_width(&mut self, _: i32, t: &str, s: f32) -> f32 {
                t.chars().count() as f32 * 9.0 * s
            }
            fn text_height(&mut self, _: i32, s: f32) -> f32 {
                16.0 * s
            }
            fn draw_text(
                &mut self,
                _: i32,
                t: &str,
                x: f32,
                y: f32,
                bank: i32,
                align: i32,
                s: f32,
                a: f32,
                _: Option<Rect>,
            ) {
                let w = self.text_width(0, t, s);
                let x0 = match align {
                    -1 => x - w,
                    0 => x - w / 2.0,
                    _ => x,
                };
                let c = if bank == 10 {
                    [0.8, 0.1, 0.1, a]
                } else if bank == 11 {
                    [1.0, 1.0, 1.0, a]
                } else {
                    [0.1, 0.1, 0.1, a]
                };
                self.fill(
                    Rect {
                        x: x0,
                        y: y - 12.0 * s,
                        w,
                        h: 10.0 * s,
                    },
                    c,
                );
            }
        }
        let Some(dir) = std::env::var_os("RUGEN_CUP_PREVIEW") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let def = ScreenDef::parse(include_str!("inkscreens/cup.toml")).unwrap();
        let mut shots: Vec<(&str, CupPage)> = Vec::new();
        let mut st = page(View::Setup, 32);
        st.have = Some(9);
        st.cfg.size = 32;
        shots.push(("setup", st));
        let mut r = page(View::Round(0), 16);
        r.bracket.as_mut().unwrap().report(true);
        shots.push(("round", r));
        let mut z = page(View::Bracket, 32);
        z.bracket.as_mut().unwrap().report(true);
        z.bracket.as_mut().unwrap().settle_quick();
        shots.push(("zoom", z));
        let mut f = page(View::Bracket, 32);
        {
            let b = f.bracket.as_mut().unwrap();
            b.report(true);
            b.settle_quick();
        }
        f.action("zoom");
        f.fillers = 23;
        shots.push(("full", f));
        let mut z8 = page(View::Bracket, 8);
        {
            let b = z8.bracket.as_mut().unwrap();
            b.report(true);
            b.settle_quick();
            b.report(true);
            b.settle_quick();
        }
        shots.push(("zoom8", z8));
        let mut po = page(View::Podium, 8);
        {
            let b = po.bracket.as_mut().unwrap();
            while !b.finished() {
                if b.player_opponent().is_some() {
                    b.report(true);
                } else {
                    b.settle_quick();
                }
            }
        }
        shots.push(("podium", po));
        let keep_def = ScreenDef::parse(include_str!("inkscreens/keep.toml")).unwrap();
        let temps: Vec<crate::temp::Temp> = (0..9)
            .map(|i| crate::temp::Temp {
                id: format!("f{i}"),
                name: format!("Fighter number {i}"),
                file: dir.join("x"),
                origin: crate::temp::Origin::Select,
                session: 0,
            })
            .collect();
        let mut kp = crate::keepscreen::KeepPage::new(&dir, crate::keepscreen::Reason::Quit, temps);
        kp.action("tog:2");
        let mut views: Vec<(&str, ScreenDef, Value)> = vec![("keep", keep_def, kp.data())];
        // the online room's bracket in the cup's look (online.toml)
        let online = ScreenDef::parse(include_str!("inkscreens/online.toml")).unwrap();
        for (name, finished) in [("online", false), ("online-podium", true)] {
            let mut p = page(View::Bracket, 8);
            {
                let b = p.bracket.as_mut().unwrap();
                b.report(true);
                b.settle_quick();
                while finished && !b.finished() {
                    if b.player_opponent().is_some() {
                        b.report(true);
                    } else {
                        b.settle_quick();
                    }
                }
            }
            let mut bk = p.online_data();
            for (k, v) in [
                ("drawn", json!(true)),
                ("calm", json!(true)),
                ("status", json!("SEMI-FINAL LIVE")),
                ("note", json!("ROOM ABCD · 2 ROUNDS")),
                ("zoom", json!(!finished)),
                ("full", json!(false)),
                ("tree", json!(!finished)),
                ("podium", json!(finished)),
                ("done", json!(finished)),
                ("watch_live", json!(!finished)),
                ("podium_label", json!("BRACKET")),
            ] {
                bk[k] = v;
            }
            views.push((
                name,
                online.clone(),
                json!({ "is_bracket": true, "bk": bk }),
            ));
        }
        views.extend(shots.into_iter().map(|(n, p)| (n, def.clone(), p.data())));
        for (name, def, data) in views {
            let mut ui = Ui::new(def, data);
            ui.set_size(1280.0, 720.0);
            let mut r = Raster {
                px: vec![240; 1280 * 720 * 3],
            };
            for _ in 0..120 {
                ui.tick(Nav::default(), &mut r);
            }
            r.px.fill(240);
            ui.draw(&mut r);
            let file = std::fs::File::create(dir.join(format!("cup-{name}.png"))).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 1280, 720);
            enc.set_color(png::ColorType::Rgb);
            enc.write_header().unwrap().write_image_data(&r.px).unwrap();
        }
    }
}
