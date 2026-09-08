// D2 base-color preview. Both factors and vertex colors are linear; sRGB texture sampling decodes.
struct Camera { view_projection: mat4x4<f32> }
struct Material {
    color: vec4<f32>,
    offset_scale: vec4<f32>,
    params: vec4<f32>,
    uv_set: vec4<u32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv0: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) uv2: vec2<f32>,
    @location(5) uv3: vec2<f32>,
    @location(6) world0: vec4<f32>,
    @location(7) world1: vec4<f32>,
    @location(8) world2: vec4<f32>,
    @location(9) world3: vec4<f32>,
}
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv01: vec4<f32>,
    @location(2) uv23: vec4<f32>,
}
@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let world = mat4x4<f32>(input.world0, input.world1, input.world2, input.world3);
    output.position = camera.view_projection * world * vec4<f32>(input.position, 1.0);
    output.color = input.color;
    output.uv01 = vec4<f32>(input.uv0, input.uv1);
    output.uv23 = vec4<f32>(input.uv2, input.uv3);
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let all_uv = array<vec2<f32>, 4>(input.uv01.xy, input.uv01.zw, input.uv23.xy, input.uv23.zw);
    let scaled = all_uv[material.uv_set.x] * material.offset_scale.zw;
    let uv = material.offset_scale.xy + vec2<f32>(
        material.params.x * scaled.x - material.params.y * scaled.y,
        material.params.y * scaled.x + material.params.x * scaled.y);
    let color = material.color * input.color * textureSample(base_texture, base_sampler, uv);
    if material.params.w == 1.0 && color.a < material.params.z { discard; }
    var alpha = 1.0;
    if material.params.w == 2.0 { alpha = color.a; }
    // Output/display profile is identity in linear [0,1]; the sRGB target encodes storage only.
    return vec4<f32>(color.rgb * alpha, alpha);
}
