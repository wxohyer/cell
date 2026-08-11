struct CameraUniform {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    view_inverse: mat4x4<f32>,
    view_proj_inverse: mat4x4<f32>,
    camera_position: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

fn fullscreen_position(vertex_index: u32) -> vec2<f32> {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return positions[vertex_index];
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let pos = fullscreen_position(vertex_index);
    var out: VertexOutput;
    out.clip_position = vec4<f32>(pos, 0.0, 1.0);
    out.ndc = pos;
    return out;
}

fn grid_line(coord: vec2<f32>, deriv: vec2<f32>, width: f32) -> f32 {
    let derivative = max(deriv, vec2<f32>(1e-4));
    let base = fract(coord);
    let cell = vec2<f32>(
        0.5 - abs(base.x - 0.5),
        0.5 - abs(base.y - 0.5),
    );
    let line_x = 1.0 - smoothstep(0.0, derivative.x * width, cell.x);
    let line_y = 1.0 - smoothstep(0.0, derivative.y * width, cell.y);
    return max(line_x, line_y);
}

fn axis_highlight(distance: f32, derivative: f32, width: f32) -> f32 {
    let slope = max(derivative, 1e-4);
    return 1.0 - smoothstep(0.0, slope * width, distance);
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VertexOutput) -> FragmentOutput {
    let clip_near = vec4<f32>(in.ndc, 0.0, 1.0);
    let clip_far = vec4<f32>(in.ndc, 1.0, 1.0);
    let world_near = camera.view_proj_inverse * clip_near;
    let world_far = camera.view_proj_inverse * clip_far;
    let near_pos = world_near.xyz / world_near.w;
    let far_pos = world_far.xyz / world_far.w;
    let ray_dir = normalize(far_pos - near_pos);

    let plane_origin = vec3<f32>(0.0, 0.0, 0.0);
    let plane_normal = vec3<f32>(0.0, 1.0, 0.0);
    let denom = dot(ray_dir, plane_normal);

    if (abs(denom) < 1e-5) {
        discard;
    }

    let t = dot(plane_origin - near_pos, plane_normal) / denom;
    if (t <= 0.0) {
        discard;
    }

    let world_pos = near_pos + ray_dir * t;
    let clip_pos = camera.view_proj * vec4<f32>(world_pos, 1.0);
    var depth = clip_pos.z / clip_pos.w;
    if (depth <= 0.0) {
        discard;
    }
    if (depth >= 1.0) {
        depth = 0.9999;
    }

    let camera_height = max(abs(camera.camera_position.y), 1e-4);
    let log_height = log(camera_height);
    let exponent = floor(log_height / log(10.0));
    let base_scale = pow(10.0, exponent);
    let normalized = camera_height / base_scale;

    var major_multiplier = 1.0;
    if (normalized > 5.0) {
        major_multiplier = 10.0;
    } else if (normalized > 2.0) {
        major_multiplier = 5.0;
    } else if (normalized > 1.0) {
        major_multiplier = 2.0;
    }

    let major_scale = base_scale * major_multiplier;
    let minor_scale = major_scale / 5.0;

    let uv_minor = world_pos.xz / minor_scale;
    let uv_major = world_pos.xz / major_scale;

    let minor_line = grid_line(uv_minor, fwidth(uv_minor), 0.8);
    let major_line = grid_line(uv_major, fwidth(uv_major), 1.4);

    let axis_x = axis_highlight(abs(world_pos.z), fwidth(world_pos.z), 1.5);
    let axis_z = axis_highlight(abs(world_pos.x), fwidth(world_pos.x), 1.5);

    let fade_radius = max(major_scale * 80.0, camera_height * 200.0);
    let fade_distance = length(world_pos.xz - camera.camera_position.xz);
    let fade = clamp(1.0 - fade_distance / fade_radius, 0.0, 1.0);
    let minor_weight = minor_line * 0.35 * fade;
    let major_weight = major_line * 0.6 * fade;
    let axis_x_weight = axis_x * 0.8 * fade;
    let axis_z_weight = axis_z * 0.8 * fade;

    var alpha = clamp(minor_weight + major_weight + axis_x_weight + axis_z_weight, 0.0, 1.0);

    var color = vec3<f32>(0.0);
    color += vec3<f32>(0.24, 0.28, 0.33) * minor_weight;
    color += vec3<f32>(0.42, 0.46, 0.52) * major_weight;
    color += vec3<f32>(0.90, 0.10, 0.10) * axis_x_weight;
    color += vec3<f32>(0.12, 0.78, 0.22) * axis_z_weight;

    if (alpha > 1e-4) {
        color /= alpha;
    }

    return FragmentOutput(vec4<f32>(color, alpha), depth);
}
