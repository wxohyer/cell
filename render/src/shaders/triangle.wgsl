struct CameraUniform {
    view_proj : mat4x4<f32>,
    view : mat4x4<f32>,
    view_inverse : mat4x4<f32>,
    view_proj_inverse : mat4x4<f32>,
    camera_position : vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera : CameraUniform;

struct VertexOutput {
    @builtin(position) position : vec4<f32>,
    @location(0) color : vec3<f32>,
};

@vertex
fn vs_main(@location(0) position : vec3<f32>, @location(1) color : vec3<f32>) -> VertexOutput {
    var out : VertexOutput;
    out.position = camera.view_proj * vec4<f32>(position, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(in : VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
