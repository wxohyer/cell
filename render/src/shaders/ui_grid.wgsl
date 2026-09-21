struct GridUniform {
    viewport_min: vec2<f32>,
    viewport_size: vec2<f32>,
    view_origin: vec2<f32>,
    _padding0: vec2<f32>,
    params0: vec4<f32>,
    params1: vec4<f32>,
    params2: vec4<f32>,
    background_color: vec4<f32>,
    minor_color: vec4<f32>,
    major_color: vec4<f32>,
    axis_x_color: vec4<f32>,
    axis_y_color: vec4<f32>,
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

fn grid_line(coord: vec2<f32>, deriv: vec2<f32>, requested_core_width: f32, requested_total_width: f32) -> f32 {
    let derivative = max(deriv, vec2<f32>(1e-4));
    let base = fract(coord);
    let boundary_distance = vec2<f32>(
        0.5 - abs(base.x - 0.5),
        0.5 - abs(base.y - 0.5),
    );
    let core_width = max(requested_core_width, 0.001);
    let total_width = max(requested_total_width, core_width);
    let core = max(
        1.0 - smoothstep(derivative.x * core_width * 0.55, derivative.x * core_width, boundary_distance.x),
        1.0 - smoothstep(derivative.y * core_width * 0.55, derivative.y * core_width, boundary_distance.y),
    );
    let fade = max(
        1.0 - smoothstep(0.0, derivative.x * total_width, boundary_distance.x),
        1.0 - smoothstep(0.0, derivative.y * total_width, boundary_distance.y),
    );
    return max(core, fade * 0.55);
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

    let minor_line = grid_line(
        uv_minor,
        fwidth(uv_minor),
        max(grid.params2.x, 0.001),
        max(grid.params2.y, 0.001),
    );
    let major_line = grid_line(
        uv_major,
        fwidth(uv_major),
        max(grid.params2.z, 0.001),
        max(grid.params2.w, 0.001),
    );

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

    let minor_weight = clamp(minor_line * grid.params1.x, 0.0, 1.0);
    let major_weight = clamp(major_line * grid.params1.y, 0.0, 1.0);
    let axis_x_weight = clamp(axis_x * grid.params1.z, 0.0, 1.0);
    let axis_y_weight = clamp(axis_y * grid.params1.z, 0.0, 1.0);

    var final_color = grid.background_color.rgb;
    final_color = mix(final_color, grid.minor_color.rgb, minor_weight);
    final_color = mix(final_color, grid.major_color.rgb, major_weight);
    final_color = mix(final_color, grid.axis_x_color.rgb, axis_x_weight);
    final_color = mix(final_color, grid.axis_y_color.rgb, axis_y_weight);
    // Same output transfer as the nodes drawn into a tagged opaque Unorm layer.
    // Other grid consumers retain linear output (padding flag defaults to zero).
    let low = final_color * 12.92;
    let high = 1.055 * pow(max(final_color, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    let encoded = select(high, low, final_color <= vec3<f32>(0.0031308));
    return vec4<f32>(mix(final_color, encoded, grid._padding0.x), grid.params1.w);
}
