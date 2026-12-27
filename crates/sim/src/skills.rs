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
}

/// What each button does; `None` when the fighter has no such move.
pub type Skills = [Option<Skill>; SLOTS];

/// Commands `code` wants done (not `command != "x"`).
fn asks(code: &Code, out: &mut Vec<String>) {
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

/// Read the moves of `data`.
pub fn read(data: &CharData) -> Skills {
    let named = NAMED.map(|n| {
        let has = data.cmd.commands.iter().any(|c| c.name == n);
        has.then(|| Skill {
            command: n.into(),
            state: 0,
            power: 0,
        })
    });
    if named.iter().flatten().count() >= 3 {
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
                    if state < s.state {
                        (s.state, s.power) = (state, power);
                    }
                }
                None => found.push(Skill {
                    command,
                    state,
                    power,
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
    for (k, s) in specials.into_iter().take(SPECIALS).enumerate() {
        out[k] = Some(s);
    }
    for (k, s) in supers.into_iter().take(SUPERS).enumerate() {
        out[SPECIALS + k] = Some(s);
    }
    out
}
