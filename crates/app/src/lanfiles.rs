//! Files of a LAN match: the host hands the guest the fighters and the stage
//! it lacks, over TCP on the number of the match's UDP port.
//!
//! One connection serves the whole visit: `rugen-get1 <fingerprint>\n` is
//! answered with `<size>\n` and the bytes, or `no\n`. The host gives only its
//! own choice, only to the player it is meeting. The guest trusts nothing:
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
/// A peer silent for this long is gone.
const SILENCE: Duration = Duration::from_secs(15);

/// What is crossing right now, for the screen.
#[derive(Default)]
pub struct Progress {
    name: Mutex<String>,
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    fn begin(&self, name: &str, total: u64) {
        if let Ok(mut n) = self.name.lock() {
            *n = name.to_uppercase();
        }
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn add(&self, n: usize) {
        self.done.fetch_add(n as u64, Ordering::Relaxed);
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
        progress: Arc<Progress>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        listener.set_nonblocking(true)?;
        let over = Arc::new(AtomicBool::new(false));
        let visit = Arc::new(Mutex::new(Visit::default()));
        let (stop, seen) = (over.clone(), visit.clone());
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
                        if let Err(e) = serve(s, &files, &progress, &stop) {
                            log::info!("lan: files for {from}: {e}");
                        }
                        mark(false);
                    }
                    Ok((_, from)) => log::info!("lan: {from} is not the other player"),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        Ok(Self { over, visit })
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
        match (&mut lines).take(128).read_line(&mut line) {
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
        progress.begin(&pick.name, size);
        log::info!("lan: sending {} ({} KB)", pick.name, size >> 10);
        out.write_all(format!("{size}\n").as_bytes())?;
        copy(&mut f, &mut out, size, progress, stop)?;
    }
}

/// Why a file did not come.
#[derive(Debug)]
pub enum Failure {
    /// The host gives no files (an older version, or rugen).
    NotOffered,
    /// It broke on the way: which one.
    Broken(String),
}

/// The guest's side: bring every one of `picks` into the library. The
/// connection comes back open: closing it tells the host we are done.
pub fn fetch(
    host: SocketAddr,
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
            progress.begin(&p.name, size);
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
        let server = Server::start(port, host.ip(), vec![(pick("a"), fake)], sent.clone()).unwrap();
        assert!(!server.visited());
        let stop = AtomicBool::new(false);
        let get = |c: &str| {
            let p = Progress::default();
            let r = fetch(host, &[pick(c)], &lib, 1 << 20, &p, &stop);
            (r.map(|_| ()), p.now())
        };
        let (other, moved) = get("b");
        assert!(matches!(other, Err(Failure::Broken(n)) if n == "fighter-b"));
        assert_eq!(moved, None, "not a byte of what was not chosen");
        let (fake, moved) = get("a");
        assert!(matches!(fake, Err(Failure::Broken(n)) if n == "fighter-a"));
        assert_eq!(moved, Some(("FIGHTER-A".into(), 100)));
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
