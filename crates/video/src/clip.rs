//! The container: what each frame's bytes are, and how fast they go by.
//! `WGV1`, width and height (u16), frames per 1000 seconds (u32), the colours
//! (u8: 1 is BT.709), how many frames (u32); a u32 for each frame, its length
//! with the top bit set where decoding may start; then the frames, H.264 as it
//! goes over a wire (Annex B). Little endian.

use std::ops::Range;

use anyhow::ensure;

const MAGIC: &[u8; 4] = b"WGV1";
const HEAD: usize = 4 + 2 + 2 + 4 + 1 + 4;
const KEY: u32 = 1 << 31;
/// More than any clip of ours has.
const FRAMES: usize = 60 * 120;

pub struct Clip {
    pub width: u32,
    pub height: u32,
    /// Frames in 1000 seconds.
    pub rate: u32,
    pub hd: bool,
    frames: Vec<Range<usize>>,
    data: Vec<u8>,
}

impl Clip {
    /// Every length is checked: the file came from the internet.
    pub fn read(data: Vec<u8>) -> anyhow::Result<Self> {
        ensure!(data.len() > HEAD && data[..4] == *MAGIC, "not a clip");
        let u16_at = |i: usize| u32::from(u16::from_le_bytes([data[i], data[i + 1]]));
        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let (width, height, rate) = (u16_at(4), u16_at(6), u32_at(8));
        let hd = data[12] == 1;
        let n = u32_at(13) as usize;
        let sized = |v: u32| (16..=1280).contains(&v) && v % 2 == 0;
        ensure!(sized(width) && sized(height), "{width}x{height}");
        ensure!((1_000..=60_000).contains(&rate), "rate {rate}");
        ensure!((1..=FRAMES).contains(&n), "{n} frames");
        let mut at = HEAD + 4 * n;
        ensure!(data.len() > at, "cut short");
        ensure!(u32_at(HEAD) & KEY != 0, "nowhere to start");
        let mut frames = Vec::with_capacity(n);
        for i in 0..n {
            let len = (u32_at(HEAD + 4 * i) & !KEY) as usize;
            ensure!(len > 0 && data.len() - at >= len, "frame {i} is cut short");
            frames.push(at..at + len);
            at += len;
        }
        ensure!(at == data.len(), "more than its frames");
        Ok(Self {
            width,
            height,
            rate,
            hd,
            frames,
            data,
        })
    }

    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 * 1000.0 / f64::from(self.rate)
    }

    pub(crate) fn frame(&self, i: usize) -> &[u8] {
        &self.data[self.frames[i].clone()]
    }
}

/// The file of `frames` (`true`: decoding may start there).
pub(crate) fn write(size: [u32; 2], rate: u32, hd: bool, frames: &[(bool, Vec<u8>)]) -> Vec<u8> {
    let body: usize = frames.iter().map(|f| f.1.len()).sum();
    let mut out = Vec::with_capacity(HEAD + 4 * frames.len() + body);
    out.extend(MAGIC);
    out.extend((size[0] as u16).to_le_bytes());
    out.extend((size[1] as u16).to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.push(u8::from(hd));
    out.extend((frames.len() as u32).to_le_bytes());
    for (key, f) in frames {
        out.extend((f.len() as u32 | if *key { KEY } else { 0 }).to_le_bytes());
    }
    for (_, f) in frames {
        out.extend(f);
    }
    out
}
