//! Matches without a server (ONLINE › LAN / DIRECT IP): the wait for the
//! other player, on a thread of its own so the menus keep running.
//!
//! The host chose its fighter and the stage, the guest brings its own fighter
//! (LAN protocol 6; an older guest plays the host's, twice). The content
//! fingerprints of the host's choice travel with its match rules, the
//! guest's fighter over the file connection, so both play exactly the same
//! (fetching what it lacks from the host, [`crate::lanfiles`]) or says what
//! is missing, instead of two different matches drifting apart. A rugen peer knows none of this: as a host it sends no choice (the
//! guest plays its own `[net]` one, as rugen does), as a guest it never
//! answers and the match starts all the same.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rugen_content::{Library, Manifest};
use rugen_net::{HandshakeRules, Punched, Socket};

use crate::lanfiles::{Failure, Progress, Server, fetch};
use crate::lang::{t, tf};
use crate::play::LanRules;

/// How long the host waits for the guest's answer (a rugen guest gives none).
const ANSWER: Duration = Duration::from_secs(4);

/// One chosen fighter or stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub fingerprint: String,
    /// Its id cut down to what the rules can carry (for messages).
    pub name: String,
}

impl Pick {
    fn of(m: &Manifest) -> Option<Self> {
        Some(Self {
            fingerprint: m.fingerprint.clone()?,
            name: plain(&m.id),
        })
    }
}

pub(crate) fn plain(id: &str) -> String {
    id.chars()
        .take(20)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// P1, P2 and the stage, in that order.
pub type Picks = [Pick; 3];

const KEYS: [&str; 3] = ["wp1", "wp2", "wst"];

/// The choice as extra rules (`;wp1=<fingerprint>.<name>...`): a peer that
/// does not know them skips them.
fn encode(picks: &Picks) -> String {
    KEYS.iter()
        .zip(picks)
        .map(|(k, p)| format!(";{k}={}.{}", p.fingerprint, p.name))
        .collect()
}

fn decode(rules: &str) -> Option<Picks> {
    let one = |key: &str| {
        let v = rules
            .split(';')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == key)?
            .1;
        let (fp, name) = v.split_once('.')?;
        rugen_proto::is_fingerprint(fp).then(|| Pick {
            fingerprint: fp.to_string(),
            name: plain(name),
        })
    };
    Some([one(KEYS[0])?, one(KEYS[1])?, one(KEYS[2])?])
}

/// The files of a choice: fighters and stage defs.
pub type Files = [PathBuf; 3];

/// A fighter or stage of this machine as the other side will look it up.
pub fn pick_of(def: &Path) -> Option<Pick> {
    Pick::of(&rugen_content::manifest_for(def)?.1)
}

/// No match with another player takes a fighter that only plays offline.
fn refuse_offline_only(lib: &Library, fighters: &[Pick]) -> Result<(), String> {
    let out = |p: &Pick| crate::offline_only::is_here(lib, &p.fingerprint);
    if fighters.iter().any(out) {
        return Err(crate::offline_only::why());
    }
    Ok(())
}

fn find(lib: &Library, picks: &Picks) -> Result<Files, String> {
    let mut out = Vec::new();
    for p in picks {
        out.push(
            lib.def_for_fingerprint(&p.fingerprint)
                .ok_or_else(|| p.name.clone())?,
        );
    }
    Ok(out.try_into().expect("three picks, three files"))
}

/// The host's choice on this machine, fetching what is missing from the
/// host (`Err`: what we still lack), and the connection it came by. `mine`
/// is the fighter we bring as P2, and its package for a host without it.
fn bring(
    socket: &mut Socket,
    host: SocketAddr,
    lib: &Library,
    picks: &Picks,
    mine: Option<(&Pick, &Path, u8)>,
    progress: &Progress,
    stop: &AtomicBool,
) -> (Result<Files, String>, Option<std::net::TcpStream>) {
    let mut missing: Vec<Pick> = Vec::new();
    for p in picks {
        if lib.def_for_fingerprint(&p.fingerprint).is_none() && !missing.contains(p) {
            missing.push(p.clone());
        }
    }
    if missing.is_empty() && mine.is_none() {
        return (find(lib, picks), None);
    }
    // the host may still be measuring the round trip: keep answering it
    let max = crate::matchup::MAX_UNPACKED;
    let visit = std::thread::scope(|s| {
        let work = s.spawn(|| fetch(host, mine, &missing, lib, max, progress, stop));
        while !work.is_finished() {
            socket.keep_answering(host, Duration::from_millis(20));
        }
        work.join()
    });
    match visit {
        Ok(Ok(v)) => (find(lib, picks), Some(v)),
        Ok(Err(Failure::Broken(what))) => (Err(what), None),
        // (a host that did not hear of our fighter would play another)
        Ok(Err(Failure::NotOffered)) if mine.is_some() => (
            Err(mine.map(|m| m.0.name.clone()).unwrap_or_default()),
            None,
        ),
        Ok(Err(Failure::NotOffered)) | Err(_) => (find(lib, picks), None),
    }
}

/// The connection of the next `NetMode::P2P` match, already made.
pub struct Link {
    pub socket: Socket,
    pub shake: Punched,
    /// The host's rules as it sent them (`None` for a guest).
    pub sent: Option<LanRules>,
    /// The colours P1 and P2 chose, as both sides know them (0: none).
    pub colours: [u8; 2],
}

static LINK: Mutex<Option<Link>> = Mutex::new(None);

/// Keep a connection for the match about to load.
pub fn keep(link: Link) {
    if let Ok(mut l) = LINK.lock() {
        *l = Some(link);
    }
}

/// The kept connection, when it is with `remote`.
pub fn take(remote: SocketAddr) -> Option<Link> {
    LINK.lock()
        .ok()?
        .take()
        .filter(|l| l.shake.remote == remote)
}

/// What we bring to the meeting.
pub enum Seat {
    /// Our choice and rules.
    Host(Box<(Picks, Files, LanRules)>),
    /// Our own `[net]` choice, for a host that sends none, and the fighter
    /// we bring, in the colour we chose for it (0: none).
    Guest(Option<Files>, Option<(Pick, PathBuf, u8)>),
}

/// The wait for the other player. Dropping it gives the wait up.
pub struct Wait {
    pub remote: SocketAddr,
    done: Receiver<Result<(Link, Files), String>>,
    stop: Arc<AtomicBool>,
    progress: Arc<Progress>,
}

impl Drop for Wait {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Wait {
    /// `seat` runs on the wait's own thread: preparing a fighter is slow.
    pub fn start(
        port: u16,
        remote: SocketAddr,
        seat: impl FnOnce() -> Result<Seat, String> + Send + 'static,
        lib: Library,
    ) -> Self {
        let (tx, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let progress = Arc::new(Progress::default());
        let moving = progress.clone();
        std::thread::spawn(move || {
            let met = seat().and_then(|s| meet(port, remote, s, &lib, &flag, &moving));
            let _ = tx.send(met);
        });
        Self {
            remote,
            done,
            stop,
            progress,
        }
    }

    /// What the wait is doing, for the screen.
    pub fn note(&self) -> String {
        match self.progress.now() {
            Some((what, n)) => {
                let key = if self.progress.sending() {
                    "online.lan_sending"
                } else {
                    "online.lan_receiving"
                };
                tf(key, &[("what", &what), ("n", &n)])
            }
            // an invite match: the tunnel stands in for the other player
            None if self.remote.ip().is_loopback() => t("online.inv_starting").to_string(),
            None => tf("online.lan_waiting", &[("addr", &self.remote)]),
        }
    }

    /// The finished meeting, once.
    pub fn poll(&self) -> Option<Result<(Link, Files), String>> {
        self.done.try_recv().ok()
    }
}

/// Peers from this protocol on say which colour they chose.
fn tells_colour(protocol: u32) -> bool {
    protocol >= rugen_net::LAN_PROTOCOL_PICKED
}

fn meet(
    port: u16,
    remote: SocketAddr,
    seat: Seat,
    lib: &Library,
    stop: &Arc<AtomicBool>,
    progress: &Arc<Progress>,
) -> Result<(Link, Files), String> {
    let text = |e: rugen_net::Error| e.to_string();
    let mut socket = Socket::bind(port).map_err(text)?;
    socket.stop_when(stop.clone());
    let hello = crate::machine::summary().encode();
    // as long as the player waits: BACK ends it
    let forever = Duration::from_secs(60 * 60);
    let log = &mut |s: &str| log::info!("lan: {s}");
    match seat {
        Seat::Host(choice) => {
            let (picks, mut files, rules) = *choice;
            refuse_offline_only(lib, &picks[..2])?;
            let sent = format!("{}{}", rules.encode(), encode(&picks));
            let content = picks.iter().zip(&files).filter_map(|(p, def)| {
                let (dir, m) = rugen_content::manifest_for(def)?;
                Some((p.clone(), lib.package(&dir, &m).ok()?))
            });
            // without it the match still works when the guest has the files
            let server = Server::start(
                port,
                remote.ip(),
                content.collect(),
                lib.clone(),
                progress.clone(),
            )
            .inspect_err(|e| log::warn!("lan: cannot give files: {e}"))
            .ok();
            let shake = socket
                .handshake_full(
                    remote,
                    forever,
                    HandshakeRules::Send(&sent),
                    Some(&hello),
                    log,
                )
                .map_err(text)?;
            let since = Instant::now();
            let answer = loop {
                let a = socket.await_answer(remote, Duration::from_millis(200));
                let busy = server.as_ref().is_some_and(|s| s.busy(ANSWER));
                if a.is_some() || (!busy && since.elapsed() >= ANSWER) {
                    break a;
                }
                if stop.load(Ordering::Relaxed) {
                    return Err(String::new());
                }
            };
            match answer {
                Some(Err(what)) => {
                    return Err(tf(
                        "online.lan_they_miss",
                        &[("what", &what.to_uppercase())],
                    ));
                }
                // it came for files and went away
                None if server.as_ref().is_some_and(Server::visited) => {
                    return Err(t("online.lan_lost").to_string());
                }
                _ => {}
            }
            let mut colours = [0; 2];
            if shake.peer_protocol.is_some_and(tells_colour) {
                colours[0] = rules.colour;
            }
            if let Some((theirs, colour)) = server.as_ref().and_then(Server::brought) {
                files[1] = theirs;
                colours[1] = colour;
            }
            let link = Link {
                socket,
                shake,
                sent: Some(rules),
                colours,
            };
            Ok((link, files))
        }
        Seat::Guest(own, mine) => {
            if let Some((p, ..)) = &mine {
                refuse_offline_only(lib, std::slice::from_ref(p))?;
            }
            let shake = socket
                .handshake_full(remote, forever, HandshakeRules::Receive, Some(&hello), log)
                .map_err(text)?;
            let mut colours = [0; 2];
            let files = match shake.rules.as_deref().and_then(decode) {
                Some(mut picks) => {
                    let takes = |v| v >= rugen_net::LAN_PROTOCOL_OWN;
                    let mine = mine
                        .filter(|_| shake.peer_protocol.is_some_and(takes))
                        .map(|(p, def, colour)| {
                            let (dir, m) = rugen_content::manifest_for(&def)?;
                            Some((p, lib.package(&dir, &m).ok()?, colour))
                        })
                        .map(|m| m.ok_or_else(|| t("online.lan_choose_first").to_string()))
                        .transpose()?;
                    // (an older host would not hear of ours, nor send its own)
                    if shake.peer_protocol.is_some_and(tells_colour) {
                        let theirs = shake.rules.as_deref().and_then(LanRules::decode);
                        colours[0] = theirs.map_or(0, |r| r.colour);
                        colours[1] = mine.as_ref().map_or(0, |m| m.2);
                    }
                    if let Some((p, ..)) = &mine {
                        picks[1] = p.clone();
                    }
                    if let Err(why) = refuse_offline_only(lib, &picks[..2]) {
                        socket.answer(remote, Err(&picks[0].name), ANSWER);
                        return Err(why);
                    }
                    let ours = mine
                        .as_ref()
                        .map(|(p, package, _)| (p, package.as_path(), colours[1]));
                    let (found, _visit) =
                        bring(&mut socket, remote, lib, &picks, ours, progress, stop);
                    let answer = found.as_ref().map(|_| ()).map_err(String::as_str);
                    let heard = socket.answer(remote, answer, ANSWER);
                    let files = found.map_err(|what| {
                        let key = if progress.now().is_some() {
                            "online.lan_failed"
                        } else {
                            "online.lan_missing"
                        };
                        tf(key, &[("what", &what.to_uppercase())])
                    })?;
                    if !heard {
                        log::warn!("lan: the host did not confirm; starting anyway");
                    }
                    files
                }
                None => own.ok_or_else(|| t("online.lan_choose_first").to_string())?,
            };
            let link = Link {
                socket,
                shake,
                sent: None,
                colours,
            };
            Ok((link, files))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(c: char, name: &str) -> Pick {
        Pick {
            fingerprint: c.to_string().repeat(64),
            name: plain(name),
        }
    }

    /// The choice rides on the rules without disturbing them, and a whole
    /// punch still fits the 512 bytes every build reads.
    #[test]
    fn the_choice_rides_on_the_rules() {
        let rules = LanRules {
            fighter_size: rugen_sim::scale::FighterSize::Normal,
            movement: rugen_sim::world::Movement {
                air_jumps: 9,
                air_dash: true,
                fast_fall: true,
            },
            seed: Some(u64::MAX),
            life: Some(99_999),
            zoom: Some([100, 160]),
            colours: true,
            root_power: true,
            skip: true,
            colour: 60,
        };
        let picks = [
            pick('a', "Evil Ryu (por alguém) com nome comprido"),
            pick('b', "kfm;x=1 y"),
            pick('c', "ink_arena"),
        ];
        let sent = format!("{}{}", rules.encode(), encode(&picks));
        assert!(sent.is_ascii() && !sent.contains(' '), "{sent}");
        assert!(sent.len() + 48 <= 512, "{} bytes", sent.len());
        assert_eq!(LanRules::decode(&sent), Some(rules));
        assert_eq!(decode(&sent), Some(picks));
        assert_eq!(decode(&rules.encode()), None, "a rugen host sends none");
    }

    fn library(tag: &str) -> Library {
        let root = std::env::temp_dir().join(format!("rugen-lan-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("chars")).unwrap();
        Library::discover(Some(&root))
    }

    fn free_port() -> u16 {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        s.local_addr().unwrap().port()
    }

    fn finish(w: &Wait) -> Result<(Link, Files), String> {
        for _ in 0..1500 {
            if let Some(r) = w.poll() {
                return r;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the meeting never ended");
    }

    fn rules() -> LanRules {
        LanRules::decode("fighter_size=normal;air_jumps=0;air_dash=0;fast_fall=0;seed=7;life=5000")
            .unwrap()
    }

    /// A guest without the host's fighter: both sides are told, nobody fights.
    #[test]
    fn a_missing_fighter_stops_both_sides() {
        let (a, b) = (free_port(), free_port());
        let at = |p| SocketAddr::from(([127, 0, 0, 1], p));
        let picks = [pick('a', "kfm"), pick('b', "kfm2"), pick('c', "stage")];
        let files = ["1", "2", "3"].map(PathBuf::from);
        let host = Wait::start(
            a,
            at(b),
            move || Ok(Seat::Host(Box::new((picks, files, rules())))),
            library("host"),
        );
        let guest = Wait::start(b, at(a), || Ok(Seat::Guest(None, None)), library("guest"));
        for side in [finish(&guest), finish(&host)] {
            let e = side.err().expect("no match");
            assert!(e.contains("KFM"), "{e}");
        }
    }

    /// A fighter that only plays offline, under another name: the guest does
    /// not take it from a host that knows no better, and no host offers it.
    #[test]
    fn who_only_plays_offline_starts_no_match() {
        let listed = crate::offline_only::one_for_tests();
        let hers = Pick {
            fingerprint: listed,
            name: "Goku".into(),
        };
        let l = library("offline-only");
        let ok = [pick('a', "kfm"), pick('b', "kfm2")];
        assert!(refuse_offline_only(&l, &ok).is_ok());
        assert!(refuse_offline_only(&l, &[pick('a', "kfm"), hers.clone()]).is_err());
        let picks = [hers, pick('b', "kfm2"), pick('c', "stage")];
        let files = ["1", "2", "3"].map(PathBuf::from);
        let host = Wait::start(
            free_port(),
            SocketAddr::from(([127, 0, 0, 1], free_port())),
            move || Ok(Seat::Host(Box::new((picks, files, rules())))),
            l,
        );
        let e = finish(&host).err().expect("no match");
        assert_eq!(e, crate::offline_only::why());
    }

    /// Giving up frees the port at once.
    #[test]
    fn giving_up_frees_the_port() {
        let port = free_port();
        let w = Wait::start(
            port,
            SocketAddr::from(([127, 0, 0, 1], free_port())),
            || Ok(Seat::Guest(None, None)),
            library("alone"),
        );
        std::thread::sleep(Duration::from_millis(150));
        assert!(w.poll().is_none(), "still waiting");
        drop(w);
        std::thread::sleep(Duration::from_millis(300));
        assert!(Socket::bind(port).is_ok());
    }
}
