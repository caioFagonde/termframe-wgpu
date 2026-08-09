struct ToneMapUniforms {
    exposure_gamma_dither: vec4<f32>,
};
@group(0) @binding(0) var hdr_texture: texture_2d<f32>;
@group(0) @binding(1) var hdr_sampler: sampler;
@group(0) @binding(2) var<uniform> settings: ToneMapUniforms;

struct Output { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Output {
    let p = array<vec2<f32>, 3>(vec2(-1.0,-1.0), vec2(3.0,-1.0), vec2(-1.0,3.0));
    var o: Output;
    o.position = vec4(p[i], 0.0, 1.0);
    o.uv = p[i] * vec2(0.5,-0.5) + vec2(0.5,0.5);
    return o;
}

fn aces_fitted(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3(0.0), vec3(1.0));
}

fn hash12(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3(p.xyx) * 0.1031);
    let q = p3 + dot(p3, p3.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

@fragment
fn fs_main(input: Output) -> @location(0) vec4<f32> {
    let exposure = exp2(settings.exposure_gamma_dither.x);
    let gamma = max(settings.exposure_gamma_dither.y, 0.1);
    let dither = settings.exposure_gamma_dither.z;
    let hdr = textureSample(hdr_texture, hdr_sampler, input.uv).rgb * exposure;
    var mapped = pow(aces_fitted(hdr), vec3(1.0 / gamma));
    mapped += (hash12(input.position.xy) - 0.5) * dither / 255.0;
    return vec4(mapped, 1.0);
}
