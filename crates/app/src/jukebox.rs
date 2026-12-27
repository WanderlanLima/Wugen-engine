//! The songs of the menus: every file of `music/` ([`crate::music`]) in the
//! order the player gave them, one after the other, on every screen but the
//! fights. The little player on the title ([`crate::uiscreen`], a theme with
//! a node `player`) works it; the shell plays it ([`drive`]).
//!
//! What the player chose is kept in `playlist.json`. A song that joins the
//! folder goes to the end of the list.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rugen_audio::Audio;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const FILE: &str = "playlist.json";

/// What is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// File names, in the player's order.
    order: Vec<String>,
    /// The song it is at.
    at: String,
    /// Not said yet: it plays, unless the title has a song of its own.
    playing: Option<bool>,
    volume: f32,
    mute: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            at: String::new(),
            playing: None,
            volume: 0.7,
            mute: false,
        }
    }
}

#[derive(Default)]
struct Player {
    root: PathBuf,
    kept: Kept,
    /// The theme has the player: without it nothing could stop the music.
    shown: bool,
    /// The menus are on, and their music is ours.
    here: bool,
    /// Our song was started since they are.
    started: bool,
    /// Start the song it is at over.
    restart: bool,
    seek: Option<f64>,
    /// Seconds: where the song is, and all of it.
    pos: f64,
    len: f64,
    /// Files that would not play.
    bad: HashSet<String>,
    /// OPTIONS turned the music down to nothing.
    silent: bool,
    /// Changed since it was written, and for how many frames.
    unsaved: Option<u32>,
}

static PLAYER: Mutex<Option<Player>> = Mutex::new(None);

fn with<T: Default>(f: impl FnOnce(&mut Player) -> T) -> T {
    let mut p = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    p.as_mut().map(f).unwrap_or_default()
}

/// The list with what is in the folder now: gone songs leave it, new ones go
/// to its end.
fn settle(order: &[String], there: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(there.len());
    for s in order.iter().chain(there) {
        if there.contains(s) && !out.contains(s) {
            out.push(s.clone());
        }
    }
    out
}

/// A file's name as a song's: `01__Theme_-_Final.mp3` is `01 Theme - Final`.
fn title(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |x| x.0);
    let words = stem.split(['_', '.', ' ']).filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// `3:07`.
fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl Player {
    fn touch(&mut self) {
        self.unsaved.get_or_insert(0);
    }

    fn scan(&mut self) {
        let there: Vec<String> = crate::music::songs(&self.root)
            .iter()
            .filter_map(|p| Some(p.file_name()?.to_string_lossy().to_string()))
            .collect();
        let order = settle(&self.kept.order, &there);
        if order != self.kept.order {
            self.kept.order = order;
            self.touch();
        }
        if !self.kept.order.contains(&self.kept.at) {
            self.kept.at = self.kept.order.first().cloned().unwrap_or_default();
            self.restart |= self.started;
            self.pos = 0.0;
        }
    }

    fn index(&self) -> usize {
        let at = self.kept.order.iter().position(|s| *s == self.kept.at);
        at.unwrap_or(0)
    }

    fn plays(&self) -> bool {
        self.kept.playing.unwrap_or(true)
    }

    fn go(&mut self, i: usize) {
        if let Some(s) = self.kept.order.get(i) {
            self.kept.at.clone_from(s);
            self.pos = 0.0;
            self.restart = true;
            self.touch();
        }
    }

    /// The next song that plays, `by` steps away at a time; `false`: none.
    fn step(&mut self, by: isize) -> bool {
        let n = self.kept.order.len();
        let mut i = self.index();
        for _ in 0..n {
            i = (i as isize + by).rem_euclid(n as isize) as usize;
            if !self.bad.contains(&self.kept.order[i]) {
                self.go(i);
                return true;
            }
        }
        false
    }

    fn act(&mut self, what: &str) {
        let (what, arg) = what.split_once(':').unwrap_or((what, ""));
        match what {
            "play" => {
                self.kept.playing = Some(!self.plays());
                self.touch();
            }
            "next" | "prev" => {
                // (back goes to the start of the song first)
                if what == "prev" && self.pos > 4.0 {
                    self.seek = Some(0.0);
                } else {
                    self.step(if what == "next" { 1 } else { -1 });
                }
                self.kept.playing = Some(true);
            }
            "pick" => {
                let i = arg.parse().unwrap_or(usize::MAX);
                if self.kept.order.get(i) == Some(&self.kept.at) && self.started {
                    self.kept.playing = Some(!self.plays());
                } else {
                    self.bad.clear();
                    self.go(i);
                    self.kept.playing = Some(true);
                }
                self.touch();
            }
            "move" => {
                let mut ends = arg.split(':').filter_map(|n| n.parse::<usize>().ok());
                let n = self.kept.order.len();
                if let (Some(a), Some(b)) = (ends.next(), ends.next())
                    && a < n
                    && b < n
                {
                    let s = self.kept.order.remove(a);
                    self.kept.order.insert(b, s);
                    self.touch();
                }
            }
            "volume" => {
                self.kept.volume = arg.parse::<f32>().unwrap_or(0.7).clamp(0.0, 1.0);
                // (whoever turns it up wants to hear it)
                self.kept.mute &= self.kept.volume <= 0.0;
                self.touch();
            }
            "mute" => {
                self.kept.mute = !self.kept.mute;
                self.touch();
            }
            "seek" => {
                let k = arg.parse::<f64>().unwrap_or(0.0).clamp(0.0, 1.0);
                self.pos = k * self.len;
                self.seek = Some(self.pos);
            }
            _ => {}
        }
    }

    fn save(&mut self) {
        self.unsaved = None;
        let text = serde_json::to_string_pretty(&self.kept).unwrap_or_default();
        let path = self.root.join(FILE);
        let part = path.with_extension("json.part");
        let done = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &path));
        if let Err(e) = done {
            log::warn!("{FILE}: {e}");
        }
    }

    fn drive(&mut self, audio: &mut Audio, silent: bool) {
        self.silent = silent;
        if let Some(n) = self.unsaved.as_mut() {
            *n += 1;
            if *n > 60 {
                self.save();
            }
        }
        if !self.here {
            return;
        }
        let path = self.root.join("music").join(&self.kept.at);
        let on = audio.track();
        // (a fight may have drawn the same song: that one loops)
        let mine = on.as_ref().is_some_and(|t| t.path == path && !t.loops);
        if self.started && !self.restart && !mine {
            // a fight or a storyboard has its own
            self.here = false;
            self.started = false;
            return;
        }
        let volume = if self.kept.mute {
            0.0
        } else {
            self.kept.volume
        };
        if !self.plays() && (!self.started || self.restart) {
            // (it starts when it is told to)
            if on.is_some() {
                audio.stop_music();
            }
            self.started = false;
            return;
        }
        let over = on.as_ref().is_some_and(|t| mine && t.over);
        if over && !self.restart && !self.step(1) {
            self.go(self.index());
        }
        if self.restart || !self.started {
            // (the same song goes on from another menu, or after a fight)
            if mine && !self.restart && !over {
                self.started = true;
            } else {
                self.start(audio, volume);
            }
            return;
        }
        audio.hold_music(!self.plays());
        audio.set_track_volume(volume);
        if let Some(at) = self.seek.take() {
            audio.seek_music(at);
            self.pos = at;
        } else if let Some(t) = on {
            (self.pos, self.len) = (t.at, t.len);
        }
    }

    fn start(&mut self, audio: &mut Audio, volume: f32) {
        (self.restart, self.seek) = (false, None);
        for _ in 0..self.kept.order.len() {
            let path = self.root.join("music").join(&self.kept.at);
            if audio.play_track(&path, volume, self.pos) {
                log::info!("menu music: {} at {}", self.kept.at, clock(self.pos));
                self.started = true;
                self.len = audio.track().map_or(0.0, |t| t.len);
                return;
            }
            self.bad.insert(self.kept.at.clone());
            if !self.step(1) {
                break;
            }
            self.restart = false;
        }
        // nothing here plays
        (self.here, self.started, self.restart) = (false, false, false);
    }

    fn json(&self, open: bool, look: Look) -> Value {
        let grown = look.grown;
        let n = self.kept.order.len();
        let i = self.index();
        let songs: Vec<Value> = if grown > 0.0 || look.list {
            let one = |(k, s): (usize, &String)| {
                json!({
                    "n": format!("{:02}", k + 1),
                    "name": title(s).to_uppercase(),
                    "on": k == i, "off": k != i,
                    "playing": k == i && self.plays(),
                    "held": k == i && !self.plays(),
                    // (they slide in one after the other)
                    "x": libm::roundf((1.0 - grown) * 90.0 * (1.0 + k.min(7) as f32 * 0.7)),
                    "bad": self.bad.contains(s),
                    "press": format!("player:pick:{k}"),
                })
            };
            self.kept.order.iter().enumerate().map(one).collect()
        } else {
            Vec::new()
        };
        let part = if self.len > 0.0 {
            self.pos / self.len
        } else {
            0.0
        };
        let volume = if self.kept.mute {
            0.0
        } else {
            self.kept.volume
        };
        let high = libm::roundf(LIST * grown);
        json!({
            "on": self.shown,
            "open": open,
            "some": n > 0,
            "none": n == 0,
            "title": title(&self.kept.at).to_uppercase(),
            "place": format!("{} / {n}", (i + 1).min(n)),
            "count": n.to_string(),
            "playing": n > 0 && self.plays(),
            "paused": n == 0 || !self.plays(),
            "mute": self.kept.mute,
            "loud": !self.kept.mute,
            "volume": volume,
            "level": format!("{}%", libm::roundf(volume * 100.0)),
            "fill": volume * 100.0,
            "at": clock(self.pos),
            "len": clock(self.len),
            "part": part.clamp(0.0, 1.0),
            "done": (part * 100.0).clamp(0.0, 100.0),
            "silent": self.silent && n > 0,
            "list": grown > 0.0 || look.list,
            "unfolds": look.list,
            "high": high,
            "top": CARD - high,
            "shown": open || look.out > 0.0,
            "out": look.out,
            "y": libm::roundf((1.0 - look.out) * 260.0),
            "songs": songs,
        })
    }
}

/// How the title has it: how far the card is out, 0 to 1, whether the list
/// is wanted, and how far that is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub out: f32,
    pub list: bool,
    pub grown: f32,
}

/// The height of the list, and where the card it comes out of starts.
const LIST: f32 = 352.0;
const CARD: f32 = 442.0;

/// Read what was kept. `shown`: the theme's title has the player.
pub fn open(root: &Path, shown: bool) {
    let mut p = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    let p = p.get_or_insert_with(|| {
        let text = std::fs::read_to_string(root.join(FILE)).unwrap_or_default();
        Player {
            root: root.to_path_buf(),
            kept: serde_json::from_str(&text).unwrap_or_default(),
            ..Default::default()
        }
    });
    p.shown = shown;
    p.here &= shown;
}

/// A menu comes up; `true`: its music is ours. `own`: the player has a song
/// for that screen alone, which plays until the player is used.
pub fn enter(own: bool) -> bool {
    with(|p| {
        p.scan();
        let ours = p.shown && !p.kept.order.is_empty() && !(own && p.kept.playing.is_none());
        p.here = ours;
        p.started &= ours;
        ours
    })
}

/// A button of the player.
pub fn act(what: &str) {
    with(|p| {
        p.act(what);
        // (the first use of it takes the menus' music over)
        if matches!(
            what.split(':').next(),
            Some("play" | "pick" | "next" | "prev")
        ) {
            p.here = p.shown && !p.kept.order.is_empty();
        }
    });
}

/// The place of the song it is at.
pub fn at() -> usize {
    with(|p| p.index())
}

/// Look at the folder again.
pub fn scan() {
    with(Player::scan);
}

/// Every frame. `silent`: OPTIONS leaves no music to hear.
pub fn drive(audio: &mut Audio, silent: bool) {
    with(|p| p.drive(audio, silent));
}

/// Write what changed: the game may not come back.
pub fn keep() {
    with(|p| {
        if p.unsaved.is_some() {
            p.save();
        }
    });
}

/// What the title shows.
pub fn json(open: bool, look: Look) -> Value {
    let p = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    let none = json!({ "on": false, "open": false });
    p.as_ref().map_or(none, |p| p.json(open, look))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(songs: &[&str]) -> Player {
        let kept = Kept {
            order: songs.iter().map(|s| s.to_string()).collect(),
            at: songs[0].into(),
            ..Default::default()
        };
        Player {
            kept,
            shown: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_list_follows_the_folder() {
        let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // (b.mp3 was deleted, d.mp3 is new)
        let got = settle(&v(&["c", "b", "a"]), &v(&["a", "c", "d"]));
        assert_eq!(got, ["c", "a", "d"]);
        assert_eq!(title("01__Theme_-_Final.v2.mp3"), "01 Theme - Final v2");
        assert_eq!((clock(187.9), clock(-1.0)), ("3:07".into(), "0:00".into()));
    }

    #[test]
    fn songs_are_moved_picked_and_skipped() {
        let mut p = player(&["a", "b", "c", "d"]);
        p.act("move:0:2");
        assert_eq!(p.kept.order, ["b", "c", "a", "d"]);
        assert_eq!(p.kept.at, "a", "the song goes on in its new place");
        assert!(!p.restart);
        p.act("move:3:0");
        p.act("move:9:0");
        assert_eq!(p.kept.order, ["d", "b", "c", "a"]);
        p.act("next");
        assert_eq!(p.kept.at, "d", "the last one is followed by the first");
        p.bad.insert("b".into());
        p.act("next");
        assert_eq!(p.kept.at, "c", "one that does not play is passed over");
        p.act("pick:3");
        assert_eq!((p.kept.at.as_str(), p.plays()), ("a", true));
        assert!(p.bad.is_empty(), "it is tried again");
        // the one that is on: a tap pauses it
        p.started = true;
        p.act("pick:3");
        assert!(!p.plays());
    }

    #[test]
    fn mute_keeps_the_volume() {
        let mut p = player(&["a"]);
        p.act("volume:0.4");
        p.act("mute");
        assert_eq!(
            (
                p.json(true, Look::default())["volume"].as_f64(),
                p.kept.volume
            ),
            (Some(0.0), 0.4)
        );
        p.act("mute");
        assert_eq!(p.json(true, Look::default())["level"], "40%");
        p.act("mute");
        p.act("volume:0.5");
        assert!(!p.kept.mute, "turning it up is wanting to hear it");
    }
}
