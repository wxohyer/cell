struct Camera { view_projection: mat4x4<f32> };
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) model0: vec4<f32>,
    @location(3) model1: vec4<f32>,
    @location(4) model2: vec4<f32>,
    @location(5) model3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) scale_offset: vec4<f32>,
    @location(8) rotation_address: vec4<f32>,
    @location(9) atlas: vec4<f32>,
};
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) scale_offset: vec4<f32>,
    @location(3) rotation_address: vec4<f32>,
    @location(4) atlas: vec4<f32>,
};
@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let model = mat4x4<f32>(input.model0,input.model1,input.model2,input.model3);
    output.position = camera.view_projection * model * vec4<f32>(input.position,1.0);
    output.uv = input.uv;
    output.color = input.color;
    output.scale_offset = input.scale_offset;
    output.rotation_address = input.rotation_address;
    output.atlas = input.atlas;
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let p = (input.uv - vec2<f32>(0.5)) * input.scale_offset.xy;
    let c = input.rotation_address.x;
    let s = input.rotation_address.y;
    var q = vec2<f32>(c*p.x - s*p.y, s*p.x + c*p.y) + vec2<f32>(0.5) + input.scale_offset.zw;
    if input.rotation_address.z > 0.5 { q = fract(q); }
    else { q = clamp(q,vec2<f32>(0.0),vec2<f32>(1.0)); }
    let uv = mix(input.atlas.xy,input.atlas.zw,q);
    // Base level only: no atlas mip can include neighboring cells. sRGB decoding is hardware-owned.
    let texel = textureSampleLevel(image,image_sampler,uv,0.0);
    let alpha = texel.a * input.color.a;
    return vec4<f32>(texel.rgb * input.color.rgb * alpha,alpha);
}
