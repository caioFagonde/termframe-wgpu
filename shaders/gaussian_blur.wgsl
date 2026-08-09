struct BlurSettings {
    direction: vec2<i32>,
    size: vec2<u32>,
};
@group(0) @binding(0) var input_image: texture_2d<f32>;
@group(0) @binding(1) var output_image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> settings: BlurSettings;

@compute @workgroup_size(8, 8, 1)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= settings.size.x || id.y >= settings.size.y) { return; }
    let center = vec2<i32>(id.xy);
    let weights = array<f32, 5>(0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);
    var color = textureLoad(input_image, center, 0) * weights[0];
    for (var i = 1; i < 5; i += 1) {
        let delta = settings.direction * i;
        let hi = clamp(center + delta, vec2(0), vec2<i32>(settings.size) - vec2(1));
        let lo = clamp(center - delta, vec2(0), vec2<i32>(settings.size) - vec2(1));
        color += (textureLoad(input_image, hi, 0) + textureLoad(input_image, lo, 0)) * weights[i];
    }
    textureStore(output_image, center, color);
}
