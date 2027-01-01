//! The rule modules of the BEYOND JUMP build that hand out boons and
//! troubles, with the modules' own numbers:
//!
//! - **Limbs** (`VP_Debuff`): 15 low hits hurt the legs, 20 high ones the
//!   arms, and twice as many more break them. Hurt legs walk slower and
//!   hurt limbs hit slower; broken ones cost life. They stay hurt all match.
//! - **Power Break** (`VP_Commentator`): a combo that takes a third of the
//!   life stops the victim's power from growing for 7 seconds.
//! - **Shadow** (`VP_Echo`): START as a special begins leaves a shadow to do
//!   it at half damage (250 of the dash gauge). Y + B early in a combo: the
//!   shadow strikes back (500).
//! - **Items** (`VP_Item`): two of eighteen a round, back / forward + TAG.
//! - **Meta World** (`VP_Meta`): down + START, 1000 power and 500 of the
//!   gauge: one of nine worlds for 9 seconds, three times a round.
//! - **Seasons** (`VP_Season`): now and then the arena goes through winter,
//!   spring, summer and autumn, each with its own rule.
//! - **Turns bonus** (`VP_Results`): the winner of a round picks one.
//! - **RPG** (`VP_Survival`): Survival with a class, levels and upgrades.
//!
//! Off in a plain [`World`] and never on online; the state lives in
//! [`Perks`], outside the players.

use crate::Buttons;
use crate::arts::{GAUGE_MAX, Hold};
use crate::explod::PosType;
use crate::hit::{MoveContact, attr};
use crate::player::assert;
use crate::stun::Announce;
use crate::team::TeamMode;
use crate::world::{Event, World};
use rugen_cns::state::{MoveType, StateType};

pub const LEG_HITS: i32 = 15;
pub const ARM_HITS: i32 = 20;
pub const ITEMS: usize = 18;
pub const WORLDS: usize = 9;
pub const META_TIME: i32 = 540;
const META_POWER: i32 = 1000;
const META_GAUGE: f32 = 500.0;
const SHADOW_COST: f32 = 250.0;
const SHADOW_HELPER: i32 = 1_420_750;
/// Ticks into a special START still leaves a shadow (ours: the module
/// wants the button down on the first one).
const SHADOW_WINDOW: i32 = 8;
const SEASON_TIME: i32 = 4200;
const MENU_TIME: i32 = 600;
/// Training: what is left of an item's wait when it is there again.
const BACK: i32 = 300;
const LOCK_TIME: i32 = 420;
const CONFUSED: i32 = 300;

/// One fighter's boons and troubles (by player index).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Perk {
    /// 0 fine, 1 hurt, 2 broken, and the hits towards the next.
    pub leg: u8,
    pub arm: u8,
    pub leg_hits: i32,
    pub arm_hits: i32,
    /// This contact of a hurt limb is paid for.
    paid: bool,
    /// Power Break: ticks left, and the power it is held at.
    pub lock: i32,
    lock_at: i32,
    heavy: bool,
    pub world: u8,
    pub worlds_left: i32,
    /// Ticks the Meta World has been on; 0: off.
    pub world_time: i32,
    pub item: [u8; 2],
    pub item_left: [bool; 2],
    wait: i32,
    /// Hits left of each.
    pub berry: i32,
    pub dodge: i32,
    pub soul: i32,
    pub steal: i32,
    pub venom: i32,
    pub hammer: i32,
    /// Ticks left of each.
    pub phoenix: i32,
    pub phase: i32,
    pub god: i32,
    /// Damage the shield still takes.
    pub shield: i32,
    pub poison: i32,
    poison_time: i32,
    pub confused: i32,
    /// The armour of `Art` halves what it takes.
    soft: bool,
    /// The class skill is unused.
    pub skill: bool,
}

/// The arena's season: 0 none, 1 winter, 2 spring, 3 summer, 4 autumn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Season {
    pub kind: u8,
    /// 1 or 2: each season has two faces.
    pub face: u8,
    time: i32,
    hits: i32,
    next: bool,
}

impl Season {
    /// One that has just begun.
    pub fn of(kind: u8) -> Self {
        Self {
            kind,
            face: 1,
            time: SEASON_TIME,
            ..Default::default()
        }
    }
}

/// A choice between fights or rounds: the fight waits for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Menu {
    pub side: usize,
    pub kind: MenuKind,
    /// What each line is ([`Perks`]' numbers), and how many there are.
    pub lines: [u8; 5],
    pub count: usize,
    pub at: usize,
    pub time: i32,
    held: Buttons,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// 1 fighter, 2 knight, 3 mage, 4 cleric.
    Class,
    /// 1..=21, see [`Rpg`].
    Upgrade,
    /// 1 life, 2 power, 3 armour, 4 drain, 5 nothing now and everything
    /// the next time ([`Perks::saved`]).
    Bonus,
}

/// Survival's character sheet, carried from fight to fight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rpg {
    pub class: u8,
    pub level: u32,
    pub exp: u32,
    /// Fights won before this one.
    pub wins: u32,
    pub attack: u8,
    pub power: u8,
    pub cry: u8,
    pub aura: bool,
    pub defence: u8,
    pub life: u8,
    pub fortify: u8,
    pub phase: bool,
    pub armor: bool,
    pub flow: bool,
    pub items: bool,
    pub meta: bool,
    pub regen: bool,
}

impl Rpg {
    /// EXP in all that ends `level`.
    pub fn goal(level: u32) -> u32 {
        let over = |n: u32| level.saturating_sub(n) * 300;
        match level {
            0 => 300,
            1..=25 => 500 + level * 300,
            26..=50 => 700 + level * 300 + over(25),
            51..=75 => 1000 + level * 300 + over(25) + over(50),
            _ => 1200 + level * 300 + over(25) + over(50) + over(75),
        }
    }

    /// After a won fight.
    pub fn earn(&mut self, exp: u32) {
        self.wins += 1;
        self.exp = self.exp.saturating_add(exp);
        if self.level < 100 && self.exp >= Self::goal(self.level) {
            self.level += 1;
        }
    }

    /// 0, 1 or 2: what the class has grown into.
    pub fn rank(&self) -> u8 {
        u8::from(self.level >= 9) + u8::from(self.level >= 19)
    }

    fn is(&self, class: u8) -> i32 {
        i32::from(self.class == class)
    }

    /// Attack and defence, in percent.
    fn strength(&self) -> [i32; 2] {
        let (lv, rank) = (self.level as i32, i32::from(self.rank()));
        [
            100 + self.is(1) * 20 * (1 + rank)
                + lv * 5
                + 20 * i32::from(self.attack)
                + 20 * i32::from(self.cry),
            100 + lv * 2
                + self.is(2) * 20 * i32::from(rank == 2)
                + self.is(4) * 10 * i32::from(lv >= 2)
                + 10 * i32::from(self.defence)
                + 10 * i32::from(self.fortify),
        ]
    }

    /// Life and power on top, for a fighter of 1000 life.
    fn body(&self) -> [i32; 2] {
        let (lv, rank) = (self.level as i32, i32::from(self.rank()));
        [
            self.is(2) * 200 * (1 + rank)
                + self.is(4) * 300 * i32::from(lv >= 2)
                + lv * 50
                + 100 * i32::from(self.life)
                + 200 * i32::from(self.fortify),
            self.is(3) * (1000 + 500 * rank)
                + self.is(1) * 2000 * i32::from(rank == 2)
                + lv * 100
                + 200 * i32::from(self.power)
                + 500 * i32::from(self.cry),
        ]
    }

    /// The same for the rival, who grows half as fast.
    fn foe(&self) -> ([i32; 2], [i32; 2]) {
        let (lv, tier) = (self.level.div_ceil(2) as i32, (self.wins / 5) as i32);
        (
            [100 + lv * 5 + tier * 20, 100 + lv * 2 + tier * 10],
            [lv * 100 + tier * 150, lv * 100 + tier * 200],
        )
    }
}

/// Every fighter's [`Perk`] and what the match shares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Perks {
    list: Vec<Perk>,
    pub season: Season,
    pub menu: Option<Menu>,
    pub rpg: Option<Rpg>,
    /// Shadows out: (its id, whose, ticks, the power to give back).
    shadows: Vec<(i32, usize, i32, i32)>,
    /// The round the items were dealt for.
    dealt: i32,
    last_win: i32,
    /// Turns: a side passed on its last bonus.
    pub saved: [bool; 2],
}

impl Perks {
    pub fn get(&self, i: usize) -> Perk {
        self.list.get(i).copied().unwrap_or_default()
    }

    fn at(&mut self, i: usize) -> &mut Perk {
        if self.list.len() <= i {
            self.list.resize(i + 1, Perk::default());
        }
        &mut self.list[i]
    }

    /// Whose shadow the player with `id` is.
    pub fn shadow_of(&self, id: i32) -> Option<usize> {
        self.shadows.iter().find(|s| s.0 == id).map(|s| s.1)
    }
}

impl World {
    fn perk_say(&mut self, i: usize, kind: Announce) {
        match kind {
            Announce::Item(_) | Announce::World(_) | Announce::ShadowStrike => {
                self.art_sound(i, 5, 3);
            }
            Announce::WorldOver | Announce::ArmorBreak | Announce::ShieldOver => {
                self.art_sound(i, 6, 0);
            }
            _ => {}
        }
        let side = usize::from(self.players[i].team);
        self.events.push(Event::Announce { side, kind });
    }

    fn perk_flash(&mut self, time: i32, add: [i32; 3]) {
        self.bgpalfx = crate::fx::PalFx {
            time,
            add,
            ..Default::default()
        };
    }

    /// `n` thousandths of the fighter's life.
    fn mille(&self, i: usize, n: i32) -> i32 {
        (self.players[i].life_max * n / 1000).max(1)
    }

    fn perk_heal(&mut self, i: usize, n: i32) {
        let p = &mut self.players[i];
        if p.alive() {
            p.life = (p.life + n).min(p.life_max);
        }
    }

    /// Life lost to anything but a blow: never the last of it.
    fn perk_hurt(&mut self, i: usize, n: i32) {
        let p = &mut self.players[i];
        if p.alive() {
            p.life = (p.life - n).max(1);
        }
    }

    pub(crate) fn perk_power(&mut self, i: usize, n: i32) {
        let p = &mut self.players[i];
        p.power = (p.power + n).clamp(0, p.power_max);
    }

    /// One fighter a side at a time.
    fn alone(&self, i: usize) -> bool {
        matches!(
            self.team_mode(usize::from(self.players[i].team)),
            TeamMode::Single | TeamMode::Turns
        )
    }

    fn has_items(&self, i: usize) -> bool {
        if self.arena_keys() {
            // (only what its player took along)
            return self.pad_build(i).items != [None; 2];
        }
        self.alone(i)
            && match &self.perks.rpg {
                Some(r) if self.players[i].team == 0 => r.items,
                Some(r) => r.wins >= 14,
                None => self.combat.items,
            }
    }

    fn has_meta(&self, i: usize) -> bool {
        self.alone(i)
            && match &self.perks.rpg {
                Some(r) if self.players[i].team == 0 => r.meta,
                Some(r) => r.wins >= 44,
                None => self.combat.meta,
            }
    }

    fn has_seasons(&self) -> bool {
        match &self.perks.rpg {
            Some(r) => r.wins >= 39,
            None => self.combat.seasons,
        }
    }

    /// The fighters on the ground now, leaders and partners alike.
    fn perk_roots(&self) -> Vec<usize> {
        (0..self.players.len())
            .filter(|&i| {
                let p = &self.players[i];
                !p.removed && !p.broken && p.helper_index == 0 && p.team < 2 && !self.is_support(i)
            })
            .collect()
    }

    /// Start a Survival fight with this sheet (right after the world is
    /// built, before the carried life is set).
    pub fn rpg_begin(&mut self, r: Rpg) {
        self.combat.rpg = true;
        self.perks.rpg = Some(r);
        for i in self.perk_roots() {
            let body = if self.players[i].team == 0 {
                r.body()
            } else {
                r.foe().1
            };
            self.rpg_grow(i, body);
        }
    }

    fn rpg_grow(&mut self, i: usize, [life, power]: [i32; 2]) {
        let p = &mut self.players[i];
        let base = self.data[p.data]
            .konst("data.life")
            .unwrap_or(1000.0)
            .max(1.0);
        // (the LIFE option's fighters have more than their own life)
        let more = (p.life_max as f32).max(base) as i32 * life / 1000;
        p.life_max += more;
        p.life += more;
        p.power_max += power;
    }

    pub(crate) fn perks_new_round(&mut self) {
        let p = &mut self.perks;
        for k in &mut p.list {
            *k = Perk {
                leg: k.leg,
                arm: k.arm,
                skill: k.skill,
                ..Default::default()
            };
        }
        p.season = Season::default();
        p.shadows.clear();
    }

    /// Items and worlds for a round, and the menu before it.
    fn deal(&mut self) {
        let first = self.perks.dealt == 0;
        self.perks.dealt = self.round.round_no;
        for i in self.perk_roots() {
            if self.arena_keys() {
                self.items_again(i);
            } else if self.has_items(i) {
                let a = self.rng.below(ITEMS as u32) as u8;
                let b = self.rng.below(ITEMS as u32) as u8;
                let k = self.perks.at(i);
                k.item = [a, if a == b { 0 } else { b }];
                k.item_left = [true; 2];
                k.wait = 600;
            }
            if self.has_meta(i) {
                let n = self.rng.below(WORLDS as u32) as u8;
                let k = self.perks.at(i);
                (k.world, k.worlds_left) = (n, 3);
            }
        }
        if let Some(r) = self.perks.rpg.filter(|_| first) {
            self.rpg_gifts(r);
            if r.class == 0 {
                self.open_menu(0, MenuKind::Class, &[1, 2, 3, 4]);
            } else if r.wins > 0 {
                let lines = self.upgrades(&r);
                self.open_menu(0, MenuKind::Upgrade, &lines);
            }
        }
        let won = std::mem::replace(&mut self.perks.last_win, -1);
        if self.combat.turns_bonus
            && let Ok(side) = usize::try_from(won)
            && side < 2
            && self.team_mode(1 - side) == TeamMode::Turns
        {
            self.open_menu(side, MenuKind::Bonus, &[1, 2, 3, 4, 5]);
        }
    }

    /// An arena's player has the items it took along, all of them unused.
    pub fn items_again(&mut self, i: usize) {
        let items = self.pad_build(i).items;
        let k = self.perks.at(i);
        k.item = items.map(Option::unwrap_or_default);
        k.item_left = items.map(|n| n.is_some());
        k.wait = 0;
    }

    /// Training: used items are back after a while.
    fn items_come_back(&mut self, i: usize) {
        let k = self.perks.get(i);
        let kit = self.pad_build(i).items;
        let used = (0..2).any(|n| kit[n].is_some() && !k.item_left[n]);
        if self.arena_keys() && used && k.wait <= BACK {
            self.items_again(i);
        }
    }

    pub(crate) fn item_view(&self, i: usize) -> [Option<crate::pad::ItemView>; 2] {
        let k = self.perks.get(i);
        let kit = self.pad_build(i).items;
        let on = self.round.round_state() == 2;
        std::array::from_fn(|n| {
            kit[n].map(|id| crate::pad::ItemView {
                id,
                left: k.item_left[n],
                ready: on && k.item_left[n] && self.item_foe(i, id).is_some(),
            })
        })
    }

    /// What the sheet gives at the start of every fight.
    fn rpg_gifts(&mut self, r: Rpg) {
        let Some(me) = self.side_leader(0) else {
            return;
        };
        let k = self.perks.at(me);
        k.skill = true;
        k.berry = if r.aura { 5 } else { 0 };
        k.phase = if r.phase { 300 } else { 0 };
        if r.armor {
            self.arts_give_armor(me, 5);
            self.perks.at(me).soft = true;
        }
        // every tenth rival brings something
        if r.wins % 10 == 9
            && let Some(e) = self.side_leader(1)
        {
            let n = self.rng.below(6);
            let k = self.perks.at(e);
            match n {
                0 => {
                    k.soft = true;
                    self.arts_give_armor(e, 3);
                }
                1 => k.soul = 5,
                2 => k.steal = 5,
                3 => k.venom = 3,
                4 => k.hammer = 3,
                _ => k.dodge = 3,
            }
        }
    }

    /// One upgrade of each kind; the rare ones now and then.
    fn upgrades(&mut self, r: &Rpg) -> Vec<u8> {
        let mut roll = |rare: u32, good: u32| {
            let n = self.rng.below(1000);
            if n < rare {
                4
            } else if n < rare + good {
                3
            } else {
                1 + (n % 2) as u8
            }
        };
        let mut a = roll(10, 200);
        let mut b = roll(10, 200);
        if a == 4 && r.aura {
            a = 3;
        }
        if b == 4 && r.phase {
            b = 3;
        }
        let mut out = vec![a, 4 + b, 8 + roll(50, 150), 12 + roll(50, 150)];
        let left: Vec<u8> = [r.armor, r.flow, r.items, r.meta, r.regen]
            .iter()
            .zip(17..)
            .filter(|(has, _)| !**has)
            .map(|(_, n)| n)
            .collect();
        if !left.is_empty() {
            out.push(left[self.rng.below(left.len() as u32) as usize]);
        }
        out
    }

    fn open_menu(&mut self, side: usize, kind: MenuKind, list: &[u8]) {
        let mut lines = [0; 5];
        for (l, n) in lines.iter_mut().zip(list) {
            *l = *n;
        }
        self.perks.menu = Some(Menu {
            side,
            kind,
            lines,
            count: list.len().min(5),
            at: 0,
            time: 0,
            held: Buttons::default(),
        });
    }

    /// A tick with a menu open: nothing else moves. False: none is.
    pub(crate) fn menu_step(&mut self, inputs: &[Buttons]) -> bool {
        let Some(mut m) = self.perks.menu else {
            return false;
        };
        let Some(i) = self.side_leader(m.side) else {
            self.perks.menu = None;
            return false;
        };
        let p = &self.players[i];
        let b = inputs.get(p.input_slot).copied().unwrap_or_default();
        let any = |b: &Buttons| b.a || b.b || b.c || b.x || b.y || b.z || b.s;
        m.time += 1;
        let done = if p.ai_level > 0 {
            m.at = self.menu_ai(i, &m);
            m.time >= 40
        } else {
            if b.d && !m.held.d {
                m.at = (m.at + 1) % m.count;
            }
            if b.u && !m.held.u {
                m.at = (m.at + m.count - 1) % m.count;
            }
            // (a button still down from the fight before is not a choice)
            (m.time > 20 && any(&b) && !any(&m.held)) || m.time >= MENU_TIME
        };
        m.held = b;
        self.perks.menu = if done { None } else { Some(m) };
        if done {
            let n = m.lines[m.at];
            match m.kind {
                MenuKind::Class => self.pick_class(i, n),
                MenuKind::Upgrade => self.pick_upgrade(i, n),
                MenuKind::Bonus => self.pick_bonus(i, n),
            }
        }
        true
    }

    fn menu_ai(&self, i: usize, m: &Menu) -> usize {
        if m.kind != MenuKind::Bonus {
            return m.time as usize / 40 % m.count;
        }
        let p = &self.players[i];
        let rich = self
            .nearest_enemy(i)
            .is_some_and(|e| self.players[e].power * 3 >= self.players[e].power_max * 2);
        if self.perks.saved[m.side.min(1)] {
            4
        } else if p.life * 4 <= p.life_max {
            0
        } else if p.power * 3 <= p.power_max {
            1
        } else if rich {
            3
        } else if p.life % 2 == 0 {
            4
        } else {
            2
        }
    }

    fn pick_class(&mut self, i: usize, n: u8) {
        let Some(mut r) = self.perks.rpg else { return };
        let was = r.body();
        r.class = n;
        self.perks.rpg = Some(r);
        self.rpg_regrow(i, was, r.body());
        if n == 3 {
            self.perk_power(i, 1000);
        }
    }

    fn rpg_regrow(&mut self, i: usize, was: [i32; 2], now: [i32; 2]) {
        // `was` is already in the life: undo it before growing again
        let p = &mut self.players[i];
        let base = p.life_max * 1000 / (1000 + was[0]);
        let life = base * (1000 + now[0]) / 1000 - p.life_max;
        p.life_max += life;
        p.life += life;
        p.power_max += now[1] - was[1];
    }

    fn pick_upgrade(&mut self, i: usize, n: u8) {
        let Some(mut r) = self.perks.rpg else { return };
        let was = r.body();
        let foe = self.nearest_enemy(i).unwrap_or(i);
        let (life, power) = (self.players[i].life_max, self.players[i].power_max);
        match n {
            1 => r.attack += 1,
            2 => r.power += 1,
            3 => r.cry += 1,
            4 => {
                r.aura = true;
                self.perks.at(i).berry = 5;
            }
            5 => r.defence += 1,
            6 => r.life += 1,
            7 => r.fortify += 1,
            8 => {
                r.phase = true;
                self.perks.at(i).phase = 300;
            }
            9 => self.perk_heal(i, life * 15 / 100),
            10 => self.perk_power(i, power / 3),
            11 => {
                self.perk_heal(i, life / 2);
                self.perk_power(i, power / 2);
            }
            12 => {
                self.perk_heal(i, life);
                self.perk_power(i, power);
            }
            13 => self.perk_hurt(foe, self.players[foe].life_max * 15 / 100),
            14 => self.perk_power(foe, -self.players[foe].power_max / 3),
            15 => self.arts_gauge_set(foe, 0.0),
            16 => {
                let p = &mut self.players[foe];
                p.life = p.life.min(p.life_max / 2).max(1);
                p.power = 0;
                self.arts_gauge_set(foe, 0.0);
            }
            17 => {
                r.armor = true;
                self.perks.at(i).soft = true;
                self.arts_give_armor(i, 5);
            }
            18 => r.flow = true,
            19 => {
                r.items = true;
                self.perks.at(i).item_left = [true; 2];
            }
            20 => {
                r.meta = true;
                self.perks.at(i).worlds_left = 3;
            }
            _ => r.regen = true,
        }
        self.perks.rpg = Some(r);
        self.rpg_regrow(i, was, r.body());
        if matches!(n, 19 | 20) {
            let (a, w) = (self.rng.below(ITEMS as u32), self.rng.below(WORLDS as u32));
            let b = self.rng.below(ITEMS as u32);
            let k = self.perks.at(i);
            if n == 19 {
                k.item = [a as u8, if a == b { 0 } else { b as u8 }];
            } else {
                k.world = w as u8;
            }
        }
    }

    fn pick_bonus(&mut self, i: usize, n: u8) {
        let foe = self.nearest_enemy(i).unwrap_or(i);
        let side = usize::from(self.players[i].team.min(1));
        let (life, power) = (self.players[i].life_max, self.players[i].power_max);
        match n {
            1 => self.perk_heal(i, life * 15 / 100),
            2 => self.perk_power(i, power / 3),
            3 => {
                self.perk_hurt(i, life / 20);
                self.perks.at(i).soft = true;
                self.arts_give_armor(i, 3);
            }
            4 => self.perk_power(foe, -self.players[foe].power_max / 3),
            _ if self.perks.saved[side] => {
                self.perk_heal(i, life);
                self.perk_power(i, power);
            }
            _ => {}
        }
        // passed once: the next time it is the elixir
        self.perks.saved[side] = n == 5 && !self.perks.saved[side];
    }

    /// Confused: every button is the other one.
    pub(crate) fn perk_input(&self, i: usize, b: Buttons) -> Buttons {
        if !self.combat.arts() || self.perks.get(i).confused <= 0 {
            return b;
        }
        Buttons {
            u: b.d,
            d: b.u,
            l: b.r,
            r: b.l,
            a: b.x,
            x: b.a,
            b: b.y,
            y: b.b,
            c: b.z,
            z: b.c,
            ..b
        }
    }

    /// Once a tick, before the other mechanics.
    pub(crate) fn perks_step(&mut self) {
        let rs = self.round.round_state();
        if rs < 3 && self.perks.dealt != self.round.round_no {
            self.deal();
        }
        self.shadow_watch();
        let roots = self.perk_roots();
        if rs != 2 {
            if rs >= 3 {
                self.perks.last_win = self.round.win_team;
                self.perks.season = Season::default();
                for i in roots {
                    let k = self.perks.get(i);
                    if k.world_time > 0 {
                        self.end_world(i);
                    }
                    *self.perks.at(i) = Perk {
                        leg: k.leg,
                        arm: k.arm,
                        leg_hits: k.leg_hits,
                        arm_hits: k.arm_hits,
                        world: k.world,
                        item: k.item,
                        skill: k.skill,
                        ..Default::default()
                    };
                }
            }
            return;
        }
        if self.has_seasons() && self.pausetime <= 0 && self.supertime <= 0 {
            self.season_step(&roots);
        }
        for i in roots {
            if self.players[i].pause_bool || self.players[i].standby || !self.players[i].alive() {
                continue;
            }
            let k = self.perks.at(i);
            k.wait -= i32::from(k.wait > 0);
            self.trouble_step(i);
            self.limb_step(i);
            if self.combat.shadow {
                self.shadow_step(i);
            }
            if self.has_items(i) {
                if self.free.again {
                    self.items_come_back(i);
                }
                self.items_step(i);
            }
            self.boon_step(i);
            if self.has_meta(i) {
                self.meta_step(i);
            }
            if self.perks.rpg.is_some() && self.players[i].team == 0 {
                self.rpg_step(i);
            }
        }
    }

    /// Poison, confusion and the held power.
    fn trouble_step(&mut self, i: usize) {
        let k = self.perks.at(i);
        k.confused -= i32::from(k.confused > 0);
        let (poison, lock, confused) = (k.poison, k.lock, k.confused);
        if poison > 0 {
            k.poison_time += 1;
            if k.poison_time >= 300 {
                (k.poison, k.poison_time) = (0, 0);
            }
            if self.frame % 6 == 0 {
                self.perk_hurt(i, self.mille(i, poison));
            }
        }
        if lock > 0 {
            let power = self.players[i].power;
            let k = self.perks.at(i);
            k.lock -= 1;
            k.lock_at = k.lock_at.min(power);
            self.players[i].power = k.lock_at;
        }
        let p = &mut self.players[i];
        if confused > 0 && p.ai_level > 0 && p.move_type == MoveType::I {
            // (its own code moves it, whatever the buttons say)
            p.pos[0] -= p.vel[0] * p.facing;
        }
    }

    /// Faster or slower on its feet by `k` of its speed.
    fn perk_pace(&mut self, i: usize, k: f32) {
        let p = &mut self.players[i];
        if p.hit_pause_time <= 0 && p.bind.is_none() {
            p.pos[0] += p.vel[0] * k * p.facing;
        }
    }

    fn limb_step(&mut self, i: usize) {
        let k = self.perks.get(i);
        if !self.combat.limbs || (k.leg == 0 && k.arm == 0) {
            return;
        }
        let p = &self.players[i];
        let no = p.state_no;
        let contact = p.move_type == MoveType::A
            && matches!(p.mctype, MoveContact::Hit | MoveContact::Guarded)
            && p.mctime.abs() == 1;
        let kick = matches!(no, 230..=250 | 430..=450 | 630..=650);
        let punch = matches!(no, 200..=220 | 400..=420 | 600..=620);
        let hurt = if kick {
            k.leg
        } else if punch {
            k.arm
        } else {
            0
        };
        if contact && !k.paid && hurt > 0 {
            let p = &mut self.players[i];
            p.hit_pause_time = p.hit_pause_time.max(15);
            if hurt == 2 {
                self.perk_hurt(i, self.mille(i, 10));
            }
        }
        self.perks.at(i).paid = contact;
        if k.leg > 0 {
            if matches!(no, 20 | 100) {
                self.perk_pace(i, -0.25 * f32::from(k.leg));
            }
            let p = &mut self.players[i];
            if no == 50 && p.vel[1] < 0.0 && p.hit_pause_time <= 0 {
                p.pos[1] -= p.vel[1] * 0.2 * f32::from(k.leg);
            }
        }
        if k.arm > 0 {
            let s = &mut self.players[i].stun;
            s.guard_points = s
                .guard_points
                .min(s.guard_max * if k.arm == 1 { 6 } else { 4 } / 10);
        }
    }

    /// The Critical Blow: a leg and an arm each one step worse.
    pub(crate) fn perk_hurt_limbs(&mut self, i: usize) {
        let k = self.perks.at(i);
        (k.leg, k.leg_hits) = ((k.leg + 1).min(2), 0);
        (k.arm, k.arm_hits) = ((k.arm + 1).min(2), 0);
    }

    /// A hit of `c` on `g` landed: which limb took it.
    fn limb_hit(&mut self, c: usize, g: usize) {
        let from = self.players[g].ghv.attr;
        if self.players[c].helper_index != 0 || from & (attr::AT_AP | attr::AT_AT) != 0 {
            return;
        }
        let mid = self.data[self.players[g].data]
            .konst("size.mid.pos.y")
            .unwrap_or(-60.0);
        let p = &self.players[c];
        let spark = p.hitdef.as_ref().map_or(0.0, |h| h.sparkxy[1]);
        let y = (p.pos[1] + spark) * self.local_scale(c);
        let low = y > (self.players[g].pos[1] + mid) * self.local_scale(g);
        let (leg, arm) = match p.state_type {
            StateType::C => (true, !low),
            StateType::A => {
                let leg = self.rng.below(2) == 0;
                (leg, !leg)
            }
            _ => (low, true),
        };
        let k = self.perks.at(g);
        let mut news = None;
        let mut take =
            |on: bool, state: &mut u8, hits: &mut i32, goal: i32, kinds: [Announce; 2]| {
                if !on || *state >= 2 {
                    return;
                }
                *hits += 1;
                if *hits >= goal * (1 + i32::from(*state)) {
                    news = Some(kinds[usize::from(*state)]);
                    (*state, *hits) = (*state + 1, 0);
                }
            };
        take(
            leg,
            &mut k.leg,
            &mut k.leg_hits,
            LEG_HITS,
            [Announce::LegHurt, Announce::LegBroken],
        );
        take(
            arm,
            &mut k.arm,
            &mut k.arm_hits,
            ARM_HITS,
            [Announce::ArmHurt, Announce::ArmBroken],
        );
        if let Some(n) = news {
            self.perk_say(g, n);
            self.set_pause_time(c, 20, 0);
        }
    }

    fn shadow_step(&mut self, i: usize) {
        if !self.perk_ready(i)
            || self.perks.shadows.iter().any(|s| s.1 == i)
            || self.arts.get(i).burnout
        {
            return;
        }
        let p = &self.players[i];
        let ai = p.ai_level > 0;
        if p.move_type == MoveType::H {
            let hyper = p.ghv.attr & (attr::AT_AH | attr::AT_AT | attr::AT_AP) != 0;
            let keys = p.input.yb > 0 && p.input.btb > 0;
            let (hit, hits) = (p.gethit, p.received_hits);
            let half = p.life * 2 <= p.life_max;
            if hyper || p.state_type == StateType::L || !(1..5).contains(&hits) {
                return;
            }
            let Some(e) = self.near_enemy(i) else { return };
            if self.players[e].move_type != MoveType::A
                || !(if ai {
                    hit && half && self.ai_roll(i, 60)
                } else {
                    keys
                })
                || !self.art_spend(i, SHADOW_COST * 2.0)
            {
                return;
            }
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(30);
            self.arts_blow(i, e);
            self.perk_say(i, Announce::ShadowCounter);
            return;
        }
        if p.move_type != MoveType::A
            || !(1000..1500).contains(&p.state_no)
            || p.state_time > SHADOW_WINDOW
            || p.mctype != MoveContact::None
        {
            return;
        }
        let wants = if ai {
            p.state_time == 1 && self.ai_roll(i, 100)
        } else {
            (1..=SHADOW_WINDOW).contains(&p.input.sb)
        };
        if wants && self.art_spend(i, SHADOW_COST) {
            self.cast_shadow(i);
        }
    }

    fn perk_ready(&self, i: usize) -> bool {
        self.art_free(i) && self.arts.get(i).hold == Hold::None
    }

    /// The shadow does the move; the fighter is free again.
    fn cast_shadow(&mut self, i: usize) {
        let (no, power) = (self.players[i].state_no, self.players[i].power);
        let Some(h) = self.spawn_helper(
            i,
            no,
            SHADOW_HELPER,
            [0.0, 0.0],
            PosType::P1,
            1,
            false,
            false,
        ) else {
            return;
        };
        let p = self.players[i].clone();
        let s = &mut self.players[h];
        s.ctrl = false;
        s.vars.clone_from(&p.vars);
        s.fvars.clone_from(&p.fvars);
        let id = s.id;
        self.perks.shadows.push((id, i, 0, power));
        self.cancel_flash(i);
        let air = p.state_type == StateType::A;
        self.players[i].move_type = MoveType::I;
        self.self_state(i, if air { 50 } else { 0 }, None, Some(true));
        self.perk_say(i, Announce::ShadowStrike);
    }

    fn shadow_watch(&mut self) {
        if self.perks.shadows.is_empty() {
            return;
        }
        let mut list = std::mem::take(&mut self.perks.shadows);
        list.retain_mut(|(id, owner, time, power)| {
            let Some(h) = self.player_by_id(*id) else {
                return false;
            };
            if self.players[h].pause_bool {
                return true;
            }
            *time += 1;
            // the move was paid for once
            if *time <= 3 {
                let p = &mut self.players[*owner];
                p.power = p.power.max(*power).min(p.power_max);
            }
            let s = &self.players[h];
            let o = &self.players[*owner];
            let over = s.ctrl
                || s.state_no < 200
                || s.move_type == MoveType::H
                || *time >= 300
                || o.move_type == MoveType::H
                || self.round.round_state() > 2;
            if over {
                self.destroy_helper(h, false, false);
                return false;
            }
            let s = &mut self.players[h];
            s.unhittable_time = s.unhittable_time.max(2);
            s.palfx = crate::fx::PalFx {
                time: 2,
                mul: [40, 30, 70],
                ..Default::default()
            };
            true
        });
        self.perks.shadows = list;
    }

    fn items_step(&mut self, i: usize) {
        let p = &self.players[i];
        let k = self.perks.get(i);
        let slot = if p.ai_level > 0 {
            if k.wait > 0 || !self.ai_roll(i, 60) {
                return;
            }
            let Some(s) = (0..2).find(|&s| k.item_left[s] && self.item_wise(i, k.item[s])) else {
                return;
            };
            s
        } else if self.arena_keys() {
            let Some(slot) = self.pad_item(i, false) else {
                return;
            };
            slot
        } else {
            if !p.tag_press {
                return;
            }
            if p.input.bb > 0 {
                0
            } else if p.input.fb > 0 {
                1
            } else {
                return;
            }
        };
        if !k.item_left[slot] {
            return;
        }
        // (the button is the item's, not the Mega Burst's)
        let arena = self.arena_keys();
        if !arena {
            self.players[i].tag_press = false;
        }
        // the second slot's 0 is another one
        let n = k.item[slot];
        let what = if n == 0 && slot == 1 && !arena {
            ITEMS as u8
        } else {
            n
        };
        if self.use_item(i, what) {
            let k = self.perks.at(i);
            k.item_left[slot] = false;
            k.wait = 600;
            self.pad_item(i, true);
            self.perk_say(i, Announce::Item(what));
        }
    }

    /// Would a computer fighter use it now?
    fn item_wise(&self, i: usize, n: u8) -> bool {
        let p = &self.players[i];
        let share = |n: i32| p.life * 100 <= p.life_max * n;
        match n {
            0 => share(40),
            2 | 9 | 5 => share(50),
            8 | 11 => share(25),
            14 => share(20),
            _ => true,
        }
    }

    /// False when it can do nothing now.
    pub(crate) fn use_item(&mut self, i: usize, n: u8) -> bool {
        let Some(e) = self.item_foe(i, n) else {
            return false;
        };
        self.item_does(i, e, n);
        true
    }

    /// The enemy item `n` of `i` is about; `None` when it would do nothing now.
    fn item_foe(&self, i: usize, n: u8) -> Option<usize> {
        let p = &self.players[i];
        let (hurt, idle) = (p.move_type == MoveType::H, p.move_type == MoveType::I);
        let share = |n: i32| p.life * 100 <= p.life_max * n;
        let e = self.nearest_enemy(i)?;
        let k = self.perks.get(i);
        let foe = self.perks.get(e);
        let ok = match n {
            0 => share(75),
            1 => p.power < p.power_max,
            2 => {
                hurt && self.perk_ready(i)
                    && p.ghv.attr & (attr::AT_AH | attr::AT_AT) == 0
                    && self.near_enemy(i).is_some()
            }
            4 => k.leg > 0 || k.arm > 0,
            5 => share(75) && !hurt && self.arts.get(i).armor <= 0,
            6 => foe.world_time > 0,
            8 => share(25),
            11 => share(50) && idle,
            14 => p.state_owner == p.data && p.bind.is_none(),
            16 => {
                idle && self.players[e].move_type != MoveType::H
                    && matches!(self.players[e].state_type, StateType::S | StateType::C)
                    && self.perk_ready(e)
                    && self.arts.get(e).armor <= 0
                    && foe.phase <= 0
                    && foe.god <= 0
            }
            17 => {
                self.arts.get(e).armor > 0
                    || foe.berry + foe.dodge + foe.soul + foe.steal + foe.venom + foe.hammer > 0
                    || foe.phoenix + foe.phase + foe.god + foe.shield > 0
            }
            18 => self.arts.get(i).burnout,
            _ => !hurt,
        };
        ok.then_some(e)
    }

    fn item_does(&mut self, i: usize, e: usize, n: u8) {
        let p = &self.players[i];
        let share = |n: i32| p.life * 100 <= p.life_max * n;
        let life = p.life_max;
        match n {
            0 => self.perk_heal(i, life / 4),
            1 => self.perk_power(i, 1000),
            2 => {
                self.arts_burst(i, e);
            }
            3 => self.perks.at(i).dodge = 3,
            4 => self.mend(i),
            5 => {
                self.perks.at(i).soft = true;
                self.arts_give_armor(i, 5);
            }
            6 => self.end_world(e),
            7 => self.perks.at(i).berry = 5,
            8 => self.perks.at(i).phoenix = 600,
            9 => self.perks.at(i).soul = 5,
            10 => self.perks.at(i).steal = 5,
            11 => self.roll_dice(i),
            12 => self.perks.at(i).venom = 3,
            13 => self.perks.at(i).hammer = 3,
            14 => self.perks.at(i).phase = 300,
            15 => self.perks.at(i).shield = self.mille(i, if share(50) { 500 } else { 250 }),
            16 => self.pull(i, e),
            17 => {
                let k = self.perks.at(e);
                (k.berry, k.dodge, k.soul, k.steal) = (0, 0, 0, 0);
                (k.venom, k.hammer, k.phoenix, k.phase) = (0, 0, 0, 0);
                (k.god, k.shield, k.soft) = (0, 0, false);
                self.arts_give_armor(e, 0);
            }
            _ => self.arts_gauge_set(i, GAUGE_MAX),
        }
        self.perk_flash(10, [40, 40, 40]);
    }

    fn mend(&mut self, i: usize) {
        let k = self.perks.at(i);
        (k.leg, k.arm, k.leg_hits, k.arm_hits) = (0, 0, 0, 0);
    }

    /// The dice: mostly good.
    fn roll_dice(&mut self, i: usize) {
        let n = self.rng.below(14);
        let (life, power) = (self.players[i].life_max, self.players[i].power_max);
        self.set_pause_time(i, 30, 0);
        match n {
            0 => {
                self.perk_heal(i, life);
                self.perk_power(i, power);
                self.arts_gauge_set(i, GAUGE_MAX);
                self.mend(i);
                let k = self.perks.at(i);
                (k.berry, k.god) = (5, 300);
            }
            1..=3 => {
                self.perk_heal(i, life);
                self.mend(i);
            }
            4..=6 => {
                self.perk_power(i, power);
                self.arts_gauge_set(i, GAUGE_MAX);
            }
            7..=9 => {
                let k = self.perks.at(i);
                (k.berry, k.soft) = (5, true);
                self.arts_give_armor(i, 5);
            }
            10..=12 => {
                let k = self.perks.at(i);
                (k.soul, k.steal) = (5, 5);
            }
            _ => {
                self.players[i].life = 1;
                self.players[i].power = 0;
                self.arts_gauge_set(i, 0.0);
            }
        }
        let face = match n {
            0 => 0,
            1..=3 => 1,
            4..=6 => 2,
            7..=9 => 3,
            10..=12 => 4,
            _ => 5,
        };
        self.perk_say(i, Announce::Dice(face));
    }

    /// The topaz: the rival is in front of the fighter, off balance.
    fn pull(&mut self, i: usize, e: usize) {
        let u = self.s240();
        let x = self.players[i].pos[0] * self.local_scale(i) + 45.0 * u * self.players[i].facing;
        let (scale, id, facing) = (
            self.local_scale(e),
            self.players[i].id,
            self.players[i].facing,
        );
        if self.in_free() {
            // (in front of it, or where it stands when that is a wall)
            let (at, way) = (self.free_spot(i), self.heading(i));
            let to = [
                at.x + libm::cosf(way) * 45.0 * u,
                at.z + libm::sinf(way) * 45.0 * u,
            ];
            let to = if self.ground_at(to).is_some() {
                to
            } else {
                [at.x, at.z]
            };
            self.free_put(e, to[0], to[1]);
            self.face(e, way + std::f32::consts::PI);
        }
        let free = self.in_free();
        let p = &mut self.players[e];
        if free {
            p.pos[1] = p.ground;
        } else {
            p.pos = [x / scale, p.ground];
            p.facing = -facing;
        }
        p.vel = [0.0, 0.0];
        p.hitdef = None;
        p.ghv = Default::default();
        p.ghv.playerid = id;
        p.ghv.hittime = 45;
        p.ghv.hitshaketime = 2;
        self.self_state(e, 5000, None, Some(false));
        self.players[e].move_type = MoveType::H;
    }

    /// What the boons in hand do every tick.
    fn boon_step(&mut self, i: usize) {
        let k = self.perks.get(i);
        if k.berry > 0 {
            self.players[i].assert_flags |= assert::UNGUARDABLE;
        }
        if k.phase > 0 || k.god > 0 {
            let p = &mut self.players[i];
            p.unhittable_time = p.unhittable_time.max(2);
            let k = self.perks.at(i);
            k.phase -= i32::from(k.phase > 0);
            k.god -= i32::from(k.god > 0);
        }
        if k.phoenix > 0 {
            self.perks.at(i).phoenix -= 1;
            let low = self.mille(i, 10);
            let p = &mut self.players[i];
            p.life = low;
            p.assert_flags |= assert::NOKO;
        }
        let glow = if k.god > 0 {
            [120, 100, 0]
        } else if k.phase > 0 {
            [40, 40, 120]
        } else if k.phoenix > 0 {
            [120, 40, 0]
        } else if k.shield > 0 {
            [0, 40, 80]
        } else if k.poison > 0 {
            [30, 0, 50]
        } else {
            return;
        };
        let p = &mut self.players[i];
        if p.palfx.time <= 0 {
            p.palfx = crate::fx::PalFx {
                time: 1,
                add: glow,
                ..Default::default()
            };
        }
    }

    fn meta_step(&mut self, i: usize) {
        let k = self.perks.get(i);
        let Some(e) = self.nearest_enemy(i) else {
            return;
        };
        if k.world_time > 0 {
            self.world_effects(i, e, k);
            return;
        }
        let foe = self.perks.get(e).world_time;
        let p = &self.players[i];
        let a = self.arts.get(i);
        if k.worlds_left <= 0
            || p.power < META_POWER
            || a.burnout
            || a.gauge < META_GAUGE
            || p.move_type == MoveType::H
            || p.state_type == StateType::A
            || !self.perk_ready(i)
            || self.players[e].bind.is_some()
            || (foe > 0 && !(60..=180).contains(&foe))
        {
            return;
        }
        let wants = if p.ai_level > 0 {
            k.wait <= 0
                && p.move_type == MoveType::I
                && (k.world != 0 || p.life * 2 <= p.life_max)
                && self.ai_roll(i, 20)
        } else {
            p.input.sb == 1 && p.input.db > 0
        };
        if !wants || !self.art_spend(i, META_GAUGE) {
            return;
        }
        self.perk_power(i, -META_POWER);
        if foe > 0 {
            self.end_world(e);
        }
        let k = self.perks.at(i);
        k.world_time = 1;
        k.worlds_left -= 1;
        k.wait = 900;
        let world = k.world;
        self.perk_say(i, Announce::World(world));
        self.set_pause_time(i, 20, 0);
        let p = &mut self.players[i];
        p.unhittable_time = p.unhittable_time.max(10);
        self.perk_flash(30, [-128, -128, -128]);
    }

    fn world_effects(&mut self, i: usize, e: usize, k: crate::perks::Perk) {
        let free = !self.players[e].pause_bool && self.players[e].alive();
        match k.world {
            0 => {
                if k.world_time % 2 == 0 && self.players[i].move_type != MoveType::H {
                    self.perk_heal(i, self.mille(i, 1));
                }
                self.arts_cool(i, 0);
            }
            1 => {
                if k.world_time % 16 == 0 {
                    self.perk_hurt(e, self.mille(e, 1));
                }
                self.arts_cool(e, 2);
            }
            // (2: the armour, see `perk_armor`)
            3 => {
                if matches!(self.players[i].state_no, 20 | 50 | 100) {
                    self.perk_pace(i, 1.25);
                }
                self.arts_gauge_set(i, GAUGE_MAX);
            }
            4 if free && matches!(self.players[e].state_no, 20 | 50 | 100) => {
                self.perk_pace(e, -0.5);
            }
            5 => self.players[i].power = self.players[i].power_max,
            6 => self.players[i].assert_flags |= assert::UNGUARDABLE,
            7 if free => {
                let u = self.s240() / self.local_scale(e);
                let own = self.players[e].state_owner == self.players[e].data;
                let p = &mut self.players[e];
                if own && p.state_type == StateType::A && p.pos[1] < p.ground - 10.0 * u {
                    p.vel[1] += 0.75 * u;
                }
                let no = p.state_no;
                if no == 20 {
                    self.perk_pace(e, -0.8);
                } else if no == 100 && self.rng.below(1000) < 350 && self.perk_ready(e) {
                    // too heavy to run: it falls over
                    self.perk_hurt(e, self.mille(e, 10));
                    self.players[e].vel = [0.0, 0.0];
                    self.players[e].move_type = MoveType::H;
                    self.self_state(e, 5110, None, Some(false));
                }
            }
            8 => {
                let k = self.perks.at(e);
                k.confused = k.confused.max(2);
            }
            _ => {}
        }
        let time = k.world_time + 1;
        self.perks.at(i).world_time = time;
        if self.bgpalfx.time <= 0 {
            let tint = [
                [-60, -20, -60],
                [-20, -80, -40],
                [-20, -30, -60],
                [-40, -20, 10],
                [-60, -60, -20],
                [-20, -20, -80],
                [10, -80, -80],
                [-30, -50, -80],
                [-20, -70, 10],
            ][usize::from(k.world) % WORLDS];
            self.perk_flash(2, tint);
        }
        if time >= META_TIME {
            self.end_world(i);
        }
    }

    fn end_world(&mut self, i: usize) {
        let k = self.perks.at(i);
        k.world_time = 0;
        match k.world {
            3 => self.arts_gauge_set(i, 1.0),
            5 => self.players[i].power = 0,
            _ => {}
        }
        self.perk_say(i, Announce::WorldOver);
    }

    fn season_step(&mut self, roots: &[usize]) {
        let mut s = self.perks.season;
        s.time -= i32::from(s.time > 0);
        // a long combo, or a costly one, moves the year on
        let share = if s.kind == 2 { 15 } else { 30 };
        let rough = roots.iter().any(|&i| {
            let p = &self.players[i];
            p.received_hits >= 20 || self.arts_taken(i) * 100 >= p.life_max * share
        });
        s.next |= s.time == 0 && s.kind > 0 && s.kind < 4 && rough;
        let calm = roots
            .iter()
            .all(|&i| self.players[i].move_type == MoveType::I);
        let faint = roots
            .iter()
            .any(|&i| self.players[i].life * 4 <= self.players[i].life_max);
        let to = if s.kind == 0 {
            (s.time == 0 && self.rng.below(1000) == 0).then(|| 1 + self.rng.below(4) as u8)
        } else if s.kind == 4 && (faint || s.time == 0 || s.hits >= 15) {
            Some(0)
        } else if s.next && calm {
            Some(s.kind + 1)
        } else if s.time == 0 && self.rng.below(1000) == 0 {
            Some(0)
        } else {
            None
        };
        if let Some(kind) = to {
            s = Season {
                kind,
                face: 1 + self.rng.below(2) as u8,
                time: SEASON_TIME,
                ..Default::default()
            };
            self.perk_flash(8, [160, 160, 160]);
            self.events.push(Event::Announce {
                side: 0,
                kind: Announce::Season(kind),
            });
        }
        self.perks.season = s;
        for &i in roots {
            let p = &self.players[i];
            if !p.alive() || p.standby {
                continue;
            }
            match (s.kind, s.face) {
                (2, 1) if self.frame % 10 == 0 => self.perk_heal(i, self.mille(i, 1)),
                (3, face) => {
                    self.perk_power(i, 1);
                    if face == 1 {
                        let g = self.arts.get(i).gauge;
                        if g > 0.0 && g < GAUGE_MAX {
                            self.arts_gauge_set(i, (g + 2.0).min(GAUGE_MAX - 0.5));
                        }
                    } else {
                        self.arts_gauge_drain(i);
                    }
                }
                (4, face) => {
                    let u = self.s240() / self.local_scale(i);
                    let p = &mut self.players[i];
                    p.assert_flags |=
                        assert::NOSTANDGUARD | assert::NOCROUCHGUARD | assert::NOAIRGUARD;
                    let own = p.state_owner == p.data && p.hit_pause_time <= 0;
                    if face == 1 {
                        if matches!(p.state_no, 20 | 50 | 100) {
                            self.perk_pace(i, 1.5);
                        }
                    } else if own && p.state_type == StateType::A && p.pos[1] > -300.0 * u {
                        if p.vel[1] < 0.0 {
                            p.pos[1] += p.vel[1] * 0.75;
                        } else {
                            p.vel[1] = (p.vel[1] - 0.3 * u).max(0.5 * u);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn rpg_step(&mut self, i: usize) {
        let Some(r) = self.perks.rpg else { return };
        let k = self.perks.get(i);
        if r.flow {
            self.arts_cool(i, 0);
        }
        if self.frame % 10 == 0 && r.regen {
            self.perk_heal(i, self.mille(i, 1));
        }
        if self.frame % 30 == 0 {
            if r.class == 4 {
                let n = [1, 5, 10][usize::from(r.rank())];
                self.perk_heal(i, self.mille(i, n));
            }
            if r.class == 3 && r.rank() == 2 {
                self.perk_power(i, 5);
            }
        }
        let p = &self.players[i];
        let keys = |n: i32| (1..=5).contains(&n);
        if !k.skill
            || p.move_type != MoveType::I
            || !self.perk_ready(i)
            || !(keys(p.input.yb) && keys(p.input.ab))
        {
            return;
        }
        self.perks.at(i).skill = false;
        self.perk_say(i, Announce::ClassSkill);
        self.set_pause_time(i, 30, 0);
        self.perk_flash(30, [-128, -128, -128]);
        let (life, rank) = (self.players[i].life_max, r.rank());
        match (r.class, rank) {
            (1, 0) => self.perk_power(i, 1000),
            (1, 1) => self.perk_power(i, 2000),
            (1, _) => {
                self.perk_power(i, i32::MAX / 2);
                self.perk_heal(i, life * 15 / 100);
            }
            (2, 0 | 1) => {
                self.perks.at(i).soft = true;
                self.arts_give_armor(i, if rank == 0 { 1 } else { 3 });
            }
            (2, _) => self.perks.at(i).shield = self.mille(i, 500),
            (3, _) => {
                if let Some(e) = self.nearest_enemy(i) {
                    let cost = self.mille(e, 60 + 40 * i32::from(rank));
                    self.perk_hurt(e, cost);
                    self.arts_blow(i, e);
                }
            }
            (_, 0) => self.perk_heal(i, life / 10),
            (_, 1) => {
                self.perk_heal(i, life / 5);
                self.mend(i);
            }
            _ => self.perks.at(i).phase = 300,
        }
    }

    /// The share of a blow `g` takes standing, if a season or a world has
    /// it armoured.
    pub(crate) fn perk_armor(&self, g: usize) -> Option<f32> {
        let k = self.perks.get(g);
        if k.world_time > 0 && k.world == 2 {
            Some(0.5)
        } else if self.perks.season.kind == 4 {
            Some(0.75)
        } else {
            None
        }
    }

    /// What the counted armour lets through, and one hit less of it.
    pub(crate) fn perk_soft(&self, g: usize) -> f32 {
        if self.perks.get(g).soft { 0.5 } else { 1.0 }
    }

    pub(crate) fn perk_armor_hit(&mut self, g: usize, left: i32) {
        if self.perks.season.kind == 4 {
            self.perks.season.hits += 1;
        }
        if left == 0 && self.perks.get(g).soft {
            self.perks.at(g).soft = false;
            self.perk_say(g, Announce::ArmorBreak);
        }
    }

    /// The feather shoes: out of the way of a plain attack.
    pub(crate) fn perk_dodge(&mut self, g: usize, hit: u32) -> bool {
        let p = &self.players[g];
        if self.perks.get(g).dodge <= 0
            || hit & (attr::AT_NA | attr::AT_SA) == 0
            || p.move_type == MoveType::H
            || p.state_type == StateType::A
            || p.state_type == StateType::L
        {
            return false;
        }
        self.perks.at(g).dodge -= 1;
        let u = self.k320(g);
        let p = &mut self.players[g];
        p.unhittable_time = p.unhittable_time.max(20);
        p.pos[0] -= 12.0 * u * p.facing;
        self.perk_say(g, Announce::Dodge);
        true
    }

    /// The damage of a hit of `c` (a fighter, a helper) on `g` before it is
    /// rounded. `None`: it does none.
    pub(crate) fn perk_damage(&mut self, c: usize, root: usize, g: usize, d: f32) -> Option<f32> {
        let k = self.perks.get(g);
        if k.phoenix > 0 || k.phase > 0 || k.god > 0 {
            return None;
        }
        let mut d = d;
        let from = self.players[c].id;
        let of = self.players[c].parent_id;
        if self
            .perks
            .shadow_of(from)
            .or(self.perks.shadow_of(of))
            .is_some()
        {
            d *= 0.5;
        }
        if let Some(r) = &self.perks.rpg {
            let (me, foe) = (r.strength(), r.foe().0);
            let (hit, take) = if self.players[root].team == 0 {
                (me[0], foe[1])
            } else {
                (foe[0], me[1])
            };
            d *= hit as f32 / take as f32;
        }
        let s = self.perks.season;
        if s.kind == 2 {
            d *= 0.5;
        }
        if s.kind == 1 && s.face == 2 && self.players[g].ghv.attr & attr::AT_AP != 0 {
            d *= 1.5;
        }
        if self.perks.get(root).world_time > 0 {
            d += self.mille(g, 10) as f32;
        }
        Some(d)
    }

    /// `d` damage goes through to `g`: what else comes with it. What is
    /// left of it (none: a shield or a link took it).
    pub(crate) fn perk_hit(&mut self, c: usize, root: usize, g: usize, d: i32) -> i32 {
        if self.combat.limbs {
            self.limb_hit(c, g);
        }
        let s = self.perks.season;
        if s.kind == 1 && s.face == 1 && self.players[g].ghv.attr & attr::AT_AP == 0 {
            self.set_pause_time(c, 10, 0);
        }
        let mine = self.perks.get(root);
        if mine.steal > 0 || (s.kind == 2 && s.face == 2) {
            self.perk_heal(root, d);
        }
        let k = self.perks.at(root);
        k.steal -= i32::from(k.steal > 0);
        k.venom -= i32::from(k.venom > 0);
        k.hammer -= i32::from(k.hammer > 0);
        if mine.world_time > 0 && mine.world == 4 {
            self.players[g].ghv.hitshaketime += 20;
        }
        let power = self.players[g].power;
        let third = self.arts_taken(g) * 100 >= self.players[g].life_max * 33;
        let on = self.combat.power_break;
        let k = self.perks.at(g);
        if mine.venom > 0 {
            (k.poison, k.poison_time) = ((k.poison + 1).min(3), 0);
        }
        if mine.hammer > 0 {
            k.confused = CONFUSED;
        }
        // (the first hit of the next combo clears it)
        k.heavy &= third;
        if third && on && !k.heavy {
            (k.heavy, k.lock, k.lock_at) = (true, LOCK_TIME, power);
            self.perk_power(root, 100);
            self.perk_say(root, Announce::PowerBreak);
            self.perk_flash(10, [-64, -64, -64]);
        }
        let k = self.perks.at(g);
        if k.soul > 0 {
            k.soul -= 1;
            self.perk_hurt(root, d);
            return 0;
        }
        if k.shield > 0 {
            k.shield -= d;
            if k.shield <= 0 {
                k.shield = 0;
                self.perk_say(g, Announce::ShieldOver);
            }
            return 0;
        }
        d
    }

    /// Do blows of `c` (a fighter, a helper) go through a guard?
    pub(crate) fn berry_breaks(&self, c: usize) -> bool {
        let p = &self.players[c];
        let root = if p.helper_index > 0 { p.root } else { c };
        self.arena_keys() && self.perks.get(root).berry > 0
    }

    /// The crit berry: a critical hit three times in five.
    pub(crate) fn perk_berry(&mut self, c: usize) -> bool {
        if self.perks.get(c).berry <= 0 || self.rng.below(100) >= 60 {
            return false;
        }
        self.perks.at(c).berry -= 1;
        true
    }

    #[cfg(test)]
    pub(crate) fn perk_mut(&mut self, i: usize) -> &mut Perk {
        self.perks.at(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{MatchSpec, TeamSpec, build_team_world, build_world};

    fn world(mode: Option<TeamMode>, ai: [i32; 2]) -> Option<World> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/mugen-1.1b1");
        let kfm = root.join("chars/kfm/kfm.def");
        if !kfm.exists() {
            return None;
        }
        let spec = MatchSpec {
            life: None,
            p1: &kfm,
            p2: &kfm,
            stage: None,
            data_dir: &root.join("data"),
            motif: &root.join("data/system.def"),
            zoom: (1.0, 1.0),
            movement: Default::default(),
            round_time: None,
            ai,
            fighter_size: Default::default(),
            seed: crate::headless::LEGACY_SEED,
        };
        Some(match mode {
            None => build_world(&spec).expect("world"),
            Some(m) => {
                let t = TeamSpec {
                    mode: [TeamMode::Single, m],
                    partners: [vec![], vec![kfm.as_path(); 2]],
                    partner_ai: [4, 4],
                };
                build_team_world(&spec, &t).expect("team world")
            }
        })
    }

    /// In the fight, both close to each other.
    fn fight(w: &mut World) {
        while w.round.round_state() != 2 {
            w.step(&[]);
        }
        w.players[0].pos[0] = -20.0;
        w.players[1].pos[0] = 25.0;
    }

    fn all(w: &mut World) {
        let c = &mut w.combat;
        (c.limbs, c.shadow, c.items, c.meta) = (true, true, true, true);
        (c.seasons, c.power_break, c.turns_bonus) = (true, true, true);
    }

    #[test]
    fn hurt_limbs_stay_hurt_through_the_match() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.limbs = true;
        fight(&mut w);
        w.players[0].state_type = StateType::C;
        for n in 0..LEG_HITS * 3 {
            assert_eq!(w.perks.get(1).leg, u8::from(n >= LEG_HITS));
            w.limb_hit(0, 1);
        }
        assert_eq!(w.perks.get(1).leg, 2);
        w.perks_new_round();
        assert_eq!(w.perks.get(1).leg, 2);
        w.mend(1);
        assert_eq!(w.perks.get(1).leg, 0);
    }

    #[test]
    fn boons_change_what_a_hit_does() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.items = true;
        fight(&mut w);
        let life = w.players[1].life_max;
        w.players[0].life = life / 2;
        assert_eq!(w.arts_damage(0, 1, 100), 100);
        w.perk_mut(0).steal = 1;
        w.arts_damage(0, 1, 100);
        assert_eq!(w.players[0].life, life / 2 + 100, "the hit heals");
        w.perk_mut(1).soul = 1;
        assert_eq!(w.arts_damage(0, 1, 100), 0);
        assert_eq!(w.players[0].life, life / 2, "the link gives it back");
        w.perk_mut(1).shield = 150;
        assert_eq!(w.arts_damage(0, 1, 100), 0);
        assert_eq!(w.perks.get(1).shield, 50);
        w.perk_mut(1).shield = 0;
        w.perk_mut(1).god = 10;
        assert_eq!(w.arts_damage(0, 1, 100), 0);
        w.perk_mut(1).god = 0;
        w.perk_mut(0).venom = 1;
        w.arts_damage(0, 1, 100);
        assert_eq!(w.perks.get(1).poison, 1);
        let before = w.players[1].life;
        for _ in 0..60 {
            w.step(&[]);
        }
        assert!(w.players[1].life < before);
    }

    #[test]
    fn items_are_used_with_a_direction_and_tag() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.items = true;
        fight(&mut w);
        let life = w.players[0].life_max;
        w.players[0].life = life / 2;
        w.perk_mut(0).item = [0, 1];
        let mut b = Buttons {
            l: true,
            ..Default::default()
        };
        w.step(&[b]);
        b.t = true;
        w.step(&[b]);
        assert_eq!(w.players[0].life, life * 3 / 4);
        assert_eq!(w.perks.get(0).item_left, [false, true]);
        for n in 0..=ITEMS as u8 {
            w.players[0].life = life / 5;
            w.use_item(0, n);
            w.step(&[]);
        }
    }

    #[test]
    fn a_meta_world_costs_and_ends() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.meta = true;
        fight(&mut w);
        for kind in 0..WORLDS as u8 {
            w.players[0].power = 1000;
            w.arts_gauge_set(0, GAUGE_MAX);
            for _ in 0..60 {
                w.step(&[]);
            }
            w.players[0].power = 1000;
            let k = w.perk_mut(0);
            (k.world, k.worlds_left) = (kind, 3);
            w.step(&[Buttons {
                d: true,
                s: true,
                ..Default::default()
            }]);
            assert_eq!(w.perks.get(0).world_time, 1, "world {kind}");
            assert_eq!(w.players[0].power, 0);
            let mut n = 0;
            while w.perks.get(0).world_time > 0 {
                w.step(&[]);
                n += 1;
                assert!(n < 700, "world {kind} never ends");
            }
        }
    }

    #[test]
    fn a_shadow_does_the_special() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.shadow = true;
        fight(&mut w);
        w.change_state(0, 1000, None, Some(false));
        let s = Buttons {
            s: true,
            ..Default::default()
        };
        w.step(&[]);
        w.step(&[s]);
        assert_eq!(w.perks.shadows.len(), 1);
        assert!(w.players[0].ctrl && w.players[0].state_no < 200);
        assert!(w.arts.get(0).gauge < 800.0);
        let life = w.players[1].life;
        for _ in 0..200 {
            w.step(&[]);
        }
        assert!(w.perks.shadows.is_empty(), "it is gone");
        assert!(w.players[1].life < life, "after its move landed");
    }

    #[test]
    fn a_shadow_strikes_back() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.shadow = true;
        fight(&mut w);
        let id = w.players[0].id;
        w.change_state(0, 200, None, Some(false));
        w.step(&[]);
        w.players[0].move_type = MoveType::A;
        w.change_state(1, 5000, None, Some(false));
        let p = &mut w.players[1];
        p.move_type = MoveType::H;
        p.received_hits = 2;
        p.ghv.playerid = id;
        (p.ghv.hittime, p.ghv.hitshaketime) = (30, 10);
        w.step(&[
            Buttons::default(),
            Buttons {
                b: true,
                y: true,
                ..Default::default()
            },
        ]);
        for _ in 0..4 {
            w.step(&[]);
        }
        assert_eq!(
            w.players[0].move_type,
            MoveType::H,
            "the attacker is blown off"
        );
    }

    #[test]
    fn seasons_come_and_go() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.seasons = true;
        w.round.time_left = -1;
        fight(&mut w);
        let mut seen = [false; 5];
        for n in 0..40_000 {
            w.round.time_left = -1;
            if n % 7000 == 0 {
                w.perks.season.time = 0;
            }
            w.step(&[]);
            seen[usize::from(w.perks.season.kind)] = true;
        }
        assert!(seen[1..].iter().filter(|s| **s).count() >= 2, "{seen:?}");
        w.perks.season = Season {
            kind: 2,
            face: 1,
            time: 100,
            ..Default::default()
        };
        assert_eq!(w.arts_damage(0, 1, 100), 50, "spring is soft");
    }

    #[test]
    fn a_third_of_the_life_holds_the_power() {
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        w.combat.power_break = true;
        fight(&mut w);
        w.players[1].power = 500;
        let d = w.players[1].life_max * 4 / 10;
        w.arts_damage(0, 1, d);
        assert_eq!(w.perks.get(1).lock, LOCK_TIME);
        assert_eq!(w.players[0].power, 100);
        w.players[1].power = 900;
        w.step(&[]);
        assert_eq!(w.players[1].power, 500);
    }

    #[test]
    fn the_turns_winner_picks_a_bonus() {
        let Some(mut w) = world(Some(TeamMode::Turns), [0, 0]) else {
            return;
        };
        w.combat.turns_bonus = true;
        fight(&mut w);
        let life = w.players[0].life_max;
        w.players[0].life = life / 2;
        w.players[1].life = 0;
        for _ in 0..1500 {
            w.step(&[]);
            if w.perks.menu.is_some() {
                break;
            }
        }
        assert_eq!(w.perks.menu.map(|m| m.kind), Some(MenuKind::Bonus));
        let was = w.players[0].life;
        for _ in 0..30 {
            w.step(&[]);
        }
        w.step(&[Buttons {
            a: true,
            ..Default::default()
        }]);
        assert!(w.perks.menu.is_none());
        assert_eq!(w.players[0].life, was + life * 15 / 100);
    }

    #[test]
    fn a_sheet_grows_and_is_picked_from() {
        let mut r = Rpg::default();
        r.earn(400);
        assert_eq!((r.level, r.wins), (1, 1));
        assert!((0..100).all(|n| Rpg::goal(n + 1) > Rpg::goal(n)));
        let Some(mut w) = world(None, [0, 0]) else {
            return;
        };
        let base = w.players[0].life_max;
        w.rpg_begin(Rpg::default());
        while w.perks.menu.is_none() {
            w.step(&[]);
        }
        let d = Buttons {
            d: true,
            ..Default::default()
        };
        let a = Buttons {
            a: true,
            ..Default::default()
        };
        w.step(&[d]);
        for _ in 0..30 {
            w.step(&[]);
        }
        w.step(&[a]);
        assert_eq!(w.perks.rpg.map(|r| r.class), Some(2));
        assert_eq!(
            w.players[0].life_max,
            base * 12 / 10,
            "a knight lives longer"
        );
        fight(&mut w);
        for n in 1..=21 {
            w.pick_upgrade(0, n);
        }
        let r = w.perks.rpg.unwrap();
        assert!(r.aura && r.phase && r.items && r.meta && r.regen);
        w.perk_mut(1).god = 0;
        assert!(w.arts_damage(0, 1, 100) > 130, "stronger");
    }

    /// Everything on, two computers: same match twice, nobody stuck.
    #[test]
    fn a_whole_match_with_everything_plays_the_same_twice() {
        let run = |rpg: bool| {
            let mut w = world(None, [8, 8])?;
            all(&mut w);
            if rpg {
                w.rpg_begin(Rpg {
                    class: 1,
                    level: 20,
                    wins: 44,
                    items: true,
                    meta: true,
                    ..Default::default()
                });
            }
            let mut stuck = 0;
            for _ in 0..12_000 {
                w.step(&[]);
                stuck = if w.perks.menu.is_some() { stuck + 1 } else { 0 };
                assert!(stuck < 100, "a menu nobody answers");
                if w.round.match_over {
                    break;
                }
            }
            Some(w)
        };
        for rpg in [false, true] {
            let (Some(a), Some(b)) = (run(rpg), run(rpg)) else {
                return;
            };
            assert_eq!(a.checksum(), b.checksum());
            assert_eq!(a.perks, b.perks);
        }
    }
}
