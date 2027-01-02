//! Two taps to a side make a fighter run or hop back, but its own command
//! asks for them within some 10 ticks and for a thumb that never strays to a
//! diagonal. Here they may be [`TWICE`] ticks apart and a little untidy:
//! what the fighter would not take is tapped again for it, as fast as it
//! likes. It is done to the player's inputs before the fight (and the other
//! player, and the replay) sees them: the simulation is the same.

use rugen_cns::cmd::{Cmd, Command, Key, parse_elem};
use rugen_sim::Buttons;
use rugen_sim::command::{CommandDef, CommandList};
use rugen_sim::input::InputBuffer;

/// Ticks from one tap to the next, at most.
const TWICE: i32 = 20;
/// The first is a tap and not a walk while it is shorter than this.
const HELD: i32 = 13;
/// A thumb that lands on a diagonal has so long to come off it.
const STRAY: i32 = 4;
/// What a fighter asks for when its file does not say.
const USUAL: i32 = 10;

#[derive(Clone, Copy, Debug)]
struct Tap {
    right: bool,
    /// Ticks since it came down, and since it was let go.
    age: i32,
    loose: i32,
}

/// One player's taps.
#[derive(Debug)]
pub struct DashTap {
    /// What the fighter makes of the inputs it is sent.
    seen: InputBuffer,
    own: CommandList,
    idle: bool,
    first: Option<Tap>,
    /// The second tap came, off its line: its side and the ticks it has left.
    second: Option<(bool, i32)>,
    /// Being tapped again: to the right, ticks to go.
    again: Option<(bool, u8)>,
}

/// How long the fighter's own two taps may take.
fn time_of(cmd: &Cmd) -> i32 {
    let twice = |c: &&Command| {
        matches!(c.elems.as_slice(), [a, b]
            if a.keys == b.keys
                && matches!(a.keys.as_slice(), [Key::F] | [Key::B])
                && [a, b].iter().all(|e| !e.hold && e.release.is_none()))
    };
    let all = cmd.commands.iter().filter(twice).map(|c| c.time);
    all.max().unwrap_or(USUAL)
}

impl DashTap {
    pub fn new(cmd: &Cmd) -> Self {
        let time = time_of(cmd);
        let twice = |name: &str| {
            let e = parse_elem(name).ok()?;
            Some(CommandDef::compile(&Command {
                name: name.into(),
                elems: vec![e.clone(), e],
                time,
                buffer_time: 1,
            }))
        };
        Self {
            seen: InputBuffer::default(),
            // (F is right here, whichever way the fighter looks)
            own: CommandList::from_defs(["F", "B"].into_iter().filter_map(twice).collect()),
            idle: true,
            first: None,
            second: None,
            again: None,
        }
    }

    /// The inputs of this tick, as the fight gets them.
    pub fn feed(&mut self, raw: Buttons) -> Buttons {
        let mut out = raw;
        let mut asks = None;
        if let Some((right, left)) = self.again.take() {
            (out.u, out.d, out.l, out.r) = (false, false, false, false);
            if left > 1 {
                self.again = Some((right, left - 1));
            } else {
                (out.l, out.r) = (!right, right);
            }
        } else {
            asks = self.watch(raw);
        }
        self.idle = !(raw.u || raw.d || raw.l || raw.r);
        self.seen.update(
            out.u, out.d, out.l, out.r, out.a, out.b, out.c, out.x, out.y, out.z, out.s,
        );
        self.own.step(&self.seen);
        if let Some(right) = asks
            && !self.own.active(if right { "F" } else { "B" })
        {
            self.again = Some((right, 2));
        }
        out
    }

    /// The side tapped twice, on the tick the second one is on its line.
    fn watch(&mut self, raw: Buttons) -> Option<bool> {
        let busy = raw.a || raw.b || raw.c || raw.x || raw.y || raw.z || raw.s;
        let side = (raw.l != raw.r && !raw.u).then_some(raw.r);
        let still = !(raw.u || raw.d || raw.l || raw.r);
        if busy {
            (self.first, self.second) = (None, None);
            return None;
        }
        if let Some((right, left)) = self.second.take() {
            if side != Some(right) {
                return None;
            }
            if !raw.d {
                return Some(right);
            }
            self.second = (left > 1).then_some((right, left - 1));
            return None;
        }
        if let Some(mut t) = self.first.take() {
            t.age += 1;
            if t.age > TWICE {
                // (too late for it; a new one may begin)
            } else if still {
                t.loose += 1;
                self.first = Some(t);
                return None;
            } else if t.loose == 0 {
                self.first = (side == Some(t.right) && t.age < HELD).then_some(t);
                return None;
            } else if side == Some(t.right) {
                if !raw.d {
                    return side;
                }
                self.second = Some((t.right, STRAY));
                return None;
            }
        }
        if let Some(right) = side.filter(|_| self.idle) {
            self.first = Some(Tap {
                right,
                age: 0,
                loose: 0,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How often a fighter that wants `F, F` within 10 ticks runs to the
    /// right when `keys` (a letter a tick: r, l, d, u, x; `3` is d + r, `9`
    /// u + r, `.` nothing) are played, and hops back to the left.
    fn runs(keys: &str) -> [usize; 2] {
        let mut t = DashTap::new(&Cmd::default());
        let mut fighter = DashTap::new(&Cmd::default());
        let mut got = [0; 2];
        for k in keys.chars().chain("....".chars()) {
            let out = t.feed(Buttons {
                r: "r39".contains(k),
                l: k == 'l',
                d: "d3".contains(k),
                u: "u9".contains(k),
                x: k == 'x',
                ..Default::default()
            });
            fighter.seen.update(
                out.u, out.d, out.l, out.r, out.a, out.b, out.c, out.x, out.y, out.z, out.s,
            );
            fighter.own.step(&fighter.seen);
            got[0] += usize::from(fighter.own.active("F"));
            got[1] += usize::from(fighter.own.active("B"));
        }
        got
    }

    fn taps(held: usize, gap: usize, key: &str) -> String {
        format!("{0}{1}{0}", key.repeat(held), ".".repeat(gap))
    }

    #[test]
    fn slow_taps_run_once() {
        for held in 1..HELD as usize {
            for gap in 1..40 {
                let want = usize::from(held + gap <= TWICE as usize);
                assert_eq!(runs(&taps(held, gap, "r")), [want, 0], "{held} {gap}");
                assert_eq!(runs(&taps(held, gap, "l")), [0, want], "{held} {gap}");
            }
        }
        assert_eq!(runs("rrrr......r"), [1, 0], "a second tap of one tick");
    }

    #[test]
    fn a_thumb_may_stray() {
        for keys in ["3rrr...rrr", "rr33....rr", "rrr...33rrrr", "33r...3rrr"] {
            assert_eq!(runs(keys), [1, 0], "{keys}");
        }
    }

    #[test]
    fn other_moves_are_left_alone() {
        for keys in [
            "rrrrrrrrrrrrrrrr...rrrr",
            "rrr...lll",
            "ddd333rrr",
            "ddd333rrrddd333rrr",
            "rrrddd333",
            "rrr...33333333",
            "rrr...999rrr",
            "rrr...xrrr",
            "rrr.........x....rrr",
        ] {
            assert_eq!(runs(keys), [0, 0], "{keys}");
        }
        // what is not two taps comes out as it went in
        let mut t = DashTap::new(&Cmd::default());
        for bits in [2, 10, 8, 8 | 16, 0, 1, 9, 4, 0, 0] {
            assert_eq!(t.feed(Buttons::from_bits(bits)).bits(), bits);
        }
    }
}
