// Compact geometry uses authored straight sRGB8. Blend in linear light into a
// transparent sRGB attachment; the resolved texture contains premultiplied RGB.
struct GeometryUniform { size: vec4<f32> }
@group(0) @binding(0) var<uniform> geometry: GeometryUniform;
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    return select(pow((value + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)),
                  value / 12.92, value <= vec3<f32>(0.04045));
}
@vertex fn vs_main(@location(0) position: vec2<f32>, @location(1) color: vec4<f32>) -> VertexOutput {
    var output: VertexOutput;
    output.position = vec4<f32>(position.x / geometry.size.x * 2.0 - 1.0,
                               1.0 - position.y / geometry.size.y * 2.0, 0.0, 1.0);
    output.color = vec4<f32>(srgb_to_linear(color.rgb), color.a);
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return input.color;
}
