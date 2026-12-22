//! The cups a TOURNAMENT can be (BEYOND JUMP's `tournaments.json` format):
//! the game's own (`cups.json` next to this file) and the player's
//! `cups.json` in the game folder, whose cups are added (one with an id of
//! the game's replaces it).
//!
//! ```json
//! {"tournaments": [{
//!   "id": "mycup", "name": "MY CUP", "desc": ["line 1", "line 2"],
//!   "sizes": [4, 8, 16], "size": 8,
//!   "sim": "tier",                 // CPU matches by strength, or "random"
//!   "thirdPlace": true,
//!   "teams": ["single", "tag", "turns"],
//!   "wins": 2,                     // rounds a fight takes (optional)
//!   "entrants": ["kfm", "Ryu"],    // these first (or "random")
//!   "onlyListed": false,           // true: nobody else
//!   "bosses": false,               // bosses may be drawn
//!   "stages": ["training"],        // stage ids (or "random")
//!   "final": {"type": "boss", "boss": "Rugal"}   // or {"type": "bracket"}
//! }]}
//! ```
//!
//! A name or description line starting with `@` is a language key.

use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::lang::t;

const BUILT_IN: &str = include_str!("cups.json");

/// After the bracket's final: nothing more, or a boss to beat for the title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Final {
    Bracket,
    /// The boss's id; `None`: the roster's strongest boss.
    Boss(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cup {
    pub id: String,
    pub name: String,
    pub desc: [String; 2],
    /// Sizes it may be played at: powers of two in 4..=32.
    pub sizes: Vec<usize>,
    pub size: usize,
    /// CPU matches follow the fighters' strength (else a coin).
    pub tier: bool,
    pub third_place: bool,
    /// `single`, `tag`, `turns` (of [`crate::config::CUP_TEAMS`]).
    pub teams: Vec<String>,
    /// Rounds a fight takes, when the cup decides it.
    pub wins: Option<u32>,
    /// Fighters in first (ids).
    pub entrants: Vec<String>,
    pub only_listed: bool,
    pub bosses: bool,
    /// Stage ids (empty: any).
    pub stages: Vec<String>,
    pub final_: Final,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    tournaments: Vec<Value>,
}

/// `@key` → the language's text.
fn text(s: &str) -> String {
    match s.strip_prefix('@') {
        Some(k) => t(k).to_string(),
        None => s.to_string(),
    }
}

/// A list of strings, or `"random"` (nothing listed).
fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// One cup of a file; `None` without an id. Anything odd falls back to the
/// STAR CUP's rules.
fn cup(v: &Value) -> Option<Cup> {
    let id = v.get("id")?.as_str()?.trim().to_lowercase();
    if id.is_empty() {
        return None;
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    let mut sizes: Vec<usize> = v
        .get("sizes")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .filter(|n| (4..=32).contains(n) && n.is_power_of_two())
                .collect()
        })
        .unwrap_or_default();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        sizes = vec![4, 8, 16];
    }
    let want = v.get("size").and_then(Value::as_u64).unwrap_or(8) as usize;
    let size = if sizes.contains(&want) {
        want
    } else {
        sizes[sizes.len().min(2) - 1]
    };
    let mut teams: Vec<String> = strings(v.get("teams"))
        .into_iter()
        .map(|t| t.to_lowercase())
        .filter(|t| crate::config::CUP_TEAMS.contains(&t.as_str()))
        .collect();
    teams.dedup();
    if teams.is_empty() {
        teams = vec!["single".into()];
    }
    let desc = strings(v.get("desc"));
    let final_ = match v.get("final") {
        Some(f) if f.get("type").and_then(Value::as_str) == Some("boss") => Final::Boss(
            f.get("boss")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        ),
        _ => Final::Bracket,
    };
    Some(Cup {
        name: text(s("name").unwrap_or(&id)),
        desc: [
            desc.first().map(|l| text(l)).unwrap_or_default(),
            desc.get(1).map(|l| text(l)).unwrap_or_default(),
        ],
        sizes,
        size,
        tier: s("sim") != Some("random"),
        third_place: b("thirdPlace", true),
        teams,
        wins: v
            .get("wins")
            .and_then(Value::as_u64)
            .map(|w| (w as u32).clamp(1, 5)),
        entrants: strings(v.get("entrants")),
        only_listed: b("onlyListed", false),
        bosses: b("bosses", false),
        stages: strings(v.get("stages")),
        final_,
        id,
    })
}

fn parse(text: &str) -> Vec<Cup> {
    match serde_json::from_str::<File>(text) {
        Ok(f) => f.tournaments.iter().filter_map(cup).collect(),
        Err(e) => {
            log::warn!("cups: {e}");
            Vec::new()
        }
    }
}

/// The game's own cups only (tests, and before the game folder is known).
pub fn built_in() -> Vec<Cup> {
    parse(BUILT_IN)
}

/// The game's cups, then the player's (`<root>/cups.json`): a player cup
/// with a game cup's id takes its place.
pub fn all(root: &Path) -> Vec<Cup> {
    let mut cups = parse(BUILT_IN);
    if let Ok(text) = std::fs::read_to_string(root.join("cups.json")) {
        for c in parse(&text) {
            match cups.iter_mut().find(|k| k.id == c.id) {
                Some(k) => *k = c,
                None => cups.push(c),
            }
        }
    }
    cups
}

/// The cup `id`, else the first one.
pub fn find(cups: &[Cup], id: &str) -> Option<Cup> {
    cups.iter()
        .find(|c| c.id.eq_ignore_ascii_case(id.trim()))
        .or(cups.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_has_three_cups() {
        let cups = parse(BUILT_IN);
        let ids: Vec<&str> = cups.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["starcup", "flashcup", "bosscup"]);
        assert_eq!(cups[0].sizes, [4, 8, 16, 32]);
        assert_eq!(cups[1].wins, Some(1));
        assert_eq!(cups[2].final_, Final::Boss(None));
        assert!(cups[2].bosses && !cups[0].bosses);
        assert!(
            !cups[0].name.starts_with('@'),
            "names come from the language"
        );
    }

    #[test]
    fn a_beyond_jump_cup_reads_and_odd_values_fall_back() {
        let text = r#"{"tournaments": [
            {"id": "StarCup", "name": "STAR CUP", "kana": "スターカップ",
             "desc": ["a", "b"], "sizes": [4, 8, 16, 32], "size": 8, "sim": "tier",
             "thirdPlace": true, "teams": ["single", "tag", "turns"],
             "entrants": "random", "bosses": false, "stages": "random",
             "final": {"type": "bracket"}},
            {"id": "odd", "sizes": [3, 64, 16], "size": 5, "teams": ["simul"],
             "entrants": ["kfm", ""], "onlyListed": true, "stages": ["dojo"],
             "final": {"type": "boss", "boss": "Rugal"}},
            {"name": "no id"}
        ]}"#;
        let cups = parse(text);
        assert_eq!(cups.len(), 2);
        assert_eq!(cups[0].id, "starcup");
        assert_eq!(cups[0].desc, ["a".to_string(), "b".to_string()]);
        let odd = &cups[1];
        assert_eq!(odd.sizes, [16]);
        assert_eq!(odd.size, 16);
        assert_eq!(odd.teams, ["single"], "SIMUL is not a cup team");
        assert_eq!(odd.entrants, ["kfm"]);
        assert!(odd.only_listed);
        assert_eq!(odd.stages, ["dojo"]);
        assert_eq!(odd.final_, Final::Boss(Some("Rugal".into())));
        assert!(parse("not json").is_empty());
    }

    #[test]
    fn the_players_cups_add_or_replace() {
        let root = std::env::temp_dir().join(format!("rugen-cups-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("cups.json"),
            r#"{"tournaments": [{"id": "flashcup", "name": "MINE"}, {"id": "new", "name": "NEW"}]}"#,
        )
        .unwrap();
        let cups = all(&root);
        assert_eq!(cups.len(), 4);
        assert_eq!(cups[1].name, "MINE");
        assert_eq!(cups[3].id, "new");
        assert_eq!(find(&cups, "nope").unwrap().id, "starcup");
        let _ = std::fs::remove_dir_all(&root);
    }
}
