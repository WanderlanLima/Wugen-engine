//! A character made fit for the servers' fairness rules: what the analysis
//! ([`crate::profile`]) blocks is taken out of its states, and constants far
//! from the usual come closer.
//!
//! The rules are met in the fight, not only on paper: a controller that
//! breaks one every frame is switched off instead of being written in a way
//! the analysis does not see, and one whose number is lowered fires once per
//! state. The result is an edit, with its own fingerprint; the author's name
//! stays and the changes are listed.

use std::collections::{BTreeMap, HashMap};

use rugen_cns::state::{Controller, StateDef};
use rugen_formats::text::{decode, section, strip_comment};
use rugen_proto::FairnessProfile;

use crate::peak;
use crate::profile::{Consts, Reading, Site, can_fire, examine, konst_i, num};

/// Longest pause a move keeps: under the 600 of the rule, and long enough for
/// a super with a scene.
const PAUSE: i32 = 500;
/// What one hit, one drain or one throw takes at most.
const HIT: i32 = 350;
const DRAIN: i32 = 300;
/// Life, attack and defence stay within these shares of the usual.
/// (the ends less than twice apart, which servers call unbalanced).
const STAT: [f32; 2] = [0.75, 1.4];
/// Power scores two edited fighters may be apart (servers allow 1.6).
const SCORE: [f32; 2] = [80.0, 125.0];
/// An edit can uncover the next thing (a throw's hit, then its state).
const ROUNDS: usize = 6;

/// One file of the character with states, as it is in memory.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A controller switched off, for this flag.
    Off { code: String, state: i32 },
    /// A number lowered, for this flag.
    Less {
        code: String,
        state: i32,
        from: String,
        to: i32,
    },
    /// `life`, `attack` or `defence`.
    Stat {
        name: &'static str,
        from: i32,
        to: i32,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Fit {
    pub before: FairnessProfile,
    pub after: FairnessProfile,
    pub changes: Vec<Change>,
}

/// Edit `texts` (in load order; `cns`: the one with the constants).
pub fn fit(texts: &mut [Text], cns: usize, localcoord: f32) -> Fit {
    let mut out = Fit::default();
    for round in 0..=ROUNDS {
        let states = parse(texts);
        let defs: BTreeMap<i32, StateDef> =
            states.iter().map(|(n, (_, s))| (*n, s.clone())).collect();
        let c = consts(texts, cns, localcoord);
        let (p, mut sites) = examine(c, &defs, Reading::Servers);
        // what they miss goes too: the copy is meant to be fair
        for s in examine(c, &defs, Reading::Exact).1 {
            if !sites.contains(&s) {
                sites.push(s);
            }
        }
        if round == 0 {
            out.before = p.clone();
        }
        out.after = p;
        if round == ROUNDS || sites.is_empty() {
            break;
        }
        let mut edits = Edits::default();
        for site in &sites {
            mend(site, &states, &mut edits, &mut out.changes);
        }
        if edits.0.is_empty() {
            break;
        }
        edits.apply(texts);
    }
    stats(texts, cns, localcoord, &mut out);
    out
}

/// A file of the character and what it becomes.
pub type Edited = (std::path::PathBuf, Vec<u8>);

/// What would make the character of `files` fit: the files that change.
pub fn plan(files: &crate::ContentFiles) -> crate::Result<(Vec<Edited>, Fit)> {
    plan_with(files, fit)
}

pub(crate) fn plan_with(
    files: &crate::ContentFiles,
    fit: impl Fn(&mut [Text], usize, f32) -> Fit,
) -> crate::Result<(Vec<Edited>, Fit)> {
    let src = crate::profile::sources(files)?;
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    let mut texts: Vec<Text> = Vec::new();
    for (name, path) in src.states {
        let Some(path) = path.filter(|p| !paths.contains(p)) else {
            continue;
        };
        let bytes =
            rugen_formats::vfs::read(&path).map_err(|e| crate::Error::Content(e.to_string()))?;
        paths.push(path);
        texts.push(Text { name, bytes });
    }
    let cns = src
        .cns
        .and_then(|c| paths.iter().position(|p| *p == c))
        .ok_or_else(|| crate::Error::Content("no constants file".into()))?;
    let old: Vec<Vec<u8>> = texts.iter().map(|t| t.bytes.clone()).collect();
    let mut fit = fit(&mut texts, cns, src.localcoord);
    // (neither is about the states)
    let height = crate::profile::analyze(files)?.height;
    (fit.before.height, fit.after.height) = (height, height);
    let edited = paths
        .into_iter()
        .zip(texts)
        .zip(old)
        .filter(|((_, t), o)| t.bytes != *o)
        .map(|((p, t), _)| (p, t.bytes))
        .collect();
    Ok((edited, fit))
}

pub(crate) fn consts(texts: &[Text], cns: usize, localcoord: f32) -> Consts {
    let text = texts.get(cns).map(|t| decode(&t.bytes)).unwrap_or_default();
    Consts::from_cns(&rugen_formats::def::Def::parse(&text), localcoord)
}

/// The states in use, each with the index of its file.
pub(crate) fn parse(texts: &[Text]) -> BTreeMap<i32, (usize, StateDef)> {
    let mut out = BTreeMap::new();
    for (i, t) in texts.iter().enumerate() {
        for s in rugen_cns::state::parse_states(&t.name, &decode(&t.bytes)).states {
            out.entry(s.no).or_insert((i, s));
        }
    }
    out
}

fn mend(
    site: &Site,
    states: &BTreeMap<i32, (usize, StateDef)>,
    edits: &mut Edits,
    changes: &mut Vec<Change>,
) {
    if site.code == "extreme_consts" {
        return; // with the other constants, at the end
    }
    let Some((file, state)) = states.get(&site.state) else {
        return;
    };
    let less = |from: &str, to: i32| Change::Less {
        code: site.code.into(),
        state: site.state,
        from: from.trim().into(),
        to,
    };
    if site.line == 0 {
        // the opponent's losses in a throw's state, scaled down together
        let taken: Vec<(&Controller, i32)> = state
            .controllers
            .iter()
            .filter(|c| c.kind == "lifeadd" && can_fire(c))
            .filter_map(|c| Some((c, taken_by(c)?)))
            .filter(|(_, v)| *v < 0)
            .collect();
        scale_down(*file, &taken, edits);
        let total = losses(&taken);
        changes.push(less(&total.to_string(), DRAIN));
        return;
    }
    let Some(c) = state.controllers.iter().find(|c| c.line == site.line) else {
        return;
    };
    match site.code {
        "long_pause" if site.state >= 0 => {
            changes.push(less(c.param("time").unwrap_or(""), PAUSE));
            edits.set(*file, c.line, "time", PAUSE.to_string());
            if num(c, "movetime").is_some_and(|m| m > PAUSE as f32) {
                edits.set(*file, c.line, "movetime", PAUSE.to_string());
            }
            edits.once(*file, c.line);
        }
        "one_hit_kill" => {
            let raw = c.param("damage").unwrap_or("").to_string();
            // the hit, and what goes through a guard
            let args = peak::split_args(&raw);
            let hit = args.first().and_then(|a| peak::capped(a, HIT));
            if let Some(hit) = hit {
                let mut v = vec![hit];
                for a in &args[1..] {
                    v.push(peak::capped(a, HIT).unwrap_or_else(|| (*a).into()));
                }
                let top = |t: &str| peak::of_text(t).map(|r| r.hi.ceil() as i32);
                let to = top(&v[0]).unwrap_or(HIT);
                // (only a number the servers misread: nothing changes)
                if top(args[0]) != Some(to) {
                    changes.push(less(&raw, to));
                }
                edits.set(*file, c.line, "damage", v.join(", "));
            } else if let Some((f, s)) = konst_i(c, "p2stateno").and_then(|n| states.get(&n)) {
                let site = Site {
                    code: site.code,
                    state: s.no,
                    line: 0,
                };
                if s.no != state.no || f != file {
                    mend(&site, states, edits, changes);
                }
            }
        }
        "target_life_add" => {
            changes.push(less(c.param("value").unwrap_or(""), -DRAIN));
            edits.set(*file, c.line, "value", (-DRAIN).to_string());
            edits.once(*file, c.line);
        }
        // the opponent's life set to nothing: the move still hurts, once
        "custom_state_kill" | "target_life_set" if c.kind.ends_with("lifeset") => {
            let kind = if c.kind == "lifeset" {
                "LifeAdd"
            } else {
                "TargetLifeAdd"
            };
            changes.push(less(c.param("value").unwrap_or(""), -DRAIN));
            edits.set(*file, c.line, "type", kind.into());
            edits.set(*file, c.line, "value", (-DRAIN).to_string());
            edits.once(*file, c.line);
        }
        _ => {
            if edits.off(*file, c.line) {
                changes.push(Change::Off {
                    code: site.code.into(),
                    state: site.state,
                });
            }
        }
    }
}

fn losses(taken: &[(&Controller, i32)]) -> i32 {
    taken
        .iter()
        .fold(0, |t: i32, (_, v)| t.saturating_add(v.saturating_neg()))
}

/// The most a `LifeAdd` takes, by either reading.
fn taken_by(c: &Controller) -> Option<i32> {
    let read = num(c, "value").map(|v| v as i32);
    let exact = peak::of_param(c, "value").map(|r| r.lo as i32);
    read.into_iter().chain(exact).min()
}

fn scale_down(file: usize, taken: &[(&Controller, i32)], edits: &mut Edits) {
    let total = losses(taken);
    for (c, v) in taken {
        let new = (i64::from(*v) * i64::from(DRAIN) / i64::from(total.max(1))) as i32;
        edits.set(file, c.line, "value", new.min(-1).to_string());
        if *v <= -50 {
            edits.once(file, c.line);
        }
    }
}

/// Life, attack and defence: into the usual range, then together until the
/// power score is one the servers pair with most others.
pub(crate) fn stats(texts: &mut [Text], cns: usize, localcoord: f32, out: &mut Fit) {
    let usual = Consts::default();
    let old = consts(texts, cns, localcoord);
    let was = [old.life, old.attack, old.defence];
    let base = [usual.life, usual.attack, usual.defence];
    let limit = |v: f32, base: i32| v.clamp(base as f32 * STAT[0], base as f32 * STAT[1]);
    let mut now = [0, 1, 2].map(|k| limit(was[k] as f32, base[k]));
    let mut p = out.after.clone();
    for _ in 0..8 {
        (p.life, p.attack, p.defence) = (now[0] as i32, now[1] as i32, now[2] as i32);
        // (a high-constants warning may be gone)
        if now[0] <= 1500.0 && now[1] <= 150.0 && now[2] <= 150.0 {
            p.flags
                .retain(|f| f.code != "high_consts" && f.code != "extreme_consts");
        }
        crate::profile::score(&mut p);
        let goal = p.power_score.clamp(SCORE[0], SCORE[1]);
        if (goal - p.power_score).abs() < 0.05 {
            break;
        }
        // the score goes with the square root of their product
        let k = libm::powf(goal / p.power_score.max(1.0), 2.0 / 3.0);
        for (v, b) in now.iter_mut().zip(base) {
            *v = limit(*v * k, b);
        }
    }
    let new = [p.life, p.attack, p.defence];
    let mut edits: Vec<(&str, i32)> = Vec::new();
    for (k, name) in ["life", "attack", "defence"].into_iter().enumerate() {
        if new[k] != was[k] {
            edits.push((name, new[k]));
            out.changes.push(Change::Stat {
                name,
                from: was[k],
                to: new[k],
            });
        }
    }
    if !edits.is_empty()
        && let Some(t) = texts.get_mut(cns)
    {
        for (key, v) in edits {
            t.bytes = set_in_section(&t.bytes, "data", key, &v.to_string());
        }
        out.after = p;
    }
}

/// `key = value` of the first `[section]` (added when it is not there).
pub fn set_in_section(bytes: &[u8], name: &str, key: &str, value: &str) -> Vec<u8> {
    let mut lines: Vec<Vec<u8>> = bytes.split(|b| *b == b'\n').map(<[u8]>::to_vec).collect();
    let mut head = None;
    for (i, l) in lines.iter().enumerate() {
        let text = decode(l);
        if let Some((n, _)) = section(&text) {
            if head.is_some() {
                break;
            }
            if n.trim_end().eq_ignore_ascii_case(name) {
                head = Some(i);
            }
        } else if head.is_some() && key_of(&text).as_deref() == Some(key) {
            lines[i] = line(key, value, l);
            return lines.join(&b'\n');
        }
    }
    let new = |like: &[u8]| line(key, value, like);
    match head {
        Some(i) => {
            let l = new(&lines[i]);
            lines.insert(i + 1, l);
        }
        None => {
            let like = lines.first().cloned().unwrap_or_default();
            lines.push(new(&like));
            let at = lines.len() - 1;
            lines.insert(at, format!("[{name}]").into_bytes());
        }
    }
    lines.join(&b'\n')
}

fn key_of(text: &str) -> Option<String> {
    let l = strip_comment(text);
    let (k, _) = l.split_once('=')?;
    Some(k.trim().to_ascii_lowercase())
}

/// The value of `key` in the first section `name` of a def.
pub fn get_in_section(bytes: &[u8], name: &str, key: &str) -> Option<String> {
    let text = decode(bytes);
    let is = |l: &str| section(l).map(|(n, _)| n.trim_end().eq_ignore_ascii_case(name));
    text.lines()
        .skip_while(|l| is(l) != Some(true))
        .skip(1)
        .take_while(|l| is(l).is_none())
        .find(|l| key_of(l).as_deref() == Some(key))
        .and_then(|l| Some(strip_comment(l).split_once('=')?.1.trim().to_string()))
}

/// A line with the ending of `like`.
fn line(key: &str, value: &str, like: &[u8]) -> Vec<u8> {
    let cr = if like.ends_with(b"\r") { "\r" } else { "" };
    format!("{key} = {value}{cr}").into_bytes()
}

/// What to write in which controller: file, line of its header.
#[derive(Default)]
pub(crate) struct Edits(HashMap<(usize, usize), BTreeMap<String, String>>);

impl Edits {
    pub(crate) fn set(&mut self, file: usize, line: usize, key: &str, value: String) {
        self.0
            .entry((file, line))
            .or_default()
            .insert(key.into(), value);
    }

    pub(crate) fn once(&mut self, file: usize, line: usize) {
        self.set(file, line, "persistent", "0".into());
    }

    /// It never fires again. `false`: already so.
    fn off(&mut self, file: usize, line: usize) -> bool {
        let e = self.0.entry((file, line)).or_default();
        e.insert("triggerall".into(), "0".into()).is_none()
    }

    pub(crate) fn apply(&self, texts: &mut [Text]) {
        for (i, t) in texts.iter_mut().enumerate() {
            if !self.0.keys().any(|(f, _)| *f == i) {
                continue;
            }
            let mut out: Vec<Vec<u8>> = Vec::new();
            let mut now: Option<&BTreeMap<String, String>> = None;
            for (n, l) in t.bytes.split(|b| *b == b'\n').enumerate() {
                let text = decode(l);
                if section(&text).is_some() {
                    now = self.0.get(&(i, n + 1));
                    out.push(l.to_vec());
                    for (k, v) in now.into_iter().flatten() {
                        out.push(line(k, v, l));
                    }
                    continue;
                }
                // (an old value goes; the other `triggerall` lines may stay)
                let old = now.is_some_and(|e| {
                    key_of(&text).is_some_and(|k| k != "triggerall" && e.contains_key(&k))
                });
                if !old {
                    out.push(l.to_vec());
                }
            }
            t.bytes = out.join(&b'\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cns: &str) -> (Fit, String) {
        let mut t = [Text {
            name: "a.cns".into(),
            bytes: cns.replace('\n', "\r\n").into_bytes(),
        }];
        let f = fit(&mut t, 0, 320.0);
        (f, decode(&t[0].bytes).replace("\r\n", "\n"))
    }

    #[test]
    fn what_blocks_is_gone_and_the_rest_stays() {
        let (f, text) = run("[Data]\nlife = 9000 ; much\nattack = 100\n
[Statedef -2]
[State -2, stop]
type = Pause
trigger1 = var(3) = 1
time = 999999
[State -2, god]
type = NotHitBy
trigger1 = 1
value = SCA
[State -2, fine]
type = VarSet
trigger1 = 1
v = 1
value = 2
[Statedef 200]
[State 200, kill]
type = HitDef
trigger1 = Time = 1
damage = 5000, 20
guardflag = MA
[State 200, long]
type = SuperPause
trigger1 = Time = 1
time = 900
movetime = 900
persistent = 1
[Statedef 300]
[State 300, grab]
type = HitDef
trigger1 = Time = 1
damage = 10
attr = S, NT
p2stateno = 310
[Statedef 310]
[State 310, a]
type = LifeAdd
trigger1 = Time = 1
value = -500
[State 310, b]
type = LifeAdd
trigger1 = Time = 9
value = -500
[State 310, c]
type = LifeSet
trigger1 = Time = 20
value = 0
");
        assert!(f.before.blocked());
        assert!(!f.after.blocked(), "{:?}", f.after.flags);
        assert!(f.after.power_score <= SCORE[1] + 0.1);
        // what it says is what the text now gives
        let again = examine(
            Consts::from_cns(&rugen_formats::def::Def::parse(&text), 320.0),
            &rugen_cns::state::parse_states("a", &text)
                .states
                .into_iter()
                .map(|s| (s.no, s))
                .collect(),
            Reading::Servers,
        );
        assert!(again.1.is_empty(), "{:?}", again.1);
        assert_eq!(again.0.power_score, f.after.power_score);
        assert!(text.contains("damage = 350, 20"), "{text}");
        assert!(text.contains("time = 500\n"), "{text}");
        assert!(!text.contains("persistent = 1"), "{text}");
        assert!(!text.contains("-500"), "{text}");
        assert!(text.contains("v = 1\nvalue = 2"), "{text}");
        // a second pass has nothing to do
        assert_eq!(run(&text).0.changes, []);
    }

    /// A number in a condition is no damage: the copy must not hit harder.
    #[test]
    fn a_misread_hit_keeps_its_damage() {
        let hit = |damage: &str| {
            run(&format!(
                "[Data]\nlife = 1000\n\n[Statedef 200]\n[State 200, a]\ntype = HitDef\n\
                 trigger1 = 1\ndamage = {damage}\nguardflag = MA\n"
            ))
        };
        // (a fighter with one weak hit also gets better constants)
        let moves = |f: &Fit| {
            let stat = |c: &&Change| matches!(c, Change::Stat { .. });
            f.changes.iter().filter(|c| !stat(c)).count()
        };
        let (f, text) = hit("cond(numhelper(1520), 14, 12), 6");
        assert!(f.before.blocked() && !f.after.blocked());
        assert_eq!(moves(&f), 0);
        assert_eq!(f.after.max_hit_damage, 14);
        let kept = "damage = cond(14, cond(numhelper(1520), 14, 12), 14), 6\n";
        assert!(text.contains(kept), "{text}");
        // a deadly branch the servers do not see; and through a guard
        let (f, text) = hit("cond(var(1), 1, 5000), 9999");
        assert!(!f.before.blocked());
        assert_eq!(moves(&f), 1);
        let kept = "damage = cond(350, cond(var(1), 1, 350), 350), 350\n";
        assert!(text.contains(kept), "{text}");
    }

    #[test]
    fn a_fair_fighter_is_left_alone() {
        let cns = "[Data]\nlife = 1000\n\n[Statedef 200]\n[State 200, a]\n\
                   type = HitDef\ntrigger1 = 1\ndamage = 300\nguardflag = MA\n";
        let (f, text) = run(cns);
        assert_eq!(f.changes, []);
        assert_eq!(text, cns);
    }

    /// Bytes that are no UTF-8 (Shift-JIS comments) come through.
    #[test]
    fn other_bytes_stay() {
        let mut t = [Text {
            name: "a".into(),
            bytes: b"; \x83\x65\x83\x58\n[Data]\nlife = 5000\n; \x83\x65".to_vec(),
        }];
        fit(&mut t, 0, 320.0);
        assert!(t[0].bytes.starts_with(b"; \x83\x65\x83\x58\n"));
        assert!(t[0].bytes.ends_with(b"\n; \x83\x65"));
        assert!(!decode(&t[0].bytes).contains("5000"));
    }
}
