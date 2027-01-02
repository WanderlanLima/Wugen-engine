//! An arena online. Every player looks through a camera of its own, so the
//! stick says nothing unless the fight knows how that camera is turned: the
//! way it turns travels with the buttons ([`Buttons::v`], a [`STEP`] a tick).
//!
//! The fight begins with an opening of [`OPENING`] ticks in which nothing
//! moves: the players' words are then no buttons but what each brings (its
//! build, its aim, and the rules of who sits first). So the input log alone
//! still plays the whole match again, for a viewer as for a recording.

use std::f32::consts::PI;

use crate::free::{Cam, Feel, Free, Wild, wrap};
use crate::input::Buttons;
use crate::skills::{Bonus, Build};
use crate::world::World;

/// Players at most.
pub const SEATS: usize = 4;
/// Ticks of the opening: every word goes round a few times, whatever the
/// input delay.
pub const OPENING: u32 = 40;
/// Words of an opening and how much each holds (bits).
const WORDS: usize = 7;
const WIDE: u32 = 8;
/// A camera's step, and how many make a turn.
pub const STEP: f32 = PI / 60.0;
const TURN: i16 = 120;
/// Who plays on for a player that left.
const STAND_IN: i32 = 4;

/// What the fight knows of one player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    /// How its camera is turned, in steps.
    yaw: i16,
    words: [u8; WORDS],
    had: u8,
    pub soft: bool,
    /// It left; the computer plays on.
    pub gone: bool,
}

/// What a player brings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Brings {
    pub build: Build,
    pub feel: Feel,
}

impl Brings {
    fn words(&self) -> [u8; WORDS] {
        let item = |k: usize| self.build.items[k].map_or(0, |n| n.saturating_add(1));
        let bonus = Bonus::ALL.iter().position(|b| *b == self.build.bonus);
        let w = self.feel.wild;
        let flags = [
            self.feel.soft,
            w.fly,
            w.clash,
            w.launch,
            w.fast,
            w.elements,
            w.props,
        ];
        let flags = (flags.iter().enumerate()).fold(0, |a, (k, on)| a | u8::from(*on) << k);
        [
            item(0),
            item(1),
            bonus.map_or(0, |k| k as u8 + 1),
            flags,
            0,
            0,
            0,
        ]
    }

    fn of(w: &[u8; WORDS]) -> Self {
        let on = |k: u8| w[3] & (1 << k) != 0;
        Self {
            build: Build {
                items: [w[0].checked_sub(1), w[1].checked_sub(1)],
                bonus: (usize::from(w[2]).checked_sub(1))
                    .and_then(|k| Bonus::ALL.get(k).copied())
                    .unwrap_or_default(),
            },
            feel: Feel {
                soft: on(0),
                wild: Wild {
                    fly: on(1),
                    clash: on(2),
                    launch: on(3),
                    fast: on(4),
                    elements: on(5),
                    props: on(6),
                },
                ..Default::default()
            },
        }
    }

    /// The word of the opening for tick `frame`.
    pub fn word(&self, frame: u32) -> Buttons {
        let k = frame as usize % WORDS;
        Buttons::from_bits((k as u16 + 1) << WIDE | u16::from(self.words()[k]))
    }
}

/// The input of a player that is no longer there: nobody presses all four
/// ways at once.
pub fn gone() -> Buttons {
    Buttons {
        u: true,
        d: true,
        l: true,
        r: true,
        ..Default::default()
    }
}

fn is_gone(b: Buttons) -> bool {
    b.u && b.d && b.l && b.r
}

/// What a device sends as its player's buttons: never what [`gone`] says.
pub fn honest(mut b: Buttons) -> Buttons {
    if is_gone(b) {
        (b.u, b.d, b.l, b.r) = (false, false, false, false);
    }
    b
}

/// The step that brings a camera the fight believes at `known` (after what
/// is still on its way) nearer to `yaw`.
pub fn turn(known: i16, yaw: f32) -> u8 {
    let off = wrap(yaw - f32::from(known) * STEP);
    if off > STEP * 0.6 {
        1
    } else if off < -STEP * 0.6 {
        2
    } else {
        0
    }
}

/// `known` after a step.
pub fn turned(known: i16, v: u8) -> i16 {
    let by = match v {
        1 => 1,
        2 => -1,
        _ => 0,
    };
    (known + by).rem_euclid(TURN)
}

impl Seat {
    pub(crate) fn yaw(&self) -> f32 {
        f32::from(self.yaw) + if self.gone { 0.5 } else { 0.0 }
    }
}

impl Free {
    /// Players of this fight sit at different devices.
    pub fn is_net(&self) -> bool {
        self.net > 0
    }
}

impl World {
    /// Play this arena between `seats` devices: `of[k]` is the fighter of who
    /// sits at `k`. Every other one is the computer's.
    pub fn sit(&mut self, of: &[usize], level: i32) {
        self.free.net = of.len().min(SEATS);
        for p in self.players.iter_mut().filter(|p| p.helper_index == 0) {
            (p.input_slot, p.ai_level) = (usize::MAX, level);
        }
        for (k, &i) in of.iter().enumerate().take(SEATS) {
            if let Some(p) = self.players.get_mut(i) {
                (p.input_slot, p.ai_level) = (k, 0);
            }
        }
    }

    /// The fighter of who sits at `k`.
    pub fn seated(&self, k: usize) -> Option<usize> {
        let sits = |p: &crate::player::Player| p.helper_index == 0 && p.input_slot == k;
        self.players.iter().position(sits)
    }

    fn seat(&self, i: usize) -> Option<&Seat> {
        let p = self.players.get(i)?;
        (self.free.is_net() && p.helper_index == 0)
            .then(|| self.free.seats.get(p.input_slot))
            .flatten()
    }

    /// The opening: the words are read, nothing else happens.
    pub(crate) fn seats_open(&mut self, inputs: &[Buttons]) -> bool {
        if !self.free.is_net() || !self.in_free() || self.frame >= OPENING {
            return false;
        }
        for (s, b) in self.free.seats.iter_mut().zip(inputs) {
            let b = b.bits();
            if let Some(k) = usize::from(b >> WIDE).checked_sub(1).filter(|k| *k < WORDS) {
                s.words[k] = b as u8;
                s.had |= 1 << k;
            }
        }
        if self.frame + 1 == OPENING {
            let brought = self.free.seats.map(|s| Brings::of(&s.words));
            for (s, b) in self.free.seats.iter_mut().zip(&brought) {
                s.soft = b.feel.soft;
            }
            // (who sits first brings the rules)
            self.free.feel = Feel {
                soft: false,
                ..brought[0].feel
            };
            for (k, b) in brought.iter().enumerate().take(self.free.net) {
                if let Some(i) = self.seated(k).filter(|i| *i < self.free.builds.len()) {
                    self.free.builds[i] = Some(b.build);
                    self.combat.items |= b.build.items != [None; 2];
                }
            }
        }
        true
    }

    /// Before a tick: the cameras turn, and who left is played on for.
    pub(crate) fn seats_step(&mut self, inputs: &[Buttons]) {
        if !self.free.is_net() {
            return;
        }
        for k in 0..self.free.net {
            let b = inputs.get(k).copied().unwrap_or_default();
            let s = &mut self.free.seats[k];
            s.yaw = turned(s.yaw, b.v);
            if is_gone(b) && !s.gone {
                s.gone = true;
                if let Some(i) = self.seated(k) {
                    self.players[i].ai_level = STAND_IN;
                }
            }
        }
    }

    /// How the camera `i` is played by is turned.
    pub(crate) fn seat_yaw(&self, i: usize) -> f32 {
        self.seat(i)
            .map_or(self.free.cam.yaw, |s| f32::from(s.yaw) * STEP)
    }

    /// The same in steps, for the device that turns it.
    pub fn seat_known(&self, k: usize) -> i16 {
        self.free.seats.get(k).map_or(0, |s| s.yaw)
    }

    /// Does the player of `i` want its attacks turned only a little?
    pub(crate) fn soft(&self, i: usize) -> bool {
        self.players[i].ai_level == 0 && self.seat(i).map_or(self.free.feel.soft, |s| s.soft)
    }

    /// The next place of the camera of who plays `me`, which the fight knows
    /// nothing of. A super made for the screen's middle is watched from the
    /// fight's own.
    pub fn free_own(&self, cam: Option<Cam>, me: usize, feel: &Feel) -> Cam {
        let was = cam.unwrap_or_default();
        if self.free_scene_on() && cam.is_some() {
            return was.eased(&self.free.cam, 0.3);
        }
        self.camera_next(was, Some(me), feel, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free::Free;
    use crate::team::TeamMode;
    use crate::{CharData, Stage};

    fn world(two: bool) -> Option<World> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1/chars/kfm/kfm.def");
        let d = p.exists().then(|| CharData::load(&p).expect("kfm"))?;
        let mut w = World::new(Stage::default(), 1);
        w.add_player(d.clone(), 0, 1);
        w.add_player(d.clone(), 1, 2);
        if two {
            w.set_teams([TeamMode::Simul; 2]);
            w.add_member(d.clone(), 0, 3);
            w.add_member(d, 1, 4);
            w.number_teams();
        }
        w.free = Free::brawl(None);
        Some(w)
    }

    fn brings() -> Brings {
        Brings {
            build: Build {
                items: [Some(3), None],
                bonus: Bonus::Fury,
            },
            feel: Feel {
                soft: true,
                wild: Wild {
                    fly: false,
                    elements: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }

    #[test]
    fn what_a_player_brings_arrives() {
        let b = brings();
        assert_eq!(Brings::of(&b.words()), b);
        let Some(mut w) = world(false) else { return };
        w.sit(&[0, 1], 0);
        for f in 0..OPENING {
            // (the first ones are empty: the input delay)
            let word = if f < 3 {
                Buttons::default()
            } else {
                b.word(f - 3)
            };
            let word = Buttons::from_bits(word.bits());
            w.step(&[word, Brings::default().word(f)]);
        }
        assert_eq!(w.free.builds[0], Some(b.build));
        assert_eq!(w.free.builds[1], Some(Build::default()));
        assert_eq!(w.free.feel.wild, b.feel.wild);
        assert!(w.soft(0) && !w.soft(1));
        // it stays so in every round
        w.free.clear();
        assert!(w.soft(0) && w.free.is_net());
    }

    #[test]
    fn the_stick_goes_by_the_players_own_camera() {
        let Some(mut w) = world(false) else { return };
        w.sit(&[0, 1], 0);
        for f in 0..1200 {
            if w.round.round_state() == 2 && w.players[1].ctrl {
                break;
            }
            w.step(
                &[brings().word(f), Brings::default().word(f)]
                    .map(|b| if f < OPENING { b } else { Buttons::default() }),
            );
        }
        // the second player's camera turns a quarter
        let mut known = w.seat_known(1);
        for _ in 0..40 {
            let b = Buttons {
                v: turn(known, PI / 2.0),
                ..Default::default()
            };
            known = turned(known, b.v);
            w.step(&[Buttons::default(), b]);
        }
        assert_eq!(known, w.seat_known(1));
        assert!((w.seat_yaw(1) - PI / 2.0).abs() < STEP, "{}", w.seat_yaw(1));
        // right on its screen is +z on the floor
        let at = w.free_spot(1);
        let b = Buttons {
            r: true,
            ..Default::default()
        };
        for _ in 0..20 {
            w.step(&[Buttons::default(), b]);
        }
        let to = w.free_spot(1);
        assert!(
            to.z - at.z > 2.0 && (to.x - at.x).abs() < (to.z - at.z),
            "{at:?} {to:?}"
        );
    }

    #[test]
    fn who_leaves_is_played_on_for() {
        let Some(mut w) = world(true) else { return };
        w.sit(&[0, 2], 4);
        assert_eq!((w.seated(1), w.players[1].ai_level), (Some(2), 4));
        for _ in 0..OPENING + 5 {
            w.step(&[Buttons::default(), gone()]);
        }
        assert!(w.players[2].ai_level > 0 && w.players[0].ai_level == 0);
        assert!(!is_gone(honest(gone())));
    }

    /// A fight played with every tick taken back and done again is the same.
    #[test]
    fn taken_back_and_played_again_it_is_the_same() {
        let Some(mut w) = world(true) else { return };
        w.sit(&[0, 2], 5);
        let word = |f: u32, k: u32| {
            if f < OPENING {
                return brings().word(f);
            }
            let r = (f / 9 + k * 31).wrapping_mul(2_654_435_761) >> 7;
            let mut b = honest(Buttons::from_bits((r & 0x0fff) as u16));
            (b.s, b.v) = (false, (f / 5 % 3) as u8);
            b
        };
        for f in 0..1800 {
            let mut was = w.clone();
            let now = [word(f, 0), word(f, 1)];
            w.step(&now);
            if f % 7 == 0 {
                // (first guessed wrong, then put right)
                let mut wrong = was.clone();
                wrong.step(&[Buttons::default(); 2]);
                was.step(&now);
                assert_eq!(was.checksum(), w.checksum(), "{f}");
                w = was;
            }
        }
        assert!(w.round.round_state() >= 2 || w.round.round_no > 1);
    }
}
