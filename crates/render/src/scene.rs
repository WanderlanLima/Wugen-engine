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
    /// What stands before the fight is left out: nearer than the first, over
    /// the second (scaled model units), and the size of a unit of 320x240.
    pub open: Option<[f32; 3]>,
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
}

struct Scene {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    /// The white texture, then the model's.
    binds: Vec<wgpu::BindGroup>,
    parts: Vec<Part>,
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
        let ibuf = buffer(bytemuck::cast_slice(&m.indices), wgpu::BufferUsages::INDEX);
        let mut parts: Vec<Part> = m
            .parts
            .iter()
            .map(|p| Part {
                indices: p.start..p.end,
                bind: p.image.filter(|i| *i < m.images.len()).map_or(0, |i| i + 1),
                pipe: match (p.alpha, p.no_depth) {
                    (Alpha::Opaque, false) => 0,
                    (Alpha::Mask, false) => 1,
                    (Alpha::Blend, _) | (Alpha::Mask, true) => 2,
                    (Alpha::Opaque, true) => 3,
                },
            })
            .collect();
        // what can be seen through goes over the rest, in the file's order
        parts.sort_by_key(|p| [0, 1, 3, 2][p.pipe]);
        let (n, b) = self.uploads.get();
        self.uploads.set((n + m.images.len() as u64, b + bytes));
        SceneId(self.scenes.list.insert(Scene {
            vbuf,
            ibuf,
            binds,
            parts,
        }))
    }

    pub fn free_scene(&mut self, id: SceneId) {
        self.scenes.list.remove(id.0);
    }

    /// Put a model behind everything drawn since [`Renderer::begin`].
    pub fn scene(&mut self, id: SceneId, view: &SceneView, tint: Tint) {
        let ([r, g, b], [ar, ag, ab]) = (tint.mul, tint.add);
        let uniform = Uniform {
            matrix: view.matrix(),
            fx_mul: [r, g, b, tint.color.clamp(0.0, 1.0)],
            fx_add: [ar, ag, ab, if tint.invert { 1.0 } else { 0.0 }],
            light: [view.light; 4],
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
        for p in &scene.parts {
            let own = if p.pipe == 0 && uniform.open[2] > 0.0 {
                OPEN
            } else {
                p.pipe
            };
            if pipe != Some(own) {
                pipe = Some(own);
                pass.set_pipeline(&gpu.pipes[own]);
            }
            pass.set_bind_group(1, &scene.binds[p.bind], &[]);
            pass.draw_indexed(p.indices.clone(), 0, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            open: None,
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
