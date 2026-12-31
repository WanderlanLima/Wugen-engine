//! What blows leave on an Arena Brawl's ground: it burns, freezes or
//! crackles for a while, after BEYOND JUMP's (`vxIgnite`, `vxFreeze`,
//! `vxElectrify`).
//!
//! As there, only what a fighter sends out (a helper, a projectile) does it,
//! where its attack box comes down to the ground. A character says nowhere
//! what its moves are made of. Some are known ([`KNOWN`]); for the others it
//! is found as BEYOND's `vxGuess` does: by the helper's name ([`WORDS`]), else
//! by the colours of its palette, which only tell fire ([`Hues`]).
//!
//! Over all of that is what somebody said by hand ([`Paint`]).

use crate::collision::{clsn_world, proj_clsn};
use crate::projectile::ProjStatus;
use crate::skills::SLOTS;
use crate::world::World;
use rugen_cns::state::MoveType;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Fire,
    Ice,
    Shock,
    /// Yellow electricity: the same in another colour.
    Volt,
    /// Scorched and glassy ground: only to be seen.
    Laser,
}

/// What a move leaves, said by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Nothing,
    Fire,
    Ice,
    Shock,
    Volt,
    Laser,
    /// Nobody said: it is found out. (One of a newer game is not known here.)
    #[default]
    #[serde(other)]
    Auto,
}

impl Choice {
    /// `None`: nobody said. `Some(None)`: it leaves nothing.
    fn said(self) -> Option<Option<Element>> {
        Some(match self {
            Self::Auto => return None,
            Self::Nothing => None,
            Self::Fire => Some(Element::Fire),
            Self::Ice => Some(Element::Ice),
            Self::Shock => Some(Element::Shock),
            Self::Volt => Some(Element::Volt),
            Self::Laser => Some(Element::Laser),
        })
    }
}

/// What was said of a fighter: of all it does, and of each of its
/// [`crate::skills::Skills`], which comes first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Paint {
    pub all: Choice,
    pub moves: [Choice; SLOTS],
}

impl Paint {
    /// Of what was made by move `by` (from 1, 0: no such move).
    fn of(&self, by: u8) -> Choice {
        match self.own(by) {
            Choice::Auto => self.all,
            c => c,
        }
    }

    fn own(&self, by: u8) -> Choice {
        let k = usize::from(by).checked_sub(1);
        k.and_then(|k| self.moves.get(k))
            .copied()
            .unwrap_or_default()
    }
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
    /// What a blow was found to be, by data slot, helper's name and action.
    told: Vec<(usize, Arc<str>, i32, Option<Element>)>,
    clock: i32,
}

/// How long each stays (BEYOND's numbers).
const BURNS: i32 = 360;
const FREEZES: i32 = 600;
const CRACKLES: i32 = 300;
const SCORCHES: i32 = 2400;
/// One laser in four leaves the ground crackling, for so long.
const AFTER: i32 = 150;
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
/// One whose element was said marks it from higher: a beam at the chest too.
const OVER: f32 = 90.0;
/// A patch is the blow's half thickness and this much more, between these.
const MORE: f32 = 16.0;
const SIZE: [f32; 2] = [22.0, 60.0];
/// A long one (a beam) leaves up to so many in a row.
const ROW: usize = 5;
/// No more than this at a time.
const MOST: usize = 14;

/// What a character's blows are made of, by a word of its name (or a few run
/// together): `Nadya`, `Terumasa` and `Yi` are BEYOND's own rules. One with
/// two has fire first: the colours choose.
const KNOWN: [(&[Element], &[&str]); 7] = [
    (
        &[Element::Ice],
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
            "gray",
            "rem",
        ],
    ),
    (
        &[Element::Fire],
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
            "genos",
            "shishio",
            "jogo",
            "sol",
            "ikki",
            "avdol",
            "escanor",
            "hiei",
        ],
    ),
    (
        &[Element::Shock],
        &[
            "enel",
            "eneru",
            "killua",
            "raiden",
            "misaka",
            "raikage",
            "thor",
            "killerb",
            "killerbee",
            "kakashi",
            "nami",
        ],
    ),
    (&[Element::Volt], &["zenitsu", "denki", "kaminari", "laxus"]),
    (&[Element::Laser], &["yi"]),
    (&[Element::Fire, Element::Ice], &["todoroki"]),
    (&[Element::Fire, Element::Shock], &["sasuke"]),
];

/// The elements of a character of that name.
fn known(name: &str) -> Option<&'static [Element]> {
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
    let of = |all: &[&str]| {
        (0..words.len()).any(|k| {
            let mut run = String::new();
            words[k..].iter().take(3).any(|w| {
                run.push_str(w);
                all.contains(&run.as_str())
            })
        })
    };
    KNOWN.iter().find(|(_, all)| of(all)).map(|(e, _)| *e)
}

/// Words of a helper's name, as BEYOND looks for them and in its order.
const WORDS: [(Element, &[&str]); 4] = [
    (
        Element::Ice,
        &[
            "ice", "frost", "freez", "frozen", "cryo", "snow", "blizz", "glaci", "hyou",
        ],
    ),
    (
        Element::Fire,
        &[
            "fire", "flame", "flam", "burn", "blaze", "fuego", "fuoco", "honoo", "ember",
            "inferno", "magma", "lava", "pyro", "incend", "heat",
        ],
    ),
    (
        Element::Shock,
        &[
            "thunder", "lightn", "electr", "volt", "spark", "plasma", "raijin", "bolt", "zap",
            "tesla", "static",
        ],
    ),
    (
        Element::Laser,
        &["laser", "beam", "ray", "kameha", "cannon", "blaster"],
    ),
];

/// What a helper's name says. A word of up to four letters stands alone, a
/// longer one may be part of another.
fn named(name: &str) -> Option<Element> {
    let name = name.to_lowercase();
    let alone = |w: &str| {
        name.split(|c: char| !c.is_ascii_lowercase())
            .any(|p| p == w)
    };
    let says = |w: &&str| {
        if w.len() < 5 {
            alone(w)
        } else {
            name.contains(*w)
        }
    };
    WORDS
        .iter()
        .find(|(_, all)| all.iter().any(says))
        .map(|(e, _)| *e)
}

/// How many colours of a palette are what (BEYOND's `vxPalHues`).
#[derive(Clone, Copy, Debug, Default)]
struct Hues {
    all: u32,
    hot: u32,
    yellow: u32,
    blue: u32,
}

impl Hues {
    /// The first colour of a palette is no colour.
    fn of(pal: &[[u8; 4]]) -> Self {
        let mut n = Self::default();
        for [r, g, b, _] in pal.iter().skip(1) {
            let [r, g, b] = [*r, *g, *b].map(|v| f32::from(v) / 255.0);
            let (top, low) = (r.max(g).max(b), r.min(g).min(b));
            let d = top - low;
            if top < 0.3 || d / top < 0.35 {
                continue;
            }
            let hue = 60.0
                * if top == r {
                    libm::fmodf((g - b) / d + 6.0, 6.0)
                } else if top == g {
                    2.0 + (b - r) / d
                } else {
                    4.0 + (r - g) / d
                };
            n.all += 1;
            if !(40.0..345.0).contains(&hue) {
                n.hot += 1;
            } else if hue < 70.0 {
                n.yellow += 1;
            } else if (170.0..260.0).contains(&hue) {
                n.blue += 1;
            }
        }
        n
    }

    /// Colours alone only tell fire.
    fn burns(self) -> bool {
        self.all >= 16 && self.hot * 10 >= self.all * 6
    }
}

/// The element of a blow: the character's own, else what the helper's name
/// says, else the colours. More yellow than blue makes electricity yellow.
fn tell(own: Option<&[Element]>, name: &str, hues: Hues) -> Option<Element> {
    let e = match own {
        Some([fire, other]) => Some(if hues.hot > hues.blue { *fire } else { *other }),
        Some(own) => own.first().copied(),
        None => named(name).or_else(|| hues.burns().then_some(Element::Fire)),
    };
    if e == Some(Element::Shock) && hues.blue < hues.yellow {
        return Some(Element::Volt);
    }
    e
}

/// Boxes around who faces `f`, where it is.
fn put(mut boxes: Vec<[f32; 4]>, [x, y]: [f32; 2], f: f32) -> Vec<[f32; 4]> {
    for b in &mut boxes {
        *b = [x + b[0] * f, y + b[1], x + b[2] * f, y + b[3]];
    }
    boxes
}

/// Who and what comes down to the ground: a helper, or a projectile (it has
/// no name).
struct Blow {
    data: usize,
    name: Arc<str>,
    action: i32,
    frame: usize,
    /// The fighter's data slot, and the move it was made by (from 1).
    who: usize,
    by: u8,
}

impl World {
    /// The data slot of the fighter `i` is, or is a helper of.
    fn fighter_of(&self, i: usize) -> usize {
        let p = &self.players[i];
        let root = if p.helper_index > 0 { p.root } else { i };
        self.players[root].data
    }

    /// What was said of a data slot.
    fn paint(&self, d: usize) -> Paint {
        self.free.paint.get(d).copied().unwrap_or_default()
    }

    /// The move root `i` is doing, from 1.
    fn doing(&mut self, i: usize) -> Option<u8> {
        if let Some(k) = self.pad_move(i) {
            return Some(k + 1);
        }
        let no = self.players[i].state_no;
        let skills = self.pad_skills(i);
        let is = |s: &crate::skills::Skill| s.states.contains(&no);
        let k = skills.iter().position(|s| s.as_ref().is_some_and(is))?;
        Some(k as u8 + 1)
    }

    /// Which move each fighter is at, and which made each new helper and
    /// projectile. (Only where something was said of moves.)
    fn blame(&mut self) {
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.helper_index > 0 {
                continue;
            }
            let free = p.ctrl
                || p.move_type == MoveType::H
                // (the usual places of plain blows)
                || p.state_no < 700;
            let was = self.walker(i).bout.made.unwrap_or(0);
            let now = self.doing(i);
            // (what it made last tick may be older than the state it is in)
            let made = now.unwrap_or(was);
            for k in 0..self.players.len() {
                let h = &self.players[k];
                if h.removed || h.helper_index == 0 || h.root != i {
                    continue;
                }
                if self.walker(k).bout.made.is_none() {
                    // a helper's own is of the move its maker is of
                    let of = self.players.iter().position(|q| q.id == h.parent_id);
                    let of = of.filter(|q| *q != i && *q != k);
                    let of = of.and_then(|q| self.walker(q).bout.made);
                    self.walker_mut(k).bout.made = Some(of.unwrap_or(made));
                }
            }
            for q in self.projs.iter_mut().filter(|q| q.owner == i) {
                q.made.get_or_insert(made);
            }
            self.walker_mut(i).bout.made = Some(match now {
                Some(k) => k,
                None if free => 0,
                None => was,
            });
        }
        // (a helper's projectiles)
        for k in 0..self.projs.len() {
            if self.projs[k].made.is_none() {
                let made = self.walker(self.projs[k].owner).bout.made;
                self.projs[k].made = Some(made.unwrap_or(0));
            }
        }
    }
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
            q.kind != Element::Laser
                && libm::hypotf(at.x - q.at[0], at.z - q.at[1]) <= q.r
                && (at.y - q.at[2]).abs() < 30.0 * u
        });
        under.next().copied()
    }

    /// What `blow` is made of; found once, by the picture it shows then.
    fn element_of(&mut self, blow: &Blow) -> Option<Element> {
        if let Some(e) = self.paint(blow.who).of(blow.by).said() {
            return e;
        }
        let (d, no) = (blow.data, blow.action);
        let told = &self.free.elements.told;
        if let Some((.., e)) = told
            .iter()
            .find(|(k, name, n, _)| (*k, *n) == (d, no) && *name == blow.name)
        {
            return *e;
        }
        let data = self.data[d].clone();
        let hues = || {
            let f = data.air.get(no)?.frames.get(blow.frame)?;
            let key = (u16::try_from(f.group).ok()?, u16::try_from(f.number).ok()?);
            let s = data.sff.get(key.0, key.1)?;
            Some(Hues::of(data.sff.palettes.get(s.palette?)?))
        };
        let own = known(&data.name).or_else(|| known(&data.display_name));
        let e = tell(own, &blow.name, hues().unwrap_or_default());
        self.free.elements.told.push((d, blow.name.clone(), no, e));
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
        if self.free.paint.iter().any(|p| *p != Paint::default()) {
            self.blame();
        }
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.removed || p.standby || p.move_type != MoveType::A || p.anim_none {
                continue;
            }
            let who = self.fighter_of(i);
            let by = self.walker(i).bout.made.unwrap_or(0);
            // (a fighter's own blows only where that was said of the move)
            let own = self.paint(who).own(by).said().flatten();
            if p.helper_index == 0 && own.is_none() {
                continue;
            }
            let team = p.team as usize;
            let blow = Blow {
                data: p.anim_owner,
                // (one without a name is called after who made it)
                name: if p.helper_name.is_empty() {
                    self.data[p.data].name.as_str().into()
                } else {
                    p.helper_name.clone()
                },
                action: p.anim.action,
                frame: p.anim.elem,
                who,
                by,
            };
            let s = self.local_scale(i);
            let (pos, f) = ([p.pos[0] * s, p.pos[1] * s], p.facing);
            let boxes = put(clsn_world(self, i, 1), pos, f);
            let line = self.free_spot(i);
            self.blow_marks(&boxes, line, &blow, team);
        }
        for k in 0..self.projs.len() {
            let p = &self.projs[k];
            if p.status != ProjStatus::Active {
                continue;
            }
            let o = &self.players[p.owner];
            let team = o.team as usize;
            let blow = Blow {
                data: o.data,
                name: Arc::default(),
                action: p.anim_no,
                frame: p.anim.elem,
                who: self.fighter_of(p.owner),
                by: p.made.unwrap_or(0),
            };
            let boxes = put(proj_clsn(self, k, 1), p.pos, p.facing);
            let line = self.free_shot(k);
            self.blow_marks(&boxes, line, &blow, team);
        }
    }

    /// Attack boxes on `line` (x along it, y down from its floor) mark the
    /// ground they come down to.
    fn blow_marks(
        &mut self,
        boxes: &[[f32; 4]],
        line: crate::free::Spot,
        blow: &Blow,
        team: usize,
    ) {
        let u = self.depth_unit();
        let said = self.paint(blow.who).own(blow.by).said().flatten();
        let near = if said.is_some() { OVER } else { NEAR };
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
                if over > near * u || over < -120.0 * u {
                    continue;
                }
                let Some(kind) = self.element_of(blow) else {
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
            Element::Shock | Element::Volt => CRACKLES,
            Element::Laser => SCORCHES,
        };
        let new = self.lay(kind, at, r, team, left);
        if new && self.players.len() > 1 { log::info!("MARCA {team} {kind:?}"); }
        if new && kind == Element::Laser {
            // (the same place and moment always say the same)
            let n = at[0].to_bits() ^ at[1].to_bits().rotate_left(13);
            let n = (n ^ self.free.elements.clock as u32).wrapping_mul(0x9e37_79b9);
            if n >> 30 == 0 {
                self.lay(Element::Shock, at, r, team, AFTER);
            }
        }
    }

    /// Whether it is a new one, not more of one that was there.
    pub(crate) fn lay(
        &mut self,
        kind: Element,
        at: [f32; 3],
        r: f32,
        team: usize,
        left: i32,
    ) -> bool {
        let all = &mut self.free.elements.patches;
        let off = |q: &Patch| libm::hypotf(q.at[0] - at[0], q.at[1] - at[1]);
        if let Some(q) = all
            .iter_mut()
            .find(|q| q.kind == kind && q.team == team && off(q) < q.r.max(r) * 0.8)
        {
            q.left = q.left.max(left);
            q.r = q.r.max(r);
            return false;
        }
        // fire melts ice, and the other way round; scorched ground is only
        // the ground under them
        let only_seen = |k: Element| k == Element::Laser;
        all.retain(|q| {
            q.kind == kind || only_seen(q.kind) || only_seen(kind) || off(q) >= q.r.max(r) * 0.8
        });
        if all.len() >= MOST {
            let k = all.iter().position(|q| only_seen(q.kind)).unwrap_or(0);
            all.remove(k);
        }
        all.push(Patch {
            kind,
            at,
            r,
            age: 0,
            left,
            team,
        });
        true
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
            Some((Element::Shock | Element::Volt, t)) if t != team && idle => {
                slide = moved.map(|v| v * NUMB)
            }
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

    fn hues(colours: &[([u8; 3], usize)]) -> Hues {
        let mut pal = vec![[0; 4]];
        for ([r, g, b], n) in colours {
            pal.extend(std::iter::repeat_n([*r, *g, *b, 255], *n));
        }
        Hues::of(&pal)
    }

    const ORANGE: [u8; 3] = [250, 130, 20];
    const YELLOW: [u8; 3] = [250, 230, 40];
    const BLUE: [u8; 3] = [30, 90, 240];

    #[test]
    fn colours_alone_only_tell_fire() {
        let of = |c: &[([u8; 3], usize)]| tell(None, "", hues(c));
        assert_eq!(of(&[(ORANGE, 12), (YELLOW, 8)]), Some(Element::Fire));
        assert_eq!(of(&[(ORANGE, 11), (YELLOW, 9)]), None);
        assert_eq!(of(&[(ORANGE, 15)]), None);
        assert_eq!(of(&[(BLUE, 40)]), None);
        assert_eq!(of(&[(YELLOW, 40)]), None);
        // greys and blacks do not count
        let grey = ([120, 120, 120], 90);
        assert_eq!(of(&[(ORANGE, 16), grey]), Some(Element::Fire));
    }

    #[test]
    fn a_helpers_name_tells_it() {
        assert_eq!(named("Ice Spike"), Some(Element::Ice));
        assert_eq!(named("bigfireball"), None);
        assert_eq!(named("Fire_Ball2"), Some(Element::Fire));
        assert_eq!(named("superflameshot"), Some(Element::Fire));
        assert_eq!(named("KamehamehaFX"), Some(Element::Laser));
        assert_eq!(named("spray"), None);
        let bolt = |c| tell(None, "Thunder", hues(&[(c, 20)]));
        assert_eq!(bolt(BLUE), Some(Element::Shock));
        assert_eq!(bolt(YELLOW), Some(Element::Volt));
    }

    #[test]
    fn what_is_said_of_a_move_comes_before_the_rest() {
        let mut p = Paint {
            all: Choice::Ice,
            ..Default::default()
        };
        p.moves[1] = Choice::Fire;
        p.moves[2] = Choice::Nothing;
        let of = |k| p.of(k).said();
        assert_eq!(of(0), Some(Some(Element::Ice)), "no move of its own");
        assert_eq!(of(1), Some(Some(Element::Ice)), "nothing said of it");
        assert_eq!(of(2), Some(Some(Element::Fire)));
        assert_eq!(of(3), Some(None), "it leaves nothing");
        assert_eq!(of(99), Some(Some(Element::Ice)));
        assert_eq!(Paint::default().of(1).said(), None);
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Paint>(&text).unwrap(), p, "{text}");
        let new: Choice = serde_json::from_str("\"poison\"").unwrap();
        assert_eq!(new, Choice::Auto, "of a newer game");
    }

    #[test]
    fn a_characters_own_comes_first() {
        let one = |name| known(name).and_then(|e| e.first().copied());
        assert_eq!(one("Dabi_v1.0"), Some(Element::Fire));
        assert_eq!(one("RukiaKuchiki"), Some(Element::Ice));
        assert_eq!(one("Killer B"), Some(Element::Shock));
        assert_eq!(one("KillerB"), Some(Element::Shock));
        assert_eq!(one("NamiPTS"), Some(Element::Shock));
        // (no word inside another)
        for name in ["Horace", "NarutoHokage", "JefftheKiller", "Nanami"] {
            assert_eq!(one(name), None, "{name}");
        }
        let blow = |name, c| tell(known(name), "ice", hues(&[(c, 20)]));
        assert_eq!(blow("Ace", BLUE), Some(Element::Fire));
        assert_eq!(blow("Zenitsu", YELLOW), Some(Element::Volt));
        assert_eq!(blow("Zenitsu", BLUE), Some(Element::Volt));
        assert_eq!(blow("Enel", YELLOW), Some(Element::Volt));
        assert_eq!(blow("SasukeAdult", ORANGE), Some(Element::Fire));
        assert_eq!(blow("SasukeAdult", BLUE), Some(Element::Shock));
        assert_eq!(blow("Todoroki", BLUE), Some(Element::Ice));
    }
}
