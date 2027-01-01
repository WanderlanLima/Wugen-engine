//! What the project's owner closes for everybody: modes of the title's menu,
//! the online page while its servers are being worked on, and games too old
//! to play together. Part of the signed panel ([`crate::panel`]), written in
//! the Modo Adm ([`crate::adminscreen`]).
//!
//! Only what [`MODES`] names can be closed. OPTIONS and the CATALOGUE (the
//! way to the Modo Adm) never are, so nobody is shut out of the fix.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::game::{Mode, Transition};
use crate::lang::t;
use crate::panel::Panel;

/// The entries of the title's menu that can be closed, and what the owner
/// calls them.
pub const MODES: [(&str, &str); 6] = [
    ("arcade", "ARCADE"),
    ("challenge", "DESAFIO"),
    ("tournament", "TORNEIO"),
    ("versus", "MODO VS"),
    ("arena", "ARENA"),
    ("practice", "PRÁTICA"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lock {
    /// Not in the menu.
    Gone,
    /// In the menu, as COMING SOON. (Also what a later game may add.)
    #[serde(other)]
    Soon,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub modes: BTreeMap<String, Lock>,
    /// The online page is closed.
    pub repairs: bool,
    /// What its owner says about it.
    pub message: String,
    /// APKs older than this build are told to update; 0: none is.
    pub build: u32,
    /// They do not play online until then.
    pub strict: bool,
    /// The servers every player sees in ONLINE.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<crate::publiclist::Public>,
}

/// Why something does not open: a line of the menu, and the whole of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub tag: String,
    pub title: String,
    pub text: String,
    /// Updating the game is the way out.
    pub update: bool,
}

/// This APK's build; `None`: not an APK of the project's (a computer).
pub fn own_build() -> Option<u32> {
    #[cfg(target_os = "android")]
    let version = crate::android::version().to_string();
    // (tests on a computer: `WUGEN_BUILD=0.8.0.103`)
    #[cfg(not(target_os = "android"))]
    let version = std::env::var("WUGEN_BUILD").ok()?;
    build_of(&version)
}

/// `0.8.0.103`: 103.
fn build_of(version: &str) -> Option<u32> {
    version.split('.').nth(3)?.parse().ok()
}

impl Control {
    pub fn lock(&self, mode: &str) -> Option<Lock> {
        let known = MODES.iter().any(|m| m.0 == mode);
        self.modes.get(mode).copied().filter(|_| known)
    }

    pub fn set(&mut self, mode: &str, lock: Option<Lock>) {
        match lock {
            Some(l) => self.modes.insert(mode.to_string(), l),
            None => self.modes.remove(mode),
        };
    }

    /// The game of build `own` is older than its owner wants.
    fn old(&self, own: Option<u32>) -> bool {
        own.is_some_and(|b| b < self.build)
    }

    fn old_stop(&self) -> Stop {
        Stop {
            tag: t("title.update_tag").into(),
            title: t("title.update_title").into(),
            text: t(if self.strict {
                "title.update_must"
            } else {
                "title.update_should"
            })
            .into(),
            update: true,
        }
    }

    /// Why the online page does not open.
    fn online(&self, own: Option<u32>) -> Option<Stop> {
        if self.repairs {
            let text = match self.message.as_str() {
                "" => t("title.repairs_text").to_string(),
                m => m.to_string(),
            };
            return Some(Stop {
                tag: t("title.repairs").into(),
                title: t("online.online").into(),
                text,
                update: false,
            });
        }
        (self.strict && self.old(own)).then(|| self.old_stop())
    }

    fn mode(&self, mode: &str) -> Option<Stop> {
        self.lock(mode)?;
        Some(Stop {
            tag: t("title.soon").into(),
            title: t(match mode {
                "challenge" => "challenge.challenge",
                "tournament" => "cup.name",
                "arena" => "common.arena",
                "practice" => "practice.practice",
                "versus" => "common.vs_mode",
                _ => "common.arcade",
            })
            .into(),
            text: t("title.soon_text").into(),
            update: false,
        })
    }
}

/// The menu's entry a transition of the menus belongs to.
fn entry(to: &Transition) -> Option<&'static str> {
    Some(match to {
        Transition::Select(m) => match m {
            Mode::Arcade => "arcade",
            Mode::Versus => "versus",
            Mode::Arena => "arena",
            // (no entry of its own to close)
            Mode::Depth
            | Mode::Free
            | Mode::Brawl
            | Mode::FreeArcade
            | Mode::BrawlArcade
            | Mode::FreeWatch
            | Mode::BrawlWatch => return None,
            Mode::Tournament => "tournament",
            Mode::Survival | Mode::BossRush | Mode::TimeAttack => "challenge",
            Mode::Training | Mode::Debugger | Mode::Tutorial | Mode::Watch => "practice",
            _ => return None,
        },
        Transition::Challenge => "challenge",
        Transition::Practice => "practice",
        Transition::Cup(_) => "tournament",
        // the title's TRAINING with the fighter on it
        Transition::Fight(s) if s.mode == Some(Mode::Training) => "practice",
        Transition::Online
        | Transition::Netplay
        | Transition::OnlineWatch(_)
        | Transition::OnlineServer(..) => "online",
        _ => return None,
    })
}

/// Why a page the menus ask for stays shut (what is under way goes on: a
/// match or a room is never cut).
pub fn stops(to: &Transition) -> Option<Stop> {
    let p = crate::panel::get();
    match entry(to)? {
        "online" => p.control.online(own_build()),
        mode => p.control.mode(mode),
    }
}

/// What a game too old says when it opens.
pub fn outdated() -> Option<Stop> {
    let p = crate::panel::get();
    p.control.old(own_build()).then(|| p.control.old_stop())
}

/// Training with the fighter on the title is possible.
pub fn training() -> bool {
    crate::panel::get().control.lock("practice").is_none()
}

/// The title's menu as its owner left it: what is gone goes, what is closed
/// says so where it describes itself.
pub fn dress(menu: &mut Vec<Value>, p: &Panel) {
    dress_for(menu, &p.control, own_build());
}

fn dress_for(menu: &mut Vec<Value>, c: &Control, own: Option<u32>) {
    let id = |m: &Value| m["id"].as_str().unwrap_or_default().to_string();
    menu.retain(|m| c.lock(&id(m)) != Some(Lock::Gone));
    for m in menu {
        let stop = match id(m).as_str() {
            "online" => c.online(own),
            mode => c.mode(mode),
        };
        m["locked"] = json!(stop.is_some());
        if let Some(s) = stop {
            m["desc"] = json!(s.tag);
        }
    }
}

/// For the title's window over the page (`event`, see
/// [`crate::events::title_json`]).
pub fn stop_json(s: &Stop, mut under: Value) -> Value {
    let set = json!({
        "open": true, "many": false, "event": false, "tag": s.tag,
        "title": s.title.to_uppercase(), "text": s.text, "left": "", "timed": false,
        "has_cast": false, "cast": "", "update": s.update,
    });
    if let (Value::Object(to), Value::Object(from)) = (&mut under, set) {
        to.extend(from);
    }
    under
}

/// What the owner's list calls a lock.
pub fn lock_name(l: Option<Lock>) -> &'static str {
    match l {
        None => "LIGADO",
        Some(Lock::Soon) => "EM BREVE",
        Some(Lock::Gone) => "ESCONDIDO",
    }
}

/// What to say of the least build.
pub fn build_name(c: &Control) -> String {
    match (c.build, c.strict) {
        (0, _) => "DESLIGADA".into(),
        (n, true) => format!("BUILD {n}, ONLINE TRAVADO PARA OS ANTIGOS"),
        (n, false) => format!("BUILD {n}, SÓ AVISA OS ANTIGOS"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Vec<Value> {
        let ids = ["arcade", "arena", "online", "catalog", "options", "exit"];
        ids.iter()
            .map(|i| json!({ "id": i, "desc": "x" }))
            .collect()
    }

    #[test]
    fn the_menu_follows_its_owner() {
        let mut c = Control::default();
        c.set("arcade", Some(Lock::Gone));
        c.set("arena", Some(Lock::Soon));
        // what may never be closed, whoever wrote it
        c.set("options", Some(Lock::Gone));
        c.set("catalog", Some(Lock::Gone));
        c.repairs = true;
        let mut m = menu();
        dress_for(&mut m, &c, None);
        let ids: Vec<&str> = m.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["arena", "online", "catalog", "options", "exit"]);
        let locked: Vec<bool> = m.iter().map(|m| m["locked"] == true).collect();
        assert_eq!(locked, [true, true, false, false, false]);
        assert_ne!(m[0]["desc"], "x");
    }

    #[test]
    fn old_games_are_told_and_stopped_only_online() {
        assert_eq!(build_of("0.8.0.103"), Some(103));
        assert_eq!(build_of("0.8.0"), None);
        let mut c = Control {
            build: 103,
            ..Default::default()
        };
        assert!(c.old(Some(102)) && !c.old(Some(103)) && !c.old(None));
        assert_eq!(c.online(Some(102)), None, "only told");
        c.strict = true;
        assert!(c.online(Some(102)).unwrap().update);
        assert_eq!(c.online(Some(103)), None);
        assert_eq!(c.online(None), None, "a computer has no build");
        assert_eq!(c.mode("arcade"), None);
        // repairs come first, with the owner's words
        (c.repairs, c.message) = (true, "VOLTA ÀS 20H".into());
        assert_eq!(c.online(Some(102)).unwrap().text, "VOLTA ÀS 20H");
    }

    #[test]
    fn every_way_in_is_known() {
        let of = |t: Transition| entry(&t);
        assert_eq!(of(Transition::Select(Mode::Survival)), Some("challenge"));
        assert_eq!(of(Transition::Select(Mode::Watch)), Some("practice"));
        assert_eq!(of(Transition::OnlineWatch("X".into())), Some("online"));
        for free in [
            Transition::Options,
            Transition::Catalog,
            Transition::Admin,
            Transition::Title,
            Transition::Quit,
        ] {
            assert_eq!(of(free), None);
        }
    }

    #[test]
    fn a_lock_from_the_future_is_a_lock() {
        let c: Control = serde_json::from_str(r#"{"modes":{"arena":"weekend"}}"#).unwrap();
        assert_eq!(c.lock("arena"), Some(Lock::Soon));
    }
}
