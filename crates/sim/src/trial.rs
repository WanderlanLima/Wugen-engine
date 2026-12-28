//! What each move of a fighter does, found out by doing it: for the screen
//! where a player picks some of them ([`crate::skills::Build`]).

use std::sync::Arc;

use crate::skills::{Build, ULTIMATE};
use crate::{Buttons, CharData, Stage, World};

/// What a move did to somebody who only stands there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trial {
    pub damage: i32,
    /// It also reached one far away.
    pub far: bool,
    /// The sprite (group, number) of the fighter doing it.
    pub pose: Option<(u16, u16)>,
}

/// The fighter against itself on a free floor, before any move; `None` when
/// the round never starts.
pub fn range(data: &Arc<CharData>) -> Option<World> {
    let mut w = World::new(Stage::default(), 7);
    w.round.config.round_time = -1;
    w.add_player(data.clone(), 0, 1);
    w.add_player(data.clone(), 1, 2);
    w.free = crate::free::Free::new(true);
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
    let mut out = tried(range, k, NEAR);
    out.far = tried(range, k, AWAY).damage > 0;
    out
}

/// How far apart they stand (in the floor's units), and the most ticks a move
/// is given.
const NEAR: f32 = 45.0;
const AWAY: f32 = 150.0;
const LONG: i32 = 1500;

fn tried(range: &World, k: usize, apart: f32) -> Trial {
    let mut w = range.clone();
    let u = w.depth_unit();
    w.free_put(0, -apart / 2.0 * u, 0.0);
    w.free_put(1, apart / 2.0 * u, 0.0);
    let ult = k == ULTIMATE;
    let mut build = Build::auto(&crate::skills::read(&w.data[w.players[0].data]));
    if !ult && build.ultimate != Some(k as u8) {
        build.skills = [Some(k as u8), None, None];
    }
    w.free.builds[0] = Some(build);
    let none = Buttons::default();
    for _ in 0..30 {
        w.step(&[none, none]);
    }
    let full = w.players[1].life_max;
    w.players[1].life = full;
    w.players[0].power = if ult { w.players[0].power_max } else { 0 };
    let press = Buttons {
        b: !ult,
        s: ult,
        ..none
    };
    let mut out = Trial::default();
    let (mut last, mut began, mut over) = (full, false, 0);
    // the pose: with its first attack box out, else as it hits, else halfway
    let (mut boxed, mut hits, mut seen) = (None, None, Vec::new());
    for t in 0..LONG {
        w.step(&[if t < 2 { press } else { none }, none]);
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
        if over > 80 || (!began && t > 30) || w.round.round_state() != 2 {
            break;
        }
    }
    out.pose = boxed.or(hits).or_else(|| seen.get(seen.len() / 2).copied());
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
}
