//! START during the fighters' presentations: it ends the one that is on.
//! Alone, or beside each other, anybody may; in a fight between two devices
//! both have to ask for it. A rule of the match ([`Skip::rule`]): recordings
//! and the other device play with the same.
//!
//! BEYOND JUMP's fighters first stand there for their player to choose a
//! colour, and the same button says that it is chosen. That is theirs, and
//! nobody takes it from them.

use crate::Buttons;
use crate::player::assert;
use crate::sctrl::Sctrl;
use crate::world::{Event, World};

/// Who may end a presentation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rule {
    #[default]
    Nobody,
    Anybody,
    Both,
}

/// States of common1 and of BEYOND JUMP before a presentation: getting ready,
/// the colour, waiting for the other one.
const BEFORE: std::ops::Range<i32> = 5900..6000;

/// `removetime` of an explod that stays until it is taken away.
const STAYS: i32 = -1;

#[derive(Clone, Debug, Default)]
pub struct Skip {
    pub rule: Rule,
    /// The fighter that is being presented, since when, and the sides that
    /// have had enough of it.
    who: Option<(usize, i32)>,
    pub asked: [bool; 2],
    held: [bool; 2],
}

impl World {
    fn in_intro(&self, i: usize) -> bool {
        let p = &self.players[i];
        p.helper_index == 0 && !p.removed && p.asserted(assert::INTRO) && !self.is_support(i)
    }

    /// The fighter whose presentation is on and can be ended.
    pub fn presented(&self) -> Option<usize> {
        if self.skip.rule == Rule::Nobody || self.round.round_state() > 1 {
            return None;
        }
        (0..self.players.len())
            .find(|&i| self.in_intro(i) && !BEFORE.contains(&self.players[i].state_no))
    }

    /// Does the player of `side` still choose a colour, which START confirms?
    pub fn choosing(&self, side: usize) -> bool {
        self.round.round_state() < 2
            && (0..self.players.len()).any(|i| {
                let p = &self.players[i];
                usize::from(p.team) == side
                    && p.ai_level == 0
                    && self.in_intro(i)
                    && BEFORE.contains(&p.state_no)
                    && self.confirms(i)
            })
    }

    /// Does START lead on from the state `i` is in?
    fn confirms(&self, i: usize) -> bool {
        let p = &self.players[i];
        let Some(s) = self.data[p.data].states.get(&p.state_no) else {
            return false;
        };
        let mut names = Vec::new();
        for c in &s.ctrls {
            if matches!(c.op, Sctrl::ChangeState { .. }) {
                let codes = c.triggerall.iter().chain(c.triggers.iter().flatten());
                codes.for_each(|t| crate::skills::asks(t, &mut names));
            }
        }
        names.iter().any(|n| n == "s" || n == "start")
    }

    /// Before the round's clock: who pressed START?
    pub(crate) fn skip_step(&mut self, inputs: &[Buttons]) {
        if self.skip.rule == Rule::Nobody || self.round.round_state() > 1 {
            return;
        }
        let now = [0, 1].map(|s| inputs.get(s).is_some_and(|b| b.s));
        let was = std::mem::replace(&mut self.skip.held, now);
        let who = self.presented();
        if who != self.skip.who.map(|w| w.0) {
            self.skip.who = who.map(|i| (i, self.frame as i32));
            self.skip.asked = [false; 2];
        }
        let Some((i, since)) = self.skip.who else {
            return;
        };
        for side in 0..2 {
            // (one that still chooses a colour means that)
            if now[side] && !was[side] && !self.choosing(side) {
                self.skip.asked[side] = true;
            }
        }
        let enough = match self.skip.rule {
            Rule::Nobody => false,
            Rule::Anybody => self.skip.asked != [false; 2],
            Rule::Both => self.skip.asked == [true; 2],
        };
        if enough {
            self.end_intro(i, self.frame as i32 - since);
            self.skip.who = None;
            self.skip.asked = [false; 2];
        }
    }

    /// Back to standing where the round starts, without the helpers that took
    /// part in the presentation, its voice, and what it put up in the last
    /// `age` ticks to take away itself.
    pub(crate) fn end_intro(&mut self, i: usize, age: i32) {
        for h in 0..self.players.len() {
            let o = &self.players[h];
            if o.root == i && h != i && o.asserted(assert::INTRO) {
                self.destroy_helper(h, false, true);
            }
        }
        let roots: Vec<usize> = self.players.iter().map(|p| p.root).collect();
        self.explods
            .retain(|e| e.removetime != STAYS || e.time > age || roots.get(e.owner) != Some(&i));
        self.events.push(Event::StopSound {
            player: i,
            channel: -1,
        });
        self.players[i].assert_flags &= !assert::INTRO;
        self.stand_ready(i);
        self.self_state(i, 0, None, Some(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharData, Stage};

    /// Two KFM whose presentation has no end: a colour first (5900 leads to
    /// 5903, which START leaves), then 190.
    fn world(rule: Rule) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let intro = "type = AssertSpecial\ntrigger1 = 1\nflag = intro\n";
        let d = d
            .with_states(
                "intro.cns",
                &format!(
                    "[Statedef 5900]\ntype = S\nctrl = 0\nanim = 0\n\
                     [State 5900, e]\ntype = ChangeState\ntrigger1 = 1\nvalue = 5903\n\
                     [Statedef 5903]\ntype = S\nmovetype = I\nphysics = N\nctrl = 0\nanim = 0\n\
                     [State 5903, i]\n{intro}\
                     [State 5903, e]\ntype = ChangeState\ntriggerall = time >= 10\n\
                     trigger1 = command = \"start\"\ntrigger2 = AILevel\nvalue = 190\n\
                     [Statedef 190]\ntype = A\nmovetype = I\nphysics = N\nctrl = 0\nanim = 0\n\
                     [State 190, i]\n{intro}\
                     [State 190, p]\ntype = PosSet\ntrigger1 = 1\ny = -40\n\
                     [State 190, x]\ntype = Explod\ntrigger1 = time = 1\nanim = 0\nid = 77\n\
                     removetime = -1\n"
                ),
            )
            .expect("states");
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d, 1, 2);
        w.skip.rule = rule;
        w.start_round();
        Some(w)
    }

    fn run(w: &mut World, n: usize, s: [bool; 2]) {
        let b = s.map(|s| Buttons {
            s,
            ..Default::default()
        });
        for _ in 0..n {
            w.step(&b);
        }
    }

    const NO: [bool; 2] = [false; 2];

    #[test]
    fn start_says_the_colour_and_then_ends_each_presentation() {
        let Some(mut w) = world(Rule::Anybody) else {
            return;
        };
        w.players[1].ai_level = 4;
        run(&mut w, 30, NO);
        assert_eq!(w.players[0].state_no, 5903);
        assert!(w.choosing(0) && !w.choosing(1), "the computer does not");
        assert_eq!(w.presented(), Some(1));
        // its own colour: the other's presentation goes on
        run(&mut w, 2, [true, false]);
        run(&mut w, 5, NO);
        assert_eq!((w.players[0].state_no, w.players[1].state_no), (190, 190));
        assert_eq!(w.presented(), Some(0));
        let puts = |w: &World, i: usize| w.explods.iter().any(|e| e.id == 77 && e.owner == i);
        assert!(puts(&w, 0) && puts(&w, 1));
        // held, it is one press
        run(&mut w, 20, [true, false]);
        assert_eq!((w.players[0].state_no, w.players[1].state_no), (0, 190));
        assert_eq!(w.players[0].pos[1], 0.0);
        assert!(!puts(&w, 0) && puts(&w, 1));
        assert_eq!(w.presented(), Some(1));
        run(&mut w, 2, NO);
        run(&mut w, 2, [true, false]);
        assert_eq!((w.players[1].state_no, w.presented()), (0, None));
        for _ in 0..400 {
            run(&mut w, 1, NO);
        }
        assert_eq!(w.round.round_state(), 2, "they fight");
    }

    #[test]
    fn two_devices_both_ask_for_it() {
        let Some(mut w) = world(Rule::Both) else {
            return;
        };
        run(&mut w, 30, NO);
        run(&mut w, 2, [true; 2]);
        run(&mut w, 5, NO);
        for (who, other) in [(0, 1), (1, 0)] {
            assert_eq!(w.presented(), Some(who));
            run(&mut w, 2, [true, false]);
            run(&mut w, 40, NO);
            assert_eq!((w.presented(), w.skip.asked), (Some(who), [true, false]));
            run(&mut w, 2, [false, true]);
            assert_eq!(w.players[who].state_no, 0, "{who} {other}");
            run(&mut w, 2, NO);
        }
        assert_eq!(w.presented(), None);
    }

    #[test]
    fn a_match_without_the_rule_shows_them_all() {
        let Some(mut w) = world(Rule::Nobody) else {
            return;
        };
        run(&mut w, 30, NO);
        run(&mut w, 2, [true; 2]);
        run(&mut w, 5, NO);
        run(&mut w, 2, [true; 2]);
        run(&mut w, 5, NO);
        assert_eq!((w.players[0].state_no, w.presented()), (190, None));
    }
}
