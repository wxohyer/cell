@group(1) @binding(0) var hdr: texture_2d<f32>;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u); let y = f32(index & 2u);
    return vec4<f32>(x*2.0-1.0, 1.0-y*2.0, 0.0, 1.0);
}
@fragment fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let color = textureLoad(hdr, vec2<i32>(position.xy), 0);
    if color.a <= 0.0 { return vec4<f32>(0.0); }
    var rgb = max(color.rgb / color.a, vec3<f32>(0.0));
    if camera.settings.x == 1.0 { rgb *= camera.settings.y; }
    if camera.settings.w > 0.0 {
        // ACES fitted display curve; scene radiance is blended in linear HDR before this pass.
        rgb = clamp((rgb*(2.51*rgb+0.03))/(rgb*(2.43*rgb+0.59)+0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(rgb * color.a, color.a);
}
