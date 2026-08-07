struct GridUniform {
    viewport_min: vec2<f32>,
    viewport_size: vec2<f32>,
    view_origin: vec2<f32>,
    _padding0: vec2<f32>,
    params0: vec4<f32>,
    params1: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> grid: GridUniform;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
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

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let viewport_min = grid.viewport_min;
    let viewport_max = viewport_min + grid.viewport_size;
    let zoom = max(grid.params0.z, 1e-4);
    let local = frag_coord.xy - viewport_min;
    let world = grid.view_origin + local / zoom;

    let minor_spacing = max(grid.params0.x, 1e-4);
    let major_spacing = max(grid.params0.y, minor_spacing);

    let uv_minor = world / minor_spacing;
    let uv_major = world / major_spacing;

    let minor_line = grid_line(uv_minor, fwidth(uv_minor), 0.9);
    let major_line = grid_line(uv_major, fwidth(uv_major), 1.4);

    let axis_width_world = grid.params0.w / zoom;
    let axis_x = axis_highlight(abs(world.x), fwidth(world.x), axis_width_world);
    let axis_y = axis_highlight(abs(world.y), fwidth(world.y), axis_width_world);

    if frag_coord.x < viewport_min.x
        || frag_coord.y < viewport_min.y
        || frag_coord.x > viewport_max.x
        || frag_coord.y > viewport_max.y
    {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let background_color = vec3<f32>(0.060, 0.074, 0.096);
    let minor_color = vec3<f32>(0.190, 0.230, 0.300);
    let major_color = vec3<f32>(0.310, 0.360, 0.440);
    let axis_x_color = vec3<f32>(0.950, 0.230, 0.230);
    let axis_y_color = vec3<f32>(0.140, 0.820, 0.320);

    let minor_weight = clamp(minor_line * grid.params1.x, 0.0, 1.0);
    let major_weight = clamp(major_line * grid.params1.y, 0.0, 1.0);
    let axis_x_weight = clamp(axis_x * grid.params1.z, 0.0, 1.0);
    let axis_y_weight = clamp(axis_y * grid.params1.z, 0.0, 1.0);

    var accum_color = background_color * grid.params1.w;
    var accum_alpha = grid.params1.w;

    accum_color += minor_color * minor_weight;
    accum_color += major_color * major_weight;
    accum_color += axis_x_color * axis_x_weight;
    accum_color += axis_y_color * axis_y_weight;

    accum_alpha = clamp(
        accum_alpha + minor_weight + major_weight + axis_x_weight + axis_y_weight,
        0.0,
        1.0,
    );

    let final_color = accum_color / max(accum_alpha, 1e-4);
    return vec4<f32>(final_color, accum_alpha);
}
