//! The SPECIAL modes (`ui/special.toml`): fights that are not a plain one
//! against another, a card each. FREE ARENA ([`rugen_sim::free`]), DEPTH
//! VERSUS ([`rugen_sim::depth`]) and ARENA (platforms and stocks).

use serde_json::{Value, json};

use crate::control::Lock;
use crate::lang::{t, tf};

/// The cards in order; an ARENA its owner took out of the menu is not here.
pub fn cards(input: &crate::config::Input) -> Value {
    let key = depth_key(input);
    let jump = if crate::touch::enabled() {
        t("special.jump").to_string()
    } else {
        key.clone()
    };
    let mut out = vec![json!({
        "id": "free",
        "icon": "star",
        "title": t("special.free"),
        "desc": t("special.free_desc"),
        "note": tf("special.free_note", &[("key", &jump)]),
        "action": "mode:free",
    })];
    out.push(json!({
        "id": "depth",
        "icon": "versus",
        "title": t("special.depth"),
        "desc": t("special.depth_desc"),
        "note": tf("special.depth_note", &[("key", &key)]),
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

/// What a player holds to walk in and out: on glass the button says 3D.
fn depth_key(input: &crate::config::Input) -> String {
    if crate::touch::enabled() {
        return "3D".into();
    }
    crate::keylabel::cap(
        input,
        0,
        crate::keylabel::TAG,
        crate::input::Device::Keyboard,
    )
    .plain()
}
