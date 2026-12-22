//! The room of an invite match (ONLINE → LAN → PLAY BY CODE): the tunnel to
//! the other player ([`rugen_net::invite`]) and what the next match would
//! be. It outlives the screen, so the players come back from a match to the
//! same connection; the title screen closes it.
//!
//! There is no server to judge the fighters here. What the official one
//! would block is told to both players instead, and READY accepts it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

use rugen_net::DirectConfig;
use rugen_net::invite::{Code, Tunnel, View};
use rugen_proto::Severity;

use crate::lang::t;
use crate::play::{FightSetup, NetMode};

pub struct Room {
    pub tunnel: Tunnel,
    /// The invitation we answer (guest).
    invite: Option<Code>,
    /// What the host has in mind, and the choice (ids) it was made from.
    mine: Option<([String; 3], Offer)>,
    reading: Option<([String; 3], Receiver<Option<Offer>>)>,
}

static ROOM: Mutex<Option<Room>> = Mutex::new(None);

/// Look at the open room, if there is one.
pub fn with<T>(f: impl FnOnce(&mut Room) -> T) -> Option<T> {
    ROOM.lock().ok()?.as_mut().map(f)
}

pub fn view() -> Option<(bool, View)> {
    with(|r| (r.tunnel.host, r.tunnel.view()))
}

/// Open a room: our own, or the one `invite` leads to.
pub fn open(port: u16, invite: Option<Code>) -> Result<(), String> {
    close();
    // making a code is the consent to a direct connection
    let cfg = DirectConfig::default();
    let tunnel = match &invite {
        None => Tunnel::host(port, &cfg),
        Some(c) => Tunnel::join(port, &cfg, c.clone()),
    }
    .map_err(|e| e.to_string())?;
    if let Ok(mut r) = ROOM.lock() {
        *r = Some(Room {
            tunnel,
            invite,
            mine: None,
            reading: None,
        });
    }
    hold(true);
    Ok(())
}

/// The same room again, with a code for the network we are on now.
pub fn reopen(port: u16) -> Result<(), String> {
    let invite = with(|r| r.invite.clone()).flatten();
    open(port, invite)
}

pub fn close() {
    let room = ROOM.lock().ok().and_then(|mut r| r.take());
    if room.is_some() {
        hold(false);
    }
}

/// `setup` is a match of the open room.
pub fn is_match(setup: &FightSetup) -> bool {
    let Some(NetMode::P2P { remote, .. }) = &setup.net else {
        return false;
    };
    with(|r| r.tunnel.remote() == *remote) == Some(true)
}

/// Android stops a game nobody looks at within seconds; the players leave
/// it to carry the codes.
fn hold(_on: bool) {
    #[cfg(target_os = "android")]
    crate::android::hold(_on);
}

/// Hand a code to the other player: the system's share sheet, or the
/// clipboard.
pub fn send(text: &str) -> bool {
    let copied = crate::clipboard::copy(text);
    #[cfg(target_os = "android")]
    let copied = crate::android::share(text) || copied;
    copied
}

/// A match as both players see it before they accept it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// Both fighters and the stage.
    pub names: [String; 3],
    /// What is unfair about each fighter ([`concern`], one letter each).
    pub flags: [String; 2],
}

/// A block-level cheat flag, as the players are told: it can stop time (T),
/// cannot be beaten (L), kills at once (K), is far too strong (S), other (O).
fn concern(code: &str) -> char {
    match code {
        "pause_loop" | "long_pause" | "round_stall" => 'T',
        "permanent_invuln" | "regen" | "life_lock" | "no_ko" => 'L',
        "one_hit_kill" | "target_life_set" | "target_life_add" | "custom_state_kill" => 'K',
        "extreme_consts" => 'S',
        _ => 'O',
    }
}

impl Offer {
    fn encode(&self) -> String {
        let mut parts: Vec<&str> = self.names.iter().map(String::as_str).collect();
        parts.extend(self.flags.iter().map(String::as_str));
        parts.join("\n")
    }

    /// From the other machine: cut to what fits the screen.
    pub fn decode(s: &str) -> Option<Self> {
        let mut p = s.split('\n').map(|l| {
            let clean = l.chars().filter(|c| !c.is_control());
            clean.take(24).collect::<String>()
        });
        let mut next = || p.next();
        Some(Self {
            names: [next()?, next()?, next()?],
            flags: [next()?, next()?],
        })
    }

    /// "GOKU: CAN STOP TIME..." for each fighter that needs it.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        let [a, b, _] = &self.names;
        // the same about both is said once
        let both = [(format!("{a}, {b}"), &self.flags[0])];
        let each = [(a.clone(), &self.flags[0]), (b.clone(), &self.flags[1])];
        let said = if self.flags[0] == self.flags[1] && a != b {
            &both[..]
        } else {
            &each[..]
        };
        for (name, flags) in said {
            let what: Vec<&str> = flags
                .chars()
                .map(|c| match c {
                    'T' => t("online.inv_flag_time"),
                    'L' => t("online.inv_flag_life"),
                    'K' => t("online.inv_flag_kill"),
                    'S' => t("online.inv_flag_stats"),
                    _ => t("online.inv_flag_other"),
                })
                .collect();
            let line = format!("{name}: {}", what.join(", "));
            if !what.is_empty() && !out.contains(&line) {
                out.push(line);
            }
        }
        out
    }
}

/// Read the fighters (slow: not on the game's thread).
fn describe(files: &[PathBuf; 3], data: &Path) -> Offer {
    let names = files.each_ref().map(|f| {
        let name = rugen_content::manifest_for(f).map(|(_, m)| m.display_name);
        let name = name.unwrap_or_default().to_uppercase();
        name.chars().take(20).collect()
    });
    let flags = [0, 1].map(|i| {
        let mut out = String::new();
        match rugen_fair::profile::analyze_def(&files[i], Some(data)) {
            Ok(p) => {
                for f in p.flags.iter().filter(|f| f.severity == Severity::Block) {
                    let c = concern(&f.code);
                    if !out.contains(c) {
                        out.push(c);
                    }
                }
            }
            Err(e) => log::warn!("invite: {}: {e}", files[i].display()),
        }
        out
    });
    Offer { names, flags }
}

impl Room {
    /// The host's choice changed (or is new): read it, then offer it.
    /// `files` prepares the chosen files (and says where the common states
    /// are); true when there is news.
    pub fn keep_offer<F: FnOnce() -> Option<([PathBuf; 3], PathBuf)> + Send + 'static>(
        &mut self,
        choice: [String; 3],
        files: impl FnOnce() -> F,
    ) -> bool {
        if !self.tunnel.host {
            return false;
        }
        if let Some((of, rx)) = &self.reading {
            if let Ok(o) = rx.try_recv() {
                let of = of.clone();
                self.reading = None;
                let o = o.unwrap_or_default();
                self.tunnel.offer(if o == Offer::default() {
                    String::new()
                } else {
                    o.encode()
                });
                self.mine = Some((of, o));
                return true;
            }
        } else if self.mine.as_ref().is_none_or(|(of, _)| *of != choice) {
            let (tx, rx) = channel();
            let files = files();
            std::thread::spawn(move || tx.send(files().map(|(f, data)| describe(&f, &data))));
            self.reading = Some((choice, rx));
        }
        false
    }

    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The match on the table, on either side.
    pub fn offer(&self, v: &View) -> Option<Offer> {
        if self.tunnel.host {
            let (_, o) = self.mine.as_ref()?;
            (self.reading.is_none() && *o != Offer::default()).then(|| o.clone())
        } else {
            Offer::decode(&v.offer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_crosses_and_warns() {
        let o = Offer {
            names: ["GOKUSSB", "YUTA", "NAMEK"].map(str::to_string),
            flags: ["TK".into(), String::new()],
        };
        assert_eq!(Offer::decode(&o.encode()), Some(o.clone()));
        assert_eq!(o.warnings().len(), 1);
        assert!(o.warnings()[0].starts_with("GOKUSSB: "));
        let same = Offer {
            flags: ["T".into(), "T".into()],
            ..o
        };
        assert_eq!(same.warnings().len(), 1);
        assert!(same.warnings()[0].starts_with("GOKUSSB, YUTA: "));
        assert_eq!(Offer::decode(""), None);
        // the other machine's text stays one short line
        let long = Offer::decode(&format!("{}\na\tb\nc\n\n", "X".repeat(900))).unwrap();
        assert_eq!((long.names[0].len(), long.names[1].as_str()), (24, "ab"));
    }
}
