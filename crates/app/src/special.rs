//! The SPECIAL modes (`ui/special.toml`): fights that are not a plain one
//! against another, a card each. FREE ARENA ([`rugen_sim::free`]), ARENA
//! BRAWL ([`rugen_sim::brawl`]), DEPTH VERSUS ([`rugen_sim::depth`]) and
//! ARENA (platforms and stocks).

use serde_json::{Value, json};

use crate::control::Lock;
use crate::lang::{t, tf};

/// The fighter select for two against two in `mode`'s arena: the player and
/// a computer against two more.
pub fn duo(mode: crate::game::Mode) -> crate::game::Transition {
    let team = (rugen_sim::team::TeamMode::Simul, 2);
    crate::game::Transition::SelectTeams(mode, [team; 2], [false, true])
}

/// The ways to fight in a 3D arena (`free`, `brawl`): one fight, two against
/// two, the arcade ladder, or looking on.
fn ways(arena: &str, input: &crate::config::Input) -> Value {
    let brawl = arena == "brawl";
    let mut out = vec![
        json!({
            "id": "one",
            "icon": "versus",
            "title": t("special.one"),
            "desc": t("special.one_desc"),
            "note": if brawl {
                tf("special.brawl_note", &[("key", &jump_key(input))])
            } else if crate::touch::enabled() {
                t("special.free_note").to_string()
            } else {
                t("special.arena_keys").to_string()
            },
            "action": format!("mode:{arena}"),
        }),
        json!({
            "id": "duo",
            "icon": "star",
            "title": t("special.duo"),
            "desc": t("special.duo_desc"),
            "note": if crate::touch::enabled() {
                t("special.duo_note").to_string()
            } else {
                let key = |k| crate::keylabel::cap(input, 0, k, crate::input::Device::Keyboard);
                let (guard, jump) = (key(crate::keylabel::GUARD), key(crate::keylabel::TAG));
                tf(
                    "special.duo_keys",
                    &[("guard", &guard.plain()), ("jump", &jump.plain())],
                )
            },
            "action": format!("duo:{arena}"),
        }),
        json!({
            "id": "arcade",
            "icon": "arcade",
            "title": if brawl { t("special.brawl_arcade") } else { t("special.free_arcade") },
            "desc": tf("special.arcade_desc", &[("n", &crate::challenge::LADDER)]),
            "note": t("special.arcade_note"),
            "action": format!("mode:{arena}_arcade"),
        }),
    ];
    out.push(json!({
        "id": "watch",
        "icon": "watch",
        "title": t("practice.watch"),
        "desc": t("special.watch_desc"),
        "note": t("fight.watch_hint"),
        "action": format!("mode:{arena}_watch"),
    }));
    if brawl {
        out.push(json!({
            "id": "rules",
            "icon": "mechanics",
            "title": t("special.rules"),
            "desc": t("special.rules_desc"),
            "note": t("special.rules_note"),
            "action": "arena:rules",
        }));
    }
    Value::Array(out)
}

/// Where two computers can be watched (`watch`, opened from PRACTICE).
fn watched() -> Value {
    json!([
        {
            "id": "flat",
            "icon": "versus",
            "title": t("special.watch_flat"),
            "desc": t("practice.watch_desc"),
            "note": t("practice.pick_2_fighters_stage"),
            "action": "mode:watch",
        },
        {
            "id": "free",
            "icon": "star",
            "title": t("special.free"),
            "desc": t("special.watch_desc"),
            "note": t("fight.watch_hint"),
            "action": "mode:free_watch",
        },
        {
            "id": "brawl",
            "icon": "bolt",
            "title": t("special.brawl"),
            "desc": t("special.watch_desc"),
            "note": t("fight.watch_hint"),
            "action": "mode:brawl_watch",
        },
    ])
}

/// The switches of an Arena Brawl ([`crate::config::GameCfg::brawl_rule`]).
pub const RULES: [&str; 6] = ["fly", "clash", "launch", "fast", "elements", "props"];

/// Their page (`rules` is open): one row each.
pub fn rules(game: &crate::config::GameCfg, page: &str) -> Value {
    if page != "rules" {
        return json!([]);
    }
    let mut game = game.clone();
    let texts = [
        ("star", t("special.rule_fly"), t("special.rule_fly_desc")),
        (
            "versus",
            t("special.rule_clash"),
            t("special.rule_clash_desc"),
        ),
        (
            "arena",
            t("special.rule_launch"),
            t("special.rule_launch_desc"),
        ),
        ("bolt", t("special.rule_fast"), t("special.rule_fast_desc")),
        (
            "challenge",
            t("special.rule_elements"),
            t("special.rule_elements_desc"),
        ),
        (
            "survival",
            t("special.rule_props"),
            t("special.rule_props_desc"),
        ),
    ];
    let row = |(id, (icon, title, desc)): (&str, (&str, &str, &str))| {
        let on = game.brawl_rule(id).is_some_and(|b| *b);
        json!({
            "id": id, "icon": icon, "title": title, "desc": desc,
            "on": on, "off": !on,
            "note": if on { t("common.on") } else { t("common.off") },
            "action": format!("rule:{id}"),
        })
    };
    RULES.into_iter().zip(texts).map(row).collect()
}

/// The cards in order, or the ways to fight in `arena`; an ARENA its owner took out of the menu is not here.
pub fn cards(input: &crate::config::Input, arena: &str) -> Value {
    if arena == "rules" {
        return json!([]);
    }
    if arena == "watch" {
        return watched();
    }
    if !arena.is_empty() {
        return ways(arena, input);
    }
    let jump = jump_key(input);
    let mut out = vec![json!({
        "id": "free",
        "icon": "star",
        "title": t("special.free"),
        "desc": t("special.free_desc"),
        "note": if crate::touch::enabled() {
            t("special.free_note").to_string()
        } else {
            t("special.arena_keys").to_string()
        },
        "action": "arena:free",
    })];
    out.push(json!({
        "id": "brawl",
        "icon": "bolt",
        "title": t("special.brawl"),
        "desc": t("special.brawl_desc"),
        "note": tf("special.brawl_note", &[("key", &jump)]),
        "action": "arena:brawl",
    }));
    out.push(json!({
        "id": "depth",
        "icon": "versus",
        "title": t("special.depth"),
        "desc": t("special.depth_desc"),
        "note": tf("special.depth_note", &[("key", &jump)]),
        "action": "mode:depth",
    }));
    if crate::panel::get().control.lock("arena") != Some(Lock::Gone) {
        out.push(json!({
            "id": "arena",
            "icon": "arena",
            "title": t("common.arena"),
            "desc": t("title.desc_arena"),
            "note": t("special.arena_note"),
            "action": "mode:arena",
        }));
    }
    Value::Array(out)
}

/// What jumps where up and down walk: TAG's button, which says so on glass.
fn jump_key(input: &crate::config::Input) -> String {
    if crate::touch::enabled() {
        return t("special.jump").into();
    }
    crate::keylabel::cap(
        input,
        0,
        crate::keylabel::TAG,
        crate::input::Device::Keyboard,
    )
    .plain()
}
