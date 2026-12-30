//! The picture a player puts in the frame of its card: cut and encoded here,
//! kept by the arena's server, drawn by everybody's game.

use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, ensure};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};

use crate::cardart::{Frame, cut};
use crate::uiscreen::MemImage;

/// Three times the frame's window; a server takes no other.
pub const SIZE: [u32; 2] = [618, 576];
const MAX: usize = 256 * 1024;
/// A picture this long is more than any frame shows of it.
const LONG: u32 = 1440;

/// A picture of the player's, no bigger than it has to be.
pub fn open(path: &Path) -> anyhow::Result<MemImage> {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let img = match ext.to_lowercase().as_str() {
        "png" => crate::kit::read_png_rgba(path)?,
        "webp" => crate::uiscreen::load_image(path)?,
        "jpg" | "jpeg" => jpeg(&std::fs::read(path)?, 8192)?,
        e => anyhow::bail!(".{e} is not .png, .jpg or .webp"),
    };
    ensure!(img.0.min(img.1) >= 32, "too small");
    let long = img.0.max(img.1);
    if long <= LONG {
        return Ok(img);
    }
    let to = |v: u32| (v * LONG).div_ceil(long).max(1);
    Ok(cut(&img, [0.0, 0.0, 1.0, 1.0], [to(img.0), to(img.1)]))
}

/// What the card shows of `img`. What is clear in it gets the dark behind.
pub fn framed(img: &MemImage, frame: &Frame) -> MemImage {
    let mut out = cut(img, frame.part_of([img.0, img.1], SIZE), SIZE);
    solid(&mut out);
    out
}

/// Clear parts get the dark behind them: a JPEG has none.
fn solid(img: &mut MemImage) {
    for p in img.2.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        for (c, under) in p.iter_mut().zip([14, 16, 26, 255]) {
            *c = ((u32::from(*c) * a + under * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
}

fn jpeg_of(img: &MemImage, quality: u8) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality).encode(
        &img.2,
        img.0 as u16,
        img.1 as u16,
        jpeg_encoder::ColorType::Rgba,
    )?;
    Ok(out)
}

/// The whole picture, kept on the device to frame it again.
pub fn whole(img: &MemImage) -> anyhow::Result<Vec<u8>> {
    let mut img = img.clone();
    solid(&mut img);
    jpeg_of(&img, 90)
}

/// `img` as a server keeps it.
pub fn encode(img: &MemImage) -> anyhow::Result<Vec<u8>> {
    for quality in [88, 75, 55, 30] {
        let out = jpeg_of(img, quality)?;
        if out.len() <= MAX {
            return Ok(out);
        }
    }
    anyhow::bail!("the picture does not get small enough")
}

/// Another player's, from a server: nothing but one of [`SIZE`] is decoded.
pub fn decode(bytes: &[u8]) -> anyhow::Result<MemImage> {
    ensure!(bytes.len() <= MAX, "too long");
    let img = jpeg(bytes, SIZE[0] as usize)?;
    ensure!([img.0, img.1] == SIZE, "{}x{}", img.0, img.1);
    Ok(img)
}

fn jpeg(bytes: &[u8], most: usize) -> anyhow::Result<MemImage> {
    let options = DecoderOptions::default()
        .set_max_width(most)
        .set_max_height(most)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut d = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let px = d.decode().map_err(|e| anyhow::anyhow!("jpeg: {e}"))?;
    let (w, h) = d.dimensions().context("jpeg: no size")?;
    ensure!(px.len() == w * h * 4, "jpeg: {} bytes", px.len());
    Ok((w as u32, h as u32, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: u32, h: u32) -> MemImage {
        let px = (0..w * h).flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]
        });
        (w, h, px.collect())
    }

    #[test]
    fn a_picture_goes_and_comes_back() {
        let shown = framed(&photo(900, 1400), &Frame::default());
        let sent = encode(&shown).unwrap();
        assert!(sent.starts_with(&[0xff, 0xd8]) && sent.ends_with(&[0xff, 0xd9]));
        let back = decode(&sent).unwrap();
        assert_eq!([back.0, back.1], SIZE);
        let far = back
            .2
            .iter()
            .zip(&shown.2)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(far.unwrap() < 24, "{far:?}");
    }

    #[test]
    fn nothing_else_from_a_server_is_drawn() {
        let other = encode(&photo(64, 64)).unwrap();
        assert!(decode(&other).is_err());
        assert!(decode(b"").is_err() && decode(&vec![0xff; MAX + 1]).is_err());
        let good = encode(&framed(&photo(618, 576), &Frame::default())).unwrap();
        assert!(decode(&good[..40]).is_err());
    }

    /// The worst there is still fits a server's limit; what is clear is dark.
    #[test]
    fn noise_fits_and_nothing_stays_clear() {
        let mut seed = 7u32;
        let px = (0..SIZE[0] * SIZE[1] * 4).map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        });
        let noise = framed(&(SIZE[0], SIZE[1], px.collect()), &Frame::default());
        assert!(encode(&noise).unwrap().len() <= MAX);
        let clear = framed(&(40, 40, vec![0; 6400]), &Frame::default());
        assert_eq!(clear.2[..4], [14, 16, 26, 255]);
    }
}
