@group(1) @binding(0) var hdr: texture_2d<f32>;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u); let y = f32(index & 2u);
    return vec4<f32>(x*2.0-1.0, 1.0-y*2.0, 0.0, 1.0);
}
@fragment fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    if camera.content_rect.w > 0.0 && (any(position.xy < camera.content_rect.xy)
        || any(position.xy >= camera.content_rect.xy + camera.content_rect.zw)) {
        return vec4<f32>(0.008, 0.012, 0.018, 1.0);
    }
    let color = textureLoad(hdr, vec2<i32>(position.xy), 0);
    if color.a <= 0.0 {
        if camera.display_background.w >= 0.0 { return camera.display_background; }
        return vec4<f32>(0.0);
    }
    var rgb = max(color.rgb / color.a, vec3<f32>(0.0));
    if camera.settings.x == 1.0 { rgb *= camera.settings.y; }
    if camera.settings.w > 0.0 {
        // ACES fitted display curve; scene radiance is blended in linear HDR before this pass.
        rgb = clamp((rgb*(2.51*rgb+0.03))/(rgb*(2.43*rgb+0.59)+0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if camera.display_background.w >= 0.0 {
        let coverage = clamp(color.a, 0.0, 1.0);
        let mapped = rgb * coverage + camera.display_background.rgb * (1.0 - coverage);
        let alpha = select(coverage, 1.0, camera.display_background.w > 0.0);
        return vec4<f32>(mapped, alpha);
    }
    return vec4<f32>(rgb * color.a, color.a);
}
