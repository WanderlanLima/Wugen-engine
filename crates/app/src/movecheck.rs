//! CONFERIR GOLPES of the Modo Adm: every special move of a fighter, done
//! against itself standing still at three distances, and what came of each.
//! It is the engine's own simulation, away from the screen: nothing is drawn
//! and nobody has to play.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use rugen_cns::cmd::{Command, Key};
use rugen_cns::state::MoveType;
use rugen_sim::{Buttons, CharData, Stage, World};

/// Between the two, in the fighter's own pixels.
const APART: [f32; 3] = [45.0, 110.0, 200.0];
/// Ticks a move may take (40 s).
const LONG: usize = 2400;
/// Moves looked at: a fighter has some ten.
const MOST: usize = 40;

/// What came of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It took this much life at its best.
    Hits(i32),
    /// It comes out and never touches somebody who stands still: a counter,
    /// something that makes the fighter stronger, or a blow that misses.
    Misses,
    /// The buttons do nothing.
    Dead,
    /// One of the two never gets to move again.
    Stuck,
    /// The simulation broke.
    Broken,
}

impl Verdict {
    pub fn bad(self) -> bool {
        matches!(self, Self::Dead | Self::Stuck | Self::Broken)
    }
}

/// How a move went once.
#[derive(Clone, Copy, Debug, Default)]
struct Try {
    started: bool,
    damage: i32,
    touched: bool,
    /// The fighter, and the other one, could move again.
    back: bool,
    free: bool,
}

fn judge(all: &[Option<Try>]) -> Verdict {
    if all.iter().any(Option::is_none) {
        return Verdict::Broken;
    }
    let ran = || all.iter().flatten().filter(|t| t.started);
    if ran().next().is_none() {
        Verdict::Dead
    } else if ran().any(|t| !t.back || !t.free) {
        Verdict::Stuck
    } else {
        match ran().map(|t| t.damage).max() {
            Some(d) if d > 0 => Verdict::Hits(d),
            _ if ran().any(|t| t.touched) => Verdict::Hits(0),
            _ => Verdict::Misses,
        }
    }
}

/// `b` with a key of a command held, for somebody who faces right.
fn press(b: &mut Buttons, k: Key) {
    match k {
        Key::U => b.u = true,
        Key::D => b.d = true,
        Key::F => b.r = true,
        Key::B => b.l = true,
        Key::UF => (b.u, b.r) = (true, true),
        Key::UB => (b.u, b.l) = (true, true),
        Key::DF => (b.d, b.r) = (true, true),
        Key::DB => (b.d, b.l) = (true, true),
        Key::A => b.a = true,
        Key::Bt => b.b = true,
        Key::C => b.c = true,
        Key::X => b.x = true,
        Key::Y => b.y = true,
        Key::Z => b.z = true,
        Key::S => b.s = true,
    }
}

/// What a player does for a command: three ticks a step, a charge as long as
/// it asks.
fn script(c: &Command) -> Vec<Buttons> {
    let n = c.elems.len();
    let pace = usize::try_from(c.time).unwrap_or(0) / n.max(1);
    let step = if n > 1 { pace.clamp(1, 3) } else { 3 };
    let (mut out, mut held) = (Vec::new(), Vec::<Key>::new());
    for (i, e) in c.elems.iter().enumerate() {
        if e.hold {
            held.extend(&e.keys);
        }
        let mut rest = Buttons::default();
        held.iter().for_each(|k| press(&mut rest, *k));
        let mut b = rest;
        e.keys.iter().for_each(|k| press(&mut b, *k));
        // the same key again: it is let go of in between
        if i > 0 && !e.hold && c.elems[i - 1].keys == e.keys {
            out.extend(std::iter::repeat_n(rest, step.min(2)));
        }
        let charge = usize::try_from(e.release.unwrap_or(0)).unwrap_or(0);
        out.extend(std::iter::repeat_n(b, charge.max(step)));
        if e.release.is_some() && i + 1 == n {
            out.push(Buttons::default());
        }
    }
    out
}

/// A fighter that stands, walks, jumps, guards or was hit does no move.
fn quiet(state: i32) -> bool {
    matches!(state, 0 | 10..=12 | 20 | 21 | 40..=52 | 60 | 100 | 101 | 105 | 106 | 115)
        || matches!(state, 120..=155 | 5000..=5299)
}

/// The moves worth a look: motions, and what is called a special.
fn moves(data: &CharData) -> Vec<Command> {
    let mut seen = BTreeSet::new();
    let special = |c: &&Command| {
        let name = c.name.to_lowercase();
        let named = ["skill", "super", "ult", "special", "hyper"];
        let button = |k: &Key| !k.is_direction();
        let last = c.elems.last();
        last.is_some_and(|l| !l.hold && l.keys.iter().any(button))
            // (the BEYOND's superdash is state 60, a run like any other here)
            && !["recovery", "hold", "superdash"].iter().any(|p| name.starts_with(p))
            && (c.elems.len() > 2 || named.iter().any(|n| name.contains(n)))
    };
    let all = data.cmd.commands.iter().filter(special);
    let new = all.filter(|c| seen.insert(c.name.to_lowercase()));
    new.take(MOST).cloned().collect()
}

/// The two of them, their gauges full, before any move.
fn ready(data: &Arc<CharData>) -> anyhow::Result<World> {
    let mut stage = Stage::default();
    (stage.bound_left, stage.bound_right) = (-400.0, 400.0);
    stage.zoom_out = 0.6;
    let mut w = World::new(stage, 7);
    w.round.config.round_time = -1;
    w.add_player(data.clone(), 0, 1);
    w.add_player(data.clone(), 1, 2);
    w.start_round();
    let none = Buttons::default();
    let mut n = 0;
    while w.round.round_state() < 2 || !w.players[0].ctrl {
        anyhow::ensure!(n < 4000, "the round never starts");
        w.step(&[none, none]);
        n += 1;
    }
    // (many fill a gauge of their own while START is held)
    let charge = Buttons { s: true, ..none };
    for i in 0..700 {
        w.step(&[if i < 460 { charge } else { none }, none]);
    }
    Ok(w)
}

fn attempt(ready: &World, keys: &[Buttons], apart: f32) -> Try {
    let none = Buttons::default();
    let mut w = ready.clone();
    w.players[0].pos[0] = -apart / 2.0;
    w.players[1].pos[0] = apart / 2.0;
    for _ in 0..90 {
        w.step(&[none, none]);
    }
    w.players[0].power = w.players[0].power_max;
    let full = w.players[1].life_max;
    w.players[1].life = full;
    let (mut t, mut last) = (Try::default(), full);
    // when it began, and when the fighter was back
    let (mut from, mut back) = (0, 0);
    for f in 0..LONG {
        w.step(&[keys.get(f).copied().unwrap_or(none), none]);
        let (p, q) = (&w.players[0], &w.players[1]);
        if !t.started && !quiet(p.state_no) {
            (t.started, from) = (true, f);
        }
        t.touched |= q.move_type == MoveType::H || q.state_owner != q.data;
        t.damage += (last - q.life).max(0);
        if t.started && !t.back && p.ctrl && quiet(p.state_no) {
            (t.back, back) = (true, f);
        }
        t.free |= t.back && q.ctrl;
        last = w.players[1].life;
        // (nobody is knocked out: the next blows count too)
        if last * 2 < full {
            (w.players[1].life, last) = (full, full);
        }
        let given_up = !t.started && f > keys.len() + 30;
        let over = t.back && f > back + 90 && (t.free || f > back + 700);
        if given_up || over && f > from {
            break;
        }
    }
    if t.started && !(t.back && t.free) {
        let at = |i: usize| {
            let p = &w.players[i];
            (p.state_no, p.ctrl, p.move_type, p.pos[0] as i32, p.life)
        };
        log::info!("{apart}: left in {:?} and {:?}", at(0), at(1));
    }
    t
}

/// Do every move of the fighter in `def`. `told`: how far, 0..1; `false`
/// stops it.
pub fn check(
    def: &Path,
    data: &Path,
    told: &mut dyn FnMut(f32) -> bool,
) -> anyhow::Result<Vec<(String, Verdict)>> {
    let char = CharData::load_with_data(def, data)?;
    let start = catch_unwind(AssertUnwindSafe(|| ready(&char)));
    let start = start.map_err(|_| anyhow::anyhow!("the simulation broke"))??;
    let all = moves(&char);
    let mut out = Vec::new();
    for (i, c) in all.iter().enumerate() {
        anyhow::ensure!(told(i as f32 / all.len() as f32), "stopped");
        let keys = script(c);
        let one =
            |apart: &f32| catch_unwind(AssertUnwindSafe(|| attempt(&start, &keys, *apart))).ok();
        let tries: Vec<Option<Try>> = APART.iter().map(one).collect();
        out.push((c.name.clone(), judge(&tries)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_is_judged_by_its_worst_and_its_best() {
        let good = Try {
            started: true,
            damage: 40,
            touched: true,
            back: true,
            free: true,
        };
        let far = Try {
            damage: 0,
            touched: false,
            ..good
        };
        assert_eq!(judge(&[Some(good), Some(far)]), Verdict::Hits(40));
        assert_eq!(judge(&[Some(far); 3]), Verdict::Misses);
        assert_eq!(judge(&[Some(Try::default()); 3]), Verdict::Dead);
        let held = Try {
            free: false,
            ..good
        };
        assert_eq!(judge(&[Some(good), Some(held)]), Verdict::Stuck);
        assert_eq!(judge(&[Some(good), None]), Verdict::Broken);
        assert!(!Verdict::Misses.bad() && Verdict::Stuck.bad());
    }
}
