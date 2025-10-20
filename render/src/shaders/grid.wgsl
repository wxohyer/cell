struct Camera {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    camera_position: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: Camera;

struct VsOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VsOutput {
    let xy = vec2<f32>(
        f32((vertex_index << 1u) & 2u),
        f32((vertex_index >> 1u) & 2u),
    );
    let position = xy * 2.0 - 1.0;

    var out: VsOutput;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.ndc = position;
    return out;
}

fn grid_line(plane_pos: vec2<f32>, spacing: f32, thickness: f32) -> f32 {
    let cell = abs(fract(plane_pos / spacing - 0.5) - 0.5);
    let dist = min(cell.x, cell.y) * spacing;
    let pixel = max(min(fwidth(plane_pos.x), fwidth(plane_pos.y)), 1e-4);
    return 1.0 - smoothstep(thickness, thickness + pixel, dist);
}

fn axis_line(distance: f32, thickness: f32) -> f32 {
    let pixel = max(fwidth(distance), 1e-4);
    return 1.0 - smoothstep(thickness, thickness + pixel, abs(distance));
}

@fragment
fn fs_main(in: VsOutput) -> @location(0) vec4<f32> {
    let base_color = vec3<f32>(0.05, 0.08, 0.12);
    let plane_height = 0.0;
    let plane_normal = vec3<f32>(0.0, 1.0, 0.0);

    let view_proj = camera.view_proj;
    let inv_view_proj = inverse(view_proj);

    let clip_near = vec4<f32>(in.ndc, -1.0, 1.0);
    let clip_far = vec4<f32>(in.ndc, 1.0, 1.0);

    let world_near = inv_view_proj * clip_near;
    let world_far = inv_view_proj * clip_far;
    let near_pos = world_near.xyz / world_near.w;
    let far_pos = world_far.xyz / world_far.w;

    let ray_origin = near_pos;
    let ray_dir = normalize(far_pos - near_pos);
    let denom = dot(plane_normal, ray_dir);

    var color = base_color;

    if (abs(denom) < 1e-5) {
        return vec4<f32>(color, 1.0);
    }

    let t = (plane_height - ray_origin.y) / denom;
    if (t < 0.0) {
        return vec4<f32>(color, 1.0);
    }

    let hit = ray_origin + ray_dir * t;
    let grid_pos = hit.xz;
    let distance = length(grid_pos);

    let view_fade = pow(clamp(dot(plane_normal, -ray_dir), 0.0, 1.0), 0.35);
    let distance_fade = clamp(1.0 - distance / 220.0, 0.0, 1.0);
    let height_fade = clamp(1.0 - abs(camera.camera_position.y - plane_height) / 180.0, 0.25, 1.0);
    let fade = view_fade * distance_fade * height_fade;

    let minor = grid_line(grid_pos, 1.0, 0.015);
    let major = grid_line(grid_pos, 10.0, 0.03);
    let minor_only = max(minor - major, 0.0);

    let grid_color = minor_only * vec3<f32>(0.17, 0.23, 0.32) +
        major * vec3<f32>(0.34, 0.39, 0.46);

    let axis_x = axis_line(grid_pos.y, 0.04);
    let axis_z = axis_line(grid_pos.x, 0.04);
    let axis_color = axis_x * vec3<f32>(0.75, 0.25, 0.25) +
        axis_z * vec3<f32>(0.25, 0.45, 0.95);

    let tint_target = vec3<f32>(0.07, 0.11, 0.16);
    let tint_strength = clamp(distance_fade * 0.6, 0.0, 1.0);
    let plane_tint = base_color + (tint_target - base_color) * tint_strength;
    color = base_color + (plane_tint - base_color) * (view_fade * 0.8);
    color += fade * grid_color + fade * axis_color;

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
