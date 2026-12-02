struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) section_distance: f32,
    @location(2) @interpolate(flat) encoded: f32,
}
@group(0) @binding(0) var pixels: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;

@vertex fn vertex(@location(0) position: vec4<f32>, @location(1) uv: vec2<f32>, @location(2) section_distance: f32, @location(3) encoded: f32) -> VertexOut {
    return VertexOut(position, uv, section_distance, encoded);
}
@fragment fn fragment(i: VertexOut) -> @location(0) vec4<f32> {
    let color = textureSample(pixels, linear_sampler, i.uv);
    if i.section_distance < 0.0 || color.a <= 0.0 { discard; }
    if i.encoded > 0.5 {
        let rgb = clamp(color.rgb / color.a, vec3<f32>(0.0), vec3<f32>(1.0));
        let linear = select(pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)), rgb / 12.92, rgb <= vec3<f32>(0.04045));
        return vec4<f32>(linear * color.a, color.a);
    }
    return color;
}
