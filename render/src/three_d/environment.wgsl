struct Environment {
    inverse: mat4x4<f32>,
    view_projection: mat4x4<f32>,
    plane_uv: array<vec4<f32>, 3>,
    grid: vec4<f32>, // spacing, fade, grid/axis bits, plane
    phase: vec4<f32>, // fill/shadow bits, studio radius, plane offset, minimum LOD
    axes: vec4<f32>, // axis coordinates, horizon/ground coverage weights
    viewport: vec4<f32>,
    grid_levels: array<vec4<f32>, 22>,
    sky_top: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    grid_ink: vec4<f32>,
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
    axis_z: vec4<f32>,
    style: vec4<f32>, // minor, major and axis coverage, linear sky flag
};
@group(0) @binding(0) var<uniform> env: Environment;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2. - 1., y * 2. - 1., 0., 1.);
}
struct Ray { near: vec3<f32>, far: vec3<f32> };
fn ray_at(position: vec4<f32>) -> Ray {
    let ndc = vec2<f32>(position.x / env.viewport.x * 2. - 1., 1. - position.y / env.viewport.y * 2.);
    let a = env.inverse * vec4<f32>(ndc, 0., 1.);
    // A finite interior sample also works for infinite-far perspective projections.
    // Stay inside far, but far enough from near that subtracting camera-relative positions
    // does not amplify f32 cancellation with the editor's small near/distance ratio.
    let b = env.inverse * vec4<f32>(ndc, 0.999, 1.);
    return Ray(a.xyz / a.w, b.xyz / b.w);
}
fn linear(c: vec3<f32>) -> vec3<f32> {
    return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045));
}
@fragment fn sky_fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let ray = ray_at(position);
    let height = normalize(ray.far - ray.near).y;
    let sky = mix(env.horizon.rgb, env.sky_top.rgb, smoothstep(0., 0.85, max(height, 0.)));
    let color = mix(sky, env.ground.rgb, smoothstep(0., 0.8, max(-height, 0.)));
    if env.style.w > 0.5 { return vec4<f32>(color, 1.); }
    return vec4<f32>(linear(color), 1.);
}
fn coordinates(p: vec3<f32>) -> vec3<f32> {
    // u, v, normal; XZ ground, XY front, ZY side.
    if env.grid.w < 0.5 { return p.xzy; }
    if env.grid.w < 1.5 { return p.xyz; }
    return p.zyx;
}
fn world(p: vec3<f32>) -> vec3<f32> {
    if env.grid.w < 0.5 { return p.xzy; }
    if env.grid.w < 1.5 { return p.xyz; }
    return p.zyx;
}
// The projection of a square pixel onto a line normal is the sum of two uniform
// distributions. Its CDF gives an analytic box-filtered line, including subpixel
// widths: no minimum-width brightening and no phase-dependent loss of line energy.
fn pixel_cdf(x: f32, minor_fraction: f32) -> f32 {
    if minor_fraction < 0.0001 {
        return clamp(x + 0.5, 0., 1.);
    }
    let half_support = (1. + minor_fraction) * 0.5;
    let plateau = (1. - minor_fraction) * 0.5;
    let distance = min(abs(x), half_support);
    var tail = 0.5 - distance;
    if distance > plateau {
        let remaining = half_support - distance;
        tail = 0.5 * remaining * remaining / minor_fraction;
    }
    return select(tail, 1. - tail, x >= 0.);
}
fn band_coverage(distance: f32, width: f32, dx: f32, dy: f32) -> f32 {
    let major = max(max(abs(dx), abs(dy)), 1e-20);
    let minor = min(abs(dx), abs(dy)) / major;
    let center = distance / major;
    let half_width = width * 0.5 / major;
    return clamp(pixel_cdf(half_width - center, minor) - pixel_cdf(-half_width - center, minor), 0., 1.);
}
fn footprint(dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    // Per-family L2 gradient, with scaling to avoid overflow before density rejection.
    let scale = max(max(abs(dx), abs(dy)), vec2<f32>(1e-20));
    let x = dx / scale;
    let y = dy / scale;
    return scale * sqrt(x * x + y * y);
}
fn bands(distance: vec2<f32>, width: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        band_coverage(distance.x, width.x, dx.x, dy.x),
        band_coverage(distance.y, width.y, dx.y, dy.y)
    );
}
fn grid_coverage(
    uv: f32, axis_distance: f32, dx: f32, dy: f32,
    physical: f32, logical: f32, level: vec4<f32>, phase_component: u32, width: f32
) -> f32 {
    let step = level.x;
    // Each lattice owns its own CPU-reduced phase, including when B becomes A.
    let cell = uv / step + level[phase_component];
    let distance = abs(fract(cell + 0.5) - 0.5) * step;
    let target_width = logical * width;
    let filtered = band_coverage(distance, target_width, dx, dy);
    let average = min(target_width / step, 1.);
    let resolved = mix(filtered, average, smoothstep(0.5, 1., physical / step));
    let density = smoothstep(3., 8., step / logical) * smoothstep(2., 4., step / physical);
    let ordinary = select(1., 0., axis_distance < step * 0.5);
    return resolved * density * ordinary;
}
fn grid_family(
    uv: f32, axis_distance: f32, dx: f32, dy: f32,
    physical: f32, logical: f32, phase_component: u32
) -> f32 {
    // The reference scale is only a lower bound. Coarsen locally before a remote
    // secondary family is lost, then let the previous major lattice take its role.
    // Directions adapt independently so a compressed v never deletes resolvable u.
    let wanted = clamp(logical * 18., 1e-7, 1e12);
    let local_lod = log2(wanted) * 0.3010299956639812 + 7.;
    let lod = clamp(max(local_lod, env.phase.w), 0., 19.);
    let index = u32(floor(lod));
    let fraction = lod - f32(index);
    let transition = fraction * fraction * (3. - 2. * fraction);
    let a = env.grid_levels[index];
    let b = env.grid_levels[index + 1u];
    let c = env.grid_levels[index + 2u];
    let fine = grid_coverage(uv, axis_distance, dx, dy, physical, logical, a, phase_component, 0.75);
    let middle_major = grid_coverage(uv, axis_distance, dx, dy, physical, logical, b, phase_component, 1.1);
    let middle_minor = grid_coverage(uv, axis_distance, dx, dy, physical, logical, b, phase_component, 0.75);
    let coarse = grid_coverage(uv, axis_distance, dx, dy, physical, logical, c, phase_component, 1.1);
    let lower_pair = max(fine * env.style.x, middle_major * env.style.y);
    let upper_pair = max(middle_minor * env.style.x, coarse * env.style.y);
    return mix(lower_pair, upper_pair, transition);
}
struct GridOutput { @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 };
@fragment fn grid_fs(@builtin(position) position: vec4<f32>) -> GridOutput {
    let ndc = vec3<f32>(position.x / env.viewport.x * 2. - 1., 1. - position.y / env.viewport.y * 2., 1.);
    let homogeneous = vec3<f32>(
        dot(env.plane_uv[0].xyz, ndc), dot(env.plane_uv[1].xyz, ndc), dot(env.plane_uv[2].xyz, ndc)
    );
    let divisor = select(-1., 1., homogeneous.z >= 0.) * max(abs(homogeneous.z), 1e-30);
    // Saturation only bounds rejected horizon fragments, far outside the maximum
    // supported 1e12 m fade distance. Valid projected plane coordinates stay continuous.
    let uv = clamp(homogeneous.xy / divisor, vec2<f32>(-1e25), vec2<f32>(1e25));
    let p = vec3<f32>(uv, env.phase.z);
    // Derivatives of continuous, camera-relative coordinates are evaluated uniformly,
    // before periodic wrapping, level selection or fragment rejection.
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let clip = env.view_projection * vec4<f32>(world(p), 1.);
    let depth = clip.z / max(clip.w, 1e-30);
    let ray = ray_at(position);
    let distance = length(ray.near - world(p));
    // Derivatives are complete. Reject sky/out-of-range pixels before local LOD work.
    let fill = (u32(env.phase.x) & 1u) != 0u;
    let receive = env.phase.x >= 2.;
    let studio = env.phase.y > 0.;
    if (!fill && !receive && env.grid.z < 0.5) || abs(homogeneous.z) < 1e-30 || !(clip.w > 0. && depth >= 0. && depth <= 1. && distance < env.grid.y) {
        discard;
    }
    let fade = 1. - smoothstep(env.grid.y * 0.25, env.grid.y, distance);
    // Elliptical diffuse pool centered on the orbit focus. The world grid
    // remains anchored when panning. The horizon fades into the chosen clear.
    var pool = 0.;
    var plane_alpha = fade;
    var line_alpha = fade;
    if studio {
        // OrbitCamera rebases the projection at its focus, not the lens.
        let delta = uv / env.phase.y * vec2<f32>(0.79, 1.);
        let radius2 = dot(delta, delta);
        pool = exp(-2.65 * radius2);
        let slope = abs(normalize(ray.far - ray.near).y);
        plane_alpha *= smoothstep(0.015, 0.26, slope) * exp(-0.32 * radius2);
        line_alpha *= smoothstep(0.025, 0.24, slope) * (0.14 + 0.86 * exp(-0.95 * radius2));
    }
    var base = vec4<f32>(0.);
    if fill {
        var color = select(linear(env.ground.rgb), env.ground.rgb, env.style.w > 0.5);
        if studio {
            let light = smoothstep(0.16, 0.48, color.g);
            let highlight = mix(vec3<f32>(0.103, 0.118, 0.141), vec3<f32>(0.16, 0.14, 0.11), light);
            color = color * mix(1.0, 0.92, light) + highlight * pool;
        }
        base = vec4<f32>(color, 1.) * plane_alpha;
    }
    if receive {
        let shade = studio_shadow(world(p)) * fade;
        base = vec4<f32>(base.rgb * (1. - shade), shade + base.a * (1. - shade));
    }
    if env.grid.z < 0.5 { return GridOutput(base, depth); }
    let grid_lines = (u32(env.grid.z) & 1u) != 0u;
    let show_axes = env.grid.z >= 2.;
    let physical = footprint(dx, dy);
    let logical = footprint(dx * env.viewport.z, dy * env.viewport.w);
    let axis_distance = abs(uv - env.axes.xy);
    // When the colored axes are off, restore the ordinary lattice at zero.
    let lattice_distance = select(vec2<f32>(1e25), axis_distance, show_axes);
    var families = vec2<f32>(0.);
    if grid_lines {
        families = vec2<f32>(
            grid_family(uv.x, lattice_distance.x, dx.x, dy.x, physical.x, logical.x, 1u),
            grid_family(uv.y, lattice_distance.y, dx.y, dy.y, physical.y, logical.y, 2u)
        );
    }
    var alpha = families.x + families.y - families.x * families.y;
    if studio {
        alpha *= select(0.54, 0.34, fill);
    }
    var premultiplied = env.grid_ink.rgb * alpha;

    let axes = bands(axis_distance, logical * 1.35, dx, dy) * env.style.z * select(0., select(1., 0.28, studio), show_axes);
    var u_color = env.axis_x.rgb;
    var v_color = env.axis_z.rgb;
    if env.grid.w > 0.5 { v_color = env.axis_y.rgb; }
    if env.grid.w > 1.5 { u_color = env.axis_z.rgb; }
    premultiplied = v_color * axes.x + premultiplied * (1. - axes.x);
    alpha = axes.x + alpha * (1. - axes.x);
    premultiplied = u_color * axes.y + premultiplied * (1. - axes.y);
    alpha = axes.y + alpha * (1. - axes.y);

    var coverage = line_alpha * select(1., 0.68, studio);
    if env.axes.z != 1. || env.axes.w != 1. {
        let down = -normalize(ray.far - ray.near).y;
        let weight = mix(env.axes.z, env.axes.w, smoothstep(0., 0.8, down));
        coverage /= mix(weight, 1., alpha * fade);
    }
    let lines = vec4<f32>(premultiplied * coverage, alpha * coverage);
    return GridOutput(lines + base * (1. - lines.a), depth);
}
