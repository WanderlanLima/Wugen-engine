//! Fingers on a fight somebody only watches: the glass is clear. One finger
//! turns and tilts an arena's camera, two bring it nearer, two taps put it
//! back. A tap shows START for a moment, for who wants to leave.

use std::time::{Duration, Instant};

use super::{Finger, Phase};

/// How long START stays after a tap, and how soon a second tap counts.
const SHOWN: Duration = Duration::from_millis(3000);
const TWICE: Duration = Duration::from_millis(350);
/// A finger that went further than this (shares of the picture's height) was
/// no tap.
const STILL: f32 = 0.02;

/// What the fingers ask of the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    /// Turned by, in shares of the picture's height.
    Turn([f32; 2]),
    /// This many times as near.
    Near(f32),
    Back,
}

#[derive(Clone, Debug, Default)]
pub struct Glance {
    fingers: Vec<(u64, [f32; 2])>,
    gone: f32,
    tapped: Option<Instant>,
    /// The finger on START.
    start: Option<u64>,
}

impl Glance {
    /// Is START on the glass?
    pub fn shows(&self, now: Instant) -> bool {
        self.start.is_some() || self.tapped.is_some_and(|t| now.duration_since(t) < SHOWN)
    }

    pub fn start_held(&self) -> bool {
        self.start.is_some()
    }

    /// A finger on a picture `h` high; `on_start`: START is under it.
    pub fn event(&mut self, f: Finger, h: f32, on_start: bool, now: Instant) -> Option<Seen> {
        let at = [f.x, f.y];
        let apart = |v: &[(u64, [f32; 2])]| match v {
            [(_, a), (_, b), ..] => Some(libm::hypotf(a[0] - b[0], a[1] - b[1]).max(1.0)),
            _ => None,
        };
        match f.phase {
            Phase::Down if on_start && self.shows(now) => {
                self.start = Some(f.id);
                None
            }
            Phase::Down => {
                if self.fingers.is_empty() {
                    self.gone = 0.0;
                } else {
                    // (two fingers are no tap)
                    self.gone = 1.0;
                }
                self.fingers.push((f.id, at));
                None
            }
            Phase::Move => {
                let was = apart(&self.fingers);
                let k = self.fingers.iter().position(|v| v.0 == f.id)?;
                let from = std::mem::replace(&mut self.fingers[k].1, at);
                let by = [(at[0] - from[0]) / h, (at[1] - from[1]) / h];
                self.gone += libm::hypotf(by[0], by[1]);
                match (was, apart(&self.fingers)) {
                    (Some(was), Some(is)) => Some(Seen::Near(is / was)),
                    _ => Some(Seen::Turn(by)),
                }
            }
            Phase::Up | Phase::Cancel => {
                if self.start == Some(f.id) {
                    self.start = None;
                    return None;
                }
                let had = self.fingers.len();
                self.fingers.retain(|v| v.0 != f.id);
                let tap = had == 1 && self.fingers.is_empty() && self.gone < STILL;
                if f.phase == Phase::Cancel || !tap {
                    return None;
                }
                let twice = self.tapped.is_some_and(|t| now.duration_since(t) < TWICE);
                self.tapped = Some(now);
                twice.then_some(Seen::Back)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, phase: Phase, x: f32, y: f32) -> Finger {
        Finger { id, phase, x, y }
    }

    #[test]
    fn fingers_turn_pinch_and_put_back() {
        let (mut g, t) = (Glance::default(), Instant::now());
        let mut go = |f, start, ms| g.event(f, 1000.0, start, t + Duration::from_millis(ms));
        assert_eq!(go(f(1, Phase::Down, 500.0, 500.0), false, 0), None);
        let turned = go(f(1, Phase::Move, 600.0, 450.0), false, 10);
        assert_eq!(turned, Some(Seen::Turn([0.1, -0.05])));
        // a second finger: nearer as they part
        go(f(2, Phase::Down, 700.0, 450.0), false, 20);
        let near = go(f(2, Phase::Move, 800.0, 450.0), false, 30);
        assert_eq!(near, Some(Seen::Near(2.0)));
        assert_eq!(go(f(2, Phase::Up, 800.0, 450.0), false, 40), None);
        assert_eq!(go(f(1, Phase::Up, 600.0, 450.0), false, 50), None);
        // two taps
        go(f(1, Phase::Down, 500.0, 500.0), false, 1000);
        assert_eq!(go(f(1, Phase::Up, 500.0, 500.0), false, 1050), None);
        go(f(1, Phase::Down, 500.0, 500.0), false, 1150);
        let back = go(f(1, Phase::Up, 502.0, 500.0), false, 1200);
        assert_eq!(back, Some(Seen::Back));
    }

    #[test]
    fn a_tap_shows_start_for_a_moment() {
        let (mut g, t) = (Glance::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        // where it will be is glass like the rest until then
        g.event(f(1, Phase::Down, 50.0, 50.0), 1000.0, true, t);
        assert!(!g.start_held() && !g.shows(t));
        g.event(f(1, Phase::Up, 50.0, 50.0), 1000.0, true, at(50));
        assert!(g.shows(at(100)) && !g.shows(at(4000)));
        g.event(f(1, Phase::Down, 50.0, 50.0), 1000.0, true, at(500));
        assert!(g.start_held() && g.shows(at(9000)));
        g.event(f(1, Phase::Up, 50.0, 50.0), 1000.0, true, at(600));
        assert!(!g.start_held());
    }
}
