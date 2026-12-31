//! What each move of a fighter does, found out by doing it: for the screen
//! where a player picks some of them ([`crate::skills::Build`]).

use std::sync::Arc;

use crate::skills::{BLOWS, Build, CHAIN};
use crate::{Buttons, CharData, Stage, World};

/// What a move did to somebody who only stands there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trial {
    pub damage: i32,
    /// It also reached one far away.
    pub far: bool,
    /// The sprite (group, number) of the fighter doing it.
    pub pose: Option<(u16, u16)>,
    /// It only comes out once its fighter has lost life.
    pub hurt: bool,
}

/// The fighter against itself on a free floor, before any move; `None` when
/// the round never starts.
pub fn range(data: &Arc<CharData>) -> Option<World> {
    range_on(data, crate::free::Free::new(true))
}

/// The same in an Arena Brawl whose blows leave their element on the ground.
pub fn brawl(data: &Arc<CharData>) -> Option<World> {
    let mut free = crate::free::Free::brawl(None);
    free.feel.wild.elements = true;
    range_on(data, free)
}

fn range_on(data: &Arc<CharData>, free: crate::free::Free) -> Option<World> {
    let mut w = World::new(Stage::default(), 7);
    w.round.config.round_time = -1;
    w.add_player(data.clone(), 0, 1);
    w.add_player(data.clone(), 1, 2);
    w.free = free;
    for _ in 0..4000 {
        if w.round.round_state() == 2 && w.players[0].ctrl {
            return Some(w);
        }
        w.step(&[]);
    }
    None
}

/// Do move `k` of [`crate::skills::Skills`] near and far in `range`.
pub fn trial(range: &World, k: usize) -> Trial {
    let hurt = !begins(range, k);
    let mut out = tried(range, k, NEAR, hurt, &mut |_| ());
    out.far = tried(range, k, AWAY, hurt, &mut |_| ()).damage > 0;
    out.hurt = hurt && out.pose.is_some();
    out
}

/// Do move `k` again (from further when it is `far`) for `see` to look at,
/// tick by tick.
pub fn watch(range: &World, k: usize, far: bool, see: &mut dyn FnMut(&World)) {
    let hurt = !begins(range, k);
    tried(range, k, if far { SHOWN } else { NEAR }, hurt, see);
}

/// How far apart they stand (in the floor's units), and the most ticks a move
/// is given.
const NEAR: f32 = 45.0;
const AWAY: f32 = 150.0;
const SHOWN: f32 = 100.0;
const LONG: i32 = 1500;
/// Ticks a move has to begin in, and the life (in hundredths) of who tries one
/// that waits for that.
const START: i32 = 30;
const LOW: i32 = 25;

/// The two of them `apart`, the first with `build`.
fn near(range: &World, apart: f32, build: Build) -> World {
    let mut w = range.clone();
    let u = w.depth_unit();
    w.free_put(0, -apart / 2.0 * u, 0.0);
    w.free_put(1, apart / 2.0 * u, 0.0);
    w.free.builds[0] = Some(build);
    for _ in 0..30 {
        w.step(&[]);
    }
    w
}

/// Does move `k` come out of a fighter nobody has touched?
fn begins(range: &World, k: usize) -> bool {
    let (mut w, press) = ready(range, k, NEAR, false);
    (0..START).any(|t| {
        w.step(&[if t < 2 { press } else { Buttons::default() }]);
        w.players[0].state_no >= 200 && !w.players[0].ctrl
    })
}

/// The two of them before move `k`, and its button; `hurt`: some moves wait
/// until their fighter has lost life.
fn ready(range: &World, k: usize, apart: f32, hurt: bool) -> (World, Buttons) {
    let mut build = Build::auto(&crate::skills::read(&range.data[range.players[0].data]));
    let ult = build.ultimate == Some(k as u8);
    if !ult {
        build.put(k as u8);
    }
    let mut w = near(range, apart, build);
    w.players[0].power = if ult { w.players[0].power_max } else { 0 };
    if hurt {
        w.players[0].life = w.players[0].life_max * LOW / 100;
    }
    // (each move has its button: [`Build::choices`])
    let on = |slot: usize| !ult && Build::choices(slot).contains(&k);
    let press = Buttons {
        b: on(0),
        c: on(1),
        z: on(2),
        s: ult,
        ..Default::default()
    };
    (w, press)
}

fn tried(range: &World, k: usize, apart: f32, hurt: bool, see: &mut dyn FnMut(&World)) -> Trial {
    let (mut w, press) = ready(range, k, apart, hurt);
    let none = Buttons::default();
    let full = w.players[1].life_max;
    w.players[1].life = full;
    let mut out = Trial::default();
    let (mut last, mut began, mut over) = (full, false, 0);
    // the pose: with its first attack box out, else as it hits, else halfway
    let (mut boxed, mut hits, mut seen) = (None, None, Vec::new());
    for t in 0..LONG {
        w.step(&[if t < 2 { press } else { none }, none]);
        see(&w);
        let p = &w.players[0];
        let busy = p.state_no >= 200 && !p.ctrl;
        began |= busy;
        let hurt = (last - w.players[1].life).max(0);
        out.damage += hurt;
        last = w.players[1].life;
        // (nobody is knocked out: the next blows count too)
        if last * 2 < full {
            (w.players[1].life, last) = (full, full);
        }
        if busy
            && over == 0
            && let Some((key, hit)) = pose(&w)
        {
            seen.push(key);
            if hit && boxed.is_none() {
                boxed = Some(key);
            }
            if hurt > 0 && hits.is_none() {
                hits = Some(key);
            }
        }
        over += i32::from(began && !busy);
        // (what it threw may still be on its way)
        if over > 80 || (!began && t > START) || w.round.round_state() != 2 {
            break;
        }
    }
    out.pose = boxed.or(hits).or_else(|| seen.get(seen.len() / 2).copied());
    out
}

/// How a blow of a chain went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tie {
    /// It did not come out, or touched nobody.
    #[default]
    Broken,
    /// It hit somebody who was free again before it.
    Loose,
    /// It hit somebody still held by the last one.
    Firm,
}

/// One blow of a chain, done after the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub tie: Tie,
    pub damage: i32,
    pub pose: Option<(u16, u16)>,
}

/// Hold the button of the blows with `build` near somebody who only stands
/// there: each place of its chain.
pub fn chain(range: &World, build: &Build, see: &mut dyn FnMut(&World)) -> [Link; CHAIN] {
    let mut w = near(range, NEAR, *build);
    let none = Buttons::default();
    let hold = Buttons { a: true, ..none };
    w.players[0].power = 0;
    let n = build.length();
    let ends = build.chain[n.max(1) - 1].is_some_and(|k| k >= BLOWS);
    let mut out = [Link::default(); CHAIN];
    let mut boxed = [false; CHAIN];
    let full = w.players[1].life_max;
    let mut last = full;
    w.players[1].life = full;
    // the place it is at, from 1; whether the other got away since the last
    // hit; ticks since it was over
    let (mut at, mut away, mut over) = (0usize, true, 0);
    for t in 0..LONG {
        w.step(&[if over == 0 { hold } else { none }, none]);
        see(&w);
        let (done, on) = w.pad_at(0);
        let p = &w.players[0];
        let blow = (200..1000).contains(&p.state_no) && !p.ctrl;
        if on.is_some() && ends && at + 1 == n {
            at = n;
        } else if blow && usize::from(done) > at {
            at = usize::from(done).min(n);
        } else if at > 0 && !blow && on.is_none() {
            over += 1;
        }
        let hurt = (last - w.players[1].life).max(0);
        last = w.players[1].life;
        if last * 2 < full {
            (w.players[1].life, last) = (full, full);
        }
        if let Some(k) = at.checked_sub(1) {
            if hurt > 0 {
                out[k].damage += hurt;
                if out[k].tie == Tie::Broken {
                    out[k].tie = if away && k > 0 { Tie::Loose } else { Tie::Firm };
                }
                away = false;
            } else {
                away |= w.players[1].ctrl;
            }
            if over == 0
                && !boxed[k]
                && let Some((key, hit)) = pose(&w)
            {
                if hit || out[k].pose.is_none() {
                    out[k].pose = Some(key);
                }
                boxed[k] = hit;
            }
        }
        if over > 60 || (at == 0 && t > 60) || w.round.round_state() != 2 {
            break;
        }
    }
    out
}

/// The sprite the first player shows, its own and not a speck, and whether it
/// has an attack box.
fn pose(w: &World) -> Option<((u16, u16), bool)> {
    let p = &w.players[0];
    let d = w
        .data
        .get(p.anim_owner)
        .filter(|_| p.anim_owner == p.data)?;
    let f = p.anim.frame(d.air.get(p.anim.action)?)?;
    let key = (u16::try_from(f.group).ok()?, u16::try_from(f.number).ok()?);
    let s = d.sff.get(key.0, key.1)?;
    (s.width >= 16 && s.height >= 24).then_some((key, !f.clsn1.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_is_told_by_doing_it() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        if !p.exists() {
            return;
        }
        let w = range(&CharData::load(&p).expect("kfm")).expect("a round");
        let palm = trial(&w, 0);
        assert!(palm.damage > 0 && palm.pose.is_some(), "{palm:?}");
        assert!(!palm.far, "a palm reaches nobody far away");
        assert_eq!(trial(&w, 0), palm, "the same each time");
    }

    /// What is said of one move is what it leaves, and the others do not.
    #[test]
    fn a_move_leaves_what_was_said() {
        use crate::elements::{Choice, Element, Paint};
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        if !p.exists() {
            return;
        }
        let w = brawl(&CharData::load(&p).expect("kfm")).expect("a round");
        let left = |paint: Paint, k: usize| {
            let mut w = w.clone();
            w.free.paint = vec![paint];
            let mut kinds = Vec::new();
            watch(&w, k, false, &mut |w| {
                for q in w.patches().iter().filter(|q| q.team == 0) {
                    if !kinds.contains(&q.kind) {
                        kinds.push(q.kind);
                    }
                }
            });
            kinds
        };
        assert_eq!(left(Paint::default(), 0), [], "a palm is no element");
        let mut paint = Paint::default();
        paint.moves[0] = Choice::Ice;
        assert_eq!(left(paint, 0), [Element::Ice]);
        assert_eq!(left(paint, 2), [], "another move");
        // said of all of it: only what is sent out
        paint.all = Choice::Fire;
        assert_eq!(left(paint, 0), [Element::Ice]);
        assert_eq!(left(paint, 2), []);
    }

    /// Every move that is shown is the one that was asked for.
    #[test]
    fn each_move_is_its_own() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        if !p.exists() {
            return;
        }
        let data = CharData::load(&p).expect("kfm");
        let w = range(&data).expect("a round");
        let skills = crate::skills::read(&data);
        let mut done = 0;
        for (k, s) in skills.iter().enumerate() {
            let Some(s) = s else { continue };
            let mut first = None;
            watch(&w, k, false, &mut |w| {
                let no = w.players[0].state_no;
                if no >= 1000 && first.is_none() {
                    first = Some(no);
                }
            });
            assert!(
                first.is_some_and(|n| s.states.contains(&n)),
                "{k} {first:?} {s:?}"
            );
            done += 1;
        }
        assert!(done >= 5, "{done}");
    }
}
