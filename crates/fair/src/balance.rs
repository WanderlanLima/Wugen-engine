//! BALANCED: a copy of a fighter for servers with a balance of their own.
//! Prototype: nothing in the game calls it yet.
//!
//! Not a ceiling, which would make every strong hit the same: up to [`FREE`]
//! nothing changes, and above it damage bends towards a limit it never
//! reaches, so the harder of two hits stays the harder one. The limit is
//! higher for moves that cost more of the power bar. What the analysis
//! ([`Reading::Exact`]) cannot follow stays as it is.

use std::collections::{BTreeMap, BTreeSet};

use rugen_cns::code::Op;
use rugen_cns::state::{Controller, StateDef};
use rugen_cns::trigger::Trigger;
use rugen_formats::text::decode;

use crate::fit::{Change, Edits, Fit, Text, consts, parse, stats};
use crate::peak;
use crate::profile::{Reading, can_fire, examine, konst_i};

/// Damage no one touches.
const FREE: f64 = 250.0;
/// What a hit comes near to: a move for free, and with the whole bar.
const TOP: [f64; 2] = [350.0, 450.0];
/// The same through a guard.
const GUARD: f64 = 150.0;
/// Ticks a time stop holds the opponent.
const STOP: i32 = 180;
/// Longest a move is safe from hits, from one controller.
const SAFE: i32 = 120;

/// Where damage `d` goes, for a move costing `share` of the bar.
pub fn bend(d: f64, share: f64) -> f64 {
    if d <= FREE {
        return d;
    }
    let room = TOP[0] + (TOP[1] - TOP[0]) * share.clamp(0.0, 1.0) - FREE;
    // (a gentler bend than the slope 1 it leaves: 600 is well over 350)
    FREE + room * (1.0 - libm::exp(-(d - FREE) / 400.0))
}

type States = BTreeMap<i32, (usize, StateDef)>;

/// Edit `texts` like [`crate::fit::fit`], by the balanced rules.
pub fn balance(texts: &mut [Text], cns: usize, localcoord: f32) -> Fit {
    let mut out = Fit::default();
    let look = |texts: &[Text]| {
        let defs = parse(texts).into_iter().map(|(n, (_, s))| (n, s)).collect();
        examine(consts(texts, cns, localcoord), &defs, Reading::Exact).0
    };
    out.before = look(texts);
    shorten_stops(texts, &mut out.changes);
    let states = parse(texts);
    let cost = costs(&states);
    let mut edits = Edits::default();
    for (no, (file, s)) in &states {
        let share = cost.get(no).copied().unwrap_or(0.0);
        hits(*file, s, share, &mut edits, &mut out.changes);
    }
    drains(&states, &cost, &mut edits, &mut out.changes);
    edits.apply(texts);
    out.after = look(texts);
    stats(texts, cns, localcoord, &mut out);
    out
}

/// [`crate::fit::plan`] by the balanced rules.
pub fn plan(files: &crate::ContentFiles) -> crate::Result<(Vec<crate::fit::Edited>, Fit)> {
    crate::fit::plan_with(files, balance)
}

/// Does a fighter keep to the balanced limits? `Err`: what does not. Each
/// game asks this of the opponent's files: a server that plays balanced does
/// not know the limits itself.
pub fn kept(files: &crate::ContentFiles) -> crate::Result<std::result::Result<(), String>> {
    let p = crate::profile::analyze_exact(files)?;
    let bad = |what: String| Ok(Err(what));
    // (a scene that stops time is left alone by [`balance`] too)
    let block = |f: &&crate::CheatFlag| f.severity == crate::Severity::Block;
    let mut blocks = p.flags.iter().filter(block);
    if let Some(f) = blocks.find(|f| f.code != "long_pause") {
        return bad(f.detail.clone());
    }
    if f64::from(p.max_hit_damage) > TOP[1] + 5.0 {
        return bad(format!("hit {}", p.max_hit_damage));
    }
    let usual = crate::profile::Consts::default();
    for (what, v, base) in [
        ("life", p.life, usual.life),
        ("attack", p.attack, usual.attack),
        ("defence", p.defence, usual.defence),
    ] {
        if f64::from(v) > f64::from(base) * 1.41 {
            return bad(format!("{what} {v}"));
        }
    }
    let src = crate::profile::sources(files)?;
    let mut texts = Vec::new();
    for (name, path) in src.states {
        let Some(path) = path else { continue };
        let bytes =
            rugen_formats::vfs::read(&path).map_err(|e| crate::Error::Content(e.to_string()))?;
        texts.push(Text { name, bytes });
    }
    let mut stops = Vec::new();
    shorten_stops(&mut texts, &mut stops);
    if !stops.is_empty() {
        return bad("time stop".into());
    }
    Ok(Ok(()))
}

/// The share of the bar spent to be in a state, handed on to the states,
/// helpers and throws that follow from it.
fn costs(states: &States) -> BTreeMap<i32, f64> {
    let mut cost: BTreeMap<i32, f64> = BTreeMap::new();
    let mut next: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
    for (&no, (_, s)) in states.iter().filter(|(n, _)| **n >= 0) {
        let mut own = 0.0f64;
        let spent = |v: i32| f64::from(-v.min(0)) / 3000.0;
        if let Some(v) = s.poweradd.as_ref().and_then(|c| c.as_const()) {
            own = own.max(spent(v.to_i()));
        }
        for c in s.controllers.iter().filter(|c| can_fire(c)) {
            let to = |k: &str| konst_i(c, k);
            match c.kind.as_str() {
                "poweradd" => own = own.max(to("value").map_or(0.0, spent)),
                "helper" => {
                    // BEYOND JUMP: the helper that takes the power
                    if to("stateno") == Some(30850) {
                        own = own.max(match to("id") {
                            Some(1) => 0.25,
                            Some(2) => 0.5,
                            Some(3) => 1.0,
                            _ => 0.0,
                        });
                    }
                    next.entry(no).or_default().extend(to("stateno"));
                }
                "changestate" | "selfstate" | "targetstate" => {
                    next.entry(no).or_default().extend(to("value"));
                }
                "hitdef" => next
                    .entry(no)
                    .or_default()
                    .extend([to("p1stateno"), to("p2stateno")].into_iter().flatten()),
                _ => {}
            }
        }
        if own > 0.0 {
            cost.insert(no, own.min(1.0));
        }
    }
    let mut open: Vec<i32> = cost.keys().copied().collect();
    while let Some(no) = open.pop() {
        let c = cost[&no];
        for &t in next.get(&no).into_iter().flatten() {
            // (standing, being hit and the common states belong to no move)
            let of_a_move = (200..5000).contains(&t) || (6000..30000).contains(&t);
            if of_a_move && cost.get(&t).is_none_or(|o| *o < c) {
                cost.insert(t, c);
                open.push(t);
            }
        }
    }
    cost
}

fn hits(file: usize, s: &StateDef, share: f64, edits: &mut Edits, changes: &mut Vec<Change>) {
    for c in s.controllers.iter().filter(|c| can_fire(c)) {
        match c.kind.as_str() {
            "hitdef" | "projectile" => {
                let raw = c.param("damage").unwrap_or("");
                let args = peak::split_args(raw);
                let mut new: Vec<String> = vec![peak::bent(args[0], &|d| bend(d, share))];
                for a in &args[1..] {
                    new.push(peak::bent(a, &|d| d.min(GUARD)));
                }
                if new.iter().zip(&args).all(|(n, a)| n == a) {
                    continue;
                }
                let to = top(&new[0]);
                // A hit set again on every frame lands over and over, and three
                // times 350 kill as well as the original did. Alone in its
                // state it keeps landing (scenes wait for `MoveHit = 1`), but
                // only the first contact takes life. After lighter hits, that
                // contact may be theirs: it is set once instead.
                if c.kind == "hitdef" {
                    let alone = s.controllers.iter().filter(|o| o.kind == "hitdef").count() == 1;
                    if alone {
                        for n in &mut new {
                            *n = format!("cond(MoveContact, 0, {n})");
                        }
                    } else {
                        edits.once(file, c.line);
                    }
                }
                changes.push(less("damage", s.no, raw, to));
                edits.set(file, c.line, "damage", new.join(", "));
            }
            "nothitby" if s.no >= 0 => {
                let long = peak::of_param(c, "time").is_some_and(|r| r.hi > f64::from(SAFE));
                if long {
                    changes.push(less(
                        "long_invuln",
                        s.no,
                        c.param("time").unwrap_or(""),
                        SAFE,
                    ));
                    edits.set(file, c.line, "time", SAFE.to_string());
                }
            }
            _ => {}
        }
    }
}

/// Life taken without a hit: `TargetLifeAdd`, and `LifeAdd` / `LifeSet` in
/// states only the opponent is put in. A state's losses count together.
fn drains(
    states: &States,
    cost: &BTreeMap<i32, f64>,
    edits: &mut Edits,
    changes: &mut Vec<Change>,
) {
    let custom = customs(states);
    for (no, (file, s)) in states {
        let share = cost.get(no).copied().unwrap_or(0.0);
        let taken: Vec<(&Controller, f64)> = s
            .controllers
            .iter()
            .filter(|c| can_fire(c))
            .filter_map(|c| {
                let own = custom.contains(no);
                let v = || peak::of_param(c, "value").map(|r| -r.lo);
                let v = match c.kind.as_str() {
                    "targetlifeadd" => v()?,
                    "lifeadd" if own => v()?,
                    // (to nothing, or to a value that is not known)
                    "targetlifeset" => 1000.0,
                    "lifeset" if own => 1000.0,
                    _ => return None,
                };
                // (no one has more life than this to lose)
                (v > 0.0).then_some((c, v.min(1000.0)))
            })
            .collect();
        let total: f64 = taken.iter().map(|(_, v)| v).sum();
        let goal = bend(total, share);
        if goal >= total {
            continue;
        }
        let most = level(taken.iter().map(|(_, v)| *v).collect(), goal)
            .round()
            .max(1.0);
        for (c, _) in taken.iter().filter(|(_, v)| *v > most) {
            let raw = c.param("value").unwrap_or("").trim();
            let set = c.kind.ends_with("lifeset");
            // a loss that hangs on something (the life left, often) goes on
            // doing so, down to the limit
            let loss = match (peak::of_text(raw).and_then(|r| r.exact()), set) {
                (Some(_), _) => None,
                (None, false) => Some(format!("({raw})")),
                (None, true) if c.kind == "lifeset" => Some(format!("(({raw}) - Life)")),
                (None, true) => Some(format!("(({raw}) - (Target, Life))")),
            };
            let to = -(most as i32);
            let new = loss.map_or(to.to_string(), |l| format!("cond({l} < {to}, {to}, {l})"));
            changes.push(less("drain", *no, raw, to));
            match c.kind.as_str() {
                "lifeset" => edits.set(*file, c.line, "type", "LifeAdd".into()),
                "targetlifeset" => edits.set(*file, c.line, "type", "TargetLifeAdd".into()),
                _ => {}
            }
            edits.set(*file, c.line, "value", new);
            if most > 50.0 {
                edits.once(*file, c.line);
            }
        }
    }
}

/// The states an opponent is put in, and the ones those lead to.
fn customs(states: &States) -> BTreeSet<i32> {
    let mut custom: BTreeSet<i32> = BTreeSet::new();
    for (_, s) in states.values() {
        for c in &s.controllers {
            custom.extend(match c.kind.as_str() {
                "hitdef" | "projectile" => konst_i(c, "p2stateno"),
                "targetstate" => konst_i(c, "value"),
                _ => None,
            });
        }
    }
    let mut open: Vec<i32> = custom.iter().copied().collect();
    while let Some(no) = open.pop() {
        for c in states.get(&no).iter().flat_map(|(_, s)| &s.controllers) {
            // (the common states are everyone's)
            let to = (c.kind == "changestate").then(|| konst_i(c, "value"));
            if let Some(to) = to.flatten().filter(|n| *n >= 200)
                && !(5000..6000).contains(&to)
                && custom.insert(to)
            {
                open.push(to);
            }
        }
    }
    custom
}

/// The most each of `all` may be for them to add up to `goal`: the small
/// ones stay whole.
fn level(mut all: Vec<f64>, goal: f64) -> f64 {
    all.sort_by(f64::total_cmp);
    let (mut left, mut n) = (goal, all.len() as f64);
    for v in all {
        if v * n >= left {
            return left / n;
        }
        left -= v;
        n -= 1.0;
    }
    f64::INFINITY
}

fn less(code: &str, state: i32, from: &str, to: i32) -> Change {
    Change::Less {
        code: code.into(),
        state,
        from: from.trim().into(),
        to,
    }
}

fn top(damage: &str) -> i32 {
    let first = peak::split_args(damage).first().copied().unwrap_or("");
    peak::of_text(first).map_or(0, |r| r.hi.ceil() as i32)
}

/// Time stops held by a helper (a long `Pause` in -2 / -3 while
/// `NumHelper(id)`): the helper leaves by its own way out, only sooner.
fn shorten_stops(texts: &mut [Text], changes: &mut Vec<Change>) {
    let states = parse(texts);
    let mut done: BTreeSet<i32> = BTreeSet::new();
    let mut add: Vec<(usize, usize, String)> = Vec::new();
    for no in [-3, -2] {
        let Some((_, s)) = states.get(&no) else {
            continue;
        };
        for c in &s.controllers {
            let long = peak::of_param(c, "time").is_some_and(|r| r.hi >= 600.0);
            if c.kind != "pause" || !long {
                continue;
            }
            let Some((id, starts)) = holder(c) else {
                continue;
            };
            let state = states
                .values()
                .flat_map(|(_, s)| &s.controllers)
                .filter(|h| h.kind == "helper" && konst_i(h, "id") == Some(id))
                .find_map(|h| konst_i(h, "stateno"))
                .unwrap_or(id);
            let Some((file, hold)) = states.get(&state) else {
                continue;
            };
            // the general way out: not one for a fighter by name
            let named = |c: &Controller| {
                c.triggerall
                    .iter()
                    .flat_map(|t| &t.ops)
                    .any(|o| matches!(o, Op::Trigger(Trigger::NameIs { .. })))
            };
            let out = hold
                .controllers
                .iter()
                .find(|c| c.kind == "changestate" && !named(c) && konst_i(c, "value").is_some());
            let Some(out) = out.filter(|_| done.insert(state)) else {
                continue;
            };
            // (a copy has its short way out already)
            let soon = |t: &rugen_cns::code::Code| match t.ops[..] {
                [Op::Trigger(Trigger::Time), Op::Int(n), Op::Ge] => n <= starts + STOP,
                _ => false,
            };
            if out.triggers.iter().any(|g| g.len() == 1 && soon(&g[0])) {
                continue;
            }
            let text = decode(&texts[*file].bytes);
            let same: String = text
                .lines()
                .skip(out.line)
                .take_while(|l| rugen_formats::text::section(l).is_none())
                .filter(|l| {
                    l.trim_start()
                        .to_ascii_lowercase()
                        .starts_with("triggerall")
                })
                .map(|l| format!("{l}\n"))
                .collect();
            let to = konst_i(out, "value").unwrap_or(0);
            add.push((
                *file,
                out.line,
                format!(
                    "[State {state}, balanced]\ntype = ChangeState\n{same}\
                     trigger1 = Time >= {}\nvalue = {to}\nignorehitpause = 1\n",
                    starts + STOP
                ),
            ));
            changes.push(less(
                "time_stop",
                state,
                c.param("time").unwrap_or(""),
                STOP,
            ));
        }
    }
    add.sort();
    for (file, line, new) in add.into_iter().rev() {
        let t = &mut texts[file];
        let mut lines: Vec<&[u8]> = t.bytes.split(|b| *b == b'\n').collect();
        let cr = lines.get(line - 1).is_some_and(|l| l.ends_with(b"\r"));
        let new = new.trim_end().replace('\n', if cr { "\r\n" } else { "\n" })
            + if cr { "\r" } else { "" };
        lines.insert(line - 1, new.as_bytes());
        t.bytes = lines.join(&b'\n');
    }
}

/// `NumHelper(id)` among the conditions, and the helper's `Time` it starts at.
fn holder(c: &Controller) -> Option<(i32, i32)> {
    let all = || c.triggerall.iter().chain(c.triggers.iter().flatten());
    let id = all().find_map(|t| {
        t.ops.windows(2).find_map(|w| match w {
            [Op::Int(id), Op::Trigger(Trigger::NumHelper)] => Some(*id),
            _ => None,
        })
    })?;
    let starts = all()
        .find_map(|t| {
            t.ops.windows(3).find_map(|w| match w {
                [Op::Trigger(Trigger::Time), Op::Int(n), Op::Ge | Op::Gt] => Some(*n),
                _ => None,
            })
        })
        .unwrap_or(0);
    Some((id, starts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cns: &str) -> (Fit, String) {
        let mut t = [Text {
            name: "a.cns".into(),
            bytes: format!("[Data]\nlife = 1000\n{cns}").into_bytes(),
        }];
        let f = balance(&mut t, 0, 320.0);
        (f, decode(&t[0].bytes).to_string())
    }

    #[test]
    fn harder_stays_harder() {
        let mut last = 0.0;
        for d in [10.0, 250.0, 251.0, 300.0, 600.0, 1000.0, 1500.0] {
            let b = bend(d, 0.0);
            assert!(b > last && b <= d && b < 350.0, "{d}: {b}");
            assert!(bend(d, 1.0) >= b && bend(d, 1.0) < 450.0);
            last = b;
        }
        assert_eq!(bend(250.0, 0.0), 250.0);
        assert!((bend(1000.0, 1.0) - 419.0).abs() < 1.0);
    }

    #[test]
    fn the_price_follows_the_move() {
        let (f, text) = run("[Statedef 3000]\npoweradd = -3000\n[State 3000, go]\n\
             type = ChangeState\ntrigger1 = MoveHit\nvalue = 3010\n\
             [Statedef 3010]\n[State 3010, hit]\ntype = HitDef\ntrigger1 = 1\n\
             damage = 99999, 5000\n[Statedef 200]\n[State 200, hit]\ntype = HitDef\n\
             trigger1 = 1\ndamage = cond(var(1), 99999, 60), 5\n");
        assert!(
            text.contains("damage = cond(MoveContact, 0, 450), cond(MoveContact, 0, 150)\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "damage = cond(MoveContact, 0, cond(var(1), 350, 60)), cond(MoveContact, 0, 5)\n"
            ),
            "{text}"
        );
        assert_eq!(f.after.max_hit_damage, 450);
    }

    #[test]
    fn a_lowered_hit_does_not_repeat() {
        let (_, text) = run("[Statedef 802]\n[State 802, hit]\ntype = HitDef\n\
             trigger1 = 1\ndamage = 9999999, 99999\n[State 802, light]\n\
             type = HitDef\ntrigger1 = 1\ndamage = 20\n");
        let hits: Vec<&str> = text.split("[State 802").skip(1).collect();
        assert!(hits[0].contains("damage = 350, 150\n"), "{text}");
        assert!(hits[0].contains("persistent = 0\n"), "{text}");
        assert!(!hits[1].contains("persistent"), "{text}");
    }

    #[test]
    fn what_is_absurd_does_not_eat_what_is_fair() {
        let (_, text) = run("[Statedef 200]\n[State 200, hit]\ntype = HitDef\n\
             trigger1 = 1\ndamage = 20\np2stateno = 210\n[Statedef 210]\n\
             [State 210, a]\ntype = LifeAdd\ntrigger1 = Time = 9\nvalue = -100\n\
             [State 210, b]\ntype = LifeAdd\ntrigger1 = Time = 9\nvalue = -99999999\n");
        assert!(text.contains("value = -100\n"), "{text}");
        assert!(text.contains("value = -238\n"), "{text}");
        assert_eq!(level(vec![200.0, 1000.0], 380.0), 190.0);
    }

    #[test]
    fn a_loss_that_hangs_on_life_is_followed_and_limited() {
        let (f, text) = run("[Statedef 200]\n[State 200, hit]\ntype = HitDef\n\
             trigger1 = 1\ndamage = 20\np2stateno = 210\n[Statedef 210]\n\
             [State 210, on]\ntype = ChangeState\ntrigger1 = Time = 9\nvalue = 220\n\
             [State 210, swap]\ntype = LifeSet\ntrigger1 = Time = 5\nvalue = P2Life\n\
             [Statedef 220]\n[State 220, end]\ntype = LifeAdd\ntrigger1 = 1\n\
             value = -Life\n");
        assert!(f.after.max_hit_damage < 400, "{:?}", f.after);
        assert!(
            text.contains("value = cond(((P2Life) - Life) < -335, -335, ((P2Life) - Life))\n"),
            "{text}"
        );
        assert!(
            text.contains("value = cond((-Life) < -335, -335, (-Life))\n"),
            "{text}"
        );
    }

    #[test]
    fn a_time_stop_ends_sooner() {
        let (_, text) = run("[Statedef -2]\n[State -2, stop]\ntype = Pause\n\
             triggerall = NumHelper(80) = 1\ntrigger1 = (Helper(80), Time >= 75)\n\
             time = 999999\n[Statedef 80]\n[State 80, dio]\ntype = ChangeState\n\
             triggerall = Name = \"dio\"\ntrigger1 = 1\nvalue = 81\n\
             [State 80, end]\ntype = ChangeState\ntriggerall = Root, StateNo != 3000\n\
             trigger1 = Time >= 700\nvalue = 81\n[Statedef 81]\n");
        let new = "[State 80, balanced]\ntype = ChangeState\n\
             triggerall = Root, StateNo != 3000\ntrigger1 = Time >= 255\nvalue = 81\n\
             ignorehitpause = 1\n[State 80, end]\n";
        assert!(text.contains(new), "{text}");
        // the copy of a copy: nothing more to shorten
        let mut t = [Text {
            name: "a.cns".into(),
            bytes: text.into_bytes(),
        }];
        let mut more = Vec::new();
        shorten_stops(&mut t, &mut more);
        assert!(more.is_empty(), "{more:?}");
    }

    #[test]
    fn an_execution_becomes_a_strong_hit() {
        let (_, text) = run("[Statedef 200]\n[State 200, hit]\ntype = HitDef\n\
             trigger1 = 1\ndamage = 20\np2stateno = 210\n[Statedef 210]\n\
             [State 210, ko]\ntype = LifeSet\ntrigger1 = Time >= 3\nvalue = 0\n");
        assert!(text.contains("type = LifeAdd\nvalue = -335\n"), "{text}");
        assert!(!text.contains("LifeSet"), "{text}");
    }
}
