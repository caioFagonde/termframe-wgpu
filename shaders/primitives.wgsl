struct Primitive {
    center_half_size: vec4<f32>,
    color: vec4<f32>,
    radius_stroke_kind: vec4<f32>,
};
@group(0) @binding(0) var<storage, read> primitives: array<Primitive>;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) primitive_index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> Output {
    let corners = array<vec2<f32>, 6>(
        vec2(-1.0,-1.0), vec2(1.0,-1.0), vec2(1.0,1.0),
        vec2(-1.0,-1.0), vec2(1.0,1.0), vec2(-1.0,1.0)
    );
    let primitive = primitives[ii];
    var output: Output;
    output.local = corners[vi];
    output.position = vec4(primitive.center_half_size.xy + output.local * primitive.center_half_size.zw, 0.0, 1.0);
    output.primitive_index = ii;
    return output;
}

@fragment
fn fs_main(input: Output) -> @location(0) vec4<f32> {
    let primitive = primitives[input.primitive_index];
    let kind = primitive.radius_stroke_kind.z;
    var distance = max(abs(input.local.x), abs(input.local.y)) - 1.0;
    if (kind > 0.5) { distance = length(input.local) - 1.0; }
    let feather = max(fwidth(distance), 0.001);
    var alpha = 1.0 - smoothstep(-feather, feather, distance);
    let stroke = primitive.radius_stroke_kind.y;
    if (stroke > 0.0) {
        let inner = abs(distance) - stroke;
        alpha = 1.0 - smoothstep(-feather, feather, inner);
    }
    return vec4(primitive.color.rgb, primitive.color.a * alpha);
}
