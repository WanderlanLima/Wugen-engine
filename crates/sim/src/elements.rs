//! What blows leave on an Arena Brawl's ground: it burns, freezes or
//! crackles for a while, after BEYOND JUMP's (`vxIgnite`, `vxFreeze`,
//! `vxElectrify`).
//!
//! As there, only what a fighter sends out (a helper, a projectile) does it,
//! where its attack box comes down to the ground. A character says nowhere
//! what its moves are made of: a few are known by name ([`KNOWN`]), for the
//! rest the colours of the picture tell ([`tell`]).

use crate::collision::{clsn_world, proj_clsn};
use crate::projectile::ProjStatus;
use crate::world::World;
use rugen_cns::state::MoveType;
use rugen_formats::sff::{Pixels, Sff, Sprite};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Fire,
    Ice,
    Shock,
}

/// A round piece of ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub kind: Element,
    /// Its middle (x, z, height) and radius, stage units.
    pub at: [f32; 3],
    pub r: f32,
    /// Ticks since it was made, and until it is gone.
    pub age: i32,
    pub left: i32,
    /// Whose: fire and electricity spare that side.
    pub team: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Elements {
    patches: Vec<Patch>,
    /// What a picture was found to be, by data slot and action.
    told: Vec<(usize, i32, Option<Element>)>,
    clock: i32,
}

/// How long each stays (BEYOND's numbers).
const BURNS: i32 = 360;
const FREEZES: i32 = 600;
const CRACKLES: i32 = 300;
/// Life the fire takes, every so many ticks; it never takes the last.
const HEAT: (i32, i32) = (6, 10);
/// On ice so much of the last tick's motion goes on.
const SLIDE: f32 = 0.88;
/// Nobody slides from a jump of its place longer than this.
const SKIP: f32 = 40.0;
/// Walking over electricity goes at this share of the speed.
const NUMB: f32 = 0.6;
/// A blow this near the ground marks it.
const NEAR: f32 = 24.0;
/// A patch is the blow's half thickness and this much more, between these.
const MORE: f32 = 16.0;
const SIZE: [f32; 2] = [22.0, 60.0];
/// A long one (a beam) leaves up to so many in a row.
const ROW: usize = 5;
/// No more than this at a time.
const MOST: usize = 14;

/// Characters known for theirs, by a word of their name.
const KNOWN: [(Element, &[&str]); 3] = [
    (
        Element::Ice,
        &[
            "hitsugaya",
            "toushirou",
            "toshiro",
            "rukia",
            "aokiji",
            "kuzan",
            "haku",
            "subzero",
            "esdeath",
            "hyoga",
            "kula",
            "nadya",
        ],
    ),
    (
        Element::Fire,
        &[
            "dabi",
            "ace",
            "sabo",
            "akainu",
            "sakazuki",
            "endeavor",
            "natsu",
            "rengoku",
            "yamamoto",
            "genryusai",
            "terumasa",
            "kyo",
            "iori",
        ],
    ),
    (
        Element::Shock,
        &[
            "enel", "eneru", "killua", "laxus", "raiden", "denki", "kaminari", "zenitsu", "misaka",
            "raikage",
        ],
    ),
];

/// The element of a character of that name.
fn known(name: &str) -> Option<Element> {
    // (NarutoHokage, Dabi_v1.0: a word ends at a capital too)
    let mut words = vec![String::new()];
    let mut low = false;
    for c in name.chars() {
        if !c.is_alphabetic() || (low && c.is_uppercase()) {
            words.push(String::new());
        }
        low = c.is_lowercase();
        if c.is_alphabetic()
            && let Some(w) = words.last_mut()
        {
            w.extend(c.to_lowercase());
        }
    }
    let of = |all: &[&str]| words.iter().any(|w| all.contains(&w.as_str()));
    KNOWN.iter().find(|(_, all)| of(all)).map(|(e, _)| *e)
}

/// Counts what a picture's colours are.
#[derive(Default)]
struct Hues {
    seen: u32,
    dark: u32,
    all: u32,
    hot: u32,
    /// Of the hot and the yellow ones, what is no plain red.
    flame: u32,
    yellow: u32,
    pale: u32,
    deep: u32,
}

impl Hues {
    fn add(&mut self, [r, g, b]: [u8; 3]) {
        let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
        let (top, low) = (r.max(g).max(b), r.min(g).min(b));
        self.seen += 1;
        self.dark += u32::from(top < 0.2);
        let d = top - low;
        // greys, whites and blacks say nothing
        if top < 0.3 || d < 0.12 {
            return;
        }
        let hue = 60.0
            * if top == r {
                libm::fmodf((g - b) / d + 6.0, 6.0)
            } else if top == g {
                2.0 + (b - r) / d
            } else {
                4.0 + (r - g) / d
            };
        let sat = d / top;
        let warm = !(70.0..345.0).contains(&hue);
        if sat < 0.5 && warm {
            // (skin and cloth)
            return;
        }
        self.all += 1;
        if warm {
            self.flame += u32::from((15.0..70.0).contains(&hue));
            if (40.0..70.0).contains(&hue) {
                self.yellow += 1;
            } else {
                self.hot += 1;
            }
        } else if (165.0..260.0).contains(&hue) {
            if sat < 0.5 && top > 0.7 {
                self.pale += 1;
            } else {
                self.deep += 1;
            }
        }
    }

    /// Fire is red and orange, with some yellow; electricity is yellow or a
    /// strong blue; ice is a light one. A drawing with black outlines is
    /// somebody or something, not an effect.
    fn tell(&self) -> Option<Element> {
        let most = |n: u32| n * 10 >= self.all * 6;
        if self.all < 16 || self.dark * 8 >= self.seen {
            None
        } else if self.hot * 4 >= self.all
            && self.flame * 3 >= self.all
            && most(self.hot + self.yellow)
        {
            Some(Element::Fire)
        } else if most(self.yellow) {
            Some(Element::Shock)
        } else if most(self.pale) {
            Some(Element::Ice)
        } else if most(self.deep + self.pale) {
            Some(Element::Shock)
        } else {
            None
        }
    }
}

/// What the pictures seem to be made of.
fn tell<'a>(sff: &Sff, sprites: impl Iterator<Item = (&'a Sprite, bool)>) -> Option<Element> {
    let mut hues = Hues::default();
    for (s, glows) in sprites {
        // (a thousand points of it are enough)
        match s.decoded().as_ref() {
            Pixels::Indexed(px) => {
                let pal = s.palette.and_then(|k| sff.palettes.get(k));
                let Some(pal) = pal else { continue };
                for i in px.iter().step_by((px.len() / 1000).max(1)) {
                    if *i != 0
                        && let Some([r, g, b, _]) = pal.get(usize::from(*i))
                    {
                        hues.add([*r, *g, *b]);
                    }
                }
            }
            Pixels::Rgba(px) => {
                for c in px.chunks_exact(4).step_by((px.len() / 4000).max(1)) {
                    if c[3] > 60 {
                        hues.add([c[0], c[1], c[2]]);
                    }
                }
            }
            Pixels::Packed(_) => {}
        }
        // (black is nothing in one that is added to what is behind it)
        if glows {
            hues.dark = 0;
        }
    }
    hues.tell()
}

/// Boxes around who faces `f`, where it is.
fn put(mut boxes: Vec<[f32; 4]>, [x, y]: [f32; 2], f: f32) -> Vec<[f32; 4]> {
    for b in &mut boxes {
        *b = [x + b[0] * f, y + b[1], x + b[2] * f, y + b[3]];
    }
    boxes
}

impl World {
    /// The ground's burning, frozen and crackling places.
    pub fn patches(&self) -> &[Patch] {
        &self.free.elements.patches
    }

    /// The one under `i`'s feet, if it stands on the ground.
    fn patch_under(&self, i: usize) -> Option<Patch> {
        let p = &self.players[i];
        let up = -p.pos[1] * self.local_scale(i);
        let u = self.depth_unit();
        if self.free.elements.patches.is_empty() || self.flies(i) || up > 4.0 * u {
            return None;
        }
        let at = self.free_spot(i);
        // (the last one made is on top)
        let all = self.free.elements.patches.iter().rev();
        let mut under = all.filter(|q| {
            libm::hypotf(at.x - q.at[0], at.z - q.at[1]) <= q.r && (at.y - q.at[2]).abs() < 30.0 * u
        });
        under.next().copied()
    }

    /// What action `no` of data slot `d` is made of.
    fn element_of(&mut self, d: usize, no: i32) -> Option<Element> {
        let told = &self.free.elements.told;
        if let Some((.., e)) = told.iter().find(|(k, n, _)| (*k, *n) == (d, no)) {
            return *e;
        }
        let data = self.data[d].clone();
        let e = known(&data.name)
            .or_else(|| known(&data.display_name))
            .or_else(|| {
                let frames = &data.air.get(no)?.frames;
                let shown = |k: usize| {
                    let f = frames.get(k)?;
                    let key = (u16::try_from(f.group).ok()?, u16::try_from(f.number).ok()?);
                    let glows = f.blend != rugen_formats::air::Blend::None;
                    data.sff.get(key.0, key.1).map(|s| (s, glows))
                };
                // its beginning, middle and end
                let n = frames.len();
                tell(
                    &data.sff,
                    [n / 4, n / 2, n * 3 / 4].into_iter().filter_map(shown),
                )
            });
        self.free.elements.told.push((d, no, e));
        e
    }

    /// Before the states run: what is on the ground ages, burns who stands
    /// there, and the blows of the last tick leave more.
    pub(crate) fn elements_step(&mut self) {
        if !self.in_brawl() || !self.free.feel.wild.elements || self.round.round_state() != 2 {
            self.free.elements.patches.clear();
            return;
        }
        if self.pausetime > 0 || self.supertime > 0 {
            return;
        }
        let el = &mut self.free.elements;
        el.clock += 1;
        for q in &mut el.patches {
            q.age += 1;
            q.left -= 1;
        }
        el.patches.retain(|q| q.left > 0);
        if el.clock % HEAT.1 == 0 {
            for i in 0..self.players.len() {
                let p = &self.players[i];
                if p.removed || p.standby || p.helper_index > 0 || !p.alive() || p.life <= HEAT.0 {
                    continue;
                }
                let team = p.team as usize;
                if self
                    .patch_under(i)
                    .is_some_and(|q| q.kind == Element::Fire && q.team != team)
                {
                    self.players[i].life -= HEAT.0;
                }
            }
        }
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.helper_index == 0 || p.move_type != MoveType::A || p.anim_none {
                continue;
            }
            let (d, no, team) = (p.anim_owner, p.anim.action, p.team as usize);
            let s = self.local_scale(i);
            let (pos, f) = ([p.pos[0] * s, p.pos[1] * s], p.facing);
            let boxes = put(clsn_world(self, i, 1), pos, f);
            let line = self.free_spot(i);
            self.blow_marks(&boxes, line, (d, no), team);
        }
        for k in 0..self.projs.len() {
            let p = &self.projs[k];
            if p.status != ProjStatus::Active {
                continue;
            }
            let o = &self.players[p.owner];
            let (d, no, team) = (o.data, p.anim_no, o.team as usize);
            let boxes = put(proj_clsn(self, k, 1), p.pos, p.facing);
            let line = self.free_shot(k);
            self.blow_marks(&boxes, line, (d, no), team);
        }
    }

    /// Attack boxes on `line` (x along it, y down from its floor) mark the
    /// ground they come down to.
    fn blow_marks(
        &mut self,
        boxes: &[[f32; 4]],
        line: crate::free::Spot,
        (d, no): (usize, i32),
        team: usize,
    ) {
        let u = self.depth_unit();
        for b in boxes {
            let (l, r) = (b[0].min(b[2]), b[0].max(b[2]));
            let (top, foot) = (b[1].min(b[3]), b[1].max(b[3]));
            let half = (r - l).min(foot - top) / 2.0;
            let size = (half + MORE * u).clamp(SIZE[0] * u, SIZE[1] * u);
            let n = ((r - l) / (size * 1.6)) as usize;
            let n = n.clamp(1, ROW);
            for k in 0..n {
                let x = l + (r - l) * (k as f32 + 0.5) / n as f32;
                let at = line.at(x);
                let Some(h) = self.ground_at(at) else {
                    continue;
                };
                let over = line.y - foot - h;
                // (one deep in a hill does not come out on top of it)
                if over > NEAR * u || over < -120.0 * u {
                    continue;
                }
                let Some(kind) = self.element_of(d, no) else {
                    return;
                };
                self.mark(kind, [at[0], at[1], h], size, team);
            }
        }
    }

    pub(crate) fn mark(&mut self, kind: Element, at: [f32; 3], r: f32, team: usize) {
        let left = match kind {
            Element::Fire => BURNS,
            Element::Ice => FREEZES,
            Element::Shock => CRACKLES,
        };
        let all = &mut self.free.elements.patches;
        let off = |q: &Patch| libm::hypotf(q.at[0] - at[0], q.at[1] - at[1]);
        if let Some(q) = all
            .iter_mut()
            .find(|q| q.kind == kind && q.team == team && off(q) < q.r.max(r) * 0.8)
        {
            q.left = left;
            q.r = q.r.max(r);
            return;
        }
        // fire melts ice, and the other way round
        all.retain(|q| q.kind == kind || off(q) >= q.r.max(r) * 0.8);
        if all.len() >= MOST {
            all.remove(0);
        }
        all.push(Patch {
            kind,
            at,
            r,
            age: 0,
            left,
            team,
        });
    }

    /// `i` moved from `from`: on ice it slides on, electricity slows it.
    pub(crate) fn elements_slip(&mut self, i: usize, from: [f32; 2]) {
        if !self.in_brawl() || !self.free.feel.wild.elements {
            return;
        }
        let p = &self.players[i];
        if p.helper_index > 0 || !p.acted || p.pause_bool {
            return;
        }
        let at = self.free_spot(i);
        let moved = [at.x - from[0], at.z - from[1]];
        let own = p.bind.is_none() && p.move_type != MoveType::H;
        let (team, idle) = (p.team as usize, p.move_type == MoveType::I);
        let jumps = libm::hypotf(moved[0], moved[1]) > SKIP * self.depth_unit();
        let under = self.patch_under(i).filter(|_| own && !jumps);
        let mut slide = moved;
        match under.map(|q| (q.kind, q.team)) {
            Some((Element::Ice, _)) => {
                let last = self.walker(i).bout.slide;
                slide = [0, 1].map(|k| moved[k] * (1.0 - SLIDE) + last[k] * SLIDE);
                if libm::hypotf(slide[0], slide[1]) < 0.05 {
                    slide = [0.0; 2];
                }
            }
            Some((Element::Shock, t)) if t != team && idle => slide = moved.map(|v| v * NUMB),
            _ => {}
        }
        if slide != moved {
            self.free_put(i, from[0] + slide[0], from[1] + slide[1]);
        }
        self.walker_mut(i).bout.slide = if jumps { [0.0; 2] } else { slide };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(colours: &[([u8; 3], u32)]) -> Option<Element> {
        let mut h = Hues::default();
        for (c, n) in colours {
            for _ in 0..*n {
                h.add(*c);
            }
        }
        h.tell()
    }

    #[test]
    fn colours_tell_the_element() {
        let (red, orange, yellow) = ([230, 40, 20], [250, 130, 20], [250, 230, 40]);
        let (pale, deep, white) = ([170, 230, 255], [30, 90, 240], [255, 255, 255]);
        assert_eq!(
            of(&[(red, 30), (orange, 30), (yellow, 30)]),
            Some(Element::Fire)
        );
        assert_eq!(of(&[(yellow, 40), (white, 90)]), Some(Element::Shock));
        assert_eq!(
            of(&[(pale, 40), (deep, 5), (white, 40)]),
            Some(Element::Ice)
        );
        assert_eq!(of(&[(deep, 40), (pale, 10)]), Some(Element::Shock));
        assert_eq!(of(&[(white, 90), (red, 5)]), None);
        // the red of a blade, and an orange suit with its outlines
        assert_eq!(of(&[(red, 80), (white, 20)]), None);
        assert_eq!(of(&[(orange, 60), ([10, 10, 10], 20)]), None);
        assert_eq!(of(&[([60, 200, 60], 50)]), None);
    }

    #[test]
    fn names_tell_it_first() {
        assert_eq!(known("Dabi_v1.0"), Some(Element::Fire));
        assert_eq!(known("RukiaKuchiki"), Some(Element::Ice));
        assert_eq!(known("Enel"), Some(Element::Shock));
        // (no word inside another)
        assert_eq!(known("Horace"), None);
        assert_eq!(known("NarutoHokage"), None);
    }
}
