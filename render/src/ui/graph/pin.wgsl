// Single-batch 32-byte `GraphPinInstance` analytic SDF shader.
// Renders all 6 pin shapes (Circle, ExecArrow, Diamond, Square, HollowRing, RerouteDot)
// and state flags (connected, hovered, selected, compatible, incompatible_dim, error)
// in one instanced draw call with Premultiplied Alpha and Early-Z depth test.

struct GraphCameraUniform {
    viewport: vec4<f32>,      // (viewport_w, viewport_h, dpr, zoom)
    pan_origin: vec4<f32>,    // (view_origin_x, view_origin_y, stretch_pivot_x, stretch_pivot_y)
    stretch_flags: vec4<f32>, // (stretch_scale_x, stretch_scale_y, output_srgb_flag, _reserved)
};

struct GraphPinInstance {
    pos: vec2<f32>,
    radius: f32,
    color_rgba8: u32,
    shape_kind: u32,
    state_flags: u32,
    depth_z: f32,
    ring_rgba8: u32,
};

const PIN_SHAPE_CIRCLE: u32 = 0u;
const PIN_SHAPE_EXEC_ARROW: u32 = 1u;
const PIN_SHAPE_DIAMOND: u32 = 2u;
const PIN_SHAPE_SQUARE: u32 = 3u;
const PIN_SHAPE_HOLLOW_RING: u32 = 4u;
const PIN_SHAPE_REROUTE_DOT: u32 = 5u;

const PIN_STATE_CONNECTED: u32 = 1u << 0u;
const PIN_STATE_HOVERED: u32 = 1u << 1u;
const PIN_STATE_SELECTED: u32 = 1u << 2u;
const PIN_STATE_COMPATIBLE: u32 = 1u << 3u;
const PIN_STATE_INCOMPATIBLE_DIM: u32 = 1u << 4u;
const PIN_STATE_ERROR: u32 = 1u << 5u;

@group(0) @binding(0)
var<uniform> camera: GraphCameraUniform;

@group(0) @binding(1)
var<storage, read> pins: array<GraphPinInstance>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) @interpolate(flat) radius_px: f32,
    @location(2) @interpolate(flat) fill_color: vec4<f32>,
    @location(3) @interpolate(flat) ring_color: vec4<f32>,
    @location(4) @interpolate(flat) shape_kind: u32,
    @location(5) @interpolate(flat) state_flags: u32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0001)), vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(1e-4)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

fn encode_pma(linear_rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    let encoded = linear_to_srgb(clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    let rgb = mix(linear_rgb, encoded, camera.stretch_flags.z);
    return vec4<f32>(rgb * a, a);
}

fn world_to_screen(world_pos: vec2<f32>) -> vec2<f32> {
    let zoom = max(camera.viewport.w, 1e-4);
    let base = (world_pos - camera.pan_origin.xy) * zoom;
    let pivot = camera.pan_origin.zw;
    let stretch = camera.stretch_flags.xy;
    return (base - pivot) * stretch + pivot;
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    let corner = quad[vid];
    let pin = pins[iid];
    let dims = max(camera.viewport.xy, vec2<f32>(1.0, 1.0));
    let zoom = max(camera.viewport.w, 1e-4);

    let is_hovered = (pin.state_flags & PIN_STATE_HOVERED) != 0u;
    let is_compat = (pin.state_flags & PIN_STATE_COMPATIBLE) != 0u;
    let is_selected = (pin.state_flags & PIN_STATE_SELECTED) != 0u;

    let hover_mul = select(1.0, 1.24, is_hovered || is_compat);
    let r_px = max(pin.radius * zoom * hover_mul, 2.2);
    let halo_pad = select(2.5, r_px * 1.15 + 4.0, is_hovered || is_compat || is_selected || ((pin.state_flags & PIN_STATE_ERROR) != 0u));
    let extent = r_px + halo_pad;

    let center_scr = world_to_screen(pin.pos);
    let local_px = corner * extent;
    let screen_px = center_scr + local_px;
    let ndc = vec2<f32>(
        (screen_px.x / dims.x) * 2.0 - 1.0,
        1.0 - (screen_px.y / dims.y) * 2.0,
    );

    let c_raw = unpack4x8unorm(pin.color_rgba8);
    let r_raw = unpack4x8unorm(pin.ring_rgba8);

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, clamp(pin.depth_z, 0.001, 0.999), 1.0);
    out.local_px = local_px;
    out.radius_px = r_px;
    out.fill_color = vec4<f32>(srgb_to_linear(c_raw.rgb), c_raw.a);
    out.ring_color = vec4<f32>(srgb_to_linear(r_raw.rgb), r_raw.a);
    out.shape_kind = pin.shape_kind;
    out.state_flags = pin.state_flags;
    return out;
}

// Signed distance to a rounded pentagon execution arrow pointing right (+X).
fn sd_exec_arrow(p: vec2<f32>, r: f32) -> f32 {
    let q = vec2<f32>(p.x, abs(p.y));
    let d_left = -q.x - r * 0.78;
    let d_top = q.y - r * 0.85;
    // Beveled right tip passing through (r * 1.15, 0) and (r * 0.2, r * 0.85).
    let tip_n = normalize(vec2<f32>(0.85, 0.95));
    let d_tip = dot(q - vec2<f32>(r * 1.15, 0.0), tip_n);
    return max(max(d_left, d_top), d_tip);
}

fn sd_pin_shape(p: vec2<f32>, r: f32, kind: u32) -> f32 {
    if (kind == PIN_SHAPE_EXEC_ARROW) {
        return sd_exec_arrow(p, r);
    } else if (kind == PIN_SHAPE_DIAMOND) {
        return (abs(p.x) + abs(p.y)) * 0.70710678 - r * 0.82;
    } else if (kind == PIN_SHAPE_SQUARE) {
        let b = vec2<f32>(r * 0.82, r * 0.82);
        let q = abs(p) - b + vec2<f32>(r * 0.22);
        return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r * 0.22;
    } else if (kind == PIN_SHAPE_REROUTE_DOT) {
        return length(p) - r * 0.78;
    } else {
        // Circle & HollowRing
        return length(p) - r;
    }
}

@fragment
fn fs_main(inp: VsOut) -> @location(0) vec4<f32> {
    let r = inp.radius_px;
    let d = sd_pin_shape(inp.local_px, r, inp.shape_kind);
    let aa = max(fwidth(d), 0.65);

    let is_connected = (inp.state_flags & PIN_STATE_CONNECTED) != 0u;
    let is_hovered = (inp.state_flags & PIN_STATE_HOVERED) != 0u;
    let is_selected = (inp.state_flags & PIN_STATE_SELECTED) != 0u;
    let is_compat = (inp.state_flags & PIN_STATE_COMPATIBLE) != 0u;
    let is_incompat = (inp.state_flags & PIN_STATE_INCOMPATIBLE_DIM) != 0u;
    let is_error = (inp.state_flags & PIN_STATE_ERROR) != 0u;

    let alpha_mul = select(1.0, 0.26, is_incompat);
    let outer_cov = 1.0 - smoothstep(-aa, aa, d);

    let ring_w = clamp(r * 0.28, 1.15, 2.4);
    let inner_cov = 1.0 - smoothstep(-aa, aa, d + ring_w);
    let is_hollow = (!is_connected && inp.shape_kind != PIN_SHAPE_REROUTE_DOT)
        || inp.shape_kind == PIN_SHAPE_HOLLOW_RING;

    var rgb = inp.fill_color.rgb;
    var a = outer_cov * inp.fill_color.a;

    if (is_hollow) {
        // Hollow ring for disconnected pin (dark/translucent center, bright outline).
        let ring_mask = clamp(outer_cov - inner_cov * 0.82, 0.0, 1.0);
        rgb = mix(inp.fill_color.rgb * 0.2, inp.fill_color.rgb, clamp(ring_mask / max(outer_cov, 1e-4), 0.0, 1.0));
        a = max(ring_mask, inner_cov * 0.22) * inp.fill_color.a;
    } else if (inp.ring_color.a > 0.05) {
        // Connected pin gets crisp outer ring contrast.
        let ring_mask = clamp(outer_cov - inner_cov, 0.0, 1.0);
        rgb = mix(inp.fill_color.rgb, inp.ring_color.rgb, ring_mask * inp.ring_color.a * 0.75);
    }

    // Outer magnetic / hover / error halo ring.
    if (is_hovered || is_compat || is_selected || is_error) {
        let halo_dist = abs(d - 2.0);
        let halo_cov = exp(-(halo_dist * halo_dist) / max(r * r * 0.28, 1.8)) * 0.72;
        let halo_rgb = select(
            select(inp.fill_color.rgb, vec3<f32>(1.0, 0.82, 0.28), is_selected && !is_compat),
            vec3<f32>(0.96, 0.24, 0.28),
            is_error,
        );
        let out_a = clamp(max(a, halo_cov), 0.0, 1.0);
        let out_rgb = mix(halo_rgb, rgb, clamp(a / max(out_a, 1e-4), 0.0, 1.0));
        rgb = out_rgb;
        a = out_a;
    }

    a *= alpha_mul;
    if (a <= 0.003) {
        discard;
    }
    return encode_pma(rgb, a);
}
