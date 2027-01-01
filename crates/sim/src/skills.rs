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

/// The ki `data` asks for its blows, by the letter alone (`power >= 200` next
/// to `command = "c"`): the least of them, 0 where one asks for none.
pub fn blows(data: &CharData) -> [i32; 3] {
    let mut out = [None::<i32>; 3];
    let ctrls = [-3, -2, -1]
        .iter()
        .filter_map(|no| data.states.get(no))
        .flat_map(|s| &s.ctrls)
        .filter(|c| matches!(c.op, Sctrl::ChangeState { .. }));
    for c in ctrls {
        for group in &c.triggers {
            let codes = || c.triggerall.iter().chain(group);
            let mut names = Vec::new();
            codes().for_each(|t| asks(t, &mut names));
            let [name] = names.as_slice() else {
                continue;
            };
            let Some(k) = ["a", "b", "c"].iter().position(|n| n == name) else {
                continue;
            };
            let cost = codes().filter_map(costs).max().unwrap_or(0);
            out[k] = Some(out[k].map_or(cost, |n| n.min(cost)));
        }
    }
    out.map(Option::unwrap_or_default)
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
    /// Its moves cost less ki.
    Focus,
    /// It gets more ki.
    Energy,
    /// Its hits give back some of the life they take.
    Drain,
    /// With little life left it hits harder.
    Fury,
    /// Once a fight it lives through what would end it.
    Last,
}

impl Bonus {
    /// Those a player chooses from.
    pub const ALL: [Self; 8] = [
        Self::Power,
        Self::Guard,
        Self::Speed,
        Self::Focus,
        Self::Energy,
        Self::Drain,
        Self::Fury,
        Self::Last,
    ];
}

/// Items a build may have: those of [`crate::perks`] that do something in an
/// arena (no broken limbs, worlds or gauge there, and nobody to take a boon
/// from but another player).
pub const ITEMS: [u8; 15] = [0, 1, 2, 3, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

/// What a fighter takes to an arena besides its moves, which are all on its
/// buttons: two items and a passive.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub struct Build {
    /// Each once a round.
    pub items: [Option<u8>; 2],
    pub bonus: Bonus,
}

/// The move of `skills` that is the ultimate. (A fighter with one super keeps
/// it for that.)
pub fn ultimate(skills: &Skills) -> Option<u8> {
    let has = |k: &usize| skills[*k].is_some();
    let k = has(&ULTIMATE)
        .then_some(ULTIMATE)
        .or_else(|| (SPECIALS..ULTIMATE).rev().find(has));
    k.map(|k| k as u8)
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
    // (the first two on a button each)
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

    #[test]
    fn a_fighter_with_one_super_keeps_it_for_the_ultimate() {
        let mut s: Skills = NAMED.map(|n| Some(Skill::of(n)));
        assert_eq!(ultimate(&s), Some(6));
        s[ULTIMATE] = None;
        assert_eq!(ultimate(&s), Some(5));
        s[5] = None;
        assert_eq!(ultimate(&s), Some(4));
        s[4] = None;
        assert_eq!(ultimate(&s), None);
    }

    #[test]
    fn a_recording_from_before_the_items_still_reads() {
        let old = r#"{"skills":[0,2,4],"ultimate":6,"chain":[0,0,0,null,null],"bonus":"guard"}"#;
        let b: Build = serde_json::from_str(old).unwrap();
        assert_eq!((b.items, b.bonus), ([None; 2], Bonus::Guard));
    }
}
