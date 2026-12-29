//! `.glb` stage models (binary glTF 2.0), read as still scenery: every mesh
//! where its node puts it, with one colour texture a material. Animations,
//! skins and lights are left out.

use crate::{Error, Result};
use serde_json::Value;

/// How a part's texture alpha is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    Opaque,
    /// Seen or not, at half alpha.
    Mask,
    Blend,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// Triangles that share a material: `indices[start..end]` of the model.
#[derive(Clone, Debug)]
pub struct Part {
    pub start: u32,
    pub end: u32,
    pub image: Option<usize>,
    pub alpha: Alpha,
    /// Drawn without hiding what comes behind it later (decals on the
    /// ground; Ikemen GO's `disableZWrite`).
    pub no_depth: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    /// Each picture with its halves ([`Image::levels`]); none for one that
    /// no part uses or that this reader has no decoder for.
    pub images: Vec<Vec<Image>>,
}

type Mat = [[f32; 4]; 4]; // columns

const ONE: Mat = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn mul(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

fn bad(what: &str) -> Error {
    Error::Format {
        format: "glb",
        msg: what.to_string(),
    }
}

fn index(v: &Value) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}

fn floats<const N: usize>(v: &Value, default: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| v[i].as_f64().map_or(default[i], |x| x as f32))
}

fn local(node: &Value) -> Mat {
    if node["matrix"].is_array() {
        let m: [f32; 16] = floats(&node["matrix"], [0.0; 16]);
        return std::array::from_fn(|c| std::array::from_fn(|r| m[c * 4 + r]));
    }
    let t = floats(&node["translation"], [0.0; 3]);
    let [x, y, z, w] = floats(&node["rotation"], [0.0, 0.0, 0.0, 1.0]);
    let s = floats(&node["scale"], [1.0; 3]);
    let turn = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let col = |i: usize| [turn[i][0] * s[i], turn[i][1] * s[i], turn[i][2] * s[i], 0.0];
    [col(0), col(1), col(2), [t[0], t[1], t[2], 1.0]]
}

struct Reader<'a> {
    json: Value,
    bin: &'a [u8],
}

impl Reader<'_> {
    fn view(&self, i: usize) -> Option<(&[u8], usize)> {
        let v = self.json["bufferViews"].get(i)?;
        let at = index(&v["byteOffset"]).unwrap_or(0);
        let end = at.checked_add(index(&v["byteLength"])?)?;
        Some((self.bin.get(at..end)?, index(&v["byteStride"]).unwrap_or(0)))
    }

    /// An accessor's values, `N` a vertex (missing ones 1.0: a colour's
    /// alpha); whole numbers come as 0..=1 when `unit`, else as they are.
    fn values<const N: usize>(&self, i: usize, unit: bool) -> Option<Vec<[f32; N]>> {
        let a = self.json["accessors"].get(i)?;
        let count = index(&a["count"])?;
        let n = match a["type"].as_str()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return None,
        };
        let kind = a["componentType"].as_u64()?;
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return None,
        };
        let (data, stride) = self.view(index(&a["bufferView"])?)?;
        let data = data.get(index(&a["byteOffset"]).unwrap_or(0)..)?;
        let stride = if stride == 0 { n * size } else { stride };
        // the last one ends inside: checked before anything is reserved
        let need = count.checked_sub(1)?.checked_mul(stride)?;
        data.get(need..need.checked_add(n * size)?)?;
        let one = |b: &[u8]| match kind {
            5120 => f32::from(b[0] as i8) / if unit { 127.0 } else { 1.0 },
            5121 => f32::from(b[0]) / if unit { 255.0 } else { 1.0 },
            5122 => f32::from(i16::from_le_bytes([b[0], b[1]])) / if unit { 32767.0 } else { 1.0 },
            5123 => f32::from(u16::from_le_bytes([b[0], b[1]])) / if unit { 65535.0 } else { 1.0 },
            5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
            _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        };
        Some(
            (0..count)
                .map(|v| {
                    let at = &data[v * stride..];
                    std::array::from_fn(|c| if c < n { one(&at[c * size..]) } else { 1.0 })
                })
                .collect(),
        )
    }

    fn indices(&self, i: usize) -> Option<Vec<u32>> {
        let a = self.json["accessors"].get(i)?;
        let count = index(&a["count"])?;
        let size = match a["componentType"].as_u64()? {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => return None,
        };
        let (data, _) = self.view(index(&a["bufferView"])?)?;
        let at = index(&a["byteOffset"]).unwrap_or(0);
        let data = data.get(at..at.checked_add(count.checked_mul(size)?)?)?;
        Some(
            data.chunks_exact(size)
                .map(|b| {
                    b.iter()
                        .rev()
                        .fold(0, |v, byte| (v << 8) | u32::from(*byte))
                })
                .collect(),
        )
    }

    fn primitive(&self, p: &Value, at: &Mat, no_depth: bool, out: &mut Model) -> Option<()> {
        // triangles only (4, the default)
        if p["mode"].as_u64().is_some_and(|m| m != 4) {
            return None;
        }
        let of = &p["attributes"];
        let pos: Vec<[f32; 3]> = self.values(index(&of["POSITION"])?, false)?;
        let material = index(&p["material"]).map(|m| &self.json["materials"][m]);
        let look = material.map(|m| &m["pbrMetallicRoughness"]);
        let texture = look.map(|l| &l["baseColorTexture"]);
        let image = texture
            .and_then(|t| index(&t["index"]))
            .and_then(|t| index(&self.json["textures"][t]["source"]));
        let set = texture.and_then(|t| index(&t["texCoord"])).unwrap_or(0);
        let unit = |i: usize| self.json["accessors"][i]["normalized"] == true;
        let uv: Vec<[f32; 2]> = index(&of[format!("TEXCOORD_{set}")])
            .and_then(|i| self.values(i, unit(i)))
            .unwrap_or_default();
        let colors: Vec<[f32; 4]> = index(&of["COLOR_0"])
            .and_then(|i| self.values(i, true))
            .unwrap_or_default();
        let base = look.map_or([1.0; 4], |l| floats(&l["baseColorFactor"], [1.0; 4]));
        let first = u32::try_from(out.vertices.len()).ok()?;
        let count = pos.len() as u32;
        let start = out.indices.len();
        match index(&p["indices"]) {
            Some(i) => {
                let list = self.indices(i)?;
                if list.iter().any(|v| *v >= count) {
                    return None;
                }
                out.indices.extend(list.iter().map(|v| v + first));
            }
            None => out.indices.extend(first..first.checked_add(count)?),
        }
        let whole = (out.indices.len() - start) / 3 * 3;
        out.indices.truncate(start + whole);
        // only the corners it uses: the parts of many files share one list,
        // which each would else have a copy of
        let mut place = vec![u32::MAX; pos.len()];
        let mut used = Vec::new();
        for v in &mut out.indices[start..] {
            let at = &mut place[(*v - first) as usize];
            if *at == u32::MAX {
                *at = first + used.len() as u32;
                used.push((*v - first) as usize);
            }
            *v = *at;
        }
        out.vertices.extend(used.into_iter().map(|i| {
            let p = pos[i];
            let c = colors.get(i).copied().unwrap_or([1.0; 4]);
            Vertex {
                pos: std::array::from_fn(|r| {
                    at[0][r] * p[0] + at[1][r] * p[1] + at[2][r] * p[2] + at[3][r]
                }),
                uv: uv.get(i).copied().unwrap_or_default(),
                color: std::array::from_fn(|k| {
                    ((c[k] * base[k]).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                }),
            }
        }));
        let alpha = match material.and_then(|m| m["alphaMode"].as_str()) {
            Some("MASK") => Alpha::Mask,
            Some("BLEND") => Alpha::Blend,
            _ => Alpha::Opaque,
        };
        out.parts.push(Part {
            start: start as u32,
            end: out.indices.len() as u32,
            image,
            alpha,
            no_depth,
        });
        Some(())
    }
}

/// Pictures larger than this are halved until they fit (a phone's memory).
const MAX_SIDE: u32 = 1024;
/// No picture is made smaller than this to fit [`parse`]'s `room`.
const MIN_SIDE: u32 = 64;
/// Pictures read at the same time.
const READERS: usize = 4;

/// The largest side of each picture, so that all of them (`sizes`) with
/// their halves take at most `room` bytes: the largest give way first.
fn sides(sizes: &[[u32; 2]], room: u64) -> Vec<u32> {
    let mut out: Vec<u32> = sizes.iter().map(|_| MAX_SIDE).collect();
    let at = |[w, h]: [u32; 2], most: u32| {
        let by = (0..32).find(|n| w.max(h) >> n <= most).unwrap_or_default();
        [w >> by, h >> by].map(|v| u64::from(v.max(1)))
    };
    let bytes = |s: [u32; 2], most: u32| {
        let [w, h] = at(s, most);
        w * h * 16 / 3
    };
    let mut total: u64 = sizes.iter().map(|s| bytes(*s, MAX_SIDE)).sum();
    while total > room {
        let largest = (0..sizes.len())
            .filter(|&i| at(sizes[i], out[i]).iter().max() > Some(&u64::from(MIN_SIDE)))
            .max_by_key(|&i| (bytes(sizes[i], out[i]), std::cmp::Reverse(i)));
        let Some(i) = largest else { break };
        let was = bytes(sizes[i], out[i]);
        out[i] = (at(sizes[i], out[i])[0].max(at(sizes[i], out[i])[1]) / 2) as u32;
        total = total - was + bytes(sizes[i], out[i]);
    }
    out
}

/// A PNG's width and height, from its header.
fn size(bytes: &[u8]) -> Option<[u32; 2]> {
    let d = png::Decoder::new(std::io::Cursor::new(bytes));
    let r = d.read_info().ok()?;
    Some([r.info().width, r.info().height])
}

fn halve(im: &Image) -> Image {
    let (w, h) = ((im.width / 2).max(1), (im.height / 2).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let from = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                let px = (x * 2 + dx).min(im.width - 1);
                let py = (y * 2 + dy).min(im.height - 1);
                let at = ((py * im.width + px) * 4) as usize;
                [0, 1, 2, 3].map(|c| u32::from(im.rgba[at + c]))
            });
            // what cannot be seen has no say in the colour
            let alpha: u32 = from.iter().map(|p| p[3]).sum();
            for c in 0..3 {
                let sum: u32 = from
                    .iter()
                    .map(|p| p[c] * if alpha == 0 { 1 } else { p[3] })
                    .sum();
                rgba.push((sum / if alpha == 0 { 4 } else { alpha }) as u8);
            }
            rgba.push(((alpha + 2) / 4) as u8);
        }
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

impl Image {
    /// This picture and its halves down to one pixel (mip levels).
    pub fn levels(self) -> Vec<Image> {
        let mut out = vec![self];
        while let Some(last) = out.last().filter(|i| i.width > 1 || i.height > 1) {
            let next = halve(last);
            out.push(next);
        }
        // the unseen texels take the colour around them, from the smaller
        // pictures up: smoothing would else pull theirs (often white) into
        // the edge of a leaf
        for i in (0..out.len() - 1).rev() {
            let (big, small) = out.split_at_mut(i + 1);
            let (big, small) = (&mut big[i], &small[0]);
            for (n, p) in big.rgba.chunks_exact_mut(4).enumerate() {
                if p[3] == 0 {
                    let (x, y) = (n as u32 % big.width / 2, n as u32 / big.width / 2);
                    let (x, y) = (x.min(small.width - 1), y.min(small.height - 1));
                    let at = ((y * small.width + x) * 4) as usize;
                    p[..3].copy_from_slice(&small.rgba[at..at + 3]);
                }
            }
        }
        out
    }
}

fn picture(bytes: &[u8], most: u32) -> Option<Image> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let used = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => used.to_vec(),
        png::ColorType::GrayscaleAlpha => used
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        _ => return None,
    };
    let mut im = Image {
        width: info.width,
        height: info.height,
        rgba,
    };
    while im.width.max(im.height) > most {
        im = halve(&im);
    }
    Some(im)
}

/// Read a `.glb`. Parts that cannot be read are left out; an error means
/// that the file is not one. The pictures are made smaller until they take
/// `room` bytes.
pub fn parse(b: &[u8], room: u64) -> Result<Model> {
    let word = |at: usize| {
        b.get(at..at + 4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    };
    if b.get(..4) != Some(b"glTF") || word(4) != Some(2) {
        return Err(bad("not a glTF 2 file"));
    }
    let len = word(12).ok_or_else(|| bad("cut short"))? as usize;
    let json = 20usize
        .checked_add(len)
        .and_then(|end| b.get(20..end))
        .ok_or_else(|| bad("cut short"))?;
    let json: Value = serde_json::from_slice(json).map_err(|e| bad(&e.to_string()))?;
    let bin = b.get(28 + len..).unwrap_or_default();
    let r = Reader { json, bin };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let nodes = list(&r.json["nodes"]);
    let scene = index(&r.json["scene"]).unwrap_or(0);
    let mut out = Model::default();
    let mut left: Vec<(usize, Mat)> = list(&r.json["scenes"][scene]["nodes"])
        .iter()
        .rev()
        .filter_map(|n| Some((index(n)?, ONE)))
        .collect();
    // a file whose nodes form a loop would never end
    let mut seen = vec![false; nodes.len()];
    while let Some((i, above)) = left.pop() {
        let Some(node) = nodes.get(i).filter(|_| !seen[i]) else {
            continue;
        };
        seen[i] = true;
        let at = mul(&above, &local(node));
        let no_depth = match &node["extras"]["disableZWrite"] {
            Value::String(s) => s != "0" && !s.is_empty(),
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::Bool(b) => *b,
            _ => false,
        };
        if let Some(m) = index(&node["mesh"]) {
            for p in list(&r.json["meshes"][m]["primitives"]) {
                if r.primitive(&p, &at, no_depth, &mut out).is_none() {
                    log::warn!("glb: a part of node {i} is not readable, left out");
                }
            }
        }
        for c in list(&node["children"]).iter().rev() {
            left.extend(index(c).map(|c| (c, at)));
        }
    }
    if out.parts.is_empty() {
        return Err(bad("no triangles"));
    }
    let files: Vec<Option<&[u8]>> = list(&r.json["images"])
        .iter()
        .enumerate()
        .map(|(i, im)| {
            let view = index(&im["bufferView"])?;
            let used = out.parts.iter().any(|p| p.image == Some(i));
            used.then(|| Some(r.view(view)?.0))?
        })
        .collect();
    let sizes: Vec<[u32; 2]> = files
        .iter()
        .map(|f| f.and_then(size).unwrap_or_default())
        .collect();
    let most = sides(&sizes, room);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(file) = files.get(i) else {
                return done;
            };
            if let Some(f) = file {
                match picture(f, most[i]) {
                    Some(im) => done.push((i, im.levels())),
                    None => log::warn!("glb: picture {i} is not readable"),
                }
            }
        }
    };
    out.images = vec![Vec::new(); files.len()];
    std::thread::scope(|s| {
        let others: Vec<_> = (1..READERS.min(files.len()))
            .map(|_| s.spawn(read))
            .collect();
        let mine = read();
        let theirs = others.into_iter().filter_map(|t| t.join().ok()).flatten();
        for (i, levels) in mine.into_iter().chain(theirs) {
            out.images[i] = levels;
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(b: &[u8]) -> Result<Model> {
        parse(b, u64::MAX)
    }

    /// The largest pictures give way, the small ones stay as they are.
    #[test]
    fn pictures_fit_the_room() {
        let sizes = [[2048, 2048], [1024, 512], [32, 32]];
        assert_eq!(sides(&sizes, u64::MAX), [MAX_SIDE; 3]);
        let most = sides(&sizes, 2 << 20);
        assert_eq!(most, [256, 512, MAX_SIDE]);
        assert_eq!(sides(&sizes, 0)[2], MAX_SIDE);
    }

    fn file(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json = json.as_bytes().to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut b = b"glTF".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
        b.extend((json.len() as u32).to_le_bytes());
        b.extend(b"JSON");
        b.extend(&json);
        b.extend((bin.len() as u32).to_le_bytes());
        b.extend(b"BIN\0");
        b.extend(bin);
        b
    }

    const TRIANGLE: &str = r#"{"scenes":[{"nodes":[0]}],
        "nodes":[{"translation":[10,0,0],"children":[1]},{"mesh":0,"scale":[2,2,2]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
        "materials":[{"alphaMode":"MASK","pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
        "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":3},
                     {"bufferView":1,"componentType":5123,"type":"SCALAR","count":3}],
        "bufferViews":[{"byteLength":36},{"byteOffset":36,"byteLength":6}]}"#;

    fn triangle(last: u16) -> Vec<u8> {
        let pos = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let mut bin: Vec<u8> = pos.iter().flat_map(|v| v.to_le_bytes()).collect();
        bin.extend([0, 1, last].iter().flat_map(|v| v.to_le_bytes()));
        bin
    }

    #[test]
    fn a_mesh_lands_where_its_nodes_put_it() {
        let m = read(&file(TRIANGLE, &triangle(2))).unwrap();
        assert_eq!(m.indices, [0, 1, 2]);
        assert_eq!(m.vertices[1].pos, [12.0, 0.0, 0.0]);
        assert_eq!(m.vertices[2].pos, [10.0, 2.0, 0.0]);
        assert_eq!(m.vertices[0].color, [255, 0, 0, 255]);
        assert_eq!(m.parts[0].alpha, Alpha::Mask);
    }

    /// A broken file is an error, never a panic.
    #[test]
    fn broken_files_are_refused() {
        assert!(read(b"glTF").is_err());
        assert!(read(&file(TRIANGLE, &triangle(9))).is_err());
        let whole = file(TRIANGLE, &triangle(2));
        for cut in 0..whole.len() {
            let _ = read(&whole[..cut]);
        }
        let looped = TRIANGLE.replace(r#""mesh":0,"#, r#""mesh":0,"children":[0],"#);
        assert!(read(&file(&looped, &triangle(2))).is_ok());
    }

    #[test]
    fn levels_halve_down_to_one_pixel() {
        let im = Image {
            width: 4,
            height: 2,
            rgba: vec![100; 32],
        };
        let sizes: Vec<_> = im.levels().iter().map(|i| (i.width, i.height)).collect();
        assert_eq!(sizes, [(4, 2), (2, 1), (1, 1)]);
    }

    /// White that is not seen does not reach the green next to it.
    #[test]
    fn unseen_texels_take_the_colour_around_them() {
        let green = [0, 200, 0, 255];
        let unseen = [255, 255, 255, 0];
        let im = Image {
            width: 2,
            height: 2,
            rgba: [green, unseen, unseen, unseen].concat(),
        };
        let levels = im.levels();
        assert_eq!(levels[0].rgba[4..8], [0, 200, 0, 0]);
        assert_eq!(levels[1].rgba, [0, 200, 0, 64]);
    }
}
