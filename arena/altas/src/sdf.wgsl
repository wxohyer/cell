// 与 Rust 端 `SdfParams` 一一对应的参数结构体。
struct SdfParams {
    resolution: vec2<f32>,
    resolution_pad: vec2<f32>,
    stroke_glow: vec4<f32>, // thickness, glow_min, glow_max, edge_softness
    flags: vec4<f32>,       // shape_kind, stroke_relative, _, _
    shape_data0: vec4<f32>,
    shape_data1: vec4<f32>,
};

@group(0)
@binding(0)
var sdf_output: texture_storage_2d<rgba8unorm, write>;

@group(0)
@binding(1)
var<uniform> params: SdfParams;

fn select_radius(p: vec2<f32>, radii: vec4<f32>) -> f32 {
    if (p.x >= 0.0) {
        if (p.y >= 0.0) {
            return radii.z; // bottom-right
        } else {
            return radii.y; // top-right
        }
    } else {
        if (p.y >= 0.0) {
            return radii.w; // bottom-left
        } else {
            return radii.x; // top-left
        }
    }
}

// 带四角独立圆角的矩形 SDF。
fn sd_rounded_box(p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>) -> f32 {
    let radius = select_radius(p, radii);
    let inner_extent = max(half_size - vec2<f32>(radius, radius), vec2<f32>(0.0, 0.0));
    let q = abs(p) - inner_extent;
    let outside = max(q, vec2<f32>(0.0, 0.0));
    let inside = min(max(q.x, q.y), 0.0);
    return length(outside) + inside - radius;
}

// 圆形 SDF。
fn sd_circle(p: vec2<f32>, radius: f32) -> f32 {
    return length(p) - radius;
}

fn sd_equilateral_triangle_unit(p: vec2<f32>) -> f32 {
    let k = sqrt(3.0);
    var q = p;
    q.x = abs(q.x);
    q -= vec2<f32>(1.0, -1.0 / k);
    if (q.x + k * q.y > 0.0) {
        q = vec2<f32>((q.x - k * q.y) / 2.0, (-k * q.x - q.y) / 2.0);
    }
    q.x -= clamp(q.x, -2.0, 0.0);
    return -length(q) * sign(q.y);
}

// 等边三角形 SDF。
fn sd_equilateral_triangle(p: vec2<f32>, scale: f32) -> f32 {
    if (scale <= 0.0) {
        return length(p);
    }
    let inv = 1.0 / scale;
    return sd_equilateral_triangle_unit(p * inv) * scale;
}

// 正六边形 SDF。
fn sd_hexagon(p: vec2<f32>, radius: f32) -> f32 {
    let k = vec3<f32>(-0.8660254, 0.5, 0.57735);
    var q = abs(p);
    q -= 2.0 * min(dot(k.xy, q), 0.0) * k.xy;
    q -= vec2<f32>(clamp(q.x, -k.z * radius, k.z * radius), radius);
    return length(q) * sign(q.y);
}

// 按枚举类型选择对应形状的 SDF 函数。
fn decode_shape_sdf(p: vec2<f32>) -> f32 {
    let shape_kind = u32(params.flags.x);
    let shape_data0 = params.shape_data0;
    let shape_data1 = params.shape_data1;

    if (shape_kind == 0u) { // Box
        return sd_rounded_box(p, shape_data0.xy, shape_data1);
    }
    if (shape_kind == 1u) { // Circle
        return sd_circle(p, shape_data0.x);
    }
    if (shape_kind == 2u) { // Triangle
        return sd_equilateral_triangle(p, shape_data0.x);
    }
    if (shape_kind == 3u) { // Hexagon
        return sd_hexagon(p, shape_data0.x);
    }
    return 1e5;
}

// 计算填充通道，使用双向 smoothstep 控制边缘过渡。
fn compute_fill(distance_px: f32, edge_softness: f32) -> f32 {
    let aa = max(edge_softness, 1.0);
    return 1.0 - smoothstep(-aa, aa, distance_px);
}

// 计算描边通道，可同时支持相对和绝对宽度。
fn compute_stroke(distance_px: f32, stroke_thickness: f32, edge_softness: f32) -> f32 {
    if (stroke_thickness <= 0.0) {
        return 0.0;
    }
    let aa = max(edge_softness, 1.0);
    let inside = 1.0 - smoothstep(-aa, aa, distance_px);
    let normalized = clamp(-distance_px / max(stroke_thickness, 1e-3), 0.0, 1.0);
    let stroke = inside * (1.0 - normalized);
    return clamp(stroke * 2.0, 0.0, 1.0);
}

// 计算 Glow 掩码，Glow 以距离区间控制衰减。
fn compute_glow(distance_px: f32, glow_min: f32, glow_max: f32) -> f32 {
    if (glow_max <= glow_min) {
        return step(distance_px, glow_min);
    }
    let outside = max(distance_px, 0.0);
    let t = (outside - glow_min) / (glow_max - glow_min);
    return clamp(1.0 - t, 0.0, 1.0);
}

// 将距离值映射到 0-1 范围，便于后续在着色器中恢复。
fn encode_sdf(distance_px: f32, range: f32) -> f32 {
    let scaled = clamp(distance_px / range, -1.0, 1.0);
    return 0.5 + scaled * 0.5;
}

// 每个工作组处理 8x8 像素块。
@compute
@workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) global_id: vec3<u32>) {
    if (global_id.x >= u32(params.resolution.x) || global_id.y >= u32(params.resolution.y)) {
        return;
    }

    let resolution = params.resolution;
    let uv = (vec2<f32>(global_id.xy) + vec2<f32>(0.5, 0.5)) / resolution;
    var p = uv * 2.0 - vec2<f32>(1.0, 1.0);

    let aspect = resolution.x / resolution.y;
    p.x *= aspect;

    let center_sdf = decode_shape_sdf(p);

    let min_dim = min(resolution.x, resolution.y);
    let pixel_scale = 0.5 * min_dim;
    let stroke_relative = params.flags.y >= 0.5;

    var stroke_thickness = params.stroke_glow.x;
    if (stroke_relative) {
        stroke_thickness *= min_dim;
    }

    let glow_min = params.stroke_glow.y;
    let glow_max = params.stroke_glow.z;
    let edge_softness = params.stroke_glow.w;

    let pixel_size = vec2<f32>(1.0 / resolution.x, 1.0 / resolution.y);
    let offsets = array<vec2<f32>, 4>(
        vec2<f32>(-0.25, -0.25),
        vec2<f32>(0.25, -0.25),
        vec2<f32>(-0.25, 0.25),
        vec2<f32>(0.25, 0.25),
    );

    var fill_accum = 0.0;
    var stroke_accum = 0.0;
    var glow_accum = 0.0;

    var i = 0u;
    loop {
        if (i >= 4u) {
            break;
        }
        let offset = offsets[i];
        let sample_uv = uv + offset * pixel_size;
        var sample_p = sample_uv * 2.0 - vec2<f32>(1.0, 1.0);
        sample_p.x *= aspect;
        let sample_distance_px = decode_shape_sdf(sample_p) * pixel_scale;
        fill_accum += compute_fill(sample_distance_px, edge_softness);
        stroke_accum += compute_stroke(sample_distance_px, stroke_thickness, edge_softness);
        glow_accum += compute_glow(sample_distance_px, glow_min, glow_max);
        i += 1u;
    }

    let sample_norm = 1.0 / 4.0;
    let fill_mask = fill_accum * sample_norm;
    let stroke_mask = stroke_accum * sample_norm;
    let glow_mask = glow_accum * sample_norm;
    let distance_px = center_sdf * pixel_scale;
    let sdf_encoded = encode_sdf(distance_px, glow_max - glow_min + 2.0 * edge_softness);

    textureStore(
        sdf_output,
        vec2<i32>(global_id.xy),
        vec4<f32>(fill_mask, stroke_mask, glow_mask, sdf_encoded),
    );
}
