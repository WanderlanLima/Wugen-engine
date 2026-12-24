//! The fight screen of `rugen_sim::perks`: the items in hand, the Meta
//! World, what is on a fighter, and the menu that waits between fights.
//! Reads the [`World`] only.

use crate::lang::{t, tf};
use crate::lifebar::Lifebar;
use rugen_render::Renderer;
use rugen_sim::World;
use rugen_sim::perks::{ITEMS, META_TIME, Menu, MenuKind, Perk};
use rugen_sim::stun::Announce;

/// The call-out of an [`Announce`] of the perks.
pub fn call_out(kind: Announce) -> Option<String> {
    Some(match kind {
        Announce::LegHurt => t("perk.leg_hurt").into(),
        Announce::LegBroken => t("perk.leg_broken").into(),
        Announce::ArmHurt => t("perk.arm_hurt").into(),
        Announce::ArmBroken => t("perk.arm_broken").into(),
        Announce::PowerBreak => t("fight.power_break").into(),
        Announce::ShadowStrike => t("perk.shadow_strike").into(),
        Announce::ShadowCounter => t("perk.shadow_counter").into(),
        Announce::Item(n) => t(&format!("items.{n}")).into(),
        Announce::Dice(n) => t(&format!("dice.{n}")).into(),
        Announce::World(n) => world_name(n),
        Announce::WorldOver => t("perk.world_over").into(),
        Announce::ArmorBreak => t("perk.armor_break").into(),
        Announce::ShieldOver => t("perk.shield_over").into(),
        Announce::Dodge => t("perk.dodge").into(),
        Announce::ClassSkill => t("perk.class_skill").into(),
        _ => return None,
    })
}

fn world_name(n: u8) -> String {
    tf("perk.world", &[("name", &t(&format!("worlds.{n}")))])
}

/// What the season changes, for the banner; 0 is none.
pub fn season_name(n: u8) -> String {
    t(&format!("seasons.{n}")).into()
}

/// What is on the fighter, shortest first in time.
fn status(k: &Perk, armor: i32) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |n: usize, left: i32| {
        if left > 0 {
            out.push(format!("{} {left}", t(&format!("items.{n}"))));
        }
    };
    let secs = |ticks: i32| (ticks + 59) / 60;
    add(8, secs(k.phoenix));
    add(14, secs(k.phase.max(k.god)));
    add(5, armor);
    add(3, k.dodge);
    add(7, k.berry);
    add(9, k.soul);
    add(10, k.steal);
    add(12, k.venom);
    add(13, k.hammer);
    add(15, k.shield);
    if k.leg > 0 {
        out.push(t(["", "perk.leg_hurt", "perk.leg_broken"][usize::from(k.leg.min(2))]).into());
    }
    if k.arm > 0 {
        out.push(t(["", "perk.arm_hurt", "perk.arm_broken"][usize::from(k.arm.min(2))]).into());
    }
    if k.poison > 0 {
        out.push(tf("perk.poison", &[("n", &k.poison)]));
    }
    if k.confused > 0 {
        out.push(t("perk.confused").into());
    }
    out.truncate(4);
    out
}

pub struct Ctx<'a> {
    /// Shares of the screen's size to pixels.
    pub hud: &'a dyn Fn(f32, f32) -> [f32; 2],
    pub u: f32,
    pub size: [f32; 2],
    /// `[video] fight_text`.
    pub scale: f32,
}

impl Ctx<'_> {
    /// A line on a dark plate from the screen's edge of `side`; its height.
    fn plate(
        &self,
        r: &mut Renderer,
        lb: &mut Lifebar,
        side: usize,
        y: f32,
        text: &str,
        back: [f32; 4],
    ) -> f32 {
        let [w, h] = self.size;
        let s = self.scale * w / 320.0 * 0.62;
        let Some([tw, th]) = lb.text_size(1, text) else {
            return 0.0;
        };
        let s = s.min(w * 0.27 / tw.max(1.0));
        let (x, wide, tall) = (w * 0.055, (tw + 8.0) * s, 11.0 * s);
        let (x0, x1) = if side == 0 {
            (x, x + wide)
        } else {
            (w - x - wide, w - x)
        };
        r.rect((self.hud)(x0, y), (self.hud)(x1, y + tall), back);
        let at = (self.hud)((x0 + x1) / 2.0, y + tall / 2.0 + th * s * 0.45);
        lb.text_at(r, 1, text, at, 0, 0, s * self.u);
        tall + h * 0.004
    }

    /// Items, world and status of both sides, from the bars upwards.
    pub fn draw(&self, r: &mut Renderer, lb: &mut Lifebar, w: &World) {
        let dark = [0.05, 0.05, 0.07, 0.72];
        for side in 0..2 {
            let Some(i) = w.side_leader(side) else {
                continue;
            };
            let k = w.perks.get(i);
            let mut lines: Vec<(String, [f32; 4])> = Vec::new();
            for s in status(&k, w.arts.get(i).armor) {
                lines.push((s, [0.32, 0.12, 0.05, 0.8]));
            }
            if k.world_time > 0 {
                let left = (META_TIME - k.world_time + 59) / 60;
                let text = format!("{} {left}", world_name(k.world));
                lines.push((text, [0.28, 0.08, 0.42, 0.9]));
            } else if k.worlds_left > 0 && w.players[i].power >= 1000 {
                let text = format!("{} x{}", world_name(k.world), k.worlds_left);
                lines.push((text, dark));
            }
            for (n, mark) in ["<", ">"].into_iter().enumerate() {
                if k.item_left[n] {
                    let id = if n == 1 && k.item[1] == 0 {
                        ITEMS
                    } else {
                        usize::from(k.item[n])
                    };
                    lines.push((format!("{mark} {}", t(&format!("items.{id}"))), dark));
                }
            }
            if let Some(s) = &w.supports[side] {
                let name = w.data[w.players[s.who].data].display_name.to_uppercase();
                if s.cool == 0 && !s.on {
                    lines.push((format!("v {name}"), [0.05, 0.3, 0.12, 0.85]));
                } else {
                    let pct = (s.ready() * 100.0) as i32;
                    lines.push((format!("v {name} {pct}%"), dark));
                }
            }
            if side == 0
                && let Some(p) = &w.perks.rpg
                && p.class > 0
            {
                let class = t(&format!("classes.{}", p.class));
                let text = tf("perk.level", &[("class", &class), ("n", &p.level)]);
                lines.push((text, [0.05, 0.2, 0.32, 0.85]));
            }
            // the last line ends right over the gauges
            let foot = if w.combat.break_system { 0.862 } else { 0.885 };
            let step = 11.0 * self.scale * self.size[0] / 320.0 * 0.62 + self.size[1] * 0.004;
            let mut y = self.size[1] * foot - step * lines.len() as f32;
            for (text, back) in lines {
                self.plate(r, lb, side, y, &text, back);
                y += step;
            }
        }
        if let Some(m) = &w.perks.menu {
            self.menu(r, lb, w, m);
        }
    }

    fn menu(&self, r: &mut Renderer, lb: &mut Lifebar, w: &World, m: &Menu) {
        let [sw, sh] = self.size;
        let hud = self.hud;
        r.rect(hud(0.0, 0.0), hud(sw, sh), [0.0, 0.0, 0.0, 0.55]);
        let (title, line): (&str, fn(u8) -> String) = match m.kind {
            MenuKind::Class => (t("perk.pick_class"), |n| {
                format!(
                    "{} · {}",
                    t(&format!("classes.{n}")),
                    t(&format!("class_help.{n}"))
                )
            }),
            MenuKind::Upgrade => (t("perk.pick_upgrade"), |n| {
                t(&format!("upgrades.{n}")).into()
            }),
            MenuKind::Bonus => (t("perk.pick_bonus"), |n| t(&format!("bonus.{n}")).into()),
        };
        let (ink, paper, bank) = lb.card_colors();
        let row = sh * 0.085;
        let (cx, wide) = (sw / 2.0, (sw * 0.31).min(sh * 0.62));
        let top = sh * 0.5 - row * (m.count as f32 + 1.0) / 2.0;
        let mut text = |r: &mut Renderer, y: f32, line: &str, bank: i32, big: f32| {
            if let Some([tw, th]) = lb.text_size(1, line) {
                let s = (sh / 240.0 * 0.8 * big).min(wide * 1.88 / tw.max(1.0));
                lb.text_at(r, 1, line, hud(cx, y + th * s * 0.45), bank, 0, s * self.u);
            }
        };
        text(r, top, title, 0, 1.2);
        for n in 0..m.count {
            let y = top + row * (n as f32 + 1.0);
            let (on, half) = (n == m.at, row * 0.42);
            if on {
                let e = sh * 0.006;
                r.rect(
                    hud(cx - wide - e, y - half - e),
                    hud(cx + wide + e, y + half + e),
                    ink,
                );
            }
            let back = if on { paper } else { [0.08, 0.08, 0.1, 0.92] };
            r.rect(hud(cx - wide, y - half), hud(cx + wide, y + half), back);
            text(r, y, &line(m.lines[n]), if on { bank } else { 0 }, 1.0);
        }
        // the bonus kept from the last time
        if m.kind == MenuKind::Bonus && w.perks.saved[m.side.min(1)] {
            let y = top + row * (m.count as f32 + 1.0);
            text(r, y, t("perk.bonus_saved"), 0, 0.8);
        }
    }
}
