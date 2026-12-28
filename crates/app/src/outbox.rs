//! The files the project's owner is sending ([`crate::admin`]): a list kept
//! in the app's private folder, so that a game that closes goes on where it
//! stopped. GitHub takes a file whole or not at all: the one that was on its
//! way starts over, those already there do not go again.

use std::path::PathBuf;

use rugen_content::Library;
use serde::{Deserialize, Serialize};

use crate::admin::Asset;

/// GitHub's limit for one release.
pub const LIMIT: usize = 1000;
/// Places kept on the main release: the panel and the lists go nowhere else.
pub const KEPT: usize = 10;
const FILE: &str = "admin-fila.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    Waiting,
    Sending,
    Sent,
    /// The same file, byte for byte, was on GitHub already.
    There,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    /// A file, or a fighter's folder.
    pub path: PathBuf,
    /// As it is called on GitHub, and on this device.
    pub name: String,
    #[serde(default)]
    pub label: String,
    pub size: u64,
    pub universe: Option<String>,
    /// The asset it takes the place of.
    pub over: Option<Asset>,
    /// The release it goes to.
    pub release: u64,
    pub step: Step,
    /// Its universe is on the list.
    #[serde(default)]
    pub grouped: bool,
    /// It waits for its launch.
    #[serde(default)]
    pub hold: bool,
}

impl Job {
    pub fn left(&self) -> bool {
        matches!(self.step, Step::Waiting | Step::Sending)
    }

    pub fn arrived(&self) -> bool {
        matches!(self.step, Step::Sent | Step::There)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Outbox {
    pub jobs: Vec<Job>,
    next: u64,
    /// The owner said to wait.
    pub paused: bool,
    /// Where new files go (`None`: the first release with room).
    pub to: Option<u64>,
    /// Something arrived that the converter was not told of.
    #[serde(default)]
    pub owed: bool,
    /// What stopped it, until the owner says to go on.
    #[serde(skip)]
    pub stuck: Option<String>,
    /// It goes on by itself then, and why it waits.
    #[serde(skip)]
    pub waits: Option<(std::time::Instant, String)>,
    /// The one on its way: its bytes, and bytes a second.
    #[serde(skip)]
    pub sent: u64,
    #[serde(skip)]
    pub pace: f64,
    /// Since when that is measured, and what arrived from then on.
    #[serde(skip)]
    since: Option<std::time::Instant>,
    #[serde(skip)]
    moved: u64,
}

/// A release files can go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub id: u64,
    pub free: usize,
}

/// Which release each of `n` files goes to; `None`: there is no place.
pub fn plan(rooms: &[Room], to: Option<u64>, n: usize) -> Vec<Option<u64>> {
    let open = rooms.iter().filter(|r| to.is_none_or(|t| t == r.id));
    let places = open.flat_map(|r| std::iter::repeat_n(Some(r.id), r.free));
    places.chain(std::iter::repeat(None)).take(n).collect()
}

/// How long until the next try, after `n` that failed in a row.
pub fn patience(n: u32) -> u64 {
    (10u64 << n.min(3)).min(60)
}

/// `14 MIN`.
pub fn time_left(bytes: u64, pace: f64) -> Option<String> {
    if pace < 1.0 {
        return None;
    }
    let min = (bytes as f64 / pace / 60.0).ceil() as u64;
    Some(match min {
        0 | 1 => "MENOS DE 1 MIN".into(),
        2..60 => format!("{min} MIN"),
        _ => format!("{} H {:02} MIN", min / 60, min % 60),
    })
}

impl Outbox {
    pub fn load(lib: &Library) -> Self {
        let text = std::fs::read_to_string(crate::admin::private(lib, FILE));
        let mut b: Self = text
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // the game closed on it
        for j in &mut b.jobs {
            if j.step == Step::Sending {
                j.step = Step::Waiting;
            }
        }
        b
    }

    pub fn save(&self, lib: &Library) {
        let done = serde_json::to_string(self)
            .map_err(std::io::Error::other)
            .and_then(|t| crate::admin::write_private(&crate::admin::private(lib, FILE), &t));
        if let Err(e) = done {
            log::warn!("{FILE}: {e}");
        }
    }

    pub fn add(&mut self, mut j: Job) {
        // the same file twice goes once
        let same = |x: &Job| x.left() && x.path == j.path && x.name == j.name;
        if self.jobs.iter().any(same) {
            return;
        }
        self.next += 1;
        j.id = self.next;
        self.jobs.push(j);
    }

    /// Bytes a second, all told: the calls between two files count too. A
    /// file leaves the game faster than it leaves the phone, so one alone
    /// says little.
    pub fn measure(&mut self) {
        let since = *self.since.get_or_insert_with(std::time::Instant::now);
        let secs = since.elapsed().as_secs_f64();
        if secs >= 4.0 {
            self.pace = (self.moved + self.sent) as f64 / secs;
        }
        // (the network of some minutes ago says nothing)
        if secs > 120.0 && self.sent == 0 {
            (self.since, self.moved) = (None, 0);
        }
    }

    /// A file is there.
    pub fn arrive(&mut self, size: u64) {
        self.moved += size;
        self.sent = 0;
        self.measure();
    }

    /// Nothing moves for now.
    pub fn stand(&mut self) {
        (self.since, self.moved, self.sent, self.pace) = (None, 0, 0, 0.0);
        for j in self.jobs.iter_mut().filter(|j| j.step == Step::Sending) {
            j.step = Step::Waiting;
        }
    }

    /// How many still go to `release`.
    pub fn coming(&self, release: u64) -> usize {
        let these = self.jobs.iter();
        these.filter(|j| j.left() && j.release == release).count()
    }

    pub fn left(&self) -> usize {
        self.jobs.iter().filter(|j| j.left()).count()
    }

    /// There is something to do, and nothing in the way.
    pub fn runs(&self) -> bool {
        !self.paused && self.stuck.is_none() && (self.left() > 0 || self.owed)
    }

    /// Bytes of all, and those that arrived.
    pub fn bytes(&self) -> (u64, u64) {
        let live = self
            .jobs
            .iter()
            .filter(|j| !matches!(j.step, Step::Failed(_)));
        live.fold((0, 0), |(all, done), j| {
            let here = match j.step {
                Step::Sending => self.sent.min(j.size),
                _ if j.arrived() => j.size,
                _ => 0,
            };
            (all + j.size, done + here)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(name: &str, step: Step) -> Job {
        Job {
            id: 0,
            path: name.into(),
            name: name.into(),
            label: name.into(),
            size: 100,
            universe: None,
            over: None,
            release: 7,
            step,
            grouped: false,
            hold: false,
        }
    }

    #[test]
    fn files_fill_one_release_then_the_next() {
        let rooms = [Room { id: 1, free: 2 }, Room { id: 2, free: 1 }];
        assert_eq!(plan(&rooms, None, 4), [Some(1), Some(1), Some(2), None]);
        assert_eq!(plan(&rooms, Some(2), 2), [Some(2), None], "only that one");
        assert_eq!(plan(&[], None, 1), [None]);
    }

    #[test]
    fn a_game_that_closed_goes_on_where_it_stopped() {
        let root = std::env::temp_dir().join(format!("wugen-outbox-{}", std::process::id()));
        std::fs::create_dir_all(root.join("chars")).unwrap();
        let lib = Library::discover(Some(&root));
        let mut b = Outbox::default();
        b.add(job("a.mp3", Step::Sent));
        b.add(job("b.mp3", Step::Sending));
        b.add(job("c.mp3", Step::Waiting));
        b.add(job("c.mp3", Step::Waiting));
        b.add(job("d.mp3", Step::Failed("X".into())));
        assert_eq!(b.jobs.len(), 4, "the same one twice goes once");
        b.sent = 40;
        assert_eq!(b.bytes(), (300, 140));
        b.owed = true;
        b.stuck = Some("SEM LUGAR".into());
        assert!(!b.runs());
        b.save(&lib);
        let b = Outbox::load(&lib);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(b.jobs[1].step, Step::Waiting, "it starts over");
        assert_eq!((b.left(), b.coming(7), b.owed), (2, 2, true));
        assert!(b.jobs[0].arrived());
        assert!(b.runs(), "what stopped it may be over");
        assert_eq!(b.jobs[3].id, 4);
    }

    #[test]
    fn waits_grow_and_end() {
        let all: Vec<u64> = (0..6).map(patience).collect();
        assert_eq!(all, [10, 20, 40, 60, 60, 60]);
        assert_eq!(time_left(600, 0.0), None);
        assert_eq!(
            time_left(6_000_000, 100_000.0).as_deref(),
            Some("MENOS DE 1 MIN")
        );
        assert_eq!(time_left(60_000_000, 100_000.0).as_deref(), Some("10 MIN"));
        assert_eq!(
            time_left(600_000_000, 100_000.0).as_deref(),
            Some("1 H 40 MIN")
        );
    }
}
