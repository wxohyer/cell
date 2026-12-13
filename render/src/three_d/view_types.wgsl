struct Light { position_kind: vec4<f32>, direction_range: vec4<f32>, color_intensity: vec4<f32>, cone: vec4<f32> }
struct Camera {
    view_projection: mat4x4<f32>, inverse: mat4x4<f32>,
    eye: vec4<f32>, forward: vec4<f32>, settings: vec4<f32>, studio: vec4<f32>,
    display_background: vec4<f32>, content_rect: vec4<f32>,
    grounded_dome: vec4<f32>, grounded_center: vec4<f32>,
    wire_color: vec4<f32>,
    lights: array<Light, 96>,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var studio_radiance: texture_cube<f32>;
@group(0) @binding(2) var studio_diffuse: texture_cube<f32>;
@group(0) @binding(3) var studio_sampler: sampler;
fn studio_direction(direction: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(camera.studio.y * direction.x + camera.studio.z * direction.z,
        direction.y, -camera.studio.z * direction.x + camera.studio.y * direction.z);
}
