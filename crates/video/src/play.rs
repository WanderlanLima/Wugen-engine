//! Shows a clip again and again. Frames are decoded a few ahead on a thread
//! of their own; it sleeps while nobody looks.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use openh264::OpenH264API;
use openh264::decoder::{DecodedYUV, Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;

use crate::Clip;

const AHEAD: usize = 3;

pub struct Player {
    clip: Arc<Clip>,
    frames: Receiver<Vec<u8>>,
    /// Where it is, in frames since it began.
    at: f64,
    taken: u64,
    dead: bool,
}

impl Player {
    pub fn new(clip: Arc<Clip>) -> Self {
        let (tx, frames) = sync_channel(AHEAD);
        let c = clip.clone();
        let made = std::thread::Builder::new()
            .name("clip".into())
            .spawn(move || {
                if let Err(e) = decode(&c, &tx) {
                    log::warn!("clip: {e:#}");
                }
            });
        Self {
            clip,
            frames,
            at: 0.0,
            taken: 0,
            dead: made.is_err(),
        }
    }

    pub fn size(&self) -> [u32; 2] {
        [self.clip.width, self.clip.height]
    }

    /// `seconds` go by: the frame to show from now on (RGBA), when it is
    /// another. A device that cannot keep up shows fewer, not later ones.
    pub fn go(&mut self, seconds: f64) -> Option<Vec<u8>> {
        if self.dead {
            return None;
        }
        let rate = f64::from(self.clip.rate) / 1000.0;
        self.at += seconds.clamp(0.0, 0.25) * rate;
        let mut got = None;
        while self.taken as f64 <= self.at {
            match self.frames.try_recv() {
                Ok(f) => {
                    got = Some(f);
                    self.taken += 1;
                }
                Err(TryRecvError::Empty) => {
                    // (its time waits for it)
                    self.at = self.taken as f64;
                    break;
                }
                Err(TryRecvError::Disconnected) => {
                    self.dead = true;
                    break;
                }
            }
        }
        got
    }

    /// It was shown to its end at least once.
    pub fn over(&self) -> bool {
        self.dead || self.taken >= self.clip.frames() as u64
    }

    /// Nothing more comes.
    pub fn broken(&self) -> bool {
        self.dead
    }
}

fn decode(clip: &Clip, tx: &SyncSender<Vec<u8>>) -> anyhow::Result<()> {
    let size = [clip.width as usize, clip.height as usize];
    loop {
        // (ours has no frames out of order: each comes out at once)
        let config = DecoderConfig::new().flush_after_decode(Flush::Flush);
        let mut dec = Decoder::with_api_config(OpenH264API::from_source(), config)?;
        let mut any = false;
        for i in 0..clip.frames() {
            let Some(yuv) = dec.decode(clip.frame(i))? else {
                continue;
            };
            let (w, h) = yuv.dimensions();
            anyhow::ensure!([w, h] == size, "a frame of {w}x{h}");
            any = true;
            if tx.send(rgba(&yuv, size, clip.hd)).is_err() {
                return Ok(());
            }
        }
        anyhow::ensure!(any, "no frame in it");
    }
}

/// Video's limited range, to RGBA, in 1/1024.
fn rgba(yuv: &DecodedYUV<'_>, [w, h]: [usize; 2], hd: bool) -> Vec<u8> {
    let [rv, gu, gv, bu] = if hd {
        [1836, 218, 546, 2163]
    } else {
        [1634, 401, 832, 2066]
    };
    let (sy, su, sv) = yuv.strides();
    let mut out = vec![255u8; w * h * 4];
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let ys = &yuv.y()[y * sy..][..w];
        let us = &yuv.u()[y / 2 * su..][..w / 2];
        let vs = &yuv.v()[y / 2 * sv..][..w / 2];
        let pairs = row.chunks_exact_mut(8).zip(ys.chunks_exact(2));
        for ((px, l), (u, v)) in pairs.zip(us.iter().zip(vs)) {
            let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
            let (r, g, b) = (rv * v, -gu * u - gv * v, bu * u);
            for (px, l) in px.chunks_exact_mut(4).zip(l) {
                let l = 1192 * (i32::from(*l) - 16) + 512;
                px[0] = ((l + r) >> 10).clamp(0, 255) as u8;
                px[1] = ((l + g) >> 10).clamp(0, 255) as u8;
                px[2] = ((l + b) >> 10).clamp(0, 255) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::encoder::Encoder;
    use openh264::formats::YUVBuffer;

    /// Ten frames, each brighter than the last.
    fn film() -> Vec<u8> {
        let mut enc = Encoder::new().unwrap();
        let frames: Vec<(bool, Vec<u8>)> = (0..10u8)
            .map(|i| {
                let mut px = vec![128u8; 64 * 32 * 3 / 2];
                px[..64 * 32].fill(20 + i * 20);
                let yuv = YUVBuffer::from_vec(px, 64, 32);
                (i == 0, enc.encode(&yuv).unwrap().to_vec())
            })
            .collect();
        crate::clip::write([64, 32], 30_000, true, &frames)
    }

    #[test]
    fn a_clip_plays_in_order_and_again() {
        let clip = Clip::read(film()).unwrap();
        assert_eq!((clip.frames(), clip.width, clip.height), (10, 64, 32));
        let mut p = Player::new(Arc::new(clip));
        let mut seen = Vec::new();
        for _ in 0..4000 {
            if let Some(px) = p.go(1.0 / 60.0) {
                assert_eq!((px.len(), px[3]), (64 * 32 * 4, 255));
                seen.push(px[0]);
            }
            if seen.len() == 12 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(seen.len(), 12, "{seen:?}");
        assert!(seen[..10].windows(2).all(|w| w[0] < w[1]), "{seen:?}");
        assert!(seen[10] < 30 && p.over() && !p.broken(), "from the start");
    }

    #[test]
    fn a_file_cut_anywhere_is_refused() {
        let whole = film();
        for n in 0..whole.len() {
            assert!(Clip::read(whole[..n].to_vec()).is_err(), "{n}");
        }
        let mut more = whole;
        more.push(0);
        assert!(Clip::read(more).is_err());
    }
}
