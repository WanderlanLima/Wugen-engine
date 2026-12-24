//! What BEYOND JUMP pays for the order the hits of a combo land in, and for
//! getting out of one (`VP_Action.zss` by V-Nix, with its numbers). Nothing
//! to press: every one of them is seen by the engine.
//!
//! - **Chain Limit**: 10 hits of normal attacks in one combo, none of them
//!   blocked: 1000 power. Once a combo, which goes on.
//! - **Chain Beat** / **Reverse Beat**: light, medium, heavy normals (or the
//!   other way round) in one combo: 200 of the dash gauge.
//! - **Chain Link**: a normal, a special and a hyper in one combo: 1000 power.
//! - **Wild Counter**: a special or hyper straight out of being hit, or of
//!   getting up, next to the opponent: 200 of the gauge and a second in which
//!   nothing hits.
//! - **Recovery**: out of a fall before the ground takes it: 200 of the gauge.
//!
//! Match rules like the ones in [`crate::arts`], which steps them.

use crate::hit::attr;
use crate::stun::Announce;
use crate::world::World;
use rugen_cns::state::{MoveType, StateType};

const LIMIT_HITS: u8 = 10;
const LIMIT_PAUSE: i32 = 30;
const LINK_PAUSE: i32 = 10;
const WILD_PAUSE: i32 = 15;
const WILD_SAFE: i32 = 60;
/// Body distance of a Wild Counter (320x240 units).
const WILD_NEAR: f32 = 40.0;
const GAUGE: f32 = 200.0;
const POWER: i32 = 1000;
/// Ticks before the same beat or link counts again.
const WAIT: i32 = 120;
/// Getting up, and recovering from a fall on the ground / in the air.
const GETTING_UP: i32 = 5120;
const RECOVERIES: [i32; 2] = [5200, 5210];

/// Steps done of a sequence of three, and the wait after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Run {
    step: u8,
    wait: i32,
}

impl Run {
    /// A hit of `kind` (0, 1, 2) landed; true when it was the last of them.
    fn hit(&mut self, kind: Option<u8>) -> bool {
        if self.wait > 0 || kind != Some(self.step) {
            return false;
        }
        self.step += 1;
        if self.step < 3 {
            return false;
        }
        (self.step, self.wait) = (0, WAIT);
        true
    }
}

/// What a tick was, for the Wild Counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pose {
    #[default]
    Other,
    Hit,
    Special,
}

/// One fighter's running combo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Links {
    /// Hits of normals towards the Chain Limit, and whether it was paid.
    normals: u8,
    limit: bool,
    beat: Run,
    back: Run,
    link: Run,
    /// This tick and the two before it.
    poses: [Pose; 3],
    wild: bool,
    recovered: bool,
}

/// Light, medium or heavy, by the state numbers everybody uses.
fn strength(state: i32) -> Option<u8> {
    match state {
        200..=259 | 400..=459 | 600..=659 => Some((state / 10 % 10 % 3) as u8),
        _ => None,
    }
}

impl World {
    /// An unblocked hit of `c` lands on `g`.
    pub(crate) fn link_hit(&mut self, c: usize, g: usize, hit: u32) {
        let r = self.combat;
        if !r.links() || self.round.round_state() != 2 || self.players[g].helper_index != 0 {
            return;
        }
        let i = if self.players[c].helper_index == 0 {
            c
        } else {
            self.players[c].root
        };
        if self.players[i].team == self.players[g].team || !self.art_free(i) {
            return;
        }
        let normal = hit & attr::AT_NA != 0;
        let kind = normal.then(|| strength(self.players[i].state_no)).flatten();
        let class = if hit & (attr::AT_NA | attr::AT_NT | attr::AT_NP) != 0 {
            Some(0)
        } else if hit & (attr::AT_SA | attr::AT_ST | attr::AT_SP) != 0 {
            Some(1)
        } else if hit & attr::AT_AH != 0 {
            Some(2)
        } else {
            None
        };
        let down = (5100..5200).contains(&self.players[g].state_no);
        let l = self.links_of(i);
        let mut limit = false;
        if r.chain_limit && normal && !l.limit && !down {
            l.normals += 1;
            limit = l.normals >= LIMIT_HITS;
            l.limit = limit;
        }
        let beat = r.chain_beat && l.beat.hit(kind);
        let back = r.reverse_beat && l.back.hit(kind.map(|k| 2 - k));
        let link = r.chain_link && l.link.hit(class);
        if limit {
            self.perk_power(i, POWER);
            self.link_say(i, Announce::ChainLimit);
            self.link_shake(30, 160.0, 2.0);
            self.link_flash(30, -128);
            self.set_pause_time(i, LIMIT_PAUSE, 0);
        }
        for (on, kind) in [(beat, Announce::ChainBeat), (back, Announce::ReverseBeat)] {
            if on {
                self.arts_gain(i, GAUGE);
                self.link_say(i, kind);
            }
        }
        if link {
            self.perk_power(i, POWER);
            self.link_say(i, Announce::ChainLink);
            if !limit {
                self.set_pause_time(i, LINK_PAUSE, 0);
            }
        }
    }

    /// Once a tick of the fight, before the states run.
    pub(crate) fn link_step(&mut self, i: usize) {
        let p = &self.players[i];
        let hurt = p.move_type == MoveType::H;
        let attack = p.move_type == MoveType::A;
        let (no, own) = (p.state_no, p.state_owner == p.data);
        let pose = if hurt || no == GETTING_UP {
            Pose::Hit
        } else if (1000..5000).contains(&no) && own {
            Pose::Special
        } else {
            Pose::Other
        };
        // the combo is over: nobody is in it, or its fighter was hit
        let combo = !hurt
            && self.enemy_roots(i).into_iter().any(|e| {
                let o = &self.players[e];
                o.move_type == MoveType::H && !o.ghv.guarded
            });
        let l = self.links_of(i);
        for run in [&mut l.beat, &mut l.back, &mut l.link] {
            run.wait -= i32::from(run.wait > 0);
            if !combo {
                run.step = 0;
            }
        }
        if !combo {
            (l.normals, l.limit) = (0, false);
        }
        l.poses = [pose, l.poses[0], l.poses[1]];
        // (a new state's number is there a tick before its move type)
        let out = attack && pose == Pose::Special && l.poses[1..].contains(&Pose::Hit);
        let wild = out && !l.wild;
        l.wild = out || l.wild && pose == Pose::Special;
        let falling_out = RECOVERIES.contains(&no) && own;
        let recovered = falling_out && !l.recovered;
        l.recovered = falling_out;
        if !self.art_free(i) {
            return;
        }
        let r = self.combat;
        if r.recovery && recovered {
            self.arts_gain(i, GAUGE);
            self.link_glow(i);
        }
        if r.wild_counter && wild && self.wild_near(i) {
            self.arts_gain(i, GAUGE);
            self.link_say(i, Announce::WildCounter);
            self.link_flash(30, 160);
            self.set_pause_time(i, WILD_PAUSE, 0);
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(WILD_SAFE);
        }
    }

    fn wild_near(&self, i: usize) -> bool {
        self.nearest_enemy(i).is_some_and(|e| {
            let s = self.local_scale(i) / self.s240();
            // body distance, roughly: the two half widths off
            self.players[e].state_type != StateType::L
                && self.rel_pos(i, e)[0].abs() * s - 30.0 < WILD_NEAR
        })
    }

    fn link_say(&mut self, i: usize, kind: Announce) {
        self.art_say(i, kind);
        self.link_glow(i);
    }

    fn link_glow(&mut self, i: usize) {
        self.players[i].palfx = crate::fx::PalFx {
            time: 30,
            add: [128, 128, 128],
            sinadd: [-128, -128, -128],
            cycletime: [120, 0, 0, 0],
            ..Default::default()
        };
    }

    fn link_flash(&mut self, time: i32, add: i32) {
        self.bgpalfx = crate::fx::PalFx {
            time,
            add: [add; 3],
            ..Default::default()
        };
    }

    fn link_shake(&mut self, time: i32, freq: f32, ampl: f32) {
        self.art_shake(time, freq, ampl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arts::GAUGE_MAX;
    use crate::headless::{MatchSpec, build_world};
    use crate::world::Event;

    fn world() -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let mut w = build_world(&MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: None,
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: Default::default(),
            round_time: None,
            ai: [0, 0],
            fighter_size: Default::default(),
            seed: crate::headless::LEGACY_SEED,
        })
        .expect("world");
        while w.round.round_state() != 2 {
            w.step(&[]);
        }
        let c = &mut w.combat;
        (c.chain_limit, c.chain_beat, c.reverse_beat) = (true, true, true);
        (c.chain_link, c.wild_counter, c.recovery) = (true, true, true);
        w.players[0].power = 0;
        w.arts_gauge_set(0, 0.0);
        w.events.clear();
        Some(w)
    }

    fn said(w: &mut World) -> Vec<Announce> {
        let out = w
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Announce { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        w.events.clear();
        out
    }

    /// P1 lands these on P2, each a tick after the other: (state, attribute).
    fn combo(w: &mut World, hits: &[(i32, u32)]) -> Vec<Announce> {
        for &(no, hit) in hits {
            let o = &mut w.players[1];
            (o.move_type, o.ghv.guarded, o.state_no) = (MoveType::H, false, 5000);
            w.players[0].state_no = no;
            w.link_hit(0, 1, hit);
            w.link_step(0);
        }
        said(w)
    }

    #[test]
    fn ten_normals_pay_a_power_bar_once_a_combo() {
        let Some(mut w) = world() else { return };
        assert!(combo(&mut w, &[(200, attr::AT_NA); 9]).is_empty());
        assert_eq!(combo(&mut w, &[(200, attr::AT_NA)]), [Announce::ChainLimit]);
        assert_eq!(w.players[0].power, 1000);
        assert!(combo(&mut w, &[(200, attr::AT_NA); 20]).is_empty());
        // the next combo counts from nothing
        w.players[1].move_type = MoveType::I;
        w.link_step(0);
        assert!(combo(&mut w, &[(200, attr::AT_NA); 9]).is_empty());
        // and so does one that was blocked half way
        w.players[1].ghv.guarded = true;
        w.link_step(0);
        assert!(combo(&mut w, &[(200, attr::AT_NA); 9]).is_empty());
    }

    #[test]
    fn beats_and_links_go_by_the_order() {
        let (n, s, h) = (attr::AT_NA, attr::AT_SA, attr::AT_HA);
        let Some(mut w) = world() else { return };
        assert_eq!(
            combo(&mut w, &[(200, n), (205, n), (440, n), (250, n)]),
            [Announce::ChainBeat]
        );
        assert!((w.arts.get(0).gauge - 200.0).abs() < 1.0);
        // too soon for another
        assert!(combo(&mut w, &[(200, n), (210, n), (220, n)]).is_empty());
        let Some(mut w) = world() else { return };
        assert_eq!(
            combo(&mut w, &[(250, n), (210, n), (430, n)]),
            [Announce::ReverseBeat]
        );
        assert_eq!(
            combo(&mut w, &[(1000, s), (3000, h)]),
            [Announce::ChainLink],
            "the normals before it were its start"
        );
        assert_eq!(w.players[0].power, 1000);
        // out of order, and with every rule off
        let Some(mut w) = world() else { return };
        assert!(combo(&mut w, &[(3000, h), (1000, s), (220, n), (200, n)]).is_empty());
        let Some(mut w) = world() else { return };
        w.combat = Default::default();
        assert!(
            combo(
                &mut w,
                &[(200, n), (210, n), (220, n), (1000, s), (3000, h)]
            )
            .is_empty()
        );
    }

    #[test]
    fn a_special_out_of_a_hit_is_a_wild_counter() {
        for (near, works) in [(true, true), (false, false)] {
            let Some(mut w) = world() else { return };
            let x = w.players[1].pos[0];
            w.players[0].pos[0] = if near { x - 40.0 } else { x - 200.0 };
            w.players[0].move_type = MoveType::H;
            w.link_step(0);
            let p = &mut w.players[0];
            (p.state_no, p.move_type) = (1000, MoveType::A);
            w.link_step(0);
            w.link_step(0);
            w.link_step(0);
            let got = said(&mut w);
            assert_eq!(got.contains(&Announce::WildCounter), works);
            assert!(got.len() <= 1, "once");
            assert_eq!(w.players[0].unhittable_time >= 50, works);
            assert_eq!(w.arts.get(0).gauge >= 200.0, works);
        }
    }

    #[test]
    fn a_recovery_fills_some_gauge_once() {
        let Some(mut w) = world() else { return };
        w.players[0].move_type = MoveType::H;
        for no in [5050, 5210, 5210, 5210] {
            w.players[0].state_no = no;
            w.link_step(0);
        }
        assert!((w.arts.get(0).gauge - 200.0).abs() < 1.0);
        w.arts_gauge_set(0, GAUGE_MAX - 50.0);
        for no in [5050, 5200] {
            w.players[0].state_no = no;
            w.link_step(0);
        }
        assert!(w.arts.get(0).gauge <= GAUGE_MAX);
    }

    /// The real thing: a punch that lands is counted, a blocked one is not.
    #[test]
    fn a_punch_that_lands_is_counted() {
        use crate::input::Buttons;
        for block in [false, true] {
            let Some(mut w) = world() else { return };
            w.players[1].pos[0] = w.players[0].pos[0] + 45.0;
            let mut most = 0;
            for t in 0..40 {
                let x = Buttons {
                    x: t == 3,
                    ..Default::default()
                };
                let back = Buttons {
                    r: block,
                    ..Default::default()
                };
                w.step(&[x, back]);
                most = most.max(w.arts.get(0).links.normals);
            }
            assert_eq!(most, u8::from(!block));
        }
    }

    /// Knocked into the air, two buttons on the way down: the fall ends in
    /// a recovery, which the rule pays. Then a special as it is over.
    #[test]
    fn two_buttons_in_a_fall_recover() {
        use crate::input::Buttons;
        for press in [true, false] {
            let Some(mut w) = world() else { return };
            w.change_state(0, 5050, None, Some(false));
            let p = &mut w.players[0];
            (p.pos[1], p.vel) = (-90.0, [0.0, 1.0]);
            (p.move_type, p.state_type) = (MoveType::H, StateType::A);
            (p.ghv.fallflag, p.ghv.fall_recover) = (true, true);
            let mut out = false;
            for t in 0..60 {
                let on = press && t % 4 == 2;
                let b = Buttons {
                    x: on,
                    y: on,
                    ..Default::default()
                };
                w.step(&[b]);
                out |= RECOVERIES.contains(&w.players[0].state_no);
                if out {
                    w.step(&[]);
                    break;
                }
            }
            assert_eq!(out, press);
            assert_eq!(w.arts.get(0).gauge > 195.0, press);
        }
    }

    /// Hit, then a special the moment it ends, through the real ticks.
    #[test]
    fn a_wild_counter_happens_in_a_real_fight() {
        let Some(mut w) = world() else { return };
        w.players[0].pos[0] = w.players[1].pos[0] - 45.0;
        w.change_state(0, 5120, None, Some(false));
        w.step(&[]);
        w.step(&[]);
        w.change_state(0, 1000, None, Some(false));
        let mut got = Vec::new();
        for _ in 0..4 {
            w.step(&[]);
            got.extend(said(&mut w));
        }
        assert_eq!(got, [Announce::WildCounter]);
        assert!(w.pausetime > 0);
    }
}
