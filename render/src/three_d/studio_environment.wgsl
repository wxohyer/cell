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
    let radiance = textureSampleLevel(studio_radiance, studio_sampler, studio_direction(visible_direction), 0.0).rgb;
    return vec4<f32>(radiance * camera.studio.x, 1.0);
}
