struct CameraUniform {
    view_proj: mat4x4<f32>;
    view: mat4x4<f32>;
    camera_position: vec4<f32>;
};

@group(0)
@binding(0)
var<uniform> camera: CameraUniform;

struct VertexInput {
    @location(0) position: vec3<f32>;
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>;
    @location(0) direction: vec3<f32>;
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let radius = 1000.0;
    let world_pos = camera.camera_position.xyz + input.position * radius;
    let clip = camera.view_proj * vec4<f32>(world_pos, 1.0);
    out.clip_position = vec4<f32>(clip.xy, clip.w, clip.w);
    out.direction = input.position;
    return out;
}

fn saturate(value: f32) -> f32 {
    return clamp(value, 0.0, 1.0);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(input.direction);
    let up_factor = saturate(dir.y * 0.5 + 0.5);
    let down_factor = saturate(-dir.y * 0.5 + 0.5);

    let zenith = vec3<f32>(0.08, 0.16, 0.36);
    let horizon = vec3<f32>(0.62, 0.73, 0.88);
    let nadir = vec3<f32>(0.92, 0.92, 0.96);

    let sky_color = mix(horizon, zenith, smoothstep(0.0, 1.0, up_factor));
    let ground_color = mix(horizon, nadir, smoothstep(0.0, 1.0, down_factor));
    let horizon_influence = saturate(1.0 - abs(dir.y));
    let blended = mix(mix(ground_color, sky_color, step(0.0, dir.y)), horizon, 0.3 * horizon_influence);

    return vec4<f32>(blended, 1.0);
}
