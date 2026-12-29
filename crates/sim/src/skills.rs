//! What a fighter's own special moves are, for a button each: read off its
//! state -1, where every command that changes state is.
//!
//! A move is known by the *command* it asks for (`QCF_a`), so its versions
//! on the ground and in the air are one. Pressing its button makes the
//! command count as done for a few ticks; whether the move comes out is up
//! to the fighter's own triggers, as if its player had drawn the motion.

use crate::chardata::CharData;
use crate::command::CommandDef;
use crate::sctrl::Sctrl;
use rugen_cns::code::{Code, Op};
use rugen_cns::trigger::Trigger as T;

/// Buttons there are: specials, supers and the ultimate.
pub const SPECIALS: usize = 4;
pub const SUPERS: usize = 2;
pub const SLOTS: usize = SPECIALS + SUPERS + 1;
pub const ULTIMATE: usize = SLOTS - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    /// The command as the fighter's files name it.
    pub command: String,
    /// The first state it leads to, and the power it asks for.
    pub state: i32,
    pub power: i32,
    /// Every state it begins in (on the ground, in the air).
    pub states: Vec<i32>,
}

impl Skill {
    fn of(command: &str) -> Self {
        Self {
            command: command.into(),
            state: 0,
            power: 0,
            states: Vec::new(),
        }
    }
}

/// What each button does; `None` when the fighter has no such move.
pub type Skills = [Option<Skill>; SLOTS];

/// Commands `code` wants done (not `command != "x"`).
pub(crate) fn asks(code: &Code, out: &mut Vec<String>) {
    for (k, op) in code.ops.iter().enumerate() {
        if let Op::Trigger(T::Command(name)) = op
            && !matches!(code.ops.get(k + 1), Some(Op::LNot))
        {
            out.push(name.to_string());
        }
    }
}

/// The power `code` asks for (`power >= 1000`).
fn costs(code: &Code) -> Option<i32> {
    code.ops.windows(3).find_map(|w| match w {
        [Op::Trigger(T::Power), Op::Int(n), Op::Ge | Op::Gt] if *n > 0 => Some(*n),
        _ => None,
    })
}

/// A command nobody does by just pressing one button: a motion and a
/// button, or several buttons at once.
fn special(def: &CommandDef) -> bool {
    let press = |s: &crate::command::Step| {
        let keys = s.keys.iter().filter(|k| !k.key.is_direction() && !k.slash);
        keys.count()
    };
    let Some(last) = def.steps.last() else {
        return false;
    };
    let turns = def
        .steps
        .iter()
        .filter(|s| s.keys.iter().all(|k| k.key.is_direction()) && !s.keys.is_empty())
        .filter(|s| s.keys.iter().any(|k| !k.slash))
        .count();
    press(last) >= 1 && (turns >= 2 || press(last) >= 2)
}

/// BEYOND JUMP's own fighters all call theirs the same.
const NAMED: [&str; SLOTS] = [
    "skill_1", "skill_2", "skill_3", "skill_4", "super_1", "super_2", "ultimate",
];

/// Where BEYOND JUMP's fighters begin theirs: one controller does them all,
/// a group of triggers each, which writes the state into a variable
/// (`var(54) := cond(pos y = 0, 1000, 1800)`).
fn begins(data: &CharData, skills: &mut Skills) {
    let is = |n: i32| (200..10000).contains(&n) && data.states.contains_key(&n);
    let mut names = Vec::new();
    for c in data.states.get(&-1).iter().flat_map(|s| &s.ctrls) {
        let Sctrl::ChangeState { value, .. } = &c.op else {
            continue;
        };
        for group in &c.triggers {
            names.clear();
            group.iter().for_each(|t| asks(t, &mut names));
            let mut to: Vec<i32> = Vec::new();
            for code in group {
                if code.ops.iter().any(|o| matches!(o, Op::SetVar(_))) {
                    let ints = code.ops.iter().filter_map(|o| match o {
                        Op::Int(n) if is(*n) => Some(*n),
                        _ => None,
                    });
                    to.extend(ints);
                }
            }
            to.extend(value.as_const().map(|v| v.to_i()).filter(|n| is(*n)));
            for s in skills.iter_mut().flatten() {
                if names.contains(&s.command) {
                    s.states.extend(&to);
                }
            }
        }
    }
    for s in skills.iter_mut().flatten() {
        s.states.sort_unstable();
        s.states.dedup();
        s.state = s.states.first().copied().unwrap_or(0);
    }
}

/// Controllers: a state and the place in it.
pub type Doors = Vec<(i32, usize)>;

/// The controllers of the states -1 to -3 that begin one of `skills`.
pub fn doors(data: &CharData, skills: &Skills) -> Doors {
    let mut out = Vec::new();
    let mut names = Vec::new();
    for no in [-3, -2, -1] {
        for (k, c) in data
            .states
            .get(&no)
            .iter()
            .flat_map(|s| s.ctrls.iter().enumerate())
        {
            if !matches!(c.op, Sctrl::ChangeState { .. }) {
                continue;
            }
            names.clear();
            let codes = c.triggerall.iter().chain(c.triggers.iter().flatten());
            codes.for_each(|t| asks(t, &mut names));
            if skills.iter().flatten().any(|s| names.contains(&s.command)) {
                out.push((no, k));
            }
        }
    }
    out
}

/// The command BEYOND JUMP's fighters transform with.
pub const FORM: &str = "down_x";

/// The controllers of the states -1 to -3 that change the fighter's form: they
/// wait for [`FORM`], and a helper of the fighter knows where they lead (a
/// plain number is a move of its own on that command).
pub fn forms(data: &CharData) -> Doors {
    let mut out = Vec::new();
    let mut names = Vec::new();
    for no in [-3, -2, -1] {
        let ctrls = data.states.get(&no).map(|s| s.ctrls.as_slice());
        for (k, c) in ctrls.unwrap_or_default().iter().enumerate() {
            let Sctrl::ChangeState { value, .. } = &c.op else {
                continue;
            };
            names.clear();
            let codes = c.triggerall.iter().chain(c.triggers.iter().flatten());
            codes.for_each(|t| asks(t, &mut names));
            if value.as_const().is_none() && names.iter().any(|n| n == FORM) {
                out.push((no, k));
            }
        }
    }
    out
}

/// The one thing a build does a little better ([`crate::pad`]).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Bonus {
    /// The computer's, and any fighter's whose player chose nothing.
    #[default]
    None,
    /// The blows of the chain do more.
    Power,
    /// Hits do less to it.
    Guard,
    /// Its dashes are back sooner.
    Speed,
    /// Its moves are back sooner.
    Focus,
    /// It gets more ki.
    Energy,
}

impl Bonus {
    /// Those a player chooses from.
    pub const ALL: [Self; 5] = [
        Self::Power,
        Self::Guard,
        Self::Speed,
        Self::Focus,
        Self::Energy,
    ];
}

/// What a fighter takes to an arena: three of its moves (places in
/// [`Skills`]), its ultimate, and the blows of its chain.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Build {
    pub skills: [Option<u8>; PICKS],
    pub ultimate: Option<u8>,
    /// a, b or c (0 to 2), or as the last one the move on a button (from
    /// [`BLOWS`]); it ends with the first `None`.
    pub chain: [Option<u8>; CHAIN],
    /// What its player gets on top.
    #[serde(default)]
    pub bonus: Bonus,
}

pub const PICKS: usize = 3;
pub const CHAIN: usize = 5;
/// Blows there are: a, b and c.
pub const BLOWS: u8 = 3;
/// The chain of [`Build::auto`].
pub const PLAIN: [Option<u8>; CHAIN] = [Some(0), Some(0), Some(0), None, None];

impl Build {
    /// The moves button `slot` may have: specials 1 and 2 are the first's, 3
    /// and 4 the second's, the supers the third's.
    pub fn choices(slot: usize) -> std::ops::Range<usize> {
        slot * 2..slot * 2 + 2
    }

    /// Can a fighter with `skills` take it: moves it has, each on its button,
    /// and a chain to begin with?
    pub fn fits(&self, skills: &Skills) -> bool {
        let has = |k: usize| skills.get(k).is_some_and(|s| s.is_some());
        let own = |(slot, k): (usize, &Option<u8>)| {
            k.is_none_or(|k| {
                let n = usize::from(k);
                Self::choices(slot).contains(&n) && has(n) && Some(k) != self.ultimate
            })
        };
        self.ultimate == Self::auto(skills).ultimate
            && self.skills.iter().enumerate().all(own)
            && self.links()
    }

    /// Blows without a gap, and a move on a button only after them.
    fn links(&self) -> bool {
        let n = self.length();
        let last = |k: usize, c: u8| match c.checked_sub(BLOWS) {
            None => true,
            Some(slot) => {
                k > 0
                    && k + 1 == n
                    && self
                        .skills
                        .get(usize::from(slot))
                        .is_some_and(Option::is_some)
            }
        };
        let mut all = self.chain.iter().enumerate();
        n > 0 && all.all(|(k, c)| c.map_or(k >= n, |c| k < n && last(k, c)))
    }

    /// How many blows its chain has.
    pub fn length(&self) -> usize {
        self.chain.iter().take_while(|c| c.is_some()).count()
    }

    /// Put `c` in place `at` of the chain; `false` when it cannot go there.
    /// A move ends the chain.
    pub fn link(&mut self, at: usize, c: u8) -> bool {
        let mut new = *self;
        let n = self.length();
        if at >= CHAIN || at > n || (at == n && n > 0 && self.chain[n - 1] >= Some(BLOWS)) {
            return false;
        }
        new.chain[at] = Some(c);
        if c >= BLOWS {
            new.chain[at + 1..].fill(None);
        }
        let ok = new.links();
        if ok {
            *self = new;
        }
        ok
    }

    /// Take the last blow away; one always stays.
    pub fn unlink(&mut self) {
        if let Some(k) = self.length().checked_sub(1).filter(|k| *k > 0) {
            self.chain[k] = None;
        }
    }

    /// Put move `k` on its button.
    pub fn put(&mut self, k: u8) {
        if let Some(s) = self.skills.get_mut(usize::from(k) / 2) {
            *s = Some(k);
        }
    }

    /// The first move of each button, and light blows.
    pub fn auto(skills: &Skills) -> Self {
        let has = |k: &usize| skills[*k].is_some();
        // (a fighter with one super keeps it for the ultimate)
        let ultimate = has(&ULTIMATE)
            .then_some(ULTIMATE)
            .or_else(|| (SPECIALS..ULTIMATE).rev().find(has));
        let first = |slot: usize| {
            let k = Self::choices(slot).find(|k| has(k) && Some(*k) != ultimate);
            k.map(|k| k as u8)
        };
        Self {
            skills: std::array::from_fn(first),
            ultimate: ultimate.map(|k| k as u8),
            chain: PLAIN,
            ..Default::default()
        }
    }
}

/// Read the moves of `data`.
pub fn read(data: &CharData) -> Skills {
    let mut named = NAMED.map(|n| {
        let has = data.cmd.commands.iter().any(|c| c.name == n);
        has.then(|| Skill::of(n))
    });
    if named.iter().flatten().count() >= 3 {
        begins(data, &mut named);
        return named;
    }
    let defs: Vec<CommandDef> = data.cmd.commands.iter().map(CommandDef::compile).collect();
    let motion = |name: &String| defs.iter().any(|d| d.name == *name && special(d));
    let mut found: Vec<Skill> = Vec::new();
    for c in data.states.get(&-1).iter().flat_map(|s| &s.ctrls) {
        let Sctrl::ChangeState { value, .. } = &c.op else {
            continue;
        };
        let Some(state) = value.as_const().map(|v| v.to_i()) else {
            continue;
        };
        if !(200..10000).contains(&state) || !data.states.contains_key(&state) {
            continue;
        }
        let mut names = Vec::new();
        let codes = || c.triggerall.iter().chain(c.triggers.iter().flatten());
        codes().for_each(|t| asks(t, &mut names));
        let power = codes().filter_map(costs).max().unwrap_or(0);
        for command in names.into_iter().filter(motion) {
            match found.iter_mut().find(|s| s.command == command) {
                Some(s) => {
                    if !s.states.contains(&state) {
                        s.states.push(state);
                    }
                    if state < s.state {
                        (s.state, s.power) = (state, power);
                    }
                }
                None => found.push(Skill {
                    command,
                    state,
                    power,
                    states: vec![state],
                }),
            }
        }
    }
    // two commands for one move: the first is enough
    let mut seen = Vec::new();
    found.retain(|s| {
        let new = !seen.contains(&s.state);
        seen.push(s.state);
        new
    });
    let (mut supers, mut specials): (Vec<Skill>, Vec<Skill>) = found
        .into_iter()
        .partition(|s| (3000..5000).contains(&s.state) || s.power >= 2000);
    specials.sort_by_key(|s| s.state);
    supers.sort_by_key(|s| (s.power, s.state));
    let mut out = Skills::default();
    if supers.len() > 1 {
        out[ULTIMATE] = supers.pop();
    }
    // (the first two on a button each: [`Build::choices`])
    for (k, s) in [0, 2, 1, 3].into_iter().zip(specials) {
        out[k] = Some(s);
    }
    for (k, s) in supers.into_iter().take(SUPERS).enumerate() {
        out[SPECIALS + k] = Some(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Skills {
        NAMED.map(|n| Some(Skill::of(n)))
    }

    #[test]
    fn a_button_has_two_moves_to_choose_from() {
        let s = all();
        let auto = Build::auto(&s);
        assert_eq!(auto.skills, [Some(0), Some(2), Some(4)]);
        for k in 0..6u8 {
            let mut b = auto;
            b.put(k);
            assert_eq!(b.skills[usize::from(k) / 2], Some(k));
            let same = (0..PICKS).filter(|n| b.skills[*n] == auto.skills[*n]);
            assert_eq!(same.count(), PICKS - usize::from(k % 2), "{b:?}");
            assert!(b.fits(&s), "{b:?}");
        }
        // a move on another's button, the ultimate on one
        for bad in [[2, 0, 4], [0, 1, 4], [0, 4, 5], [0, 2, 6]] {
            let skills = bad.map(Some);
            assert!(!Build { skills, ..auto }.fits(&s), "{bad:?}");
        }
        // one it has not; the other of the two is left
        let mut few = all();
        few[0] = None;
        assert!(!auto.fits(&few));
        assert_eq!(Build::auto(&few).skills, [Some(1), Some(2), Some(4)]);
        few[1] = None;
        assert_eq!(Build::auto(&few).skills, [None, Some(2), Some(4)]);
    }

    #[test]
    fn a_chain_ends_with_a_move() {
        let s = all();
        let mut b = Build::auto(&s);
        assert!(b.link(3, 1) && b.link(4, 2));
        assert_eq!(b.chain, [0, 0, 0, 1, 2].map(Some));
        assert!(b.fits(&s) && !b.link(5, 0), "five at most");
        // a move on a button cuts what came after it, and nothing follows it
        assert!(b.link(2, BLOWS + 1));
        assert_eq!(b.chain, [Some(0), Some(0), Some(4), None, None]);
        assert!(b.fits(&s) && !b.link(3, 0) && !b.link(0, BLOWS));
        assert!(b.link(2, 2) && b.link(3, 0));
        // no gap, no button that is empty
        assert!(
            !Build {
                chain: [Some(0), None, Some(0), None, None],
                ..b
            }
            .fits(&s)
        );
        b.skills[2] = None;
        assert!(!b.link(2, BLOWS + 2));
        for _ in 0..9 {
            b.unlink();
        }
        assert_eq!(b.length(), 1);
    }
}
