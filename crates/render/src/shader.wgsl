struct Camera {
    // logical viewport size, camera center (logical), zoom, pad
    screen: vec2<f32>,
    center: vec2<f32>,
    zoom: f32,
    _pad: f32,
    _pad2: vec2<f32>,
};
@group(0) @binding(0) var<uniform> cam: Camera;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    // PalFX multiply rgb + colour saturation (1 = untouched, 0 = greyscale)
    @location(3) fx_mul: vec4<f32>,
    // PalFX add rgb + invert flag
    @location(4) fx_add: vec4<f32>,
    // atlas rectangle [x, y, w, h] sampled as the whole texture (w = 0: none)
    @location(5) rect: vec4<u32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) fx_mul: vec4<f32>,
    @location(3) fx_add: vec4<f32>,
    @location(4) @interpolate(flat) rect: vec4<u32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let p = (in.pos - cam.center) * cam.zoom / (cam.screen * 0.5);
    out.clip = vec4<f32>(p.x, -p.y, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    out.fx_mul = in.fx_mul;
    out.fx_add = in.fx_add;
    out.rect = in.rect;
    return out;
}

// Apply PalFX-style tint, modulate, premultiply alpha.
// color.a scales the source; fx_mul.a is colour saturation (+2 when inverting);
// fx_add.a is the destination scale for Add/Sub blends, or -1 for normal alpha.
fn finish(c_in: vec4<f32>, in: VsOut) -> vec4<f32> {
    // MUGEN / Ikemen order: invert, colour (the mean of r, g, b), add, then
    // multiply: palfx add = 255 whitens even with mul < 256
    var rgb = c_in.rgb;
    let invert = in.fx_mul.a >= 2.0;
    let sat = select(in.fx_mul.a, in.fx_mul.a - 2.0, invert);
    if (invert) {
        rgb = vec3<f32>(1.0) - rgb;
    }
    let grey = (rgb.r + rgb.g + rgb.b) / 3.0;
    rgb = mix(vec3<f32>(grey), rgb, sat);
    rgb = (rgb + in.fx_add.rgb) * in.fx_mul.rgb;
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * in.color.rgb;
    let a = c_in.a * in.color.a;
    let out_a = select(c_in.a * (1.0 - in.fx_add.a), a, in.fx_add.a < 0.0);
    return vec4<f32>(rgb * a, out_a);
}

// indexed sprite: R8Uint texture + 256x1 palette
@group(1) @binding(0) var idx_tex: texture_2d<u32>;
@group(1) @binding(1) var pal_tex: texture_2d<f32>;

@fragment
fn fs_indexed(in: VsOut) -> @location(0) vec4<f32> {
    // a glyph of an atlas page is sampled with its own size and origin, so
    // its pixels come out exactly as from a texture of its own
    let whole = in.rect.z == 0u;
    let dim = select(vec2<f32>(f32(in.rect.z), f32(in.rect.w)), vec2<f32>(textureDimensions(idx_tex)), whole);
    let origin = select(vec2<i32>(i32(in.rect.x), i32(in.rect.y)), vec2<i32>(0, 0), whole);
    let texel = origin + vec2<i32>(clamp(in.uv * dim, vec2<f32>(0.0), dim - vec2<f32>(1.0)));
    let i = textureLoad(idx_tex, texel, 0).r;
    let c = textureLoad(pal_tex, vec2<i32>(i32(i), 0), 0);
    return finish(c, in);
}

// rgba sprite, or solid color via 1x1 white
@group(1) @binding(0) var rgba_tex: texture_2d<f32>;
@group(1) @binding(1) var rgba_samp: sampler;

@fragment
fn fs_rgba(in: VsOut) -> @location(0) vec4<f32> {
    return finish(textureSample(rgba_tex, rgba_samp, in.uv), in);
}

// low-spec mode: the frame rendered at a lower resolution, copied to the
// window as it is (no tint, no premultiply; the pipeline does not blend)
@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(rgba_tex, rgba_samp, in.uv);
}

// ---- distance-field fonts: a glyph's texels say how far its edge is (128 on
// it, more inside), so one cut stays sharp at any size. The bank's palette
// holds its look: 1 / 2 the face at the top / bottom, 3 the outline, 4 the
// glow, 5 their widths (r: outline, g: glow, in 1/16 texel) and the reach of
// the field (b, in texels).

fn field_at(p: vec2<i32>) -> f32 {
    return f32(textureLoad(idx_tex, p, 0).r);
}

@fragment
fn fs_sdf(in: VsOut) -> @location(0) vec4<f32> {
    let whole = in.rect.z == 0u;
    let dim = select(vec2<f32>(f32(in.rect.z), f32(in.rect.w)), vec2<f32>(textureDimensions(idx_tex)), whole);
    let origin = select(vec2<i32>(i32(in.rect.x), i32(in.rect.y)), vec2<i32>(0, 0), whole);
    let g = in.uv * dim;
    // texels a screen pixel covers
    let per = max(0.5 * (length(dpdx(g)) + length(dpdy(g))), 0.001);
    let at = clamp(g - vec2<f32>(0.5), vec2<f32>(0.0), dim - vec2<f32>(1.0));
    let base = floor(at);
    let f = at - base;
    let i = origin + vec2<i32>(base);
    let j = min(i + vec2<i32>(1, 1), origin + vec2<i32>(dim) - vec2<i32>(1, 1));
    let top = mix(field_at(i), field_at(vec2<i32>(j.x, i.y)), f.x);
    let bottom = mix(field_at(vec2<i32>(i.x, j.y)), field_at(j), f.x);
    let widths = textureLoad(pal_tex, vec2<i32>(5, 0), 0) * 255.0;
    let d = (mix(top, bottom, f.y) - 128.0) / 127.0 * widths.b;
    // fx_mul.r: 0 the whole glyph, 1 what lies behind the face, 2 the face
    let part = in.fx_mul.r;
    var rgb = vec3<f32>(0.0);
    var a = 0.0;
    if (part < 1.5) {
        let glow = textureLoad(pal_tex, vec2<i32>(4, 0), 0);
        let reach = max(widths.g / 16.0, 0.001);
        let near = clamp(1.0 + d / reach, 0.0, 1.0);
        a = glow.a * near * near;
        rgb = glow.rgb * a;
        let line = textureLoad(pal_tex, vec2<i32>(3, 0), 0);
        let o = line.a * clamp(0.5 + (d + widths.r / 16.0) / per, 0.0, 1.0);
        rgb = rgb * (1.0 - o) + line.rgb * o;
        a = a + o - a * o;
    }
    if (part < 0.5 || part > 1.5) {
        let first = textureLoad(pal_tex, vec2<i32>(1, 0), 0);
        let last = textureLoad(pal_tex, vec2<i32>(2, 0), 0);
        let face = mix(first, last, smoothstep(0.25, 0.75, in.uv.y));
        let c = face.a * clamp(0.5 + d / per, 0.0, 1.0);
        rgb = rgb * (1.0 - c) + face.rgb * c;
        a = a + c - a * c;
    }
    return vec4<f32>(rgb * in.color.rgb, a) * in.color.a;
}

// ---- shapes: boxes drawn from their distance field (`Renderer::shape`).
// uv: units from the box's top left corner; color / fx_mul: the fill at its
// start and end; fx_add: the edge; rect: width, height and radius in 1/8 units,
// then the edge's (or the glow's) width in 1/4 units with flags above it.

fn box_dist(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// half a step of an 8-bit channel, to break the bands of dark blends
fn grain(p: vec2<f32>) -> f32 {
    return (fract(52.9829189 * fract(dot(floor(p), vec2<f32>(0.06711056, 0.00583715)))) - 0.5) / 255.0;
}

@fragment
fn fs_shape(in: VsOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(f32(in.rect.x), f32(in.rect.y)) / 8.0;
    let width = f32(in.rect.w & 255u) / 4.0;
    let flags = in.rect.w >> 8u;
    let d = box_dist(in.uv - size * 0.5, size * 0.5, f32(in.rect.z) / 8.0);
    let per = max(fwidth(d), 0.0001);
    let at = clamp(in.uv / max(size, vec2<f32>(0.001)), vec2<f32>(0.0), vec2<f32>(1.0));
    let add = (flags & 16u) != 0u;
    if ((flags & 8u) != 0u) {
        let k = 1.0 - clamp(d / max(width, 0.01), 0.0, 1.0);
        let a = in.color.a * k * k * k * clamp(0.5 + d / per, 0.0, 1.0);
        return vec4<f32>(in.color.rgb * a, select(a, 0.0, add));
    }
    let t = select(at.y, at.x, (flags & 1u) != 0u);
    let cover = clamp(0.5 - d / per, 0.0, 1.0);
    let first = vec4<f32>(in.color.rgb * in.color.a, in.color.a);
    let last = vec4<f32>(in.fx_mul.rgb * in.fx_mul.a, in.fx_mul.a);
    var c = mix(first, last, t) * cover;
    // where the edge is lit from: everywhere, the top, the left, the right
    let side = (flags >> 1u) & 3u;
    var lit = 1.0;
    if (side == 1u) { lit = 1.0 - 0.8 * at.y; }
    if (side == 2u) { lit = 1.0 - 0.88 * smoothstep(0.0, 0.7, at.x); }
    if (side == 3u) { lit = 1.0 - 0.88 * smoothstep(0.0, 0.7, 1.0 - at.x); }
    let inner = clamp(0.5 - (d + width) / per, 0.0, 1.0);
    let e = in.fx_add.a * lit * (cover - inner);
    c = vec4<f32>(c.rgb * (1.0 - e) + in.fx_add.rgb * e, c.a + e - c.a * e);
    let rgb = c.rgb + vec3<f32>(grain(in.clip.xy)) * c.a;
    return vec4<f32>(rgb, select(c.a, 0.0, add));
}

// ---- effects painted by the GPU (`Renderer::fx`). uv: units from the top
// left corner; color: the first colour and the strength; fx_mul: the second
// colour and the time in seconds; fx_add: the effect's own numbers; rect:
// width and height in 1/4 units, the effect, 1 = added to what is behind.

fn hash12(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    q = q + dot(q, q.yzx + vec3<f32>(33.33));
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash12(i), hash12(i + vec2<f32>(1.0, 0.0)), u.x);
    let b = mix(hash12(i + vec2<f32>(0.0, 1.0)), hash12(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(a, b, u.y);
}

// Two energies pushing against each other. n: where they meet (share of the
// width), its lean (in heights), how much colour the sides carry, the light
// where they meet.
fn clash(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let p = uv / size.y;
    // (a whole screen of this runs on phones: the noise a line of the seam
    // needs is only worked out next to it)
    let bend = 0.022 * sin(p.y * 4.3 + t * 0.61) + 0.014 * sin(p.y * 8.9 - t * 0.83);
    var s = p.x - n.x * size.x / size.y - (0.5 - p.y) * n.y - bend;
    let close = min(n.w, 1.0) * (1.0 - smoothstep(0.18, 0.3, abs(s)));
    var beat = 0.0;
    if (close > 0.0) {
        s = s - close * (noise(vec2<f32>(p.y * 11.0 - t * 1.7, t * 2.3)) - 0.5) * 0.035;
        beat = close * (0.72 + 0.56 * noise(vec2<f32>(p.y * 13.0 - t * 3.1, t * 3.7)));
    }
    let far = abs(s);
    let cold = step(0.0, s);
    let own = mix(a, b, cold);
    // broad slanted planes, then streams running to the middle
    let plane = fract(p.x * 1.15 + p.y * n.y * 1.15 + 0.13 + (0.5 - cold) * t * 0.03);
    let step1 = smoothstep(0.498, 0.502, plane) * 0.5 + smoothstep(0.748, 0.752, plane) * 0.5;
    let run = far * 1.5 + t * 0.42;
    let lane = p.y * 6.5 + s * 0.9 + cold * 41.0;
    let stream = smoothstep(0.42, 0.95, noise(vec2<f32>(run, lane)) * 0.62 + noise(vec2<f32>(run * 2.4 + 9.0, lane * 2.7)) * 0.42);
    let near = exp(-far * 1.7);
    var rgb = own * (0.055 + n.z * (0.2 + 0.5 * near) + 0.05 * step1 * (0.4 + n.z));
    rgb = rgb + own * stream * (0.07 + n.z * 0.55) * (0.35 + near);
    // the planes sink into the dark at the foot, the light between them stays
    rgb = mix(rgb, vec3<f32>(0.02, 0.027, 0.058), 0.74 * smoothstep(0.3, 1.0, p.y));
    rgb = rgb + mix(own, vec3<f32>(1.0), 0.35) * exp(-far * 7.5) * 0.55 * n.w;
    rgb = rgb + vec3<f32>(1.0, 0.95, 0.88) * exp(-far * 46.0) * beat * n.w;
    return vec4<f32>(rgb, 1.0);
}

// A dark ground torn from top to foot. n: where (share of the width), its lean
// (in heights), how much colour the sides carry, the light of the tear. No
// noise on purpose: it fills whole screens on phones.
fn rift(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let p = uv / size.y;
    // a broken line: two saw teeth of different length
    let tooth = abs(fract(p.y * 2.3 + 0.2) - 0.5) * 0.17 + abs(fract(p.y * 5.9 + 0.6) - 0.5) * 0.06;
    let s = p.x - n.x * size.x / size.y - (0.5 - p.y) * n.y - tooth + 0.057;
    let far = abs(s);
    let right = step(0.0, s);
    let own = mix(a, b, right);
    // the ground: flat planes leaning like the tear
    let q = p.x + p.y * n.y;
    let plane = step(0.5, fract(q * 0.9 + 0.1)) * 0.012 + step(0.72, fract(q * 0.9 + 0.1)) * 0.012;
    var rgb = vec3<f32>(0.036, 0.033, 0.046) + vec3<f32>(plane);
    rgb = rgb + own * n.z * (0.32 * exp(-far * 3.2) + 0.05 * (1.0 - p.y));
    // splinters: leaning cells that light up near the tear and drift off it
    let g = vec2<f32>((q + (0.5 - right) * t * 0.035) * 9.0, p.y * 13.0);
    let h = hash12(floor(g));
    let f = fract(g);
    let bit = step(0.86, h) * step(f.x, 0.35 + 0.6 * fract(h * 7.0)) * step(abs(f.y - 0.5), 0.12 + 0.3 * fract(h * 31.0));
    rgb = rgb + mix(own, vec3<f32>(1.0), step(0.965, h) * 0.7) * bit * n.w * exp(-far * 4.5) * (0.6 + 0.4 * sin(t * 2.0 + h * 90.0));
    // the tear: white, with a colour each side
    let core = 1.0 - smoothstep(0.004, 0.0065, far - 0.006 * sin(p.y * 9.0));
    let rim = 1.0 - smoothstep(0.013, 0.016, far);
    rgb = mix(rgb, own, rim * min(n.w, 1.0));
    rgb = mix(rgb, vec3<f32>(1.0), core * min(n.w, 1.0));
    return vec4<f32>(rgb, 1.0);
}

// A graphite ground under one leaning beam, with a thin line of each other
// colour beside it. n: where the beam is (share of the width), its lean (in
// heights), how strong it is, the light of the lines. No noise on purpose.
fn strike(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let p = uv / size.y;
    let q = p.x + p.y * n.y;
    let s = q - n.x * size.x / size.y - 0.5 * n.y;
    // the ground: wide planes, lighter at the top
    let plane = step(0.5, fract(q * 0.55 + 0.3)) * 0.014;
    var rgb = vec3<f32>(0.05, 0.05, 0.058) * (1.35 - 0.8 * p.y) + vec3<f32>(plane);
    // the beam fades towards the foot; fine stripes run down in it
    let half_w = 0.085;
    let body = 1.0 - smoothstep(half_w, half_w + 0.003, abs(s));
    let stripes = 0.86 + 0.14 * step(0.5, fract(s * 46.0));
    let run = 0.82 + 0.18 * smoothstep(0.75, 1.0, fract(p.y * 0.7 - t * 0.09 + floor(s * 23.0) * 0.37));
    rgb = mix(rgb, a * stripes * run, body * n.z * (1.0 - 0.62 * p.y));
    // its glow on the ground, and the two lines
    rgb = rgb + a * n.z * 0.16 * exp(-max(abs(s) - half_w, 0.0) * 5.0) * (1.0 - body);
    let white = 1.0 - smoothstep(0.0022, 0.0045, abs(s - half_w - 0.026));
    let other = 1.0 - smoothstep(0.005, 0.0075, abs(s - half_w - 0.05));
    rgb = mix(rgb, vec3<f32>(1.0), white * n.w * (1.0 - 0.5 * p.y));
    rgb = mix(rgb, b, other * n.w * (1.0 - 0.4 * p.y));
    return vec4<f32>(rgb, 1.0);
}

// Energy running along a bar. n: speed, how much of it shows, how many times
// longer than high its streaks are (0: one).
fn flow(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let p = uv / size.y / vec2<f32>(max(n.z, 1.0), 1.0);
    let x = p.x + p.y * 0.35;
    let slow = noise(vec2<f32>(x * 0.8 - t * n.x, p.y * 1.3));
    let fast = noise(vec2<f32>(x * 2.6 - t * n.x * 1.9, p.y * 2.8 + 7.0));
    let e = smoothstep(0.5, 0.98, slow * 0.6 + fast * 0.55);
    return vec4<f32>(mix(a, b, fast), e * n.y);
}

// Rays from the middle. n: how many, the clear middle (share of the height),
// turns a second.
fn burst(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let q = (uv - size * 0.5) / size.y;
    let r = length(q);
    let turn = (atan2(q.y, q.x) / 6.2831853 + 0.5 + t * n.z);
    let k = turn * n.x;
    let id = floor(k);
    let wrap = id - floor(id / n.x) * n.x;
    let h = hash12(vec2<f32>(wrap, 3.0));
    let edge = abs(k - id - 0.5) * 2.0;
    let thin = 0.25 + 0.6 * h;
    let ray = 1.0 - smoothstep(thin - 0.05, thin + 0.05 + 0.02 / max(r, 0.02), edge);
    let start = n.y * (0.8 + 0.6 * h);
    let e = ray * smoothstep(start, start + 0.12, r) * (1.0 - smoothstep(0.28, 0.5, r * (0.8 + 0.5 * h)));
    return vec4<f32>(mix(a, b, clamp(r * 2.0, 0.0, 1.0)), e);
}

// A ring running outwards. n: how far it got (0..1).
fn ring(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, n: vec4<f32>) -> vec4<f32> {
    let r = length(uv - size * 0.5) / (min(size.x, size.y) * 0.5);
    let at = 0.08 + 0.86 * (1.0 - (1.0 - n.x) * (1.0 - n.x));
    let w = 0.12 * (1.0 - n.x) + 0.006;
    let k = 1.0 - clamp(abs(r - at) / w, 0.0, 1.0);
    return vec4<f32>(mix(a, b, n.x), k * k * (1.0 - n.x));
}

// Colour closing in from the edges. n: reach (share of the height), the side
// it comes from (-1 left, 1 right, 0 all round).
fn edges(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, n: vec4<f32>) -> vec4<f32> {
    let reach = max(n.x * size.y, 1.0);
    let far = min(uv, size - uv);
    var d = min(far.x, far.y);
    if (n.y < -0.5) { d = uv.x; }
    if (n.y > 0.5) { d = size.x - uv.x; }
    let k = 1.0 - clamp(d / reach, 0.0, 1.0);
    return vec4<f32>(a, k * k);
}

// A band of light crossing a box. n: where it is (share of the width), its
// width in units, the box's radius.
fn sheen(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, n: vec4<f32>, px: f32) -> vec4<f32> {
    let k = (uv.x - n.x * size.x) / max(n.y, 0.5);
    let d = box_dist(uv - size * 0.5, size * 0.5, n.z);
    return vec4<f32>(a, exp(-k * k) * clamp(0.5 - d / px, 0.0, 1.0));
}

// Dots growing along a line. n: their pitch in units, the share they fill at
// the start and the end, the direction (0 down, 1 across).
fn dots(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, t: f32, n: vec4<f32>, px: f32) -> vec4<f32> {
    let q = vec2<f32>(uv.x + uv.y, uv.y - uv.x) * 0.70710678 / n.x + vec2<f32>(0.0, t * 0.12);
    let along = mix(uv.y / size.y, uv.x / size.x, n.w);
    // (the field ends softly at its sides)
    let ends = smoothstep(0.0, 0.2, uv.x / size.x) * smoothstep(0.0, 0.2, 1.0 - uv.x / size.x);
    let r = mix(n.y, n.z, clamp(along, 0.0, 1.0)) * 0.72 * ends;
    let d = length(fract(q) - vec2<f32>(0.5)) - r;
    return vec4<f32>(a, clamp(0.5 - d * n.x / (px * 1.6), 0.0, 1.0) * step(0.02, r));
}

// A dark (or light) veil: nothing at the top, full at the foot, soft at the
// sides. n: where it starts, where it is full (shares of the height), the
// width of the soft sides (share of the width).
fn veil(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, n: vec4<f32>) -> vec4<f32> {
    let p = uv / size;
    let side = max(n.z, 0.001);
    let ends = smoothstep(0.0, side, p.x) * smoothstep(0.0, side, 1.0 - p.x);
    return vec4<f32>(a, smoothstep(n.x, max(n.y, n.x + 0.001), p.y) * ends);
}

// Two lights running along a box's rim, over a faint line that breathes. n:
// the box's radius, the line's width in units, turns a second, how far inside
// of the box the rim is.
fn trace(uv: vec2<f32>, size: vec2<f32>, a: vec3<f32>, b: vec3<f32>, t: f32, n: vec4<f32>) -> vec4<f32> {
    let half = size * 0.5 - vec2<f32>(n.w);
    let p = uv - size * 0.5;
    let d = abs(box_dist(p, half, n.x)) / max(n.y, 0.1);
    let line = exp(-d * d) + 0.25 * exp(-d * 0.9);
    // how far around: along the top, down, back, up
    let q = clamp(p, -half, half);
    let flat = half.y - abs(q.y) < half.x - abs(q.x);
    let across = select(half.x * 3.0 + half.y * 2.0 - q.x, q.x + half.x, q.y < 0.0);
    let down = select(half.x * 4.0 + half.y * 3.0 - q.y, half.x * 2.0 + half.y + q.y, q.x > 0.0);
    let s = select(down, across, flat) / (4.0 * (half.x + half.y));
    let behind = fract((t * n.z - s) * 2.0);
    let light = exp(-behind * 9.0) + exp(-(1.0 - behind) * 70.0);
    let rest = 0.10 + 0.05 * sin(t * 1.3);
    return vec4<f32>(mix(b, a, clamp(light, 0.0, 1.0)), line * (rest + light));
}

@fragment
fn fs_fx(in: VsOut) -> @location(0) vec4<f32> {
    let size = max(vec2<f32>(f32(in.rect.x), f32(in.rect.y)) / 4.0, vec2<f32>(0.25));
    let a = in.color.rgb;
    let b = in.fx_mul.rgb;
    let t = in.fx_mul.a;
    let n = in.fx_add;
    let kind = in.rect.z;
    var c = vec4<f32>(0.0);
    // units a window pixel covers (a derivative: outside of any branch)
    let px = max(fwidth(in.uv.x), 0.0001);
    if (kind == 0u) {
        c = clash(in.uv, size, a, b, t, n);
    } else if (kind == 1u) {
        c = flow(in.uv, size, a, b, t, n);
    } else if (kind == 2u) {
        c = burst(in.uv, size, a, b, t, n);
    } else if (kind == 3u) {
        c = ring(in.uv, size, a, b, n);
    } else if (kind == 4u) {
        c = edges(in.uv, size, a, n);
    } else if (kind == 5u) {
        c = sheen(in.uv, size, a, n, px);
    } else if (kind == 8u) {
        c = rift(in.uv, size, a, b, t, n);
    } else if (kind == 9u) {
        c = strike(in.uv, size, a, b, t, n);
    } else if (kind == 10u) {
        c = trace(in.uv, size, a, b, t, n);
    } else if (kind == 7u) {
        c = veil(in.uv, size, a, n);
    } else {
        c = dots(in.uv, size, a, t, n, px);
    }
    let k = clamp(c.a, 0.0, 1.0) * in.color.a;
    let rgb = clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * k + vec3<f32>(grain(in.clip.xy)) * k;
    return vec4<f32>(rgb, select(k, 0.0, in.rect.w == 1u));
}
