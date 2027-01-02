//! Pictures over the fight, after the visual modules of BEYOND JUMP
//! (`VP_ZoomCancel`, `VP_InkHitSpark`, `VP_Aura`, `VP_Blood`): ink splashes
//! on hits, an ink outline, blood and the zoom on a super. Like the
//! call-outs (`fightmsg.rs`) they read the [`World`] after each step and
//! never write to it, so they show in every match, online too. The shapes
//! are made here; nothing comes from another pack.

use crate::config::Video;
use rugen_cns::state::MoveType;
use rugen_render::Renderer;
use rugen_sim::World;
use rugen_sim::stun::Announce;

/// Ticks an ink splash lasts, and how many show at most.
const INK_TIME: i32 = 18;
const INK_MAX: usize = 24;
/// Blood shows on a fighter under half its life, surely under a quarter.
const BLOOD_LIFE: f32 = 0.5;
const BLOOD_WAIT: i32 = 10;
const DROPS_MAX: usize = 60;
/// Stains on the floor, and how long they stay (the last ones fade).
const STAINS_MAX: usize = 40;
const STAIN_TIME: i32 = 900;
/// The super zoom: how much closer, and the ticks of the ghosts' slide.
const ZOOM: f32 = 0.22;
const GHOST_TIME: i32 = 24;
/// Ticks the streaks of a dash last.
const GUST_TIME: i32 = 20;
const BLOOD: [f32; 3] = [0.62, 0.02, 0.05];
const INK: [f32; 3] = [0.05, 0.05, 0.06];
/// The splash of each side's colour (the module's orange and blue).
const SIDE: [[f32; 3]; 2] = [[1.0, 0.55, 0.1], [0.1, 0.65, 1.0]];
/// Cells across a splash.
const GRID: i32 = 35;

/// One row of a splash: x from, x to and y, in cells from its middle.
type Run = [i32; 3];

struct Splash {
    /// Stage units, y up from the floor being negative (as in the world).
    pos: [f32; 2],
    shape: usize,
    flip: [bool; 2],
    size: f32,
    color: [f32; 3],
    age: i32,
}

/// A dash or a cancel sets off: streaks past the fighter, and a ring.
struct Gust {
    pos: [f32; 2],
    dir: f32,
    color: [f32; 3],
    /// Where each streak is: along, up (of the fighter's own), and how long.
    streaks: Vec<[f32; 3]>,
    age: i32,
}

struct Drop {
    pos: [f32; 2],
    vel: [f32; 2],
    size: f32,
    floor: f32,
}

struct Stain {
    pos: [f32; 2],
    width: f32,
    left: i32,
}

#[derive(Clone, Copy, Default)]
struct Seen {
    hits: i32,
    life: i32,
    wait: i32,
}

/// The zoom on a super, as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Close {
    /// The fighter the super belongs to.
    pub who: usize,
    /// 0 (the usual view) ..= 1.
    pub amount: f32,
    /// Ticks into the super.
    pub time: i32,
}

pub struct FightFx {
    ink: bool,
    pub outline: bool,
    blood: bool,
    zoom: bool,
    round: i32,
    seen: Vec<Seen>,
    shapes: Vec<Vec<Run>>,
    splashes: Vec<Splash>,
    gusts: Vec<Gust>,
    drops: Vec<Drop>,
    stains: Vec<Stain>,
    close: Option<Close>,
    rng: u32,
}

impl FightFx {
    pub fn new(cfg: &Video) -> Self {
        let mut fx = Self {
            ink: cfg.ink_sparks,
            outline: cfg.ink_outline,
            blood: cfg.blood,
            zoom: cfg.super_zoom,
            round: 0,
            seen: Vec::new(),
            shapes: Vec::new(),
            splashes: Vec::new(),
            gusts: Vec::new(),
            drops: Vec::new(),
            stains: Vec::new(),
            close: None,
            rng: 0x9e37_79b9,
        };
        for _ in 0..5 {
            let shape = fx.shape();
            fx.shapes.push(shape);
        }
        fx
    }

    /// 0.0..1.0, of its own: the match's dice are not touched.
    fn dice(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / 16_777_216.0
    }

    /// A splash: a blot with uneven arms and loose drops around it.
    fn shape(&mut self) -> Vec<Run> {
        const ARMS: usize = 11;
        let half = GRID / 2;
        let arms: Vec<f32> = (0..ARMS)
            .map(|i| {
                let long = if i % 2 == 0 { 0.55 } else { 0.25 };
                (0.3 + long * self.dice()) * half as f32
            })
            .collect();
        let drops: Vec<[f32; 3]> = (0..6)
            .map(|_| {
                let a = self.dice() * std::f32::consts::TAU;
                let d = (0.7 + 0.25 * self.dice()) * half as f32;
                [
                    libm::cosf(a) * d,
                    libm::sinf(a) * d,
                    0.8 + 1.8 * self.dice(),
                ]
            })
            .collect();
        let inside = |x: i32, y: i32| {
            let (fx, fy) = (x as f32, y as f32);
            let turn =
                libm::atan2f(fy, fx).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            let at = turn * ARMS as f32;
            let i = at as usize % ARMS;
            let t = at.fract();
            let r = arms[i] * (1.0 - t) + arms[(i + 1) % ARMS] * t;
            fx.hypot(fy) <= r || drops.iter().any(|d| (fx - d[0]).hypot(fy - d[1]) <= d[2])
        };
        let mut runs = Vec::new();
        for y in -half..=half {
            let mut from = None;
            for x in -half..=half + 1 {
                let on = x <= half && inside(x, y);
                match (on, from) {
                    (true, None) => from = Some(x),
                    (false, Some(f)) => {
                        runs.push([f, x, y]);
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        runs
    }

    /// Call after every step.
    pub fn observe(&mut self, w: &World) {
        if self.round != w.round.round_no {
            self.round = w.round.round_no;
            self.seen.clear();
            self.splashes.clear();
            self.gusts.clear();
            self.drops.clear();
            self.stains.clear();
            self.close = None;
        }
        let u = w.stage.width / 320.0;
        self.age(u);
        self.follow_super(w);
        let fresh = self.seen.len();
        self.seen.resize(w.players.len(), Seen::default());
        for (i, p) in w.players.iter().enumerate() {
            if p.helper_index != 0 || p.removed || p.team > 1 {
                continue;
            }
            let last = self.seen[i];
            self.seen[i] = Seen {
                hits: p.received_hits,
                life: p.life,
                wait: (last.wait - 1).max(0),
            };
            // (a super's hits come under its own pictures)
            if i >= fresh || p.received_hits <= last.hits || w.supertime > 0 || p.standby {
                continue;
            }
            let s = w.data_scale(p.data);
            let mid = w.data[p.data].konst("size.mid.pos.y").unwrap_or(-60.0);
            let (mut x, mut lift, mut size) = (p.pos[0] * s, w.lane(i) * w.depth_unit(), 1.0);
            if w.in_free() {
                let at = w.free_spot(i);
                [x, lift, size, _] = w.free_point([at.x, at.z, at.y]);
            }
            let at = [x + p.facing * 6.0 * u, (p.pos[1] + mid) * s * size + lift];
            let max = p.life_max.max(1) as f32;
            let hurt = (last.life - p.life).max(0) as f32 / max;
            if self.ink {
                self.splash(at, hurt, 1 - p.team as usize, u);
            }
            let left = p.life as f32 / max;
            let sure = if left <= 0.25 { 0.9 } else { 0.5 };
            if self.blood && left <= BLOOD_LIFE && last.wait == 0 && self.dice() < sure {
                self.seen[i].wait = BLOOD_WAIT;
                self.bleed(at, -p.facing, p.ground * s + lift, u);
            }
        }
    }

    /// The dash gauge's moves, in their colours.
    pub fn rush(&mut self, w: &World, side: usize, kind: Announce) {
        let color = match kind {
            Announce::DashCancel => [0.2, 1.0, 0.25],
            Announce::DashCancelEx => [1.0, 0.85, 0.1],
            Announce::DashCounter => [0.2, 0.6, 1.0],
            Announce::Dash => [0.15, 1.0, 0.95],
            Announce::HeatDash => [1.0, 0.2, 0.15],
            Announce::ImpactStart => [1.0, 0.35, 0.85],
            Announce::ExcelDrive => [0.15, 1.0, 0.95],
            Announce::FlowState => [0.5, 0.95, 1.0],
            Announce::ImpactCounter => [1.0, 0.75, 0.15],
            _ => return,
        };
        let Some(p) = w.side_leader(side).map(|i| &w.players[i]) else {
            return;
        };
        if w.in_free() {
            return;
        }
        let (i, s) = (w.side_leader(side).unwrap_or(0), w.data_scale(p.data));
        let mid = w.data[p.data].konst("size.mid.pos.y").unwrap_or(-60.0);
        let streaks = (0..16)
            .map(|_| {
                [
                    self.dice() * 110.0 - 30.0,
                    self.dice() * 96.0 - 48.0,
                    25.0 + 60.0 * self.dice(),
                ]
            })
            .collect();
        self.gusts.push(Gust {
            pos: [
                p.pos[0] * s,
                (p.pos[1] + mid) * s + w.lane(i) * w.depth_unit(),
            ],
            // (they blow against the way it goes)
            dir: if p.vel[0] < 0.0 { p.facing } else { -p.facing },
            color,
            streaks,
            age: 0,
        });
    }

    fn splash(&mut self, at: [f32; 2], hurt: f32, side: usize, u: f32) {
        let size = if hurt < 0.05 {
            1.0
        } else if hurt < 0.1 {
            1.5
        } else {
            2.0
        };
        for (color, k, off) in [(SIDE[side], 1.15, 10.0), (INK, 1.0, 3.0)] {
            if self.splashes.len() >= INK_MAX {
                self.splashes.remove(0);
            }
            let shape = (self.dice() * self.shapes.len() as f32) as usize;
            let flip = [self.dice() < 0.5, self.dice() < 0.5];
            let jump = [self.dice() - 0.5, self.dice() - 0.5];
            self.splashes.push(Splash {
                pos: [at[0] + jump[0] * off * u, at[1] + jump[1] * off * u],
                shape: shape.min(self.shapes.len() - 1),
                flip,
                size: size * k,
                color,
                age: 0,
            });
        }
    }

    fn bleed(&mut self, at: [f32; 2], dir: f32, floor: f32, u: f32) {
        for _ in 0..5 + (self.dice() * 4.0) as i32 {
            if self.drops.len() >= DROPS_MAX {
                self.drops.remove(0);
            }
            let vel = [
                dir * (0.4 + 2.4 * self.dice()) * u,
                -(1.0 + 2.8 * self.dice()) * u,
            ];
            let size = (1.0 + 1.2 * self.dice()) * u;
            self.drops.push(Drop {
                pos: at,
                vel,
                size,
                floor,
            });
        }
    }

    fn age(&mut self, u: f32) {
        self.gusts.retain_mut(|g| {
            g.age += 1;
            g.age < GUST_TIME
        });
        self.splashes.retain_mut(|s| {
            s.age += 1;
            s.age < INK_TIME
        });
        self.stains.retain_mut(|s| {
            s.left -= 1;
            s.left > 0
        });
        let mut landed = Vec::new();
        self.drops.retain_mut(|d| {
            d.vel[1] += 0.2 * u;
            d.pos[0] += d.vel[0];
            d.pos[1] += d.vel[1];
            let down = d.vel[1] > 0.0 && d.pos[1] >= d.floor;
            if down {
                landed.push(([d.pos[0], d.floor], d.size));
            }
            !down
        });
        for (pos, size) in landed {
            if self.stains.len() >= STAINS_MAX {
                self.stains.remove(0);
            }
            let width = size * (1.5 + 2.0 * self.dice());
            let deep = self.dice() * 3.0 * u;
            self.stains.push(Stain {
                pos: [pos[0], pos[1] + deep],
                width,
                left: STAIN_TIME,
            });
        }
    }

    /// Whose super it is, and how close the view is by now.
    fn follow_super(&mut self, w: &World) {
        if !self.zoom {
            return;
        }
        let on = w.supertime > 0 && w.round.round_state() == 2;
        match self.close.as_mut() {
            Some(c) => {
                c.time += 1;
                let goal = if on { 1.0 } else { 0.0 };
                c.amount += (goal - c.amount) * if on { 0.12 } else { 0.2 };
                if !on && c.amount < 0.02 {
                    self.close = None;
                }
            }
            None if on => {
                let root = |p: &rugen_sim::Player| p.helper_index == 0 && !p.removed && p.team < 2;
                let attack = |p: &rugen_sim::Player| {
                    p.move_type == MoveType::A && (1000..5000).contains(&p.state_no)
                };
                self.close = w
                    .players
                    .iter()
                    .position(|p| root(p) && attack(p) && p.super_move_time > 0)
                    .or_else(|| w.players.iter().position(|p| root(p) && attack(p)))
                    .filter(|&who| w.foes_near(who))
                    .map(|who| Close {
                        who,
                        amount: 0.0,
                        time: 0,
                    });
            }
            None => {}
        }
    }

    pub fn close(&self) -> Option<Close> {
        self.close
    }

    /// The view moved closer to the super's owner, never showing what the
    /// usual one (`x`, `zoom`, `width` stage units at zoom 1) does not.
    pub fn view(&self, w: &World, x: f32, zoom: f32, width: f32) -> (f32, f32) {
        let Some(c) = self.close.filter(|_| !w.free_team()) else {
            return (x, zoom);
        };
        let Some(p) = w.players.get(c.who) else {
            return (x, zoom);
        };
        let near = 1.0 + ZOOM * c.amount;
        let room = width / zoom / 2.0 * (1.0 - 1.0 / near);
        let want = p.pos[0] * w.data_scale(p.data) - x;
        (x + want.clamp(-room, room), zoom * near)
    }

    /// How far to each side the super's two ghosts are, and how solid.
    pub fn ghosts(&self, who: usize, u: f32) -> Option<(f32, f32)> {
        let c = self.close.filter(|c| c.who == who && c.time < GHOST_TIME)?;
        let t = c.time as f32 / GHOST_TIME as f32;
        Some(((1.0 - t) * (1.0 - t) * 90.0 * u, 0.25 + 0.3 * t))
    }

    /// What lies on the floor, behind the fighters. `floor`: the drawn y of
    /// the world's 0.
    pub fn draw_floor(&self, r: &mut Renderer, floor: f32, u: f32) {
        for s in &self.stains {
            let a = (s.left as f32 / 120.0).min(1.0) * 0.8;
            let y = floor + s.pos[1];
            let c = [BLOOD[0] * 0.7, BLOOD[1], BLOOD[2], a];
            r.rect(
                [s.pos[0] - s.width, y - 0.6 * u],
                [s.pos[0] + s.width, y + 0.6 * u],
                c,
            );
        }
        for g in &self.gusts {
            let t = g.age as f32 / GUST_TIME as f32;
            let [cr, cg, cb] = g.color;
            let (x, y) = (g.pos[0], floor + g.pos[1]);
            for (k, [along, up, long]) in g.streaks.iter().enumerate() {
                let near = x + g.dir * (along + 130.0 * t) * u;
                let far = near + g.dir * long * (1.0 - 0.5 * t) * u;
                let half = (if k % 3 == 0 { 1.1 } else { 0.55 }) * u;
                let at = y + up * u;
                r.rect(
                    [near.min(far), at - half],
                    [near.max(far), at + half],
                    [cr, cg, cb, 0.85 * (1.0 - t)],
                );
            }
            // the ring it breaks through, seen from the side
            let size = (18.0 + 40.0 * (1.0 - (1.0 - t) * (1.0 - t))) * u;
            let dot = 1.3 * u;
            for k in 0..56 {
                let a = k as f32 / 56.0 * std::f32::consts::TAU;
                let px = x + (g.dir * 14.0 * t) * u + libm::cosf(a) * size * 0.28;
                let py = y + libm::sinf(a) * size;
                r.rect(
                    [px - dot, py - dot],
                    [px + dot, py + dot],
                    [cr, cg, cb, 0.7 * (1.0 - t)],
                );
            }
        }
    }

    /// Over the fighters.
    pub fn draw(&self, r: &mut Renderer, floor: f32, u: f32) {
        for d in &self.drops {
            let (h, y) = (d.size / 2.0, floor + d.pos[1]);
            let c = [BLOOD[0], BLOOD[1], BLOOD[2], 1.0];
            r.rect([d.pos[0] - h, y - h], [d.pos[0] + h, y + h], c);
        }
        for s in &self.splashes {
            // out fast, then it thins away
            let t = s.age as f32 / INK_TIME as f32;
            let grow = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
            let cell = s.size * (0.4 + 0.6 * grow) * u;
            let a = ((1.0 - t) * 1.8).min(0.9);
            let c = [s.color[0], s.color[1], s.color[2], a];
            for [x0, x1, y] in &self.shapes[s.shape] {
                let (mut x0, mut x1) = (*x0 as f32, *x1 as f32);
                if s.flip[0] {
                    (x0, x1) = (1.0 - x1, 1.0 - x0);
                }
                let y = if s.flip[1] { -*y } else { *y } as f32;
                let top = floor + s.pos[1] + y * cell;
                r.rect(
                    [s.pos[0] + x0 * cell, top],
                    [s.pos[0] + x1 * cell, top + cell],
                    c,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let spec = rugen_sim::headless::MatchSpec {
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
            seed: rugen_sim::headless::LEGACY_SEED,
        };
        let mut w = rugen_sim::headless::build_world(&spec).expect("KFM world");
        while w.round.round_state() != 2 {
            w.step(&[]);
        }
        Some(w)
    }

    #[test]
    fn a_dash_blows_past_and_is_gone() {
        let Some(w) = world() else { return };
        let mut fx = FightFx::new(&Video::default());
        fx.observe(&w);
        fx.rush(&w, 0, Announce::Parry);
        assert!(fx.gusts.is_empty());
        for kind in [Announce::DashCancel, Announce::Dash] {
            fx.rush(&w, 0, kind);
        }
        assert_eq!(fx.gusts.len(), 2);
        assert_ne!(fx.gusts[0].color, fx.gusts[1].color);
        for _ in 0..GUST_TIME {
            fx.observe(&w);
        }
        assert!(fx.gusts.is_empty());
    }

    #[test]
    fn a_hit_splashes_ink_and_blood_only_when_hurt() {
        let Some(mut w) = world() else { return };
        let mut fx = FightFx::new(&Video::default());
        fx.blood = true;
        fx.observe(&w);
        for low in [false, true] {
            w.players[1].received_hits = 0;
            fx.observe(&w);
            if low {
                w.players[1].life = w.players[1].life_max / 10;
            }
            // (each hit has its odds: many of them)
            for h in 1..40 {
                w.players[1].received_hits = h;
                fx.observe(&w);
                assert!(!fx.splashes.is_empty());
            }
            assert_eq!(!fx.stains.is_empty() || !fx.drops.is_empty(), low);
        }
        for _ in 0..STAIN_TIME * 2 {
            fx.observe(&w);
        }
        assert!(fx.splashes.is_empty() && fx.drops.is_empty() && fx.stains.is_empty());
    }

    #[test]
    fn a_super_brings_the_view_closer_and_back() {
        let Some(mut w) = world() else { return };
        let mut fx = FightFx::new(&Video::default());
        fx.zoom = true;
        fx.observe(&w);
        assert_eq!(fx.view(&w, 0.0, 1.0, 320.0), (0.0, 1.0));
        w.supertime = 30;
        w.players[0].move_type = MoveType::A;
        w.players[0].state_no = 3000;
        for _ in 0..40 {
            fx.observe(&w);
        }
        let (x, z) = fx.view(&w, 0.0, 1.0, 320.0);
        assert!(z > 1.2 && x < 0.0);
        // still inside the usual view
        assert!(x - 160.0 / z >= -160.01);
        w.supertime = 0;
        for _ in 0..40 {
            fx.observe(&w);
        }
        assert_eq!(fx.view(&w, 0.0, 1.0, 320.0), (0.0, 1.0));
    }
}
