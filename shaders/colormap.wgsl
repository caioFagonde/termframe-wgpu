struct FieldSettings {
    range_contours_opacity: vec4<f32>,
};
@group(0) @binding(0) var field_texture: texture_2d<f32>;
@group(0) @binding(1) var field_sampler: sampler;
@group(0) @binding(2) var<uniform> settings: FieldSettings;

struct Output { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Output {
    let p = array<vec2<f32>, 3>(vec2(-1.0,-1.0), vec2(3.0,-1.0), vec2(-1.0,3.0));
    var o: Output;
    o.position = vec4(p[i], 0.0, 1.0);
    o.uv = p[i] * vec2(0.5,-0.5) + vec2(0.5,0.5);
    return o;
}

// Turbo-inspired map with monotonic luminance at the low end and a bright peak.
fn scientific_color(t0: f32) -> vec3<f32> {
    let t = clamp(t0, 0.0, 1.0);
    let c0 = vec3(0.04, 0.18, 0.42);
    let c1 = vec3(0.02, 0.78, 0.86);
    let c2 = vec3(0.94, 0.18, 0.82);
    let c3 = vec3(1.00, 0.92, 0.18);
    if (t < 0.333333) { return mix(c0, c1, t * 3.0); }
    if (t < 0.666667) { return mix(c1, c2, (t - 0.333333) * 3.0); }
    return mix(c2, c3, (t - 0.666667) * 3.0);
}

@fragment
fn fs_main(input: Output) -> @location(0) vec4<f32> {
    let raw = textureSample(field_texture, field_sampler, input.uv).r;
    let low = settings.range_contours_opacity.x;
    let high = max(settings.range_contours_opacity.y, low + 1e-6);
    let value = clamp((raw - low) / (high - low), 0.0, 1.0);
    let contour_count = max(settings.range_contours_opacity.z, 1.0);
    let phase = abs(fract(value * contour_count) - 0.5);
    let line = 1.0 - smoothstep(0.38, 0.49, phase);
    let color = scientific_color(value) + line * 0.15;
    return vec4(color, settings.range_contours_opacity.w);
}
