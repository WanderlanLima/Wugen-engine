//! A reliable byte stream over datagrams, for the files of an invite match
//! ([`crate::invite`]): numbered segments, selective acknowledgements, a
//! congestion window. One stream each way, one connection at a time.
//!
//! Datagram: `conn u16, kind u8`, then `seq u32, bytes` ([`DATA`]; no bytes:
//! the end) or `next u32, room u16, bitmap` ([`ACK`]) or nothing ([`RESET`]).

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

const DATA: u8 = 0;
const ACK: u8 = 1;
const RESET: u8 = 2;

/// Bytes per segment: with every header under any path's MTU.
const SEGMENT: usize = 1100;
/// Bytes waiting to be sent before [`Stream::room`] says no.
const BUFFER: usize = 512 << 10;
/// Segments received and not yet read, at most.
const WINDOW: usize = 768;
const BITMAP: usize = 96;
/// Segments per call of [`Stream::pump`], so bursts fit socket buffers.
const BURST: usize = 48;
/// Segments in flight whatever gets lost: a radio link loses some without
/// being full, and nothing else shares the path while files move.
const MIN_WINDOW: f32 = 24.0;
const MIN_RTO: Duration = Duration::from_millis(200);
const MAX_RTO: Duration = Duration::from_secs(3);
/// A quiet connection says it is still there (a fighter takes a while to
/// unpack before the next one is asked for).
const STILL_HERE: Duration = Duration::from_secs(2);

struct Flying {
    bytes: Vec<u8>,
    sent: Instant,
    again: bool,
}

pub(crate) struct Stream {
    pub(crate) conn: u16,
    // sending
    queue: VecDeque<u8>,
    ending: bool,
    end_sent: bool,
    next: u32,
    flying: BTreeMap<u32, Flying>,
    cwnd: f32,
    threshold: f32,
    peer_room: usize,
    last_loss: Instant,
    srtt: Option<f32>,
    var: f32,
    backoff: u32,
    // receiving
    want: u32,
    early: BTreeMap<u32, Vec<u8>>,
    ready: VecDeque<u8>,
    end_seen: bool,
    ack_due: bool,
    last_sent: Option<Instant>,
    pub(crate) reset: bool,
    pub(crate) last_heard: Instant,
}

impl Stream {
    pub(crate) fn new(conn: u16) -> Self {
        let now = Instant::now();
        Self {
            conn,
            queue: VecDeque::new(),
            ending: false,
            end_sent: false,
            next: 0,
            flying: BTreeMap::new(),
            cwnd: 16.0,
            threshold: f32::MAX,
            peer_room: 64,
            last_loss: now,
            srtt: None,
            var: 0.0,
            backoff: 0,
            want: 0,
            early: BTreeMap::new(),
            ready: VecDeque::new(),
            end_seen: false,
            ack_due: false,
            last_sent: None,
            reset: false,
            last_heard: now,
        }
    }

    /// The connection a datagram belongs to, and whether it can open one
    /// (or deserves an answer).
    pub(crate) fn peek(d: &[u8]) -> Option<(u16, bool)> {
        let conn = u16::from_be_bytes(d.get(..2)?.try_into().ok()?);
        Some((conn, *d.get(2)? != RESET))
    }

    pub(crate) fn reset_for(conn: u16) -> Vec<u8> {
        let mut out = conn.to_be_bytes().to_vec();
        out.push(RESET);
        out
    }

    /// Bytes [`Self::write`] takes now.
    pub(crate) fn room(&self) -> usize {
        BUFFER.saturating_sub(self.queue.len())
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        self.queue.extend(bytes);
    }

    /// Nothing more to write.
    pub(crate) fn end(&mut self) {
        self.ending = true;
    }

    /// What arrived, in order.
    pub(crate) fn readable(&mut self) -> &mut VecDeque<u8> {
        &mut self.ready
    }

    /// The other side ended and everything it sent was read.
    pub(crate) fn drained(&self) -> bool {
        self.end_seen && self.ready.is_empty()
    }

    /// Both directions are over and acknowledged.
    pub(crate) fn over(&self) -> bool {
        (self.reset && self.ready.is_empty())
            || (self.drained() && self.end_sent && self.flying.is_empty())
    }

    fn rto(&self) -> Duration {
        let ms = self.srtt.map_or(600.0, |s| s + 4.0 * self.var);
        let ms = ms * (1u32 << self.backoff.min(4)) as f32;
        Duration::from_millis(ms as u64).clamp(MIN_RTO, MAX_RTO)
    }

    pub(crate) fn receive(&mut self, d: &[u8]) {
        let Some((&kind, body)) = d.get(2..).and_then(|d| d.split_first()) else {
            return;
        };
        self.last_heard = Instant::now();
        match kind {
            DATA => {
                let Some((seq, bytes)) = body.split_first_chunk::<4>() else {
                    return;
                };
                let seq = u32::from_be_bytes(*seq);
                self.ack_due = true;
                if seq < self.want || seq >= self.want + WINDOW as u32 {
                    return;
                }
                self.early.insert(seq, bytes.to_vec());
                // (a full reader holds the rest back: see `room` in the ACK)
                while let Some(b) = self.early.remove(&self.want) {
                    self.want += 1;
                    self.end_seen |= b.is_empty();
                    self.ready.extend(b);
                }
            }
            ACK => self.on_ack(body),
            RESET => self.reset = true,
            _ => {}
        }
    }

    fn on_ack(&mut self, body: &[u8]) {
        let (Some(next), Some(room)) = (
            body.get(..4).and_then(|b| b.try_into().ok()),
            body.get(4..6).and_then(|b| b.try_into().ok()),
        ) else {
            return;
        };
        let next = u32::from_be_bytes(next);
        self.peer_room = usize::from(u16::from_be_bytes(room));
        let now = Instant::now();
        let bits = &body[6..];
        let has = |seq: u32| {
            seq < next || {
                let i = (seq - next) as usize;
                bits.get(i / 8).is_some_and(|b| b & (1 << (i % 8)) != 0)
            }
        };
        let done: Vec<u32> = self.flying.keys().copied().filter(|s| has(*s)).collect();
        let Some(&top) = done.last() else { return };
        self.backoff = 0;
        for s in done {
            let Some(f) = self.flying.remove(&s) else {
                continue;
            };
            if !f.again {
                let ms = now.duration_since(f.sent).as_secs_f32() * 1000.0;
                match self.srtt {
                    None => (self.srtt, self.var) = (Some(ms), ms / 2.0),
                    Some(r) => {
                        self.var += ((ms - r).abs() - self.var) / 4.0;
                        self.srtt = Some(r + (ms - r) / 8.0);
                    }
                }
            }
            if self.cwnd < self.threshold {
                self.cwnd += 1.0;
            } else {
                self.cwnd += 1.0 / self.cwnd;
            }
        }
        self.cwnd = self.cwnd.min(WINDOW as f32);
        // three later ones arrived: it is lost
        let grace = Duration::from_millis(self.srtt.unwrap_or(100.0) as u64 / 4 + 1);
        let lost: Vec<u32> = self
            .flying
            .iter()
            .filter(|(s, f)| **s + 3 <= top && now.duration_since(f.sent) > grace)
            .map(|(s, _)| *s)
            .collect();
        let rto = self.rto();
        for s in &lost {
            if let Some(f) = self.flying.get_mut(s) {
                // (sent again by the next pump, whatever the window)
                if !f.again || now.duration_since(f.sent) > rto {
                    f.sent = now - MAX_RTO * 2;
                    self.shrink(now, 0.8);
                }
            }
        }
    }

    /// Slower, once per round trip.
    fn shrink(&mut self, now: Instant, by: f32) {
        let trip = Duration::from_millis(self.srtt.unwrap_or(100.0) as u64);
        if now.duration_since(self.last_loss) > trip {
            self.last_loss = now;
            self.cwnd = (self.cwnd * by).max(MIN_WINDOW);
            self.threshold = self.cwnd;
        }
    }

    fn data(&self, seq: u32, bytes: &[u8]) -> Vec<u8> {
        let mut out = self.conn.to_be_bytes().to_vec();
        out.push(DATA);
        out.extend(seq.to_be_bytes());
        out.extend(bytes);
        out
    }

    /// The datagrams to send now.
    pub(crate) fn pump(&mut self) -> Vec<Vec<u8>> {
        let now = Instant::now();
        let mut out = Vec::new();
        let rto = self.rto();
        let mut late = false;
        let due: Vec<u32> = self
            .flying
            .iter()
            .filter(|(_, f)| now.duration_since(f.sent) >= rto)
            .map(|(s, _)| *s)
            .take(BURST)
            .collect();
        for s in due {
            let Some(f) = self.flying.get_mut(&s) else {
                continue;
            };
            late |= now.duration_since(f.sent) < MAX_RTO * 2;
            (f.sent, f.again) = (now, true);
            let bytes = f.bytes.clone();
            out.push(self.data(s, &bytes));
        }
        if late {
            self.backoff += 1;
            self.shrink(now, 0.5);
        }
        let window = (self.cwnd as usize).min(self.peer_room.max(1));
        while self.flying.len() < window && out.len() < BURST {
            let n = self.queue.len().min(SEGMENT);
            if n == 0 && (!self.ending || self.end_sent) {
                break;
            }
            self.end_sent |= n == 0;
            let bytes: Vec<u8> = self.queue.drain(..n).collect();
            out.push(self.data(self.next, &bytes));
            self.flying.insert(
                self.next,
                Flying {
                    bytes,
                    sent: now,
                    again: false,
                },
            );
            self.next += 1;
        }
        self.ack_due |= self
            .last_sent
            .is_none_or(|t| now.duration_since(t) >= STILL_HERE);
        if std::mem::take(&mut self.ack_due) {
            let mut d = self.conn.to_be_bytes().to_vec();
            d.push(ACK);
            d.extend(self.want.to_be_bytes());
            let held = self.ready.len() / SEGMENT + self.early.len();
            d.extend((WINDOW.saturating_sub(held) as u16).to_be_bytes());
            let mut bits = [0u8; BITMAP];
            for s in self.early.keys() {
                let i = (s - self.want) as usize;
                if let Some(b) = bits.get_mut(i / 8) {
                    *b |= 1 << (i % 8);
                }
            }
            let used = bits.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
            d.extend(&bits[..used]);
            out.push(d);
        }
        if !out.is_empty() {
            self.last_sent = Some(now);
        }
        out
    }

    /// The reader made room: say so (a sender may be waiting for it).
    pub(crate) fn taken(&mut self) {
        self.ack_due = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes cross a line that loses, doubles, delays and reorders.
    #[test]
    fn everything_arrives_in_order_over_a_bad_line() {
        for (loss, delay) in [(0u32, 0u64), (10, 5), (30, 15)] {
            let (mut a, mut b) = (Stream::new(1), Stream::new(1));
            let mut rng = 12345u32;
            let mut roll = |n: u32| {
                rng = rng.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (rng >> 16) % n
            };
            let size = if loss == 0 { 4_000_000 } else { 400_000 };
            let data: Vec<u8> = (0..size).map(|i: u32| (i * 7 + i / 251) as u8).collect();
            let (mut sent, mut got) = (0, Vec::new());
            let mut line: Vec<(Instant, bool, Vec<u8>)> = Vec::new();
            let start = Instant::now();
            while !(a.over() && b.over()) {
                assert!(start.elapsed() < Duration::from_secs(30), "{loss}%: stuck");
                let n = a.room().min(data.len() - sent);
                a.write(&data[sent..sent + n]);
                sent += n;
                if sent == data.len() {
                    a.end();
                }
                if !b.readable().is_empty() {
                    got.extend(b.readable().drain(..));
                    b.taken();
                }
                if b.drained() {
                    b.end();
                }
                let now = Instant::now();
                for (to_b, side) in [(true, &mut a), (false, &mut b)] {
                    for d in side.pump() {
                        let copies = if roll(100) < loss {
                            0
                        } else {
                            1 + u32::from(roll(100) < 2)
                        };
                        for _ in 0..copies {
                            let ms = delay + u64::from(roll(5)) * u64::from(delay > 0);
                            line.push((now + Duration::from_millis(ms), to_b, d.clone()));
                        }
                    }
                }
                let (due, rest) = line.into_iter().partition(|l| l.0 <= now);
                line = rest;
                let due: Vec<_> = due;
                for (_, to_b, d) in due {
                    if to_b { b.receive(&d) } else { a.receive(&d) }
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            assert!(got == data, "{loss}%: {} of {}", got.len(), data.len());
        }
    }
}
