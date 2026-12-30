//! The SPECIAL modes (`ui/special.toml`): fights that are not a plain one
//! against another, a card each. FREE ARENA ([`rugen_sim::free`]), ARENA
//! BRAWL ([`rugen_sim::brawl`]), DEPTH VERSUS ([`rugen_sim::depth`]) and
//! ARENA (platforms and stocks).

use serde_json::{Value, json};

use crate::control::Lock;
use crate::lang::{t, tf};

/// The two ways to fight in a 3D arena (`free`, `brawl`): one fight, or the
/// arcade ladder.
fn ways(arena: &str, input: &crate::config::Input) -> Value {
    let brawl = arena == "brawl";
    json!([
        {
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
        },
        {
            "id": "arcade",
            "icon": "arcade",
            "title": if brawl { t("special.brawl_arcade") } else { t("special.free_arcade") },
            "desc": tf("special.arcade_desc", &[("n", &crate::challenge::LADDER)]),
            "note": t("special.arcade_note"),
            "action": format!("mode:{arena}_arcade"),
        },
    ])
}

/// The cards in order, or the ways to fight in `arena`; an ARENA its owner took out of the menu is not here.
pub fn cards(input: &crate::config::Input, arena: &str) -> Value {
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
