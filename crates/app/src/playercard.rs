//! A player's card: colours, back, frame and title, chosen in an arena
//! ([`crate::online`]) and kept by its server. It shows in the arena and,
//! beside the opponent's, while an online fight gets ready (`ui/meeting.toml`).
//! A server holds the names below, so a card reads in each player's language;
//! a name this game does not know shows as the first of its list.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::lang::{t, tf};

/// Name, ground, accent.
pub const COLORS: [(&str, &str, &str); 12] = [
    ("neon", "#5b1fb8", "#22d3ee"),
    ("ember", "#a8152f", "#ffb31a"),
    ("jungle", "#0c4f3a", "#7ce04a"),
    ("party", "#1f2f8f", "#ff5fa8"),
    ("ice", "#1583b8", "#e6f7ff"),
    ("night", "#1c1c26", "#ff3b4e"),
    ("sand", "#8a4b12", "#ffe08a"),
    ("violet", "#8f1f86", "#ffd629"),
    ("gold", "#6b4700", "#ffd24a"),
    ("aurora", "#0b4a5e", "#b6ff6b"),
    ("plasma", "#3a0ca3", "#ff4fd8"),
    ("royal", "#2a0a4a", "#ffcf5c"),
];
pub const BACKS: [&str; 9] = [
    "rays", "stripes", "sun", "dots", "split", "burst", "bolts", "grid", "eclipse",
];
pub const FRAMES: [&str; 9] = [
    "simple", "gold", "corners", "accent", "bars", "steel", "blades", "storm", "crown",
];
/// The first: no title.
pub const TITLES: [&str; 16] = [
    "none",
    "comeback",
    "first_blood",
    "owner",
    "wall",
    "lightning",
    "lone_wolf",
    "combo",
    "fearless",
    "street",
    "hunter",
    "veteran",
    "centurion",
    "unstoppable",
    "elite",
    "disciplined",
];

/// What a server gives as a prize (its `/v1/progress` says for what).
const PRIZES: [(&str, &[&str]); 4] = [
    ("color", &["gold", "aurora", "plasma", "royal"]),
    ("back", &["bolts", "grid", "eclipse"]),
    ("frame", &["steel", "blades", "storm", "crown"]),
    (
        "title",
        &[
            "veteran",
            "centurion",
            "unstoppable",
            "elite",
            "disciplined",
        ],
    ),
];

pub fn is_prize(kind: &str, name: &str) -> bool {
    PRIZES.iter().any(|p| p.0 == kind && p.1.contains(&name))
}

/// What the server keeps (`/v1/card`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub color: String,
    pub back: String,
    pub frame: String,
    pub title: String,
}

/// Where `name` is among `all` (the first when it is not).
fn place<'a>(mut all: impl Iterator<Item = &'a str>, name: &str) -> usize {
    all.position(|n| n == name).unwrap_or(0)
}

impl Card {
    pub fn color(&self) -> usize {
        place(COLORS.iter().map(|c| c.0), &self.color)
    }

    pub fn back(&self) -> usize {
        place(BACKS.into_iter(), &self.back)
    }

    pub fn frame(&self) -> usize {
        place(FRAMES.into_iter(), &self.frame)
    }

    pub fn title(&self) -> usize {
        place(TITLES.into_iter(), &self.title)
    }

    /// The title in the player's language; empty: none.
    pub fn title_text(&self) -> &'static str {
        match TITLES[self.title()] {
            "comeback" => t("arena.t_comeback"),
            "first_blood" => t("arena.t_first_blood"),
            "owner" => t("arena.t_owner"),
            "wall" => t("arena.t_wall"),
            "lightning" => t("arena.t_lightning"),
            "lone_wolf" => t("arena.t_lone_wolf"),
            "combo" => t("arena.t_combo"),
            "fearless" => t("arena.t_fearless"),
            "street" => t("arena.t_street"),
            "hunter" => t("arena.t_hunter"),
            "veteran" => t("arena.t_veteran"),
            "centurion" => t("arena.t_centurion"),
            "unstoppable" => t("arena.t_unstoppable"),
            "elite" => t("arena.t_elite"),
            "disciplined" => t("arena.t_disciplined"),
            _ => "",
        }
    }
}

/// A card with whose it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub card: Card,
    pub name: String,
    pub tier: String,
    pub rating: i32,
    pub wins: u32,
    pub streak: u32,
    /// 0: the server has no levels.
    pub level: u32,
}

/// Both cards of a fight that is about to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meeting {
    pub sides: [Shown; 2],
    /// RANKED, or where the fight comes from.
    pub label: String,
    /// The matches between the two so far, as this device knows them.
    pub score: Option<[u32; 2]>,
}

impl Shown {
    /// The page's data; `art`: the picture's key and whether it fills its
    /// rectangle (none: the player's initial stands in for it).
    pub fn data(&self, art: Option<(&str, bool)>) -> Value {
        let (_, c1, c2) = COLORS[self.card.color()];
        let name = self.name.to_uppercase();
        let long = name.chars().count() > 9;
        let title = self.card.title_text();
        json!({
            "c1": c1,
            "c2": c2,
            "back": { BACKS[self.card.back()]: true },
            "frame": { FRAMES[self.card.frame()]: true },
            "title": title,
            "art": art.map_or("", |a| a.0),
            "cutout": art.is_some_and(|a| !a.1),
            "plate": art.is_some_and(|a| a.1),
            "bare": art.is_none(),
            "initial": name.chars().next().map(String::from),
            "tier": self.tier,
            "level": if self.level > 0 { tf("arena.level_short", &[("n", &self.level)]) } else { String::new() },
            "name": name,
            "long": long,
            "short": !long,
            "wins": self.wins.to_string(),
            "rating": self.rating.to_string(),
            "streak": self.streak.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_look_is_the_first() {
        let c: Card = serde_json::from_value(json!({"color": "ice", "back": "future"})).unwrap();
        assert_eq!((c.color(), c.back(), c.frame(), c.title()), (4, 0, 0, 0));
        assert_eq!(c.title_text(), "");
    }

    /// The server keeps names of at most 24 of `a-z 0-9 _`; every title has
    /// its words.
    #[test]
    fn a_server_takes_every_name() {
        let names = COLORS.iter().map(|c| c.0).chain(BACKS).chain(FRAMES);
        for n in names.chain(TITLES) {
            let known = |c: char| c.is_ascii_lowercase() || c == '_';
            assert!(n.len() <= 24 && n.chars().all(known), "{n}");
        }
        for title in &TITLES[1..] {
            let title = title.to_string();
            let c = Card {
                title,
                ..Default::default()
            };
            assert!(!c.title_text().is_empty(), "{}", c.title);
        }
    }

    #[test]
    fn a_picture_that_fills_its_rectangle_leaves_room_for_the_back() {
        let s = Shown {
            name: "wan".into(),
            ..Default::default()
        };
        let d = s.data(Some(("mem:p1", true)));
        assert_eq!((&d["plate"], &d["cutout"]), (&json!(true), &json!(false)));
        assert_eq!(d["back"], json!({"rays": true}));
        assert_eq!((&d["bare"], &d["name"]), (&json!(false), &json!("WAN")));
        assert_eq!(s.data(None)["initial"], "W");
    }
}
