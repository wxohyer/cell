struct Light { position_kind: vec4<f32>, direction_range: vec4<f32>, color_intensity: vec4<f32> }
struct Camera {
    view_projection: mat4x4<f32>, eye: vec4<f32>, forward: vec4<f32>, settings: vec4<f32>,
    lights: array<Light, 32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;
