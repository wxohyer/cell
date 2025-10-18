// 与 Rust 端 `GradientParams` 对应，用于描述目标尺寸和颜色。
const MAX_STOPS : u32 = 8u;

struct GradientStop {
    color: vec4<f32>,
    position: f32,
    _pad: vec3<f32>,
};

struct GradientParams {
    size: vec2<f32>,
    stop_count: u32,
    kind: u32,
    _pad: vec2<f32>,
    stops: array<GradientStop, MAX_STOPS>,
};

@group(0)
@binding(0)
var gradient_output: texture_storage_2d<rgba8unorm, write>;

@group(0)
@binding(1)
var<uniform> params: GradientParams;

// 每个工作组处理 8x8 像素。
@compute
@workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) global_id: vec3<u32>) {
    if (global_id.x >= u32(params.size.x) || global_id.y >= u32(params.size.y)) {
        return;
    }

    let resolution = vec2<f32>(params.size);
    let uv = (vec2<f32>(global_id.xy) + vec2<f32>(0.5, 0.5)) / resolution;

    // 根据不同渐变类型计算插值因子 t。
    var t = 0.0;
    switch params.kind {
        case 0u: { // Horizontal
            t = uv.x;
        }
        case 1u: { // Vertical
            t = uv.y;
        }
        case 2u: { // Radial
            let center = vec2<f32>(0.5, 0.5);
            t = distance(uv, center) / 0.5;
        }
        case 3u: { // Diagonal
            let dir = normalize(vec2<f32>(1.0, 1.0));
            t = dot(uv, dir);
        }
        default: {
            t = 0.0;
        }
    }

    t = clamp(t, 0.0, 1.0);

    let stop_count = i32(params.stop_count);
    var color = params.stops[0].color;

    for (var i = 0; i < stop_count - 1; i = i + 1) {
        let current = params.stops[i];
        let next = params.stops[i + 1];
        let reach_next = (t <= next.position) || (i == stop_count - 2);
        if (reach_next) {
            let denom = max(next.position - current.position, 1e-5);
            let segment_t = clamp((t - current.position) / denom, 0.0, 1.0);
            color = current.color + (next.color - current.color) * segment_t;
            break;
        }
    }

    textureStore(gradient_output, vec2<i32>(global_id.xy), color);
}
