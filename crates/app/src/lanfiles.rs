//! Files of a LAN match: the host hands the guest the fighters and the stage
//! it lacks, over TCP on the number of the match's UDP port.
//!
//! One connection serves the whole visit: `rugen-get1 <fingerprint>\n` is
//! answered with `<size>\n` and the bytes, or `no\n`. The guest names the
//! fighter it brings with `rugen-put1 <fingerprint> <size> <name> <colour>\n`: `have\n`,
//! or `send\n`, the bytes and `ok\n`. The host gives only its own choice, only to the player it is meeting. Neither side trusts the other:
//! the library recomputes the fingerprint from the content before keeping it,
//! in the download cache, never in `chars/` or `stages/`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rugen_content::Library;

use crate::lan::Pick;

const GET: &str = "rugen-get1 ";
const PUT: &str = "rugen-put1 ";
/// A peer silent for this long is gone.
const SILENCE: Duration = Duration::from_secs(15);

/// What is crossing right now, for the screen.
#[derive(Default)]
pub struct Progress {
    name: Mutex<String>,
    done: AtomicU64,
    total: AtomicU64,
    sending: AtomicBool,
}

impl Progress {
    fn begin(&self, name: &str, total: u64, sending: bool) {
        self.sending.store(sending, Ordering::Relaxed);
        if let Ok(mut n) = self.name.lock() {
            *n = name.to_uppercase();
        }
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn add(&self, n: usize) {
        self.done.fetch_add(n as u64, Ordering::Relaxed);
    }

    /// It goes to the other player (else it comes from them).
    pub fn sending(&self) -> bool {
        self.sending.load(Ordering::Relaxed)
    }

    /// The file's name and percentage; `None` before the first one.
    pub fn now(&self) -> Option<(String, u64)> {
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        (total > 0).then(|| {
            let name = self.name.lock().map(|n| n.clone()).unwrap_or_default();
            (name, (done * 100 / total).min(100))
        })
    }
}

fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    size: u64,
    progress: &Progress,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    let mut buf = vec![0u8; 64 << 10];
    let mut left = size;
    while left > 0 {
        if stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("given up"));
        }
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = from.read(&mut buf[..want])?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        to.write_all(&buf[..n])?;
        left -= n as u64;
        progress.add(n);
    }
    to.flush()
}

/// The host's side, for as long as it lives.
pub struct Server {
    over: Arc<AtomicBool>,
    visit: Arc<Mutex<Visit>>,
    brought: Arc<Mutex<Option<(PathBuf, u8)>>>,
}

#[derive(Default)]
struct Visit {
    open: bool,
    last: Option<Instant>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

impl Server {
    /// Serve `files` (the choice, by fingerprint) to `guest`.
    pub fn start(
        port: u16,
        guest: IpAddr,
        files: Vec<(Pick, PathBuf)>,
        lib: Library,
        progress: Arc<Progress>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        listener.set_nonblocking(true)?;
        let over = Arc::new(AtomicBool::new(false));
        let visit = Arc::new(Mutex::new(Visit::default()));
        let brought = Arc::new(Mutex::new(None));
        let (stop, seen, theirs) = (over.clone(), visit.clone(), brought.clone());
        std::thread::spawn(move || {
            let mark = |open| {
                if let Ok(mut v) = seen.lock() {
                    *v = Visit {
                        open,
                        last: Some(Instant::now()),
                    };
                }
            };
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((s, from)) if from.ip() == guest => {
                        mark(true);
                        if let Err(e) = serve(s, &files, &lib, &theirs, &progress, &stop) {
                            log::info!("lan: files for {from}: {e}");
                        }
                        mark(false);
                    }
                    Ok((_, from)) => log::info!("lan: {from} is not the other player"),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        Ok(Self {
            over,
            visit,
            brought,
        })
    }

    /// The fighter the guest brought (its def, in our library) and the
    /// colour it chose.
    pub fn brought(&self) -> Option<(PathBuf, u8)> {
        self.brought.lock().ok()?.clone()
    }

    /// The guest is fetching files, or stopped less than `grace` ago.
    pub fn busy(&self, grace: Duration) -> bool {
        self.visit
            .lock()
            .is_ok_and(|v| v.open || v.last.is_some_and(|t| t.elapsed() < grace))
    }

    /// The guest came for files at all.
    pub fn visited(&self) -> bool {
        self.visit.lock().is_ok_and(|v| v.last.is_some())
    }
}

fn serve(
    s: TcpStream,
    files: &[(Pick, PathBuf)],
    lib: &Library,
    brought: &Mutex<Option<(PathBuf, u8)>>,
    progress: &Progress,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_write_timeout(Some(SILENCE))?;
    // between requests the guest checks what it got: long on a slow phone
    s.set_read_timeout(Some(Duration::from_millis(250)))?;
    let mut out = s.try_clone()?;
    let mut lines = BufReader::new(s);
    let mut line = String::new();
    loop {
        match (&mut lines).take(160).read_line(&mut line) {
            Ok(0) => return Ok(()),
            Ok(_) if line.ends_with('\n') => {}
            Ok(_) => return Err(std::io::ErrorKind::InvalidData.into()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                continue;
            }
            Err(e) => return Err(e),
        }
        if let Some(put) = line.strip_prefix(PUT).and_then(parse_put) {
            // (an older guest says none)
            let colour = line.split_whitespace().nth(4).and_then(|c| c.parse().ok());
            line.clear();
            // (both ends of the connection share the time limit)
            out.set_read_timeout(Some(SILENCE))?;
            let (def, answer) = take_theirs(&put, &mut lines, &mut out, lib, progress, stop)?;
            // noted before the guest hears of it: it may start at once
            if let Ok(mut b) = brought.lock() {
                *b = Some((def, colour.unwrap_or(0)));
            }
            out.write_all(answer)?;
            out.set_read_timeout(Some(Duration::from_millis(250)))?;
            continue;
        }
        let file = line
            .strip_prefix(GET)
            .and_then(|fp| files.iter().find(|(p, _)| p.fingerprint == fp.trim()));
        line.clear();
        let Some((pick, path)) = file else {
            out.write_all(b"no\n")?;
            continue;
        };
        let mut f = std::fs::File::open(path)?;
        let size = f.metadata()?.len();
        progress.begin(&pick.name, size, true);
        log::info!("lan: sending {} ({} KB)", pick.name, size >> 10);
        out.write_all(format!("{size}\n").as_bytes())?;
        copy(&mut f, &mut out, size, progress, stop)?;
    }
}

/// The guest's announcement: its fighter and the size of the package.
fn parse_put(s: &str) -> Option<(Pick, u64)> {
    let mut w = s.split_whitespace();
    let (fp, size, name) = (w.next()?, w.next()?.parse().ok()?, w.next()?);
    let ok = rugen_proto::is_fingerprint(fp) && (1..=crate::matchup::MAX_UNPACKED).contains(&size);
    ok.then(|| {
        let pick = Pick {
            fingerprint: fp.to_string(),
            name: crate::lan::plain(name),
        };
        (pick, size)
    })
}

/// The guest's fighter, from our library or from the guest, and what to
/// answer once it is noted.
fn take_theirs(
    (pick, size): &(Pick, u64),
    from: &mut impl Read,
    out: &mut impl Write,
    lib: &Library,
    progress: &Progress,
    stop: &AtomicBool,
) -> std::io::Result<(PathBuf, &'static [u8])> {
    if crate::offline_only::is_here(lib, &pick.fingerprint) {
        return Err(std::io::Error::other("it only plays offline"));
    }
    if let Some(def) = lib.def_for_fingerprint(&pick.fingerprint) {
        return Ok((def, b"have\n"));
    }
    let part = lib
        .cache_dir()
        .join("net/partial")
        .join(format!("{}.put", pick.fingerprint));
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    out.write_all(b"send\n")?;
    progress.begin(&pick.name, *size, false);
    let got = std::fs::File::create(&part)
        .and_then(|mut f| copy(from, &mut f, *size, progress, stop))
        .and_then(|()| {
            lib.install_package(&part, &pick.fingerprint, crate::matchup::MAX_UNPACKED)
                .map_err(|e| std::io::Error::other(e.to_string()))
        });
    let _ = std::fs::remove_file(&part);
    got.inspect_err(|e| log::warn!("lan: {} did not come: {e}", pick.name))?;
    let def = lib
        .def_for_fingerprint(&pick.fingerprint)
        .ok_or_else(|| std::io::Error::other("not in the library"))?;
    log::info!("lan: received {}", pick.name);
    Ok((def, b"ok\n"))
}

/// Why a file did not come.
#[derive(Debug)]
pub enum Failure {
    /// The host gives no files (an older version, or rugen).
    NotOffered,
    /// It broke on the way: which one.
    Broken(String),
}

fn give(
    mut s: &TcpStream,
    lines: &mut impl BufRead,
    (p, package, colour): (&Pick, &std::path::Path, u8),
    progress: &Progress,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    s.set_write_timeout(Some(SILENCE))?;
    s.set_read_timeout(Some(SILENCE))?;
    let mut f = std::fs::File::open(package)?;
    let size = f.metadata()?.len();
    s.write_all(format!("{PUT}{} {size} {} {colour}\n", p.fingerprint, p.name).as_bytes())?;
    let mut heard = |what: &str| -> std::io::Result<bool> {
        let mut line = String::new();
        lines.take(32).read_line(&mut line)?;
        match line.trim() {
            "have" => Ok(false),
            l if l == what => Ok(true),
            l => Err(std::io::Error::other(format!("answer {l:?}"))),
        }
    };
    if !heard("send")? {
        return Ok(());
    }
    log::info!("lan: sending {} ({} KB)", p.name, size >> 10);
    progress.begin(&p.name, size, true);
    copy(&mut f, &mut s, size, progress, stop)?;
    // the other side checks what it got: long on a slow phone
    s.set_read_timeout(Some(SILENCE * 6))?;
    heard("ok").map(|_| ())
}

/// The guest's side: hand over the fighter it brings (`mine`: its package),
/// then bring every one of `picks` into the library. The
/// connection comes back open: closing it tells the host we are done.
pub fn fetch(
    host: SocketAddr,
    mine: Option<(&Pick, &std::path::Path, u8)>,
    picks: &[Pick],
    lib: &Library,
    max_bytes: u64,
    progress: &Progress,
    stop: &AtomicBool,
) -> Result<TcpStream, Failure> {
    let s = TcpStream::connect_timeout(&host, Duration::from_secs(4)).map_err(|e| {
        log::info!("lan: {host} gives no files: {e}");
        Failure::NotOffered
    })?;
    let mut lines = s.try_clone().map(BufReader::new).map_err(|e| {
        log::warn!("lan: {e}");
        Failure::NotOffered
    })?;
    if let Some(mine) = mine {
        let p = mine.0;
        give(&s, &mut lines, mine, progress, stop).map_err(|e| {
            log::warn!("lan: {} did not get there: {e}", p.name);
            Failure::Broken(p.name.clone())
        })?;
    }
    for p in picks {
        let part = lib
            .cache_dir()
            .join("net/partial")
            .join(format!("{}.lan", p.fingerprint));
        let got = (|| -> std::io::Result<()> {
            s.set_read_timeout(Some(SILENCE))?;
            s.set_write_timeout(Some(SILENCE))?;
            (&s).write_all(format!("{GET}{}\n", p.fingerprint).as_bytes())?;
            let mut size = String::new();
            (&mut lines).take(32).read_line(&mut size)?;
            let size: u64 = size
                .trim()
                .parse()
                .map_err(|_| std::io::Error::other("not given"))?;
            if size == 0 || size > max_bytes {
                return Err(std::io::Error::other(format!("{size} bytes")));
            }
            if let Some(dir) = part.parent() {
                std::fs::create_dir_all(dir)?;
            }
            progress.begin(&p.name, size, false);
            let mut f = std::fs::File::create(&part)?;
            copy(&mut lines, &mut f, size, progress, stop)
        })()
        .map_err(|e| e.to_string())
        .and_then(|()| {
            lib.install_package(&part, &p.fingerprint, max_bytes)
                .map_err(|e| e.to_string())
        });
        let _ = std::fs::remove_file(&part);
        match got {
            Ok((_, m)) => log::info!("lan: received {}", m.display_name),
            Err(e) => {
                log::warn!("lan: {} did not come: {e}", p.name);
                return Err(Failure::Broken(p.name.clone()));
            }
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host gives its choice and nothing else, and a file that is not
    /// what it claims never enters the library.
    #[test]
    fn only_the_choice_and_only_the_real_thing() {
        let root = std::env::temp_dir().join(format!("rugen-lanfiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("chars")).unwrap();
        let lib = Library::discover(Some(&root));
        let pick = |c: &str| Pick {
            fingerprint: c.repeat(64),
            name: format!("fighter-{c}"),
        };
        let fake = root.join("fake.rgc");
        std::fs::write(&fake, vec![7u8; 300_000]).unwrap();
        let port = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.local_addr())
            .unwrap()
            .port();
        let host = SocketAddr::from(([127, 0, 0, 1], port));
        let sent = Arc::new(Progress::default());
        let server = Server::start(
            port,
            host.ip(),
            vec![(pick("a"), fake)],
            lib.clone(),
            sent.clone(),
        )
        .unwrap();
        assert!(!server.visited());
        let stop = AtomicBool::new(false);
        let get = |c: &str| {
            let p = Progress::default();
            let r = fetch(host, None, &[pick(c)], &lib, 1 << 20, &p, &stop);
            (r.map(|_| ()), p.now())
        };
        let (other, moved) = get("b");
        assert!(matches!(other, Err(Failure::Broken(n)) if n == "fighter-b"));
        assert_eq!(moved, None, "not a byte of what was not chosen");
        let (fake, moved) = get("a");
        assert!(matches!(fake, Err(Failure::Broken(n)) if n == "fighter-a"));
        assert_eq!(moved, Some(("FIGHTER-A".into(), 100)));
        // (the host counts a block once it is written: we may have it first)
        for _ in 0..200 {
            if sent.now() == moved {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(sent.now(), moved);
        assert!(server.visited());
        assert!(lib.def_for_fingerprint(&"a".repeat(64)).is_none());
        let left = walk(&lib.cache_dir().join("net"));
        assert!(left.is_empty(), "{left:?}");
        drop(server);
        std::thread::sleep(Duration::from_millis(400));
        assert!(matches!(get("a").0, Err(Failure::NotOffered)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The guest hands over a fighter the host never had; the second time it
    /// is known, and one that is not what it claims stays out.
    #[test]
    fn the_guest_brings_a_fighter() {
        let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1");
        if !from.join("chars/kfm/kfm.def").exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rugen-lanput-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let library = |side: &str| {
            std::fs::create_dir_all(root.join(side).join("chars")).unwrap();
            Library::discover(Some(&root.join(side)))
        };
        let kfm = root.join("guest/chars/kfm.rgc");
        let (host, guest) = (library("host"), library("guest"));
        rugen_content::convert::convert_path(
            &from.join("chars/kfm"),
            &kfm,
            rugen_formats::rgc::Kind::Char,
            &from.join("data"),
        )
        .unwrap();
        let (_, m) = guest
            .prepare_char(&guest.find_char("kfm").unwrap())
            .unwrap();
        let pick = Pick {
            fingerprint: m.fingerprint.unwrap(),
            name: "kfm".into(),
        };
        assert!(host.def_for_fingerprint(&pick.fingerprint).is_none());
        let port = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.local_addr())
            .unwrap()
            .port();
        let at = SocketAddr::from(([127, 0, 0, 1], port));
        let seen = Arc::new(Progress::default());
        let server = Server::start(port, at.ip(), Vec::new(), host.clone(), seen.clone()).unwrap();
        let stop = AtomicBool::new(false);
        let bring = |p: &Pick| {
            let moved = Progress::default();
            let r = fetch(at, Some((p, &kfm, 5)), &[], &guest, 1 << 20, &moved, &stop);
            (r.is_ok(), moved.now())
        };
        let lie = Pick {
            fingerprint: "a".repeat(64),
            ..pick.clone()
        };
        assert!(!bring(&lie).0);
        assert!(server.brought().is_none());
        assert_eq!(bring(&pick), (true, Some(("KFM".into(), 100))));
        assert!(!seen.sending(), "it came to the host");
        let def = host.def_for_fingerprint(&pick.fingerprint);
        assert!(def.is_some());
        assert_eq!(server.brought(), def.map(|d| (d, 5)));
        assert_eq!(bring(&pick), (true, None), "known: nothing crosses");
        drop(server);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                out.extend(walk(&e.path()));
            } else {
                out.push(e.path());
            }
        }
        out
    }
}
