//! The frames of the players' cards: one folder each in `motif/cards/`, named
//! as a server keeps it (`a-z 0-9 _`, at most 24), with a `frame.webp` (or
//! `.png`). A new folder is a new frame; its README tells how to draw one.
//!
//! One picture does for all the divisions: its grey is the metal of the
//! player's, its steel blue the metal that goes with it, any other colour
//! stays. A `silver.webp` beside it (`tin` `bronze` ... `legend`) is that
//! division's own, shown as it is.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::playercard::FRAMES;
use crate::uiscreen::MemImage;

/// Twice a card's size in the pages: what the fighter's pictures get too.
const SIZE: [u32; 2] = [500, 832];
/// In the row a player chooses from.
const SMALL: [u32; 2] = [120, 200];

type Ramp = [[f32; 3]; 3];

/// Dark, middle and light of a division's metal and of the one beside it.
struct Metal {
    rank: &'static str,
    own: Ramp,
    other: Ramp,
}

const fn metal(rank: &'static str, own: [u32; 3], other: [u32; 3]) -> Metal {
    const fn rgb(c: u32) -> [f32; 3] {
        [
            ((c >> 16) & 255) as f32,
            ((c >> 8) & 255) as f32,
            (c & 255) as f32,
        ]
    }
    const fn ramp(c: [u32; 3]) -> Ramp {
        [rgb(c[0]), rgb(c[1]), rgb(c[2])]
    }
    Metal {
        rank,
        own: ramp(own),
        other: ramp(other),
    }
}

/// The lowest division first.
const METALS: [Metal; 7] = [
    metal(
        "TIN",
        [0x17150f, 0x5b564a, 0xa8a08c],
        [0x2a1a10, 0x7a5236, 0xc79a72],
    ),
    metal(
        "BRONZE",
        [0x260e04, 0xa05a28, 0xffc890],
        [0x15181c, 0x6e7680, 0xd8dee6],
    ),
    metal(
        "SILVER",
        [0x14171f, 0x8d97a8, 0xffffff],
        [0x3a2405, 0xcf9532, 0xfff0b4],
    ),
    metal(
        "GOLD",
        [0x3c2002, 0xdc9a26, 0xfff6c4],
        [0x30060c, 0xc22a34, 0xff9c94],
    ),
    metal(
        "PLATINUM",
        [0x0a2228, 0x57b4b4, 0xf0ffff],
        [0x191c26, 0x98a2b4, 0xffffff],
    ),
    metal(
        "DIAMOND",
        [0x0a1248, 0x4684ff, 0xeefaff],
        [0x06303c, 0x28c4e8, 0xdcffff],
    ),
    metal(
        "LEGEND",
        [0x2c0634, 0xd8389c, 0xffe0f4],
        [0x402404, 0xf0a820, 0xfff8cc],
    ),
];

/// `rank` as one of the divisions (the lowest, when this game has none so).
pub fn division(rank: &str) -> &'static str {
    METALS
        .iter()
        .find(|m| m.rank == rank)
        .map_or(METALS[0].rank, |m| m.rank)
}

static DIR: OnceLock<PathBuf> = OnceLock::new();
static ALL: OnceLock<Vec<&'static str>> = OnceLock::new();

/// Where the frames are, from the launch on.
pub fn start(assets: &Path) {
    let _ = DIR.set(assets.join("motif").join("cards"));
}

fn dir() -> &'static Path {
    DIR.get_or_init(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../motif/cards"))
}

/// The game's own frames, then the ones that came later, by name.
pub fn all() -> &'static [&'static str] {
    ALL.get_or_init(|| {
        let mut all = FRAMES.to_vec();
        all.extend(found(dir()).into_iter().map(|n| &*n.leak()));
        all
    })
}

/// The frames in `dir` that [`FRAMES`] does not name.
fn found(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| picture(&e.path(), "frame").is_some())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| {
            let fits = n.len() <= 24
                && n.bytes()
                    .all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_'));
            if !fits {
                log::warn!("card frame {n}: a name is a-z 0-9 _, at most 24");
            }
            fits && !FRAMES.contains(&n.as_str())
        })
        .collect();
    out.sort();
    out
}

fn picture(frame: &Path, name: &str) -> Option<PathBuf> {
    let of = |ext: &str| frame.join(format!("{name}.{ext}"));
    [of("webp"), of("png")].into_iter().find(|p| p.is_file())
}

/// The key a page draws frame `name` with, for a player of `rank`.
pub fn key(rank: &str, name: &str) -> String {
    format!("card:{}:{name}", division(rank))
}

/// ... and a picture of the theme in the metal of `rank`.
pub fn dyed(rank: &str, file: &str) -> String {
    format!("tier:{}:{file}", division(rank))
}

/// The picture of `spec`: `<division>:<frame>`, with `:s` for the small one.
pub fn load(spec: &str) -> anyhow::Result<MemImage> {
    let mut it = spec.split(':');
    let (rank, name) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let size = if it.next().is_some() { SMALL } else { SIZE };
    let name = all().iter().find(|n| **n == name).unwrap_or(&FRAMES[0]);
    let home = dir().join(name);
    let own = picture(&home, &rank.to_ascii_lowercase());
    let file = own
        .clone()
        .or_else(|| picture(&home, "frame"))
        .ok_or_else(|| anyhow::anyhow!("no frame.webp in {}", home.display()))?;
    let mut img = crate::uiscreen::load_image(&file)?;
    if [img.0, img.1] != size {
        img = crate::cardart::cut(&img, [0.0, 0.0, 1.0, 1.0], size);
    }
    if own.is_none() {
        dye(&mut img.2, rank);
    }
    Ok(img)
}

/// Is there time for one more small one in this frame of the page? They come
/// one after the other: all at once, the page would stand still.
pub fn may_load(spec: &str) -> bool {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !spec.ends_with(":s") {
        return true;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < Duration::from_millis(12)) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

/// The metals of `rank` over the grey and the steel blue of `rgba`.
pub fn dye(rgba: &mut [u8], rank: &str) {
    let m = METALS.iter().find(|m| m.rank == rank).unwrap_or(&METALS[0]);
    let table = |r: &Ramp| -> Vec<[f32; 3]> {
        (0..256)
            .map(|v| {
                let v = v as f32 / 255.0 * 2.0;
                let (a, b, k) = if v < 1.0 {
                    (r[0], r[1], v)
                } else {
                    (r[1], r[2], v - 1.0)
                };
                [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * k)
            })
            .collect()
    };
    let (own, other) = (table(&m.own), table(&m.other));
    for p in rgba.chunks_exact_mut(4).filter(|p| p[3] > 0) {
        let [r, g, b] = [p[0], p[1], p[2]].map(f32::from);
        let top = r.max(g).max(b);
        // neither grey nor steel blue: a colour of the artist's
        let near = 0.1 * top + 4.0;
        if (r - g).abs() > near || r - b > near {
            continue;
        }
        let k = ((b - r) / b.max(1.0) / 0.6).clamp(0.0, 1.0);
        let (x, y) = (own[top as usize], other[top as usize]);
        for c in 0..3 {
            p[c] = (x[c] + (y[c] - x[c]) * k + 0.5) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_is_the_divisions_metal_and_colours_stay() {
        let px = [
            128, 128, 128, 255, 102, 102, 255, 200, 200, 20, 40, 255, 9, 9, 9, 0,
        ];
        let of = |rank: &str| {
            let mut p = px;
            dye(&mut p, rank);
            p
        };
        let (silver, gold) = (of("SILVER"), of("GOLD"));
        assert_eq!(silver[..3], [0x8d, 0x97, 0xa8]);
        assert_ne!(silver[..3], gold[..3]);
        assert_eq!(silver[4..8], [255, 240, 180, 200]);
        for p in [silver, gold] {
            assert_eq!(p[8..], px[8..]);
        }
        assert_eq!(of("CHAMPION"), of("TIN"));
    }

    #[test]
    fn every_frame_of_the_game_is_there() {
        for name in FRAMES {
            let img = load(&format!("SILVER:{name}")).unwrap();
            assert_eq!([img.0, img.1], SIZE, "{name}");
            // the player's picture shows through the middle
            let at = ((SIZE[1] * 2 / 5 * SIZE[0] + SIZE[0] / 2) * 4 + 3) as usize;
            assert_eq!(img.2[at], 0, "{name}");
            assert_eq!(load(&format!("GOLD:{name}:s")).unwrap().1, SMALL[1]);
        }
        assert_eq!(all()[..FRAMES.len()], FRAMES);
        for m in &METALS {
            assert_eq!(division(m.rank), m.rank);
        }
    }

    #[test]
    fn a_folder_is_a_frame() {
        let d = std::env::temp_dir().join(format!("wugen-frames-{}", std::process::id()));
        for (name, file) in [
            ("dragao", "frame.png"),
            ("Com Espaco", "frame.webp"),
            ("vazia", "x.txt"),
            ("gold", "frame.webp"),
            ("ano_2027", "frame.webp"),
        ] {
            std::fs::create_dir_all(d.join(name)).unwrap();
            std::fs::write(d.join(name).join(file), "").unwrap();
        }
        assert_eq!(found(&d), ["ano_2027", "dragao"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
