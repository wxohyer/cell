// Infinite zoomable analytic `fwidth(worldPos)` graph background grid.
// Single fullscreen triangle (3 vertices, zero Vertex Buffer), drawn after opaque nodes
// (`depthWrite: false`, `CompareFunction::LessEqual`) to leverage hardware Early-Z rejection,
// with unified Premultiplied Alpha and `log(zoom)` multi-level smooth cross-fade.

struct GridUniform {
    viewport_min_size: vec4<f32>, // (min_x, min_y, width, height)
    camera: vec4<f32>,            // (view_origin_x, view_origin_y, zoom, dpr)
    spacing_lod: vec4<f32>,       // (base_spacing, major_div, pattern_kind, vignette_strength)
    line_params: vec4<f32>,       // (minor_opacity, major_opacity, axis_opacity, output_srgb_flag)
    background_color: vec4<f32>,
    minor_color: vec4<f32>,
    major_color: vec4<f32>,
    axis_x_color: vec4<f32>,
    axis_y_color: vec4<f32>,
};

struct GraphCameraUniform {
    viewport: vec4<f32>,      // (vp_w_logical, vp_h_logical, dpr, zoom)
    pan_origin: vec4<f32>,    // (view_origin_x, view_origin_y, stretch_pivot_x, stretch_pivot_y)
    stretch_flags: vec4<f32>, // (stretch_scale_x, stretch_scale_y, output_srgb_flag, _reserved)
};

@group(0) @binding(0)
var<uniform> grid: GridUniform;

@group(0) @binding(1)
var<uniform> cam: GraphCameraUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let pos = positions[vid];
    var out: VsOut;
    // Place grid at far depth (0.9995) so opaque node bodies written earlier reject grid pixels via Early-Z.
    out.clip_pos = vec4<f32>(pos, 0.9995, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let low = color * 12.92;
    let high = 1.055 * pow(max(color, vec3<f32>(1e-4)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, color <= vec3<f32>(0.0031308));
}

fn eval_grid_level(
    world_pos: vec2<f32>,
    world_deriv: vec2<f32>,
    spacing: f32,
    pattern_kind: f32,
    dpr: f32,
    is_major: bool,
) -> f32 {
    let cell_coord = world_pos / spacing;
    let deriv = max(world_deriv / spacing, vec2<f32>(1e-5));
    // Distance to nearest integer grid line in cell space [0, 0.5].
    let cell_offset = fract(cell_coord + vec2<f32>(0.5)) - vec2<f32>(0.5);
    let dist_px = abs(cell_offset) / deriv;

    // Anti-aliasing fade when cell spacing approaches Nyquist (< 4px).
    let px_per_cell = 1.0 / max(max(deriv.x, deriv.y), 1e-5);
    let nyquist_fade = smoothstep(3.0, 10.0, px_per_cell);

    if (pattern_kind < 0.5) {
        // Dots pattern
        let radial_px = length(dist_px);
        let radius = select(1.05, 1.65, is_major) * clamp(sqrt(dpr), 1.0, 1.5);
        return (1.0 - smoothstep(max(radius - 0.65, 0.0), radius + 0.65, radial_px)) * nyquist_fade;
    } else if (pattern_kind < 1.5) {
        // Cross (+) pattern at grid intersections
        let arm_len = select(3.2, 5.2, is_major) * clamp(sqrt(dpr), 1.0, 1.5);
        let arm_w = select(0.55, 0.85, is_major) * clamp(sqrt(dpr), 1.0, 1.5);
        let horiz = (1.0 - smoothstep(arm_w - 0.4, arm_w + 0.55, dist_px.y))
            * (1.0 - smoothstep(arm_len - 0.5, arm_len + 0.5, dist_px.x));
        let vert = (1.0 - smoothstep(arm_w - 0.4, arm_w + 0.55, dist_px.x))
            * (1.0 - smoothstep(arm_len - 0.5, arm_len + 0.5, dist_px.y));
        return max(horiz, vert) * nyquist_fade;
    } else {
        // Crisp analytic lines pattern
        let half_w = select(0.45, 0.72, is_major) * clamp(sqrt(dpr), 1.0, 1.45);
        let lx = 1.0 - smoothstep(max(half_w - 0.45, 0.0), half_w + 0.65, dist_px.x);
        let ly = 1.0 - smoothstep(max(half_w - 0.45, 0.0), half_w + 0.65, dist_px.y);
        return max(lx, ly) * nyquist_fade;
    }
}

fn composite_pma_over(dst: vec4<f32>, src_rgb: vec3<f32>, src_a: f32) -> vec4<f32> {
    let a = clamp(src_a, 0.0, 1.0);
    return vec4<f32>(src_rgb * a + dst.rgb * (1.0 - a), a + dst.a * (1.0 - a));
}

@fragment
fn fs_main(inp: VsOut) -> @location(0) vec4<f32> {
    let vp_min = grid.viewport_min_size.xy;
    let vp_size = max(grid.viewport_min_size.zw, vec2<f32>(1.0, 1.0));
    let zoom = max(grid.camera.z, 1e-4);
    let dpr = max(grid.camera.w, 1.0);

    let local_px = inp.clip_pos.xy - vp_min;
    // 与节点/引脚/连线共享同一边缘微拉伸变换的精确逆映射，保证背景网格与画布内容同步拉伸不滑移。
    let pivot_px = cam.pan_origin.zw * dpr;
    let stretch = max(cam.stretch_flags.xy, vec2<f32>(1e-4, 1e-4));
    let unstretched_px = (local_px - pivot_px) / stretch + pivot_px;
    let world_pos = grid.camera.xy + unstretched_px / zoom;
    // Uniform analytic derivative across all grid levels and origin axes.
    let world_deriv = max(fwidth(world_pos), vec2<f32>(1e-5));

    if (local_px.x < 0.0 || local_px.y < 0.0 || local_px.x > vp_size.x || local_px.y > vp_size.y) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let base_step = max(grid.spacing_lod.x, 4.0);
    let major_div = max(grid.spacing_lod.y, 2.0);
    let pattern_kind = grid.spacing_lod.z;
    let vignette_str = clamp(grid.spacing_lod.w, 0.0, 0.5);

    // Continuous log(zoom) LOD octave selection so zoom never pops or flickers.
    let target_px = base_step * dpr;
    let desired_world_step = target_px / zoom;
    let log_base = log(major_div);
    let raw_octave = log(max(desired_world_step / base_step, 1e-5)) / log_base;
    let octave_floor = floor(raw_octave);
    let lod_frac = clamp(raw_octave - octave_floor, 0.0, 1.0);
    let lod_smooth = lod_frac * lod_frac * (3.0 - 2.0 * lod_frac);

    let spacing_0 = base_step * pow(major_div, octave_floor);
    let spacing_1 = spacing_0 * major_div;
    let spacing_2 = spacing_1 * major_div;

    let cov_0 = eval_grid_level(world_pos, world_deriv, spacing_0, pattern_kind, dpr, false);
    let cov_1 = eval_grid_level(world_pos, world_deriv, spacing_1, pattern_kind, dpr, true);
    let cov_2 = eval_grid_level(world_pos, world_deriv, spacing_2, pattern_kind, dpr, true);

    let minor_a = grid.line_params.x * (1.0 - lod_smooth);
    let major_a = mix(grid.line_params.y, grid.line_params.x, lod_smooth);
    let super_a = grid.line_params.y * lod_smooth;

    // Start from background color (premultiplied).
    var acc = vec4<f32>(grid.background_color.rgb * grid.background_color.a, grid.background_color.a);
    acc = composite_pma_over(acc, grid.minor_color.rgb, cov_0 * minor_a);
    acc = composite_pma_over(acc, grid.major_color.rgb, cov_1 * major_a);
    acc = composite_pma_over(acc, grid.major_color.rgb, cov_2 * super_a);

    // Subtle origin (0, 0) X & Y axes.
    let axis_opacity = grid.line_params.z;
    if (axis_opacity > 0.001) {
        let axis_w = 1.15 * clamp(sqrt(dpr), 1.0, 1.5);
        let dist_x_axis = abs(world_pos.y) / world_deriv.y;
        let dist_y_axis = abs(world_pos.x) / world_deriv.x;
        let cov_x = (1.0 - smoothstep(axis_w * 0.4, axis_w + 0.7, dist_x_axis)) * axis_opacity;
        let cov_y = (1.0 - smoothstep(axis_w * 0.4, axis_w + 0.7, dist_y_axis)) * axis_opacity;
        acc = composite_pma_over(acc, grid.axis_x_color.rgb, cov_x);
        acc = composite_pma_over(acc, grid.axis_y_color.rgb, cov_y);
    }

    // Subtle radial edge vignette.
    if (vignette_str > 0.001) {
        let centered = (local_px / vp_size) * 2.0 - vec2<f32>(1.0);
        let vig = smoothstep(0.45, 1.45, length(centered)) * vignette_str;
        acc = vec4<f32>(acc.rgb * (1.0 - vig), acc.a);
    }

    // Optional explicit sRGB output encoding for display-encoded Unorm intermediates (aligned with grid.rs).
    let srgb_flag = grid.line_params.w;
    if (srgb_flag > 0.5 && acc.a > 1e-5) {
        let straight = clamp(acc.rgb / acc.a, vec3<f32>(0.0), vec3<f32>(1.0));
        let encoded = linear_to_srgb(straight);
        return vec4<f32>(encoded * acc.a, acc.a);
    }
    return acc;
}
