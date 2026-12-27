//! The pictures the project's owner gives fighters for the menus (IMAGEM in
//! the Modo Adm): framed there, sent beside the panel ([`crate::panel`]) and
//! named in it by their SHA-256, so the signature covers them too.
//!
//! One picture of [`SIZE`] stands for all of a fighter's: the big one of the
//! CHARACTER SELECT and the VS screen, its card, its small faces. The files
//! end in `@2x`: the theme draws those smooth.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::Context;
use rugen_content::{Library, Manifest, PortraitInfo};
use serde::{Deserialize, Serialize};

use crate::uiscreen::MemImage;

/// What goes to the players.
pub const SIZE: [u32; 2] = [540, 720];
/// Smaller ones made of it here: a card's, and the faces beside a name.
const CARD: [u32; 2] = [240, 320];
const FACE: [u32; 2] = [96, 128];
/// A picture this long is more than any frame shows of it.
const LONG: u32 = 1440;
const MAX: u64 = 4 << 20;
/// How each is called on GitHub: the converter leaves it alone.
const NAME: &str = "cartao-";
const RELEASES: &str = "https://github.com/WanderlanLima/Wugen-conteudo/releases/download";

/// A fighter's picture, as the panel names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Art {
    pub sha256: String,
    /// The release it is on (empty: not sent yet).
    pub tag: String,
}

impl Art {
    /// Nothing else than a hash and a release's name becomes a path.
    fn sane(&self) -> bool {
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        self.sha256.len() == 64
            && self.sha256.chars().all(hex)
            && self
                .tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    }

    /// Its name on GitHub.
    pub fn file(&self) -> String {
        format!("{NAME}{}.webp", self.sha256.get(..16).unwrap_or_default())
    }
}

/// A file of these.
pub fn is_art(name: &str) -> bool {
    name.starts_with(NAME) && name.ends_with(".webp")
}

/// A picture that is on this device.
pub struct Local {
    pub full: PathBuf,
    card: PathBuf,
    face: PathBuf,
}

static DIR: OnceLock<PathBuf> = OnceLock::new();

fn home(lib: &Library) -> &'static Path {
    DIR.get_or_init(|| lib.cache_dir().join("cartoes"))
}

/// Where the pictures are, from the launch on.
pub fn start(lib: &Library) {
    home(lib);
}

fn paths(dir: &Path, a: &Art) -> Local {
    let of = |what: &str| dir.join(format!("{}{what}@2x.webp", &a.sha256[..16]));
    Local {
        full: of(""),
        card: of("-c"),
        face: of("-r"),
    }
}

/// `a` on this device. The full one is written last: it is there, all are.
pub fn local(a: &Art) -> Option<Local> {
    let dir = DIR.get().filter(|_| a.sane())?;
    Some(paths(dir, a)).filter(|l| l.full.is_file())
}

/// The picture takes the place of what the fighter brings.
pub fn dress(a: &Art, m: &mut Manifest) {
    let Some(l) = local(a) else { return };
    let of = |p: &Path, s: [u32; 2]| {
        Some(PortraitInfo {
            // (a whole path: joined to the fighter's folder it stays itself)
            file: p.display().to_string(),
            width: s[0],
            height: s[1],
            axis: [s[0] as i32 / 2, s[1] as i32],
        })
    };
    m.art = Some(l.full.display().to_string());
    m.portrait_big = of(&l.card, CARD);
    m.portrait_small = of(&l.face, FACE);
}

/// The card of a fighter the panel in force has a picture for.
pub fn card(id: &str) -> Option<PathBuf> {
    let p = crate::panel::get();
    Some(local(p.fighter(id)?.art.as_ref()?)?.card)
}

/// The same, as big as it is.
pub fn full(id: &str) -> Option<PathBuf> {
    let p = crate::panel::get();
    Some(local(p.fighter(id)?.art.as_ref()?)?.full)
}

/// `a` as a card shows it (the draft of the Modo Adm).
pub fn card_of(a: &Art) -> Option<PathBuf> {
    Some(local(a)?.card)
}

/// Bring what the panel in force names and is not here. From a thread that
/// can wait.
pub fn fetch(lib: &Library) {
    let dir = home(lib);
    let panel = crate::panel::get();
    let base = match std::env::var("WUGEN_PANEL") {
        Ok(u) => u.rsplit_once('/').map(|x| x.0.to_string()),
        Err(_) => None,
    };
    let mut news = false;
    for (id, f) in &panel.fighters {
        let Some(a) = f.art.as_ref().filter(|a| a.sane() && local(a).is_none()) else {
            continue;
        };
        let url = match &base {
            Some(b) => format!("{b}/{}", a.file()),
            None => format!("{RELEASES}/{}/{}", a.tag, a.file()),
        };
        match bring(dir, a, &url) {
            Ok(()) => news = true,
            Err(e) => log::warn!("the picture of {id}: {e:#}"),
        }
    }
    if news {
        crate::prepare::catalog_moved();
    }
    // (the owner's device keeps them all: an older panel may come back)
    if crate::owner::signing(lib).is_none() {
        prune(dir, &panel);
    }
}

fn bring(dir: &Path, a: &Art, url: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let part = dir.join("cartao.part");
    let sha = rugen_update::net::download(url, &part, MAX, &mut |_, _| {})?;
    let bytes = std::fs::read(&part);
    let _ = std::fs::remove_file(&part);
    anyhow::ensure!(sha == a.sha256, "not the picture the panel names");
    write(dir, a, &bytes?)
}

/// The three files of a picture.
fn write(dir: &Path, a: &Art, bytes: &[u8]) -> anyhow::Result<()> {
    let img = crate::uiscreen::decode_webp(bytes)?;
    let l = paths(dir, a);
    let all = [0.0, 0.0, 1.0, 1.0];
    std::fs::create_dir_all(dir)?;
    std::fs::write(&l.card, encode(&cut(&img, all, CARD))?)?;
    std::fs::write(&l.face, encode(&cut(&img, all, FACE))?)?;
    let part = l.full.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &l.full)?;
    Ok(())
}

/// What no fighter of the panel wears any more.
fn prune(dir: &Path, p: &crate::panel::Panel) {
    let used: Vec<&str> = p
        .fighters
        .values()
        .filter_map(|f| f.art.as_ref()?.sha256.get(..16))
        .collect();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !used.iter().any(|u| name.starts_with(u)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// --------------------------------------------------------------- framing

/// Where the frame is on a picture: `zoom` 0..1 (all of the frame, to a
/// quarter of it), `at` 0..1 of the room there is to each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub zoom: f32,
    pub at: [f32; 2],
}

impl Default for Frame {
    fn default() -> Self {
        // (a head is at the top)
        Self {
            zoom: 0.0,
            at: [0.5, 0.0],
        }
    }
}

impl Frame {
    /// `x y w h` of the frame, as parts of a picture of `size`.
    pub fn part(&self, size: [u32; 2]) -> [f32; 4] {
        self.part_of(size, SIZE)
    }

    /// The same, for a frame as wide and high as `to`.
    pub fn part_of(&self, size: [u32; 2], to: [u32; 2]) -> [f32; 4] {
        let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
        let ratio = to[0] as f32 / to[1] as f32;
        let (fw, fh) = if w / h > ratio {
            (h * ratio, h)
        } else {
            (w, w / ratio)
        };
        let k = 1.0 / (1.0 + 3.0 * self.zoom.clamp(0.0, 1.0));
        let (fw, fh) = (fw * k / w, fh * k / h);
        let at = self.at.map(|v| v.clamp(0.0, 1.0));
        [(1.0 - fw) * at[0], (1.0 - fh) * at[1], fw, fh]
    }
}

/// What a box of `w` by `h` shows of a frame it covers, `y` 0..1 of what is
/// over: the theme's `fit = "cover"`, for a picture that is not framed yet.
pub fn covered(part: [f32; 4], w: f32, h: f32, y: f32) -> [f32; 4] {
    let (fw, fh) = (SIZE[0] as f32, SIZE[1] as f32);
    let s = (w / fw).max(h / fh);
    let (sw, sh) = ((w / s / fw).min(1.0), (h / s / fh).min(1.0));
    [
        part[0] + part[2] * (1.0 - sw) / 2.0,
        part[1] + part[3] * (1.0 - sh) * y,
        part[2] * sw,
        part[3] * sh,
    ]
}

/// `part` of `img` at `size`: the average of what each pixel covers.
pub fn cut(img: &MemImage, part: [f32; 4], size: [u32; 2]) -> MemImage {
    let (w, h, px) = (img.0, img.1, &img.2);
    let span = |k: u32, n: u32, from: f32, len: f32, of: u32| {
        let at = |k: u32| (from + len * k as f32 / n as f32) * of as f32;
        (at(k), at(k + 1).max(at(k) + 0.001))
    };
    let reach = |(a, b): (f32, f32), of: u32| -> Vec<(u32, f32)> {
        // a picture made bigger blends between the two nearest
        let (a, b) = if b - a < 1.0 {
            let m = (a + b) / 2.0;
            (m - 0.5, m + 0.5)
        } else {
            (a, b)
        };
        let last = of as i32 - 1;
        let first = libm::floorf(a) as i32;
        (first..libm::ceilf(b) as i32)
            .map(|i| {
                let over = (b.min(i as f32 + 1.0) - a.max(i as f32)).max(0.0);
                (i.clamp(0, last) as u32, over)
            })
            .collect()
    };
    let cols: Vec<Vec<(u32, f32)>> = (0..size[0])
        .map(|x| reach(span(x, size[0], part[0], part[2], w), w))
        .collect();
    let mut out = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        let rows = reach(span(y, size[1], part[1], part[3], h), h);
        for col in &cols {
            let (mut sum, mut all) = ([0f32; 4], 0f32);
            for &(sy, ky) in &rows {
                for &(sx, kx) in col {
                    let i = ((sy * w + sx) * 4) as usize;
                    let k = kx * ky;
                    let a = f32::from(px[i + 3]) * k;
                    for c in 0..3 {
                        sum[c] += f32::from(px[i + c]) * a;
                    }
                    sum[3] += a;
                    all += k;
                }
            }
            let a = sum[3].max(0.0001);
            let rgb = [sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / all.max(0.0001)];
            out.extend(rgb.map(|v| libm::roundf(v).clamp(0.0, 255.0) as u8));
        }
    }
    (size[0], size[1], out)
}

pub fn encode(img: &MemImage) -> anyhow::Result<Vec<u8>> {
    use image_webp::{ColorType, WebPEncoder};
    let mut out = Vec::new();
    let enc = WebPEncoder::new(&mut out);
    let whole = img.2.chunks_exact(4).all(|p| p[3] == 255);
    let done = if whole {
        let rgb: Vec<u8> = img
            .2
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        enc.encode(&rgb, img.0, img.1, ColorType::Rgb8)
    } else {
        enc.encode(&img.2, img.0, img.1, ColorType::Rgba8)
    };
    done.map_err(|e| anyhow::anyhow!("webp: {e}"))?;
    Ok(out)
}

/// A picture the owner chose: read, no longer than it has to be, and kept
/// where the page can draw it while it is framed.
pub fn open(lib: &Library, path: &Path) -> anyhow::Result<(MemImage, PathBuf)> {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let img = match ext.to_lowercase().as_str() {
        "png" => crate::kit::read_png_rgba(path)?,
        "webp" => crate::uiscreen::load_image(path)?,
        e => anyhow::bail!(".{e} is not .png or .webp"),
    };
    let long = img.0.max(img.1);
    anyhow::ensure!(img.0.min(img.1) >= 32, "too small");
    let img = if long > LONG {
        let to = |v: u32| (v * LONG).div_ceil(long).max(1);
        cut(&img, [0.0, 0.0, 1.0, 1.0], [to(img.0), to(img.1)])
    } else {
        img
    };
    let dir = home(lib);
    std::fs::create_dir_all(dir)?;
    close(lib);
    let shown = dir.join(format!("{OPEN}{}@2x.webp", rugen_fair::trust::now()));
    std::fs::write(&shown, encode(&img)?).context("write")?;
    Ok((img, shown))
}

const OPEN: &str = "escolha-";

/// What was chosen is framed, or not wanted.
pub fn close(lib: &Library) {
    for e in std::fs::read_dir(home(lib)).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(OPEN) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The framed part, ready to be sent.
pub fn keep(lib: &Library, img: &MemImage, frame: &Frame) -> anyhow::Result<Art> {
    let bytes = encode(&cut(img, frame.part([img.0, img.1]), SIZE))?;
    let hash = rugen_formats::rgc::sha256(&bytes);
    let a = Art {
        sha256: hash.iter().map(|b| format!("{b:02x}")).collect(),
        tag: String::new(),
    };
    write(home(lib), &a, &bytes)?;
    Ok(a)
}

/// A portrait's pixels: the fighter's own PNG or the owner's picture.
pub fn read(path: &Path) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    if path.extension().is_some_and(|e| e == "webp") {
        crate::uiscreen::load_image(path)
    } else {
        Ok(rugen_content::read_png(path)?)
    }
}

/// Does the picture fill its rectangle, corner to corner? Such a one gets the
/// slant of the theme; a figure cut out stands on its own.
pub fn is_plate(path: &Path) -> bool {
    static SEEN: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&s) = seen.get(path) {
        return s;
    }
    let filled = crate::uiscreen::load_image(path).is_ok_and(|img| fills(&img));
    seen.insert(path.to_path_buf(), filled);
    filled
}

/// [`is_plate`] of a picture already read.
pub fn fills((w, h, px): &(u32, u32, Vec<u8>)) -> bool {
    let solid = |x: u32, y: u32| px.get(((y * w + x) * 4 + 3) as usize) == Some(&255);
    *w > 0 && *h > 0 && {
        let (r, b) = (w - 1, h - 1);
        let mid = [(r / 2, 0), (0, b / 2), (r, b / 2)];
        let corners = [(0, 0), (r, 0), (0, b), (r, b)];
        // (a picture may have a cut corner, not most of an edge)
        let n = |p: &[(u32, u32)]| p.iter().filter(|p| solid(p.0, p.1)).count();
        n(&corners) >= 3 && n(&mid) >= 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_stays_on_the_picture() {
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        let f = Frame::default();
        // a wide one: all of its height, the middle of it
        assert!(near(f.part([1200, 800]), [0.25, 0.0, 0.5, 1.0]));
        // a tall one: all of its width, from the top
        assert!(near(f.part([600, 1600]), [0.0, 0.0, 1.0, 0.5]));
        let f = Frame {
            zoom: 1.0,
            at: [1.0, 1.0],
        };
        assert!(near(f.part([540, 720]), [0.75, 0.75, 0.25, 0.25]));
        // a tall card shows the middle of the frame, a wide one its top
        let all = [0.0, 0.0, 1.0, 1.0];
        assert!(near(covered(all, 270.0, 720.0, 0.1), [0.25, 0.0, 0.5, 1.0]));
        assert!(near(covered(all, 540.0, 360.0, 0.1), [0.0, 0.05, 1.0, 0.5]));
    }

    #[test]
    fn pictures_are_cut_and_come_back() {
        // red on the left, blue on the right
        let px = |x: u32| {
            if x < 8 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        };
        let img: MemImage = (16, 8, (0..128).flat_map(|i| px(i % 16)).collect());
        let half = cut(&img, [0.5, 0.0, 0.5, 1.0], [4, 4]);
        assert!(half.2.chunks(4).all(|p| p == [0, 0, 255, 255]));
        let back = crate::uiscreen::decode_webp(&encode(&half).unwrap()).unwrap();
        assert_eq!(back, half);
        // bigger than it was: no hole and no edge past it
        let big = cut(&img, [0.0, 0.0, 1.0, 1.0], [64, 64]);
        assert!(big.2.chunks(4).all(|p| p[3] == 255 && p[1] == 0));
    }

    #[test]
    fn a_panel_names_no_path() {
        let a = |sha: &str, tag: &str| Art {
            sha256: sha.into(),
            tag: tag.into(),
        };
        let ok = "ab".repeat(32);
        assert!(a(&ok, "conteudo-2").sane() && a(&ok, "").sane());
        assert!(!a(&ok, "../x").sane());
        assert!(!a("../../../../etc/passwd", "conteudo").sane());
        assert!(is_art(&a(&ok, "").file()) && !is_art("cartao.zip"));
    }
}
