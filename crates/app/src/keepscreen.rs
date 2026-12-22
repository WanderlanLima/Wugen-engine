//! The KEEP page (`ui/keep.toml`): the temporary fighters ([`crate::temp`])
//! of a session that ended or of a cup that ended, each with a tick; KEEP
//! ALL, KEEP TICKED, KEEP NONE, and DO NOT ASK AGAIN. What is not kept is
//! deleted.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::game::Transition;
use crate::lang::{t, tf};
use crate::temp::Temp;

/// Why the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// QUIT: this session's.
    Quit,
    /// At launch: the last session's (the game was closed without QUIT).
    LastTime,
    /// A cup ended: the fighters drawn to fill it.
    Cup,
}

pub struct KeepPage {
    pub reason: Reason,
    root: PathBuf,
    items: Vec<(Temp, String, bool)>,
    dont_ask: bool,
}

/// What the page decided: the game saves `dont_ask` and goes on to `then`.
#[derive(Debug)]
pub struct KeepDone {
    pub dont_ask: bool,
    pub reason: Reason,
}

impl KeepPage {
    pub fn new(root: &Path, reason: Reason, temps: Vec<Temp>) -> Self {
        let items = temps
            .into_iter()
            .map(|tp| {
                let face = crate::catalog::get()
                    .and_then(|c| c.face_path(&*c.char_item(&tp.id)?))
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                (tp, face, true)
            })
            .collect();
        Self {
            reason,
            root: root.to_path_buf(),
            items,
            dont_ask: false,
        }
    }

    /// `keep:<what>[:<n>]` without the prefix.
    pub fn action(&mut self, a: &str) -> Option<Transition> {
        let (what, arg) = a.split_once(':').unwrap_or((a, ""));
        let ids = |f: &dyn Fn(bool) -> bool, items: &[(Temp, String, bool)]| -> Vec<String> {
            items
                .iter()
                .filter(|(_, _, on)| f(*on))
                .map(|(tp, ..)| tp.id.clone())
                .collect()
        };
        let (keep, drop) = match what {
            "tog" => {
                if let Some(it) = arg
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.items.get_mut(i))
                {
                    it.2 = !it.2;
                }
                return None;
            }
            "dont" => {
                self.dont_ask = !self.dont_ask;
                return None;
            }
            "all" => (ids(&|_| true, &self.items), Vec::new()),
            "marked" => (ids(&|on| on, &self.items), ids(&|on| !on, &self.items)),
            "none" | "back" => (Vec::new(), ids(&|_| true, &self.items)),
            _ => return None,
        };
        crate::temp::keep(&self.root, &keep);
        let gone = crate::temp::discard(&self.root, &drop);
        log::info!("temporary fighters: {} kept, {gone} deleted", keep.len());
        Some(Transition::KeepDone(KeepDone {
            dont_ask: self.dont_ask,
            reason: self.reason,
        }))
    }

    pub fn data(&self) -> Value {
        let items: Vec<Value> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, (tp, face, on))| {
                json!({
                    "name": tp.name.to_uppercase(),
                    "face": face,
                    "has_face": !face.is_empty(),
                    "no_face": face.is_empty(),
                    "initial": tp.name.chars().find(|c| c.is_alphanumeric())
                        .map(|c| c.to_uppercase().to_string()).unwrap_or_default(),
                    "on": *on,
                    "off": !*on,
                    "action": format!("keep:tog:{i}"),
                })
            })
            .collect();
        let marked = self.items.iter().filter(|it| it.2).count();
        json!({
            "title": t("keep.title"),
            "line": t(match self.reason {
                Reason::Quit => "keep.line_quit",
                Reason::LastTime => "keep.line_last",
                Reason::Cup => "keep.line_cup",
            }),
            "items": items,
            "marked_label": tf("keep.keep_marked", &[("n", &marked)]),
            "dont_on": self.dont_ask,
            "dont_off": !self.dont_ask,
            "dont_label": t("keep.dont_ask"),
            "paged": self.items.len() > 12,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_marked_deletes_the_rest() {
        let root = std::env::temp_dir().join(format!("rugen-keep-{}", std::process::id()));
        let chars = root.join("chars");
        std::fs::create_dir_all(&chars).unwrap();
        for n in ["A", "B"] {
            let f = chars.join(format!("{n}.rgc"));
            std::fs::write(&f, "x").unwrap();
            crate::temp::landed(&root, n, n, &f, crate::temp::Origin::Select);
        }
        let mut p = KeepPage::new(&root, Reason::Quit, crate::temp::all(&root));
        assert_eq!(p.data()["items"].as_array().unwrap().len(), 2);
        assert!(p.action("tog:1").is_none());
        p.action("dont");
        match p.action("marked") {
            Some(Transition::KeepDone(d)) => assert!(d.dont_ask),
            other => panic!("{other:?}"),
        }
        assert!(chars.join("A.rgc").exists() && !chars.join("B.rgc").exists());
        assert!(crate::temp::all(&root).is_empty(), "A is the player's now");
        let _ = std::fs::remove_dir_all(&root);
    }
}
