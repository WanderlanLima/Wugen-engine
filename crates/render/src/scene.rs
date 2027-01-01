//! 3D stages: a still model drawn before the frame's sprites, in a pass of
//! its own with a depth buffer. A frame without one pays nothing.

use super::{Renderer, Slots, Tint, color};
use bytemuck::{Pod, Zeroable};
use rugen_formats::glb::{Alpha, Model};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneId(usize);

/// Where a model is looked at from: straight along -z, or as `turn` says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneView {
    /// In the model's units after `scale`.
    pub eye: [f32; 3],
    pub scale: [f32; 3],
    /// Half the width and height seen at distance 1.
    pub half: [f32; 2],
    pub near: f32,
    pub far: f32,
    /// The camera's right, up and backwards, and how far the picture is
    /// moved on the screen (-1..=1 is all of it).
    pub turn: Option<([[f32; 3]; 3], [f32; 2])>,
    /// The power of the light painted on the model: 1 as it is, less is
    /// brighter where it is dark.
    pub light: f32,
    /// How much more light a dark model gets: 1 as it is, more is brighter.
    pub gain: f32,
    /// What stands before the fight is left out: nearer than the first, over
    /// the second (scaled model units), and the size of a unit of 320x240.
    pub open: Option<[f32; 3]>,
    /// The fighters, each to be seen whatever is before it: its middle (in
    /// the model's own units) and its floor (scaled ones).
    pub who: [Option<([f32; 3], f32)>; 4],
}

impl SceneView {
    /// Model to clip space, by columns.
    fn matrix(&self) -> [[f32; 4]; 4] {
        if let Some((axes, shift)) = self.turn {
            return self.turned(axes, shift);
        }
        let ([ex, ey, ez], [sx, sy, sz]) = (self.eye, self.scale);
        let [w, h] = self.half;
        let k = self.far / (self.near - self.far);
        [
            [sx / w, 0.0, 0.0, 0.0],
            [0.0, sy / h, 0.0, 0.0],
            [0.0, 0.0, sz * k, -sz],
            [-ex / w, -ey / h, (self.near - ez) * k, ez],
        ]
    }

    fn turned(&self, [r, u, b]: [[f32; 3]; 3], shift: [f32; 2]) -> [[f32; 4]; 4] {
        let k = self.far / (self.near - self.far);
        // each clip coordinate as (what multiplies the point, the rest)
        let row = |v: [f32; 3], by: f32| {
            let at: f32 = (0..3).map(|i| v[i] * self.eye[i]).sum();
            [v[0] * by, v[1] * by, v[2] * by, -at * by]
        };
        let w = row(b, -1.0);
        let mut x = row(r, 1.0 / self.half[0]);
        let mut y = row(u, 1.0 / self.half[1]);
        let mut z = row(b, k);
        z[3] += self.near * k;
        for i in 0..4 {
            x[i] += shift[0] * w[i];
            y[i] += shift[1] * w[i];
        }
        let by = [self.scale[0], self.scale[1], self.scale[2], 1.0];
        std::array::from_fn(|c| [x[c] * by[c], y[c] * by[c], z[c] * by[c], w[c] * by[c]])
    }

    /// Where a point of the model lands: -1..=1 across and up the screen.
    pub fn project(&self, p: [f32; 3]) -> [f32; 2] {
        let m = self.matrix();
        let at = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
        [at(0) / at(3), at(1) / at(3)]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    matrix: [[f32; 4]; 4],
    fx_mul: [f32; 4],
    fx_add: [f32; 4],
    light: [f32; 4],
    open: [f32; 4],
    /// Half of what is seen at distance 1, the camera's height and the
    /// nearest it sees (the furthest is the light's last).
    half: [f32; 4],
    /// Each fighter's place on the screen, how far it is (0 = nobody) and
    /// its floor.
    who: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
    uv: [f32; 2],
    color: [u8; 4],
}

struct Part {
    indices: std::ops::Range<u32>,
    /// Of [`Scene::binds`].
    bind: usize,
    pipe: usize,
    bounds: Bounds,
}

/// The least and the most of each coordinate.
type Bounds = [[f32; 3]; 2];

/// Triangles in one block of a stage, at most: small enough that most of
/// what the camera does not see is left out. A large model has larger ones,
/// so that there are about as many.
const BLOCK: usize = 250;
const BLOCKS: usize = 250;

/// How far about a fighter it is seen through what is before it (320x240
/// units; `scene.wgsl` has the same).
const RING: f32 = 66.0;

/// A triangle and its place in the file.
type Tri = (u32, [u32; 3]);

fn bounds(m: &Model, tris: &[Tri]) -> Bounds {
    let mut b = [[f32::MAX; 3], [f32::MIN; 3]];
    for i in tris.iter().flat_map(|t| &t.1) {
        let p = m.vertices[*i as usize].pos;
        for k in 0..3 {
            (b[0][k], b[1][k]) = (b[0][k].min(p[k]), b[1][k].max(p[k]));
        }
    }
    b
}

/// Cut `tris` in halves across their longest side until each is a block. Of
/// two in the same place the later one still comes later: it is the one seen.
fn blocks(m: &Model, most: usize, tris: &mut [Tri], out: &mut Vec<(usize, Bounds)>) {
    let b = bounds(m, tris);
    if tris.len() <= most {
        tris.sort_unstable_by_key(|t| t.0);
        out.push((tris.len(), b));
        return;
    }
    let long = |k: &usize| b[1][*k] - b[0][*k];
    let k = (0..3)
        .max_by(|a, b| long(a).total_cmp(&long(b)))
        .unwrap_or(0);
    let at = |t: &Tri| -> f32 { t.1.iter().map(|i| m.vertices[*i as usize].pos[k]).sum() };
    let mid = tris.len() / 2;
    tris.select_nth_unstable_by(mid, |a, b| at(a).total_cmp(&at(b)).then(a.0.cmp(&b.0)));
    let (low, high) = tris.split_at_mut(mid);
    blocks(m, most, low, out);
    blocks(m, most, high, out);
}

/// The parts of a model in the order they are drawn, large ones in blocks,
/// and the triangles to go with them.
///
/// Last, where each of the model's triangles went.
fn cut(m: &Model) -> (Vec<Part>, Vec<u32>, Vec<u32>) {
    let mut whole: Vec<_> = m
        .parts
        .iter()
        .map(|p| {
            let bind = bind_of(p, m.images.len());
            (pipe_of(p), bind, p.start as usize..p.end as usize)
        })
        .collect();
    // what can be seen through goes over the rest, in the file's order
    whole.sort_by_key(|p| [0, 1, 3, 2][p.0]);
    let (mut parts, mut indices) = (Vec::new(), Vec::with_capacity(m.indices.len()));
    let mut place = vec![u32::MAX; m.indices.len() / 3];
    let most = BLOCK.max(m.indices.len() / 3 / BLOCKS);
    for (pipe, bind, range) in whole {
        let first = range.start / 3;
        let mut tris: Vec<Tri> = m.indices[range]
            .chunks_exact(3)
            .zip(0..)
            .map(|(t, n)| (n, [t[0], t[1], t[2]]))
            .collect();
        let mut sizes = Vec::new();
        if pipe < 2 {
            blocks(m, most, &mut tris, &mut sizes);
        } else {
            // (these are drawn in their own order)
            sizes.push((tris.len(), bounds(m, &tris)));
        }
        for (n, bounds) in sizes.into_iter().filter(|s| s.0 > 0) {
            let start = parts.last().map_or(0, |p: &Part| p.indices.end);
            parts.push(Part {
                indices: start..start + n as u32 * 3,
                bind,
                pipe,
                bounds,
            });
        }
        for (n, t) in tris.into_iter() {
            if let Some(p) = place.get_mut(first + n as usize) {
                *p = (indices.len() / 3) as u32;
            }
            indices.extend(t);
        }
    }
    (parts, indices, place)
}

impl Uniform {
    /// How `b` is drawn: `None` when none of it is in the picture, else
    /// whether some of it may stand before the fight.
    fn sees(&self, [lo, hi]: &Bounds) -> Option<bool> {
        let corners: [[f32; 4]; 8] = std::array::from_fn(|n| {
            let p = [0, 1, 2].map(|k| if n >> k & 1 == 0 { lo[k] } else { hi[k] });
            let m = &self.matrix;
            std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
        });
        // all of it past one side of what the camera sees
        let past = |far: fn(&[f32; 4]) -> f32| corners.iter().all(|c| far(c) < 0.0);
        if past(|c| c[3] + c[0])
            || past(|c| c[3] - c[0])
            || past(|c| c[3] + c[1])
            || past(|c| c[3] - c[1])
            || past(|c| c[2])
            || past(|c| c[3] - c[2])
        {
            return None;
        }
        // (the shader's `gone`: before the nearest fighter, or before any
        // and about it on the screen)
        let [near, over, unit, up] = self.open;
        if unit <= 0.0 {
            return Some(false);
        }
        let first = corners.iter().map(|c| c[3]).fold(f32::MAX, f32::min);
        let top = (lo[1] * up).max(hi[1] * up);
        let before =
            |far: f32, floor: f32| (far - first) * unit > 14.0 && (top - floor) * unit > 12.0;
        let about = |[x, y, far, _]: [f32; 4]| {
            // (one that reaches behind the camera may be anywhere)
            first <= 0.0
                || [x, y].iter().enumerate().all(|(k, at)| {
                    let by = RING / (self.half[k] * far * unit);
                    let on = |c: &[f32; 4]| c[k] / c[3];
                    corners.iter().any(|c| on(c) > at - by)
                        && corners.iter().any(|c| on(c) < at + by)
                })
        };
        let any = |w: &[f32; 4]| w[2] > 0.0 && before(w[2], w[3]) && about(*w);
        Some(before(near, over) || self.who.iter().any(any))
    }
}

struct Scene {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    /// The white texture, then the model's.
    binds: Vec<wgpu::BindGroup>,
    parts: Vec<Part>,
    /// As they were uploaded, and where each of the model's went
    /// ([`Renderer::scene_hide`]).
    indices: Vec<u32>,
    place: Vec<u32>,
    hidden: bool,
    /// What is drawn besides ([`Renderer::scene_extra`]).
    extra: Option<(wgpu::Buffer, Vec<Part>)>,
}

/// How a part is drawn.
fn pipe_of(p: &rugen_formats::glb::Part) -> usize {
    match (p.alpha, p.no_depth) {
        (Alpha::Opaque, false) => 0,
        (Alpha::Mask, false) => 1,
        (Alpha::Blend, _) | (Alpha::Mask, true) => 2,
        (Alpha::Opaque, true) => 3,
    }
}

fn bind_of(p: &rugen_formats::glb::Part, pictures: usize) -> usize {
    p.image.filter(|i| *i < pictures).map_or(0, |i| i + 1)
}

/// Opaque, cut out, blended, and decals (blended or not, no depth written).
const PIPES: usize = 5;
/// The opaque ones when some of the model is left out (apart, because a
/// shader that may leave a grain out is slower).
const OPEN: usize = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;

struct Gpu {
    pipes: [wgpu::RenderPipeline; PIPES],
    ubuf: wgpu::Buffer,
    ubind: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    depth: Option<([u32; 2], wgpu::TextureView)>,
}

#[derive(Default)]
pub(super) struct Scenes {
    list: Slots<Scene>,
    gpu: Option<Gpu>,
    /// This frame's.
    now: Option<(SceneId, Uniform)>,
}

impl Scenes {
    pub(super) fn none(&mut self) {
        self.now = None;
    }

    pub(super) fn shown(&self) -> bool {
        self.now
            .is_some_and(|(id, _)| self.list.get(id.0).is_some())
    }
}

impl Renderer {
    fn scene_gpu(&self) -> Gpu {
        let d = &self.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let size = std::mem::size_of::<Uniform>() as u64;
        let ulayout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let ubuf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ubind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout: &ulayout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[&ulayout, &self.rgba_layout],
            push_constant_ranges: &[],
        });
        let pipe = |fs: &str, write: bool| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scene"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4],
                    }],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: write,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.config.format,
                        blend: (!write).then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview: None,
                cache: None,
            })
        };
        Gpu {
            pipes: [
                pipe("fs_solid", true),
                pipe("fs_cut", true),
                pipe("fs_blend", false),
                pipe("fs_solid", false),
                pipe("fs_open", true),
            ],
            ubuf,
            ubind,
            sampler: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("scene"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            depth: None,
        }
    }

    /// Upload a model.
    pub fn add_scene(&mut self, m: &Model) -> SceneId {
        if self.scenes.gpu.is_none() {
            self.scenes.gpu = Some(self.scene_gpu());
        }
        let gpu = self.scenes.gpu.as_ref().expect("just made");
        let white = rugen_formats::glb::Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        let white = [white];
        let mut bytes = 0;
        let binds = std::iter::once(&white[..])
            .chain(m.images.iter().map(Vec::as_slice))
            .map(|levels| {
                let levels = if levels.is_empty() {
                    &white[..]
                } else {
                    levels
                };
                let size = wgpu::Extent3d {
                    width: levels[0].width,
                    height: levels[0].height,
                    depth_or_array_layers: 1,
                };
                let data: Vec<u8> = levels.iter().flat_map(|l| &l.rgba).copied().collect();
                bytes += data.len() as u64;
                let tex = self.device.create_texture_with_data(
                    &self.queue,
                    &wgpu::TextureDescriptor {
                        label: Some("scene"),
                        size,
                        mip_level_count: levels.len() as u32,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &data,
                );
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("scene"),
                    layout: &self.rgba_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &tex.create_view(&Default::default()),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                        },
                    ],
                })
            })
            .collect();
        let verts: Vec<Vertex> = m
            .vertices
            .iter()
            .map(|v| Vertex {
                pos: v.pos,
                uv: v.uv,
                color: v.color,
            })
            .collect();
        let buffer = |contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("scene"),
                    contents,
                    usage,
                })
        };
        let vbuf = buffer(bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX);
        let (parts, indices, place) = cut(m);
        let ibuf = buffer(
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        );
        let (n, b) = self.uploads.get();
        self.uploads.set((n + m.images.len() as u64, b + bytes));
        SceneId(self.scenes.list.insert(Scene {
            vbuf,
            ibuf,
            binds,
            parts,
            indices,
            place,
            hidden: false,
            extra: None,
        }))
    }

    /// Draw these of the model's triangles no more.
    pub fn scene_hide(&mut self, id: SceneId, tris: &[u32]) {
        let Some(s) = self.scenes.list.get_mut(id.0) else {
            return;
        };
        let mut at: Vec<u32> = tris
            .iter()
            .filter_map(|t| s.place.get(*t as usize).copied())
            .filter(|p| *p != u32::MAX)
            .collect();
        at.sort_unstable();
        // (those side by side go in one)
        let mut k = 0;
        while k < at.len() {
            let mut n = k + 1;
            while n < at.len() && at[n] <= at[n - 1] + 1 {
                n += 1;
            }
            let many = (at[n - 1] - at[k] + 1) as usize;
            let none = vec![0u32; many * 3];
            self.queue
                .write_buffer(&s.ibuf, u64::from(at[k]) * 12, bytemuck::cast_slice(&none));
            s.hidden = true;
            k = n;
        }
    }

    /// Triangles to draw with a model, each list as a part of it is.
    pub fn scene_extra(
        &mut self,
        id: SceneId,
        lists: &[(&rugen_formats::glb::Part, &[rugen_formats::glb::Vertex])],
    ) {
        let Some(s) = self.scenes.list.get_mut(id.0) else {
            return;
        };
        let mut lists: Vec<_> = lists.iter().filter(|l| !l.1.is_empty()).collect();
        lists.sort_by_key(|l| [0, 1, 3, 2][pipe_of(l.0)]);
        let mut verts: Vec<Vertex> = Vec::new();
        let mut parts = Vec::new();
        for (p, list) in lists {
            let start = verts.len() as u32;
            let mut b = [[f32::MAX; 3], [f32::MIN; 3]];
            for v in *list {
                for (k, x) in v.pos.iter().enumerate() {
                    (b[0][k], b[1][k]) = (b[0][k].min(*x), b[1][k].max(*x));
                }
                verts.push(Vertex {
                    pos: v.pos,
                    uv: v.uv,
                    color: v.color,
                });
            }
            parts.push(Part {
                indices: start..verts.len() as u32,
                bind: bind_of(p, s.binds.len() - 1),
                pipe: pipe_of(p),
                bounds: b,
            });
        }
        s.extra = (!verts.is_empty()).then(|| {
            let buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("scene extra"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            (buf, parts)
        });
    }

    /// The model as it was uploaded.
    pub fn scene_whole(&mut self, id: SceneId) {
        let Some(s) = self.scenes.list.get_mut(id.0) else {
            return;
        };
        if s.hidden {
            self.queue
                .write_buffer(&s.ibuf, 0, bytemuck::cast_slice(&s.indices));
            s.hidden = false;
        }
        s.extra = None;
    }

    pub fn free_scene(&mut self, id: SceneId) {
        self.scenes.list.remove(id.0);
    }

    /// Put a model behind everything drawn since [`Renderer::begin`].
    pub fn scene(&mut self, id: SceneId, view: &SceneView, tint: Tint) {
        let ([r, g, b], [ar, ag, ab]) = (tint.mul, tint.add);
        let matrix = view.matrix();
        let who = view.who.map(|one| {
            let Some((p, floor)) = one else {
                return [0.0; 4];
            };
            let [x, y] = view.project(p);
            let m = &matrix;
            let far = m[0][3] * p[0] + m[1][3] * p[1] + m[2][3] * p[2] + m[3][3];
            [x, y, far.max(0.0), floor]
        });
        let uniform = Uniform {
            matrix,
            half: [view.half[0], view.half[1], view.eye[1], view.near],
            who,
            fx_mul: [r, g, b, tint.color.clamp(0.0, 1.0)],
            fx_add: [ar, ag, ab, if tint.invert { 1.0 } else { 0.0 }],
            light: [view.light, view.gain, 0.0, view.far],
            open: view.open.map_or([0.0; 4], |[near, over, u]| {
                [near, over, 1.0 / u, view.scale[1]]
            }),
        };
        self.scenes.now = Some((id, uniform));
    }

    pub(super) fn encode_scene(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        clear: [f64; 4],
    ) {
        let Scenes { list, gpu, now } = &mut self.scenes;
        let (Some((id, uniform)), Some(gpu)) = (now, gpu) else {
            return;
        };
        let Some(scene) = list.get(id.0) else {
            return;
        };
        self.queue
            .write_buffer(&gpu.ubuf, 0, bytemuck::bytes_of(uniform));
        if gpu.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("scene depth"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            gpu.depth = Some((size, tex.create_view(&Default::default())));
        }
        let Some((_, depth)) = &gpu.depth else {
            return;
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(color(clear)),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_bind_group(0, &gpu.ubind, &[]);
        pass.set_vertex_buffer(0, scene.vbuf.slice(..));
        pass.set_index_buffer(scene.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        let mut pipe = None;
        // triangles, those the slow way, draws
        let mut drawn = [0; 3];
        let mut draw = |pass: &mut wgpu::RenderPass,
                        one: Option<(usize, usize, std::ops::Range<u32>)>| {
            let Some((own, bind, indices)) = one else {
                return;
            };
            if pipe != Some(own) {
                pipe = Some(own);
                pass.set_pipeline(&gpu.pipes[own]);
            }
            pass.set_bind_group(1, &scene.binds[bind], &[]);
            drawn[usize::from(own == OPEN)] += indices.len() / 3;
            drawn[2] += 1;
            pass.draw_indexed(indices, 0, 0..1);
        };
        let mut next: Option<(usize, usize, std::ops::Range<u32>)> = None;
        for p in &scene.parts {
            let Some(before) = uniform.sees(&p.bounds) else {
                continue;
            };
            let own = if p.pipe == 0 && before { OPEN } else { p.pipe };
            // (blocks side by side go in one)
            match &mut next {
                Some((q, bind, r)) if (*q, *bind, r.end) == (own, p.bind, p.indices.start) => {
                    r.end = p.indices.end;
                }
                _ => {
                    draw(&mut pass, next.take());
                    next = Some((own, p.bind, p.indices.clone()));
                }
            }
        }
        draw(&mut pass, next);
        if let Some((buf, parts)) = &scene.extra {
            pass.set_vertex_buffer(0, buf.slice(..));
            for p in parts {
                let Some(before) = uniform.sees(&p.bounds) else {
                    continue;
                };
                let own = if p.pipe == 0 && before { OPEN } else { p.pipe };
                pass.set_pipeline(&gpu.pipes[own]);
                pass.set_bind_group(1, &scene.binds[p.bind], &[]);
                pass.draw(p.indices.clone(), 0..1);
            }
        }
        log::trace!("scene: {drawn:?} of {} triangles", scene.ibuf.size() / 12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looked at from (0, 1, 10): what is nearer than 6 and over 0 is in the
    /// way.
    fn uniform() -> Uniform {
        let v = SceneView {
            eye: [0.0, 1.0, 10.0],
            scale: [1.0; 3],
            half: [0.5, 0.25],
            near: 1.0,
            far: 100.0,
            turn: None,
            light: 1.0,
            gain: 1.0,
            open: None,
            who: [None; 4],
        };
        Uniform {
            matrix: v.matrix(),
            fx_mul: [1.0; 4],
            fx_add: [0.0; 4],
            light: [1.0; 4],
            open: [6.0, 0.0, 100.0, 1.0],
            half: [0.5, 0.25, 0.0, 0.0],
            who: [[0.0; 4]; 4],
        }
    }

    #[test]
    fn only_what_the_camera_sees_is_drawn() {
        let u = uniform();
        let cube =
            |x: f32, y: f32, z: f32| [[x - 0.5, y - 0.5, z - 0.5], [x + 0.5, y + 0.5, z + 0.5]];
        assert_eq!(u.sees(&cube(0.0, 1.0, 0.0)), Some(false));
        // before the fight, and flat on the floor there
        assert_eq!(u.sees(&cube(0.0, 1.0, 6.0)), Some(true));
        assert_eq!(u.sees(&[[-1.0, 0.0, 5.0], [1.0, 0.01, 7.0]]), Some(false));
        // to the sides, over, behind the camera, too far
        for at in [
            [9.0, 1.0, 0.0],
            [-9.0, 1.0, 0.0],
            [0.0, 9.0, 0.0],
            [0.0, 1.0, 12.0],
            [0.0, 1.0, -99.0],
        ] {
            assert_eq!(u.sees(&cube(at[0], at[1], at[2])), None, "{at:?}");
        }
        // before one further away, seen about the middle of the screen
        let mut u = u;
        u.who[1] = [0.0, 0.0, 14.0, 0.0];
        assert_eq!(u.sees(&cube(0.0, 1.0, 0.0)), Some(true));
        assert_eq!(u.sees(&cube(4.0, 1.0, 0.0)), Some(false));
        // all round the camera
        assert!(u.sees(&[[-50.0; 3], [50.0; 3]]).is_some());
    }

    #[test]
    fn a_large_part_is_cut_in_blocks_and_keeps_its_triangles() {
        use rugen_formats::glb::{Part as Own, Vertex as Corner};
        let n = 4000u32;
        let mut m = Model::default();
        for i in 0..n * 3 {
            m.vertices.push(Corner {
                pos: [(i * 7919 % 1000) as f32, 0.0, (i * 104_729 % 700) as f32],
                uv: [0.0; 2],
                color: [255; 4],
            });
            m.indices.push(i);
        }
        let part = |start, end, alpha| Own {
            start,
            end,
            image: None,
            alpha,
            no_depth: false,
        };
        m.parts = vec![
            part(0, 6000, Alpha::Blend),
            part(6000, n * 3, Alpha::Opaque),
        ];
        let (parts, indices, place) = cut(&m);
        for (t, p) in place.iter().enumerate() {
            let (t, p) = (t * 3, *p as usize * 3);
            assert_eq!(m.indices[t..t + 3], indices[p..p + 3]);
        }
        // the solid one first, in blocks one after the other
        assert!(parts.len() > 2 && parts.last().is_some_and(|p| p.pipe == 2));
        let mut at = 0;
        for p in &parts {
            assert_eq!(p.indices.start, at);
            at = p.indices.end;
            for i in &indices[p.indices.start as usize..at as usize] {
                let v = m.vertices[*i as usize].pos;
                assert!((0..3).all(|k| p.bounds[0][k] <= v[k] && v[k] <= p.bounds[1][k]));
            }
        }
        // the see-through one as it was, and nothing lost
        assert_eq!(indices[indices.len() - 6000..], m.indices[..6000]);
        let mut all = indices.clone();
        all.sort_unstable();
        assert_eq!(all, m.indices);
    }

    #[test]
    fn nearer_things_look_bigger_and_come_first() {
        let v = SceneView {
            eye: [0.0, 1.0, 10.0],
            scale: [2.0; 3],
            half: [0.5, 0.25],
            near: 1.0,
            far: 100.0,
            turn: None,
            light: 1.0,
            gain: 1.0,
            open: None,
            who: [None; 4],
        };
        // looked at straight on, turned is the same
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let same = SceneView {
            turn: Some((axes, [0.0; 2])),
            ..v
        };
        for (a, b) in v.matrix().iter().zip(same.matrix()) {
            for (a, b) in a.iter().zip(b) {
                assert!((a - b).abs() < 1e-5, "{a} {b}");
            }
        }
        // the middle of the view, and its right edge 10 away (5 = 2.5 * 2)
        assert_eq!(v.project([0.0, 0.5, 0.0]), [0.0, 0.0]);
        assert_eq!(v.project([2.5, 0.5, 0.0]), [1.0, 0.0]);
        assert!(v.project([1.0, 0.0, 2.0])[0] > v.project([1.0, 0.0, 0.0])[0]);
        // depth 0 at `near`, 1 at `far`
        let m = v.matrix();
        let depth = |z: f32| (m[2][2] * z + m[3][2]) / (m[2][3] * z + m[3][3]);
        assert!(depth(4.5).abs() < 1e-5);
        assert!((depth(-45.0) - 1.0).abs() < 1e-5);
    }
}
