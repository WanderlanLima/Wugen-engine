//! An MP4 the owner chose, made into a [`crate::Clip`].

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, bail, ensure};
use openh264::OpenH264API;
use openh264::decoder::{Decoder, DecoderConfig, Flush};
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType,
};
use openh264::formats::{YUVBuffer, YUVSource};
use re_mp4::{Mp4, StsdBoxContent, Track, TrackKind};

use crate::{LONGEST, MAX, clip};

/// Bits per second of a clip of [`MAX`]: 7 MB for 30 seconds. A long one
/// gets fewer, so that no clip is much bigger than [`WHOLE`].
const BITS: f64 = 1_800_000.0;
const WHOLE: f64 = 36.0 * 8e6;
const FASTEST: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    /// As it is seen, turned.
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
}

/// The stretch wanted, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    pub from: f64,
    pub len: f64,
}

struct Source {
    file: BufReader<File>,
    mp4: Mp4,
    track: u32,
    /// Quarter turns to the right that make it upright.
    turn: u8,
}

impl Source {
    fn open(path: &Path) -> anyhow::Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut file = BufReader::new(file);
        let mp4 = Mp4::read(&mut file, size).context("not an MP4")?;
        let all = mp4.tracks();
        let t = all.values().find(|t| t.kind == Some(TrackKind::Video));
        let t = t.context("no video in it")?;
        let trak = t.trak(&mp4);
        ensure!(
            matches!(trak.mdia.minf.stbl.stsd.contents, StsdBoxContent::Avc1(_)),
            "codec {}",
            t.codec_string(&mp4).unwrap_or_else(|| "unknown".into())
        );
        ensure!(
            t.width >= 16 && t.height >= 16 && t.timescale > 0 && !t.samples.is_empty(),
            "an empty video"
        );
        let m = &trak.tkhd.matrix;
        let turn = match (m.a.signum(), m.b.signum()) {
            (0, 1) => 1,
            (-1, 0) => 2,
            (0, -1) => 3,
            _ => 0,
        };
        let track = t.track_id;
        Ok(Self {
            file,
            track,
            turn,
            mp4,
        })
    }

    fn track(&self) -> &Track {
        &self.mp4.tracks()[&self.track]
    }

    fn info(&self) -> Info {
        let t = self.track();
        let (w, h) = (u32::from(t.width), u32::from(t.height));
        let (width, height) = if self.turn % 2 == 1 { (h, w) } else { (w, h) };
        let end = t
            .samples
            .iter()
            .map(|s| s.composition_timestamp + s.duration as i64);
        Info {
            width,
            height,
            seconds: end.max().unwrap_or(0) as f64 / t.timescale as f64,
        }
    }

    fn sample(&mut self, i: usize) -> anyhow::Result<Vec<u8>> {
        let s = self.track().samples[i];
        ensure!(s.size <= 32 << 20, "a frame of {} bytes", s.size);
        self.file.seek(SeekFrom::Start(s.offset))?;
        let mut out = vec![0; s.size as usize];
        self.file.read_exact(&mut out)?;
        Ok(out)
    }
}

pub fn probe(path: &Path) -> anyhow::Result<Info> {
    Ok(Source::open(path)?.info())
}

/// The stream's own headers, and how many bytes say a unit's length.
fn headers(avcc: &[u8]) -> anyhow::Result<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let get = |i: usize| avcc.get(i).copied().context("bad H.264 headers");
    let size = usize::from(get(4)? & 3) + 1;
    let mut at = 6;
    let mut count = usize::from(get(5)? & 31);
    for list in 0..2 {
        for _ in 0..count {
            let len = usize::from(get(at)?) << 8 | usize::from(get(at + 1)?);
            let unit = avcc
                .get(at + 2..at + 2 + len)
                .context("bad H.264 headers")?;
            out.extend([0, 0, 0, 1]);
            out.extend(unit);
            at += 2 + len;
        }
        if list == 0 {
            count = usize::from(get(at)?);
            at += 1;
        }
    }
    Ok((out, size))
}

/// Units that say their length, as units after a start code.
fn annex_b(sample: &[u8], size: usize, out: &mut Vec<u8>) -> anyhow::Result<()> {
    let mut rest = sample;
    while rest.len() > size {
        let len = rest[..size].iter().fold(0, |n, b| n << 8 | usize::from(*b));
        let unit = rest.get(size..size + len).context("a broken frame")?;
        out.extend([0, 0, 0, 1]);
        out.extend(unit);
        rest = &rest[size + len..];
    }
    Ok(())
}

/// One plane made smaller and turned upright: each byte is the average of
/// what it covers.
struct Scale {
    out: [usize; 2],
    turn: u8,
    xs: Vec<(usize, usize)>,
    ys: Vec<(usize, usize)>,
}

impl Scale {
    fn new(from: [usize; 2], out: [usize; 2], turn: u8) -> Self {
        // (sizes before the turn)
        let lying = if turn % 2 == 1 { [out[1], out[0]] } else { out };
        let spans = |n: usize, of: usize| {
            let at = |i: usize| i * of / n;
            (0..n).map(|i| (at(i), at(i + 1).max(at(i) + 1))).collect()
        };
        Self {
            out,
            turn,
            xs: spans(lying[0], from[0]),
            ys: spans(lying[1], from[1]),
        }
    }

    fn run(&self, px: &[u8], stride: usize, out: &mut [u8]) {
        let (w, h) = (self.xs.len(), self.ys.len());
        let mut sums = vec![0u32; w];
        for (y, &(y0, y1)) in self.ys.iter().enumerate() {
            sums.fill(0);
            for row in y0..y1 {
                let row = &px[row * stride..];
                for (sum, &(x0, x1)) in sums.iter_mut().zip(&self.xs) {
                    *sum += row[x0..x1].iter().map(|v| u32::from(*v)).sum::<u32>();
                }
            }
            for (x, (sum, &(x0, x1))) in sums.iter().zip(&self.xs).enumerate() {
                let n = ((x1 - x0) * (y1 - y0)) as u32;
                let (ox, oy) = match self.turn {
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    3 => (y, w - 1 - x),
                    _ => (x, y),
                };
                out[oy * self.out[0] + ox] = ((sum + n / 2) / n) as u8;
            }
        }
    }
}

/// The size a clip of `w` by `h` gets: inside [`MAX`] (standing or lying),
/// never bigger than it was.
fn fitted(w: u32, h: u32) -> [usize; 2] {
    let k = (f64::from(MAX[0]) / f64::from(w))
        .min(f64::from(MAX[1]) / f64::from(h))
        .min(1.0);
    [w, h].map(|v| ((f64::from(v) * k / 2.0).round() as usize * 2).max(16))
}

/// A small silent clip of `take`. `told` hears how far it is (0..1) and
/// answers whether to go on.
pub fn shrink(
    path: &Path,
    take: Take,
    told: &mut dyn FnMut(f32) -> bool,
) -> anyhow::Result<Vec<u8>> {
    let src = Source::open(path)?;
    let info = src.info();
    let from = take.from.clamp(0.0, (info.seconds - 0.5).max(0.0));
    let len = take
        .len
        .clamp(0.5, f64::from(LONGEST))
        .min(info.seconds - from);
    let t = src.track();
    let scale = t.timescale as f64;
    let at = |s: &re_mp4::Sample| s.composition_timestamp as f64 / scale;
    let found = t.samples.len() as f64 / info.seconds.max(0.001);
    // (phones film at 60 and more, or at whatever the light allows)
    let rate = if found > FASTEST + 0.5 {
        FASTEST
    } else {
        found.max(5.0)
    };
    let start = t
        .samples
        .iter()
        .rposition(|s| s.is_sync && at(s) <= from + 0.001);
    let start = start.unwrap_or(0);
    // decoded in the file's order, shown by the time each has
    let last = t.samples.iter().rposition(|s| at(s) < from + len);
    let last = last.context("nothing there")?.max(start);
    let mut times: Vec<f64> = t.samples[start..=last].iter().map(at).collect();
    times.sort_by(f64::total_cmp);
    let sync: Vec<bool> = t.samples[start..=last].iter().map(|s| s.is_sync).collect();
    let avcc = t.raw_codec_config(&src.mp4).context("no H.264 headers")?;
    let (head, unit) = headers(&avcc)?;

    let size = fitted(info.width, info.height);
    let hd = info.width.min(info.height) >= 720;
    let share = (size[0] * size[1]) as f64 / f64::from(MAX[0] * MAX[1]);
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(
            (BITS.min(WHOLE / len) * share.max(0.25)) as u32,
        ))
        .max_frame_rate(FrameRate::from_hz(rate as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .usage_type(UsageType::CameraVideoRealTime)
        .complexity(Complexity::High)
        .intra_frame_period(IntraFramePeriod::from_num_frames((rate * 5.0) as u32))
        .scene_change_detect(true)
        .skip_frames(false);
    let mut enc = Encoder::with_api_config(OpenH264API::from_source(), config)?;
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    let mut dec = Decoder::with_api_config(OpenH264API::from_source(), config)?;

    let total = (len * rate).floor().max(1.0) as usize;
    let mut out: Vec<(bool, Vec<u8>)> = Vec::with_capacity(total);
    let mut shown = 0;
    let mut scales: Option<([usize; 2], Scale, Scale)> = None;
    let half = [size[0] / 2, size[1] / 2];
    let mut frame = vec![0u8; size[0] * size[1] * 3 / 2];
    let mut each = |yuv: &openh264::decoder::DecodedYUV<'_>,
                    out: &mut Vec<(bool, Vec<u8>)>|
     -> anyhow::Result<()> {
        // it stays on until the next one's time
        let until = times.get(shown + 1).copied().unwrap_or(f64::MAX);
        shown += 1;
        let next = |out: &Vec<_>| from + (out.len() as f64 + 0.5) / rate;
        if out.len() >= total || next(out) >= until {
            return Ok(());
        }
        let (w, h) = yuv.dimensions();
        if scales.as_ref().is_none_or(|s| s.0 != [w, h]) {
            scales = Some((
                [w, h],
                Scale::new([w, h], size, src.turn),
                Scale::new([w / 2, h / 2], half, src.turn),
            ));
        }
        let Some((_, luma, chroma)) = &scales else {
            bail!("no size");
        };
        let (sy, su, sv) = yuv.strides();
        let (y, uv) = frame.split_at_mut(size[0] * size[1]);
        let (u, v) = uv.split_at_mut(half[0] * half[1]);
        luma.run(yuv.y(), sy, y);
        chroma.run(yuv.u(), su, u);
        chroma.run(yuv.v(), sv, v);
        let small = YUVBuffer::from_vec(frame.clone(), size[0], size[1]);
        while out.len() < total && next(out) < until {
            let ms = (out.len() as f64 * 1000.0 / rate) as u64;
            let bits = enc.encode_at(&small, openh264::Timestamp::from_millis(ms))?;
            let key = matches!(bits.frame_type(), FrameType::IDR);
            let bytes = bits.to_vec();
            ensure!(!bytes.is_empty(), "the encoder left a frame out");
            out.push((key, bytes));
        }
        Ok(())
    };
    let mut bad = 0;
    let mut samples = Source::open(path)?;
    for (i, is_sync) in sync.iter().enumerate() {
        let mut bytes = if *is_sync { head.clone() } else { Vec::new() };
        annex_b(&samples.sample(start + i)?, unit, &mut bytes)?;
        match dec.decode(&bytes) {
            Ok(Some(yuv)) => each(&yuv, &mut out)?,
            Ok(None) => {}
            // (one broken frame shows for a moment; a file of them is no use)
            Err(e) => {
                bad += 1;
                ensure!(bad < 30, "H.264: {e}");
            }
        }
        if !told((out.len() as f32 / total as f32).min(1.0)) {
            bail!("stopped");
        }
    }
    for yuv in dec.flush_remaining()? {
        each(&yuv, &mut out)?;
    }
    ensure!(!out.is_empty(), "no frame came out");
    Ok(clip::write(
        [size[0] as u32, size[1] as u32],
        (rate * 1000.0).round() as u32,
        hd,
        &out,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_fits_and_is_even() {
        assert_eq!(fitted(1920, 1080), [960, 540]);
        assert_eq!(fitted(1080, 1920), [304, 540]);
        assert_eq!(fitted(640, 360), [640, 360]);
        assert_eq!(fitted(2400, 1080), [960, 432]);
    }

    #[test]
    fn planes_are_averaged_and_turned() {
        // 4x2, twice as wide as what comes out
        let px = [0, 2, 10, 12, 4, 6, 20, 22];
        let mut out = [0; 2];
        Scale::new([4, 2], [2, 1], 0).run(&px, 4, &mut out);
        assert_eq!(out, [3, 16]);
        Scale::new([4, 2], [1, 2], 1).run(&px, 4, &mut out);
        assert_eq!(out, [3, 16], "to the right: the left end is on top");
        Scale::new([4, 2], [1, 2], 3).run(&px, 4, &mut out);
        assert_eq!(out, [16, 3]);
        Scale::new([4, 2], [2, 1], 2).run(&px, 4, &mut out);
        assert_eq!(out, [16, 3]);
    }

    #[test]
    fn lengths_become_start_codes() {
        let mut out = Vec::new();
        annex_b(&[0, 2, 7, 8, 0, 1, 9], 2, &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 1, 7, 8, 0, 0, 0, 1, 9]);
        assert!(annex_b(&[0, 9, 1], 2, &mut out).is_err());
        let avcc = [1, 100, 0, 31, 0xff, 0xe1, 0, 2, 0x67, 1, 1, 0, 1, 0x68];
        let (head, size) = headers(&avcc).unwrap();
        assert_eq!((head.len(), size), (11, 4));
        assert!(headers(&avcc[..9]).is_err());
    }
}
