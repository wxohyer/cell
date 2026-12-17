@group(0) @binding(4) var studio_backdrop: texture_2d<f32>;
@group(0) @binding(5) var studio_backdrop_sampler: sampler;

struct BackgroundVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> BackgroundVertex {
    let ndc = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - vec2<f32>(1.0);
    return BackgroundVertex(vec4<f32>(ndc, 0.0, 1.0), ndc);
}
@fragment fn fs_main(input: BackgroundVertex) -> @location(0) vec4<f32> {
    let a = camera.inverse * vec4<f32>(input.ndc, 0.0, 1.0);
    let b = camera.inverse * vec4<f32>(input.ndc, 0.999, 1.0);
    let direction = normalize(b.xyz / b.w - a.xyz / a.w);
    // The near-plane origin also preserves orthographic camera rays.
    let visible_direction = grounded_background_direction(a.xyz/a.w, direction, camera.grounded_dome, camera.grounded_center);
    let rotated = studio_direction(visible_direction);
    var radiance: vec3<f32>;
    if camera.grounded_center.w > 0.5 {
        let radial = length(rotated.xz);
        var longitude = 0.0;
        if radial > 1e-7 { longitude = atan2(rotated.z, rotated.x); }
        let uv = vec2<f32>(longitude / 6.28318530718 + 0.5, atan2(radial, rotated.y) / 3.14159265359);
        radiance = textureSampleLevel(studio_backdrop, studio_backdrop_sampler, uv, 0.0).rgb;
    } else {
        radiance = textureSampleLevel(studio_radiance, studio_sampler, rotated, 0.0).rgb;
    }
    return vec4<f32>(radiance * camera.grounded_center.z, 1.0);
}
