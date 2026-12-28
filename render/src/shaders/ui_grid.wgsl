struct GridUniform {
    viewport_min: vec2<f32>,
    viewport_size: vec2<f32>,
    view_origin: vec2<f32>,
    // flags.x: srgb_encoded_output (0.0 or 1.0)
    // flags.y: pattern (0.0 = lines, 1.0 = dots)
    flags: vec2<f32>,
    // params0: [minor_spacing, major_spacing, zoom, axis_width_px]
    params0: vec4<f32>,
    // params1: [minor_opacity, major_opacity, axis_opacity, lod_blend]
    params1: vec4<f32>,
    // params2: [minor_core_width, minor_total_width, major_core_width, major_total_width]
    params2: vec4<f32>,
    // params3: [super_spacing, super_opacity, dot_radius_px, _reserved]
    params3: vec4<f32>,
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

fn grid_dot(coord: vec2<f32>, deriv: vec2<f32>, radius_px: f32) -> f32 {
    let derivative = max(deriv, vec2<f32>(1e-4));
    let cell_offset = fract(coord + vec2<f32>(0.5)) - vec2<f32>(0.5);
    let dist_px = length(cell_offset / derivative);
    return 1.0 - smoothstep(max(radius_px - 0.65, 0.0), radius_px + 0.65, dist_px);
}

fn axis_highlight(distance: f32, derivative: f32, width_px: f32) -> f32 {
    let slope = max(derivative, 1e-4);
    return 1.0 - smoothstep(0.0, slope * width_px, distance);
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let low = color * 12.92;
    let high = 1.055 * pow(max(color, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, color <= vec3<f32>(0.0031308));
}

fn composite_over(dst: vec4<f32>, src_rgb: vec3<f32>, src_a: f32) -> vec4<f32> {
    let a = clamp(src_a, 0.0, 1.0);
    let inv = 1.0 - a;
    return vec4<f32>(src_rgb * a + dst.rgb * inv, a + dst.a * inv);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let viewport_min = grid.viewport_min;
    let viewport_max = viewport_min + grid.viewport_size;
    let zoom = max(grid.params0.z, 1e-4);
    let local = frag_coord.xy - viewport_min;
    let world = grid.view_origin + local / zoom;
    // Single uniform derivative for all grid levels and axes.
    let world_deriv = max(fwidth(world), vec2<f32>(1e-4));

    if frag_coord.x < viewport_min.x
        || frag_coord.y < viewport_min.y
        || frag_coord.x > viewport_max.x
        || frag_coord.y > viewport_max.y
    {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let minor_spacing = max(grid.params0.x, 1e-4);
    let major_spacing = max(grid.params0.y, minor_spacing);
    let super_spacing = max(grid.params3.x, major_spacing);
    let lod_blend = clamp(grid.params1.w, 0.0, 1.0);
    let is_dots = grid.flags.y > 0.5;

    var minor_weight = 0.0;
    if grid.params1.x > 0.001 {
        let uv_minor = world / minor_spacing;
        let deriv_minor = world_deriv / minor_spacing;
        let minor_cov = select(
            grid_line(uv_minor, deriv_minor, grid.params2.x, grid.params2.y),
            grid_dot(uv_minor, deriv_minor, max(grid.params3.z, 0.75)),
            is_dots,
        );
        minor_weight = clamp(minor_cov * grid.params1.x, 0.0, 1.0);
    }

    var major_cov = 0.0;
    if grid.params1.y > 0.001 {
        let uv_major = world / major_spacing;
        let deriv_major = world_deriv / major_spacing;
        major_cov = select(
            grid_line(uv_major, deriv_major, grid.params2.z, grid.params2.w),
            grid_dot(uv_major, deriv_major, max(grid.params3.z * 1.35, 1.0)),
            is_dots,
        );
    }
    let major_weight = clamp(major_cov * grid.params1.y, 0.0, 1.0);

    var super_weight = 0.0;
    if lod_blend > 0.001 && grid.params3.y > 0.001 {
        let uv_super = world / super_spacing;
        let deriv_super = world_deriv / super_spacing;
        let super_cov = select(
            grid_line(uv_super, deriv_super, grid.params2.z, grid.params2.w),
            grid_dot(uv_super, deriv_super, max(grid.params3.z * 1.5, 1.15)),
            is_dots,
        );
        super_weight = clamp(super_cov * grid.params3.y, 0.0, 1.0);
    }

    let major_tier_rgb = mix(grid.major_color.rgb, grid.minor_color.rgb, lod_blend);
    let combined_major_weight = max(major_weight, super_weight);
    let combined_major_rgb = select(major_tier_rgb, grid.major_color.rgb, super_weight >= major_weight);

    var axis_x_weight = 0.0;
    var axis_y_weight = 0.0;
    if grid.params1.z > 0.001 {
        let axis_width_px = max(grid.params0.w, 0.5);
        axis_x_weight = clamp(
            axis_highlight(abs(world.x), world_deriv.x, axis_width_px) * grid.params1.z,
            0.0,
            1.0,
        );
        axis_y_weight = clamp(
            axis_highlight(abs(world.y), world_deriv.y, axis_width_px) * grid.params1.z,
            0.0,
            1.0,
        );
    }

    var out_rgb: vec3<f32>;
    var out_alpha: f32;
    if grid.background_color.a >= 0.999 {
        var color = grid.background_color.rgb;
        color = mix(color, grid.minor_color.rgb, minor_weight);
        color = mix(color, combined_major_rgb, combined_major_weight);
        if grid.params1.z > 0.001 {
            color = mix(color, grid.axis_x_color.rgb, axis_x_weight);
            color = mix(color, grid.axis_y_color.rgb, axis_y_weight);
        }
        out_rgb = color;
        out_alpha = 1.0;
    } else {
        var acc = vec4<f32>(grid.background_color.rgb * grid.background_color.a, grid.background_color.a);
        if minor_weight > 0.0001 {
            acc = composite_over(acc, grid.minor_color.rgb, minor_weight);
        }
        if combined_major_weight > 0.0001 {
            acc = composite_over(acc, combined_major_rgb, combined_major_weight);
        }
        if axis_x_weight > 0.0001 {
            acc = composite_over(acc, grid.axis_x_color.rgb, axis_x_weight);
        }
        if axis_y_weight > 0.0001 {
            acc = composite_over(acc, grid.axis_y_color.rgb, axis_y_weight);
        }
        out_alpha = clamp(acc.a, 0.0, 1.0);
        out_rgb = select(vec3<f32>(0.0), acc.rgb / max(out_alpha, 1e-5), out_alpha > 1e-5);
    }

    if grid.flags.x > 0.5 {
        out_rgb = linear_to_srgb(out_rgb);
    }
    return vec4<f32>(out_rgb * out_alpha, out_alpha);
}
