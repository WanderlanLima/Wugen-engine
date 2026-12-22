//! A match by invitation: two players on different networks meet without a
//! server. The host's game makes a code (its addresses and half of the
//! match key), the guest's game answers with one of its own, the players
//! carry both over any messenger, and the two games open the way to each
//! other at the same time ([`crate::direct`]).
//!
//! What follows is a LAN match: [`Tunnel`] stands on this machine as the
//! other player. The game's UDP socket and the file transfer's TCP
//! connection talk to [`Tunnel::remote`] (127.0.0.1) and the tunnel carries
//! both, authenticated, over the one path that works. The tunnel outlives
//! the match, so the next one needs no code.
//!
//! The codes are secrets of the two players: they name their addresses, and
//! whoever holds both could sit in for one of them.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::direct::{Candidate, D_OWN, Direct, DirectConfig, decode_candidates, encode_candidates};
use crate::stream::Stream;
use crate::{Error, Result};

const K_GAME: u8 = D_OWN;
const K_FILE: u8 = D_OWN + 1;
const K_SEAT: u8 = D_OWN + 2;

const INVITE: &str = "WUGEN1";
const ANSWER: &str = "WUGEN2";
const F_SYMMETRIC: u8 = 1;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The path is given up as gone after this much silence.
const GONE: Duration = Duration::from_secs(12);
/// Trying for this long without a path: the networks do not allow it.
const HOPELESS: Duration = Duration::from_secs(20);

/// What a code says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    /// The guest's answer (else the host's invitation).
    pub answer: bool,
    symmetric: bool,
    nonce: [u8; 16],
    /// An answer names the invitation it is for.
    to: [u8; 2],
    cands: Vec<Candidate>,
}

/// Why a text is not the code we need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// No code in it.
    NoCode,
    /// Cut short or changed on the way.
    Broken,
    /// An invitation where an answer belongs, or the other way round.
    WrongKind,
    /// The answer to another invitation.
    Other,
}

fn mark(nonce: &[u8; 16]) -> [u8; 2] {
    let c = crc32fast::hash(nonce).to_be_bytes();
    [c[0], c[1]]
}

impl Code {
    /// `WUGEN1-...`: capitals and digits only, so no messenger dresses it up.
    pub fn text(&self) -> String {
        let mut b = vec![if self.symmetric { F_SYMMETRIC } else { 0 }];
        b.extend(self.nonce);
        if self.answer {
            b.extend(self.to);
        }
        b.extend(&encode_candidates(0, &self.cands)[1..]);
        let crc = crc32fast::hash(&b).to_be_bytes();
        b.extend(&crc[..3]);
        let head = if self.answer { ANSWER } else { INVITE };
        let mut out = format!("{head}-");
        let (mut acc, mut n) = (0u32, 0);
        for byte in b {
            acc = (acc << 8 | u32::from(byte)) & 0xFFFF;
            n += 8;
            while n >= 5 {
                n -= 5;
                out.push(char::from(ALPHABET[(acc >> n) as usize & 31]));
            }
        }
        if n > 0 {
            out.push(char::from(ALPHABET[(acc << (5 - n)) as usize & 31]));
        }
        out
    }

    /// The code in `text`, which may be a whole message around it.
    pub fn parse(text: &str) -> std::result::Result<Self, Bad> {
        let text = text.to_ascii_uppercase();
        let at = |head: &str| text.rfind(&format!("{head}-")).map(|i| i + head.len() + 1);
        let (answer, start) = match (at(INVITE), at(ANSWER)) {
            (None, None) => return Err(Bad::NoCode),
            // both (an answer quoting the invitation): the last one
            (i, a) if a > i => (true, a.unwrap_or_default()),
            (i, _) => (false, i.unwrap_or_default()),
        };
        let (mut acc, mut n, mut b) = (0u32, 0, Vec::new());
        for c in text[start..].bytes() {
            let Some(v) = ALPHABET.iter().position(|a| *a == c) else {
                break;
            };
            acc = (acc << 5 | v as u32) & 0xFFFF;
            n += 5;
            if n >= 8 {
                n -= 8;
                b.push((acc >> n) as u8);
            }
        }
        Self::decode(answer, &b).ok_or(Bad::Broken)
    }

    fn decode(answer: bool, b: &[u8]) -> Option<Self> {
        // the candidates say how long the code is: what follows is not ours
        let head = 17 + if answer { 2 } else { 0 };
        let mut len = head + 1;
        for _ in 0..*b.get(head)? {
            len += if *b.get(len + 1)? == 6 { 20 } else { 8 };
        }
        let (body, rest) = b.split_at_checked(len)?;
        if rest.get(..3)? != &crc32fast::hash(body).to_be_bytes()[..3] {
            return None;
        }
        let mut cands = vec![0];
        cands.extend(&body[head..]);
        Some(Self {
            answer,
            symmetric: body[0] & F_SYMMETRIC != 0,
            nonce: body[1..17].try_into().ok()?,
            to: if answer { [body[17], body[18]] } else { [0; 2] },
            cands: decode_candidates(&cands)?.1,
        })
    }
}

/// Where the meeting stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Finding our addresses out: no code yet.
    #[default]
    Preparing,
    /// The code is ready; the host waits for the answer.
    Ready,
    /// Both codes are known (or the guest's is on its way): trying.
    Trying,
    /// Tried long enough to doubt it; still trying.
    Hopeless,
    Connected,
    /// The path worked and went silent.
    Lost,
    /// This machine has no network.
    Offline,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub status: Status,
    /// Our code, for the other player.
    pub code: Option<String>,
    /// Our network changed since the code was made: it no longer leads here.
    pub moved: bool,
    pub ping_ms: Option<u32>,
    /// The match the other side has in mind ([`Tunnel::offer`]).
    pub offer: String,
    /// We asked for a match (and did not take it back).
    pub ready: bool,
    /// The other player asked for a match.
    pub peer_ready: bool,
    /// We began a match and the other player went back out of it.
    pub peer_left: bool,
    /// Both did: the match to begin now ([`Tunnel::begun`]).
    pub begin: bool,
}

enum Word {
    Dial(Code),
    /// Ask for a match, or no longer.
    Seat(bool),
    /// What the match would be.
    Offer(String),
}

/// This machine's end of an invite match. Dropping it hangs up.
pub struct Tunnel {
    pub host: bool,
    remote: SocketAddr,
    nonce: [u8; 16],
    view: Arc<Mutex<View>>,
    words: Mutex<Sender<Word>>,
    over: Arc<AtomicBool>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// UDP and TCP on one loopback port, like the LAN host's.
fn stand_in() -> Result<(UdpSocket, TcpListener, SocketAddr)> {
    let mut last = std::io::Error::other("no port");
    for _ in 0..20 {
        let u = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let at = u.local_addr()?;
        match TcpListener::bind(at) {
            Ok(t) => {
                u.set_nonblocking(true)?;
                t.set_nonblocking(true)?;
                return Ok((u, t, at));
            }
            Err(e) => last = e,
        }
    }
    Err(Error::Io(last))
}

impl Tunnel {
    /// Invite somebody. `port`: the game's own (UDP and TCP) on this machine.
    pub fn host(port: u16, cfg: &DirectConfig) -> Result<Self> {
        Self::start(port, cfg, None)
    }

    /// Answer an invitation.
    pub fn join(port: u16, cfg: &DirectConfig, invite: Code) -> Result<Self> {
        Self::start(port, cfg, Some(invite))
    }

    fn start(port: u16, cfg: &DirectConfig, invite: Option<Code>) -> Result<Self> {
        let host = invite.is_none();
        let direct = Direct::invite(cfg, u8::from(!host))
            .ok_or_else(|| Error::Rendezvous("no direct path".into()))?;
        let (udp, tcp, remote) = stand_in()?;
        let (tx, words) = channel();
        let view = Arc::new(Mutex::new(View::default()));
        let over = Arc::new(AtomicBool::new(false));
        let nonce = direct.nonce();
        let core = Core {
            direct,
            udp,
            tcp,
            game: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            view: view.clone(),
            words,
            to: invite.as_ref().map(|c| mark(&c.nonce)),
            dialed: None,
            code: None,
            file: None,
            conns: 0,
            seat: Seat::default(),
            peer: 0,
            said: String::new(),
            offer: String::new(),
            last_seat: None,
            busy: Instant::now(),
        };
        let stop = over.clone();
        std::thread::Builder::new()
            .name("invite".into())
            .spawn(move || core.run(invite, &stop))?;
        Ok(Self {
            host,
            remote,
            nonce,
            view,
            words: Mutex::new(tx),
            over,
        })
    }

    /// The other player, as the LAN code sees it.
    pub fn remote(&self) -> SocketAddr {
        self.remote
    }

    pub fn view(&self) -> View {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }

    fn say(&self, w: Word) {
        if let Ok(tx) = self.words.lock() {
            let _ = tx.send(w);
        }
    }

    /// The host got the guest's answer.
    pub fn answered(&self, code: Code) -> std::result::Result<(), Bad> {
        if !self.host || !code.answer {
            return Err(Bad::WrongKind);
        }
        if code.to != mark(&self.nonce) {
            return Err(Bad::Other);
        }
        self.say(Word::Dial(code));
        Ok(())
    }

    /// The match we have in mind, in the application's words (short). The
    /// other side reads it in [`View::offer`]; changing it takes both sides'
    /// READY back, so nobody walks into a match they did not see.
    pub fn offer(&self, text: String) {
        self.say(Word::Offer(text));
    }

    /// Ask for a match, or take it back.
    pub fn seat(&self, ready: bool) {
        if let Ok(mut v) = self.view.lock() {
            (v.ready, v.begin) = (ready, false);
        }
        self.say(Word::Seat(ready));
    }

    /// [`View::begin`] was seen: the match is being set up.
    pub fn begun(&self) {
        if let Ok(mut v) = self.view.lock() {
            v.begin = false;
        }
    }
}

/// Matches are numbered, so that a player back from one does not walk into
/// the other's end of it: both begin when both offer the same number.
#[derive(Default)]
struct Seat {
    ready: bool,
    played: u32,
    begin: bool,
}

struct File {
    stream: Stream,
    tcp: Option<TcpStream>,
    /// Nothing more comes from the TCP side.
    read_over: bool,
    wrote_end: bool,
}

struct Core {
    direct: Direct,
    udp: UdpSocket,
    tcp: TcpListener,
    game: SocketAddr,
    view: Arc<Mutex<View>>,
    words: Receiver<Word>,
    /// The invitation we answer.
    to: Option<[u8; 2]>,
    /// The code we dial, since when.
    dialed: Option<(Code, Instant)>,
    code: Option<String>,
    file: Option<File>,
    conns: u16,
    seat: Seat,
    /// The match number the other side offers (0: none), and what it said.
    peer: u32,
    said: String,
    offer: String,
    last_seat: Option<(Instant, u32)>,
    /// Last traffic of the game or a file.
    busy: Instant,
}

impl Core {
    fn run(mut self, invite: Option<Code>, stop: &AtomicBool) {
        let mut buf = vec![0u8; 4096];
        if let Some(c) = invite {
            self.dial(c);
        }
        while !stop.load(Ordering::Relaxed) {
            while let Ok(w) = self.words.try_recv() {
                match w {
                    Word::Dial(c) => self.dial(c),
                    Word::Seat(on) => {
                        self.seat.ready = on;
                        self.seat.begin = false;
                    }
                    Word::Offer(o) => {
                        if o != self.offer {
                            self.offer = o;
                            self.last_seat = None;
                            if self.seat.ready {
                                self.seat.ready = false;
                            }
                        }
                    }
                }
            }
            self.direct.poll();
            self.direct.pump_invite();
            while let Some(p) = self.direct.inbox.pop_front() {
                self.receive(&p);
            }
            loop {
                match self.udp.recv_from(&mut buf) {
                    // another program on this machine is not the game
                    Ok((n, from)) if from == self.game => {
                        self.busy = Instant::now();
                        self.direct.send_own(K_GAME, &buf[..n]);
                    }
                    Ok(_) => {}
                    // (nobody listens there between matches)
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                    Err(_) => break,
                }
            }
            self.files(&mut buf);
            self.take_seat();
            self.show();
            let idle = self.busy.elapsed() > Duration::from_secs(2);
            std::thread::sleep(Duration::from_millis(if idle { 8 } else { 1 }));
        }
    }

    fn dial(&mut self, c: Code) {
        // the same code again: nothing to start over
        if self.dialed.as_ref().is_some_and(|(d, _)| *d == c) {
            return;
        }
        self.direct.dial(c.nonce, &c.cands);
        self.file = None;
        self.conns = 0;
        self.peer = 0;
        self.seat = Seat::default();
        self.dialed = Some((c, Instant::now()));
    }

    fn receive(&mut self, p: &[u8]) {
        let Some((&kind, body)) = p.split_first() else {
            return;
        };
        match kind {
            K_GAME => {
                self.busy = Instant::now();
                let _ = self.udp.send_to(body, self.game);
            }
            K_FILE => {
                self.busy = Instant::now();
                let Some((conn, opens)) = Stream::peek(body) else {
                    return;
                };
                if self.file.as_ref().is_none_or(|f| f.stream.conn != conn) {
                    // the guest's connection reached us: bring it to the host's
                    // file server
                    if !opens {
                        return;
                    }
                    if self.to.is_some() || conn <= self.conns {
                        // over on this side
                        self.direct.send_own(K_FILE, &Stream::reset_for(conn));
                        return;
                    }
                    self.conns = conn;
                    match TcpStream::connect_timeout(&self.game, Duration::from_millis(500)) {
                        Ok(s) => self.file = Some(File::new(conn, s)),
                        Err(_) => {
                            self.direct.send_own(K_FILE, &Stream::reset_for(conn));
                            return;
                        }
                    }
                }
                if let Some(f) = self.file.as_mut() {
                    f.stream.receive(body);
                }
            }
            K_SEAT => {
                let Some((n, said)) = body.split_first_chunk::<4>() else {
                    return;
                };
                self.peer = u32::from_be_bytes(*n);
                let said = String::from_utf8_lossy(said);
                if said != self.said {
                    self.said = said.into_owned();
                    self.seat.ready = false;
                }
            }
            _ => {}
        }
    }

    fn files(&mut self, buf: &mut [u8]) {
        if self.to.is_some()
            && let Ok((s, _)) = self.tcp.accept()
        {
            self.conns += 1;
            self.file = Some(File::new(self.conns, s));
        }
        let Some(f) = self.file.as_mut() else { return };
        f.carry(buf);
        for d in f.stream.pump() {
            self.direct.send_own(K_FILE, &d);
        }
        if f.stream.over() || f.stream.last_heard.elapsed() > GONE {
            if !f.stream.over() {
                log::info!("invite: a file connection went silent");
            }
            self.file = None;
        } else {
            self.busy = Instant::now();
        }
    }

    fn take_seat(&mut self) {
        // the next match, or the one the other side already walked into
        let next = self.peer.max(self.seat.played + 1);
        let connected = self.direct.selected_kind().is_some();
        if self.seat.ready && connected && self.peer == next {
            // (the offer stays up: the other side may not have seen it yet)
            self.seat = Seat {
                ready: false,
                played: next,
                begin: true,
            };
            if let Ok(mut v) = self.view.lock() {
                v.begin = true;
            }
        }
        let offer = if self.seat.ready {
            next
        } else if self.seat.begin {
            self.seat.played
        } else {
            0
        };
        let due = self
            .last_seat
            .is_none_or(|(t, o)| o != offer || t.elapsed() > Duration::from_millis(200));
        if connected && due {
            self.last_seat = Some((Instant::now(), offer));
            let mut b = offer.to_be_bytes().to_vec();
            b.extend(self.offer.as_bytes());
            self.direct.send_own(K_SEAT, &b);
        }
    }

    fn show(&mut self) {
        if self.code.is_none()
            && let Some(cands) = self.direct.gathered()
        {
            if cands.is_empty() {
                if let Ok(mut v) = self.view.lock() {
                    v.status = Status::Offline;
                }
                return;
            }
            let code = Code {
                answer: self.to.is_some(),
                symmetric: self.direct.symmetric() == Some(true),
                nonce: self.direct.nonce(),
                to: self.to.unwrap_or_default(),
                cands: cands.to_vec(),
            };
            self.code = Some(code.text());
        }
        let status = match (&self.dialed, &self.code) {
            _ if self.direct.selected_kind().is_some() => {
                if self.direct.silent() > GONE {
                    Status::Lost
                } else {
                    Status::Connected
                }
            }
            (_, None) => Status::Preparing,
            (None, _) => Status::Ready,
            (Some((c, since)), _) => {
                // two networks that hide the port they send from, and no
                // address in common: no hole to meet in
                let both = c.symmetric
                    && self.direct.symmetric() == Some(true)
                    && !c.cands.iter().any(|a| a.addr.is_ipv6());
                // the guest cannot know when the host has the answer
                let wait = if both { HOPELESS / 4 } else { HOPELESS };
                let doubt = if self.to.is_none() {
                    since.elapsed() > wait
                } else {
                    both
                };
                if doubt {
                    Status::Hopeless
                } else {
                    Status::Trying
                }
            }
        };
        if let Ok(mut v) = self.view.lock() {
            if v.status != status {
                log::info!("invite: {status:?}");
            }
            v.status = status;
            v.code.clone_from(&self.code);
            v.moved = self.direct.moved && self.direct.selected_kind().is_none();
            v.ping_ms = self.direct.srtt().and_then(|s| s.rtt).map(|r| r as u32);
            v.peer_left = self.seat.begin && self.peer != self.seat.played;
            v.peer_ready = self.peer > self.seat.played;
            v.ready = self.seat.ready || self.seat.begin;
            v.offer.clone_from(&self.said);
        }
    }
}

impl File {
    fn new(conn: u16, tcp: TcpStream) -> Self {
        let _ = tcp.set_nonblocking(true);
        let _ = tcp.set_nodelay(true);
        Self {
            stream: Stream::new(conn),
            tcp: Some(tcp),
            read_over: false,
            wrote_end: false,
        }
    }

    /// Between the TCP connection and the stream, as far as both go.
    fn carry(&mut self, buf: &mut [u8]) {
        if self.stream.reset && self.stream.readable().is_empty() {
            self.tcp = None;
        }
        let Some(tcp) = self.tcp.as_mut() else {
            if !self.read_over {
                self.read_over = true;
                self.stream.end();
            }
            self.stream.readable().clear();
            return;
        };
        let mut broken = false;
        while !self.read_over && self.stream.room() >= buf.len() {
            match tcp.read(buf) {
                Ok(0) => {
                    self.read_over = true;
                    self.stream.end();
                }
                Ok(n) => self.stream.write(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    broken = true;
                    break;
                }
            }
        }
        let mut took = false;
        while !broken {
            let (a, _) = self.stream.readable().as_slices();
            if a.is_empty() {
                break;
            }
            match tcp.write(a) {
                Ok(n) if n > 0 => {
                    self.stream.readable().drain(..n);
                    took = true;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                _ => broken = true,
            }
        }
        if took {
            self.stream.taken();
        }
        if self.stream.drained() && !self.wrote_end {
            self.wrote_end = true;
            let _ = tcp.shutdown(std::net::Shutdown::Write);
        }
        if broken {
            self.tcp = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::CandKind;

    fn cfg() -> DirectConfig {
        DirectConfig {
            loopback: true,
            host_only: true,
            ..Default::default()
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(15), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn free() -> (UdpSocket, u16) {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let p = s.local_addr().unwrap().port();
        (s, p)
    }

    #[test]
    fn a_code_survives_a_message_and_nothing_else() {
        let c = Code {
            answer: true,
            symmetric: true,
            nonce: std::array::from_fn(|i| i as u8 * 13),
            to: [7, 9],
            cands: [
                "192.168.0.7:41000",
                "177.1.2.3:41000",
                "[2804:14c:1::5]:41001",
            ]
            .iter()
            .zip([CandKind::Host, CandKind::Srflx, CandKind::Host])
            .map(|(a, kind)| Candidate {
                kind,
                addr: a.parse().unwrap(),
            })
            .collect(),
        };
        let text = c.text();
        assert!(text.len() < 110, "{} {text}", text.len());
        assert_eq!(Code::parse(&text), Ok(c.clone()));
        let chat = format!("Bora! {}\nenviado do meu celular", text.to_lowercase());
        assert_eq!(Code::parse(&chat), Ok(c));
        assert_eq!(Code::parse("oi, tudo bem?"), Err(Bad::NoCode));
        assert_eq!(Code::parse(&text[..text.len() - 8]), Err(Bad::Broken));
        let mut typo = text.into_bytes();
        typo[20] = if typo[20] == b'A' { b'B' } else { b'A' };
        assert_eq!(
            Code::parse(std::str::from_utf8(&typo).unwrap()),
            Err(Bad::Broken)
        );
    }

    /// Two tunnels, codes carried by hand, then datagrams, a file and two
    /// matches in a row, the second without a code.
    #[test]
    fn two_players_meet_by_code() {
        let ((ga, pa), (gb, pb)) = (free(), free());
        let a = Tunnel::host(pa, &cfg()).unwrap();
        until("a code", || a.view().status == Status::Ready);
        let invite = Code::parse(&a.view().code.unwrap()).unwrap();
        let b = Tunnel::join(pb, &cfg(), invite.clone()).unwrap();
        until("an answer", || b.view().code.is_some());
        let answer = Code::parse(&b.view().code.unwrap()).unwrap();
        assert_eq!(a.answered(invite.clone()), Err(Bad::WrongKind));
        // somebody else's answer opens nothing
        let c = Tunnel::host(pa, &cfg()).unwrap();
        assert_eq!(c.answered(answer.clone()), Err(Bad::Other));
        drop(c);
        a.answered(answer).unwrap();
        until("a path", || {
            [&a, &b]
                .iter()
                .all(|t| t.view().status == Status::Connected)
        });
        // pasted once more: nothing breaks
        a.answered(Code::parse(&b.view().code.unwrap()).unwrap())
            .unwrap();
        let mut buf = [0u8; 2000];
        ga.send_to(b"oi", a.remote()).unwrap();
        let (n, from) = gb.recv_from(&mut buf).unwrap();
        assert_eq!((&buf[..n], from), (&b"oi"[..], b.remote()));
        gb.send_to(&[5; 1200], b.remote()).unwrap();
        assert_eq!(ga.recv_from(&mut buf).unwrap(), (1200, a.remote()));
        // a stranger on this machine is not the game
        let (other, _) = free();
        other.send_to(b"x", a.remote()).unwrap();
        gb.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        assert!(gb.recv_from(&mut buf).is_err());

        // the guest fetches from the host's server
        let server = TcpListener::bind(("127.0.0.1", pa)).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i ^ (i >> 9)) as u8).collect();
        let want = data.clone();
        let give = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut ask = [0u8; 4];
            s.read_exact(&mut ask).unwrap();
            assert_eq!(&ask, b"get\n");
            s.write_all(&data).unwrap();
            // the guest hangs up
            assert_eq!(s.read(&mut ask).unwrap(), 0);
        });
        let mut s = TcpStream::connect(b.remote()).unwrap();
        s.write_all(b"get\n").unwrap();
        let mut got = vec![0u8; want.len()];
        s.read_exact(&mut got).unwrap();
        assert!(got == want);
        drop(s);
        give.join().unwrap();
        // nobody serves any more: the connection just ends
        let mut s = TcpStream::connect(b.remote()).unwrap();
        s.write_all(b"get\n").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(matches!(s.read(&mut buf), Ok(0) | Err(_)));

        for (first, second) in [(&a, &b), (&b, &a)] {
            first.seat(true);
            until("the offer", || second.view().peer_ready);
            assert!(!first.view().begin && !second.view().begin);
            second.seat(true);
            until("both seats", || first.view().begin && second.view().begin);
            first.begun();
            second.begun();
            // back from the match, one of them does not start another alone
            std::thread::sleep(Duration::from_millis(500));
            assert!(!first.view().begin && !second.view().begin);
            assert!(!first.view().peer_ready && !second.view().peer_ready);
        }
        // another match in mind: both look again
        b.seat(true);
        until("the offer", || a.view().peer_ready);
        a.offer("Arale x Yuta".into());
        a.seat(true);
        until("what it is", || b.view().offer == "Arale x Yuta");
        std::thread::sleep(Duration::from_millis(100));
        assert!(!b.view().begin && !b.view().ready);
        b.seat(true);
        until("both seats", || a.view().begin && b.view().begin);
        a.begun();
        b.begun();
        // (its new offer may still be on the way)
        until("both in it", || !a.view().peer_left);
        b.seat(false);
        until("one left", || a.view().peer_left);
        a.seat(false);
        // taking it back
        a.seat(true);
        until("the offer", || b.view().peer_ready);
        a.seat(false);
        until("no offer", || !b.view().peer_ready);
    }

    /// A router and a bad line between the two: neither sees the other's
    /// own address, one datagram in twelve is lost, the rest take 20 to 45 ms
    /// and overtake each other.
    #[test]
    fn a_match_survives_a_bad_line() {
        let ((ga, pa), (gb, pb)) = (free(), free());
        let line = |s: &UdpSocket| {
            s.set_nonblocking(true).unwrap();
            s.local_addr().unwrap()
        };
        // what each code names is the router, in front of the player
        let (as_a, as_b) = (free().0, free().0);
        let (at_a, at_b) = (line(&as_a), line(&as_b));
        let a = Tunnel::host(pa, &cfg()).unwrap();
        until("a code", || a.view().status == Status::Ready);
        let mut invite = Code::parse(&a.view().code.unwrap()).unwrap();
        let real_a = invite.cands[0].addr;
        invite.cands[0].addr = at_a;
        let b = Tunnel::join(pb, &cfg(), invite).unwrap();
        until("an answer", || b.view().code.is_some());
        let mut answer = Code::parse(&b.view().code.unwrap()).unwrap();
        let real_b = answer.cands[0].addr;
        answer.cands[0].addr = at_b;
        a.answered(answer).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let over = stop.clone();
        let router = std::thread::spawn(move || {
            let mut rng = 99u32;
            let mut roll = |n: u32| {
                rng = rng.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (rng >> 16) % n
            };
            let mut line: Vec<(Instant, bool, Vec<u8>)> = Vec::new();
            let mut buf = [0u8; 2000];
            while !over.load(Ordering::Relaxed) {
                for (to_a, s) in [(true, &as_a), (false, &as_b)] {
                    while let Ok((n, _)) = s.recv_from(&mut buf) {
                        if roll(12) > 0 {
                            let at = Duration::from_millis(20 + u64::from(roll(25)));
                            line.push((Instant::now() + at, to_a, buf[..n].to_vec()));
                        }
                    }
                }
                let now = Instant::now();
                line.retain(|(at, to_a, d)| {
                    if *at > now {
                        return true;
                    }
                    let _ = if *to_a {
                        as_b.send_to(d, real_a)
                    } else {
                        as_a.send_to(d, real_b)
                    };
                    false
                });
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        until("a path", || {
            [&a, &b]
                .iter()
                .all(|t| t.view().status == Status::Connected)
        });
        assert!(a.view().ping_ms.unwrap() >= 40);

        let server = TcpListener::bind(("127.0.0.1", pa)).unwrap();
        let data: Vec<u8> = (0..600_000u32).map(|i| (i ^ (i >> 7)) as u8).collect();
        let want = data.clone();
        let give = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            // busy for longer than a dead line is waited for
            std::thread::sleep(GONE + Duration::from_secs(1));
            s.write_all(&data).unwrap();
        });
        let mut got = Vec::new();
        let start = Instant::now();
        let mut s = TcpStream::connect(b.remote()).unwrap();
        s.read_to_end(&mut got).unwrap();
        assert!(got == want, "{} bytes", got.len());
        println!("600 KB in {:?}", start.elapsed());
        give.join().unwrap();

        // the game's own datagrams: late and thinned out, never wrong
        gb.set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        for i in 0..200u8 {
            ga.send_to(&[i; 60], a.remote()).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let (mut buf, mut n) = ([0u8; 100], 0);
        while let Ok((len, _)) = gb.recv_from(&mut buf) {
            assert!(len == 60 && buf[..60].iter().all(|b| *b == buf[0]));
            n += 1;
        }
        assert!((150..=200).contains(&n), "{n} of 200");
        b.seat(true);
        a.seat(true);
        until("both seats", || a.view().begin && b.view().begin);
        stop.store(true, Ordering::Relaxed);
        router.join().unwrap();
        // and when the line dies, both notice
        until("the loss", || {
            [&a, &b].iter().all(|t| t.view().status == Status::Lost)
        });
    }
}
