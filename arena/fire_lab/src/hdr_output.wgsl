// 在同一线性 HDR 表面合成舞台和烟火后，再应用网页的 ACES 显示变换。
@group(0) @binding(0) var scene_color: texture_2d<f32>;

@vertex
fn fullscreen_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let vertices = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
    return vec4f(vertices[index], 0., 1.);
}

fn display_transform(color: vec3f) -> vec3f {
    // Fire Pro 的 ACES 显示变换使用 AP1 工作空间。
    let input_matrix = mat3x3f(
        vec3f(0.59719, 0.07600, 0.02840),
        vec3f(0.35458, 0.90834, 0.13383),
        vec3f(0.04823, 0.01566, 0.83777));
    let output_matrix = mat3x3f(
        vec3f(1.60475, -0.10208, -0.00327),
        vec3f(-0.53108, 1.10813, -0.07276),
        vec3f(-0.07367, -0.00605, 1.07602));
    let v = input_matrix * (max(vec3f(0.), color) / 0.6);
    let mapped = (v * (v + 0.0245786) - 0.000090537)
        / (v * (0.983729 * v + 0.4329510) + 0.238081);
    return clamp(output_matrix * mapped, vec3f(0.0), vec3f(1.0));
}

@fragment
fn display_fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let linear = textureLoad(scene_color, vec2i(pixel.xy), 0);
    return vec4f(display_transform(linear.rgb), linear.a);
}
