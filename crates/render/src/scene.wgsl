struct Scene {
    matrix: mat4x4<f32>,
    // PalFX multiply rgb + colour saturation
    fx_mul: vec4<f32>,
    // PalFX add rgb + 1 when inverting
    fx_add: vec4<f32>,
    // the power of the light painted on the model (1 = as it is)
    // and how much more of it there is (1 = as it is)
    light: vec4<f32>,
    // what stands nearer than x and over the height y is left out: z is a
    // stage unit's inverse (0 = nothing is), w the model's upright scale
    open: vec4<f32>,
    // half of what is seen at distance 1, the camera's height, the nearest
    // it sees (the furthest is the light's w)
    half: vec4<f32>,
    // the fighters: place on the screen, how far, floor (far 0 = nobody)
    who: array<vec4<f32>, 4>,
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
    // the place on the screen times how far, how far, and how high
    @location(3) at: vec4<f32>,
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
    out.color = vec4<f32>(pow(max(color.rgb, vec3<f32>(0.0001)), vec3<f32>(scene.light.x)), color.a);
    out.before = vec2<f32>(scene.open.x - out.clip.w, pos.y * scene.open.w - scene.open.y) * scene.open.z;
    out.at = vec4<f32>(out.clip.xyw, pos.y * scene.open.w);
    return out;
}

// how much of what is `d` nearer than a fighter and `h` over its floor goes
fn thin(d: f32, h: f32) -> f32 {
    return clamp((d - 14.0) / 40.0, 0.0, 1.0) * clamp((h - 12.0 - d * 0.12) / 14.0, 0.0, 1.0);
}

// is this one of the grains gone from what stands before the fight?
fn gone(in: VsOut) -> bool {
    var a = thin(in.before.x, in.before.y);
    // about each fighter, whatever is before that one
    let on = in.at.xy / in.at.z;
    for (var i = 0; i < 4; i++) {
        let w = scene.who[i];
        if (w.z > 0.0 && scene.open.z > 0.0) {
            let off = length((on - w.xy) * scene.half.xy) * w.z * scene.open.z;
            let near = thin((w.z - in.at.z) * scene.open.z, (in.at.w - w.w) * scene.open.z);
            a = max(a, near * clamp((66.0 - off) / 22.0, 0.0, 1.0));
        }
    }
    let p = floor(in.clip.xy);
    let grain = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    return a > grain * 0.98 + 0.01;
}

// a dark stage with more light: what is bright nears white and never passes it
fn lit(c: vec3<f32>) -> vec3<f32> {
    if (scene.light.y == 1.0) {
        return c;
    }
    return vec3<f32>(1.0) - pow(max(vec3<f32>(1.0) - c, vec3<f32>(0.0001)), vec3<f32>(scene.light.y));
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
    return vec4<f32>(tinted(lit((textureSample(tex, samp, in.uv) * in.color).rgb)), 1.0);
}

struct Open {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

// how far under the floor what is behind something gone may be, in units of
// 320x240: any lower it is the sky's own bottom
const UNDER: f32 = 400.0;

// what is gone stays as a thing that far under the floor, or the furthest
// there is: seen only where a stage has nothing better behind it
fn behind(in: VsOut) -> f32 {
    let fall = scene.half.z - in.at.w;
    let most = scene.half.z - scene.open.y + UNDER / scene.open.z;
    if (scene.open.z <= 0.0 || fall <= 0.0 || most <= fall) {
        return 1.0;
    }
    let far = in.at.z * most / fall;
    let last = scene.light.w;
    return clamp(last * (far - scene.half.w) / ((last - scene.half.w) * far), 0.0, 1.0);
}

@fragment
fn fs_open(in: VsOut) -> Open {
    let c = textureSample(tex, samp, in.uv) * in.color;
    var out: Open;
    out.color = vec4<f32>(tinted(lit(c.rgb)), 1.0);
    out.depth = select(in.clip.z, behind(in), gone(in));
    return out;
}

@fragment
fn fs_cut(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (c.a < 0.5 || gone(in)) {
        discard;
    }
    return vec4<f32>(tinted(lit(c.rgb)), 1.0);
}

@fragment
fn fs_blend(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (gone(in)) {
        discard;
    }
    return vec4<f32>(tinted(lit(c.rgb)), c.a);
}
