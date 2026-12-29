struct Scene {
    matrix: mat4x4<f32>,
    // PalFX multiply rgb + colour saturation
    fx_mul: vec4<f32>,
    // PalFX add rgb + 1 when inverting
    fx_add: vec4<f32>,
    // the power of the light painted on the model (1 = as it is)
    light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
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
    return out;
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
fn fs_cut(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    if (c.a < 0.5) {
        discard;
    }
    return vec4<f32>(tinted(c.rgb), 1.0);
}

@fragment
fn fs_blend(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv) * in.color;
    return vec4<f32>(tinted(c.rgb), c.a);
}
