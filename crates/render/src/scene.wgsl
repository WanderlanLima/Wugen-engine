struct Scene {
    matrix: mat4x4<f32>,
    // PalFX multiply rgb + colour saturation
    fx_mul: vec4<f32>,
    // PalFX add rgb + 1 when inverting
    fx_add: vec4<f32>,
    // the power of the light painted on the model (1 = as it is)
    light: vec4<f32>,
    // what stands nearer than x and over the height y is left out: z is a
    // stage unit's inverse (0 = nothing is), w the model's upright scale
    open: vec4<f32>,
};
@group(0) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // how much nearer than that, and how far over it (320x240 units)
    @location(2) before: vec2<f32>,
};

@vertex
fn vs_main(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> VsOut {
    var out: VsOut;
    out.clip = scene.matrix * vec4<f32>(pos, 1.0);
    out.uv = uv;
    out.color = vec4<f32>(pow(max(color.rgb, vec3<f32>(0.0001)), scene.light.rgb), color.a);
    out.before = vec2<f32>(scene.open.x - out.clip.w, pos.y * scene.open.w - scene.open.y) * scene.open.z;
    return out;
}

// is this one of the grains gone from what stands before the fight?
fn gone(in: VsOut) -> bool {
    let d = in.before.x;
    let a = clamp((d - 14.0) / 40.0, 0.0, 1.0) * clamp((in.before.y - 12.0 - d * 0.12) / 14.0, 0.0, 1.0);
    let p = floor(in.clip.xy);
    let grain = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    return a > grain * 0.98 + 0.01;
}

// the same order as the sprites' `finish`: invert, colour, add, multiply
fn tinted(c: vec3<f32>) -> vec3<f32> {
    var rgb = mix(c, vec3<f32>(1.0) - c, scene.fx_add.a);
    let grey = (rgb.r + rgb.g + rgb.b) / 3.0;
    rgb = mix(vec3<f32>(grey), rgb, scene.fx_mul.a);
    return clamp((rgb + scene.fx_add.rgb) * scene.fx_mul.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_solid(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(tinted((textureSample(tex, samp, in.uv) * in.color).rgb), 1.0);
}

@fragment
fn fs_open(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (gone(in)) {
        discard;
    }
    return vec4<f32>(tinted(c.rgb), 1.0);
}

@fragment
fn fs_cut(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (c.a < 0.5 || gone(in)) {
        discard;
    }
    return vec4<f32>(tinted(c.rgb), 1.0);
}

@fragment
fn fs_blend(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (gone(in)) {
        discard;
    }
    return vec4<f32>(tinted(c.rgb), c.a);
}
