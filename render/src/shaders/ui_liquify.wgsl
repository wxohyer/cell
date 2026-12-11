// 全屏像素级液化（Photoshop 向前推）后处理着色器：
// 运行在全局后处理 Pass 中，直接对主 UI 离屏帧缓冲做屏幕空间逆向位移采样，
// 完全独立于任何引脚或控件的几何形状与 SDF。

struct LiquifyBrush {
    pos: vec2<f32>,
    dir: vec2<f32>,
    radius: f32,
    pressure: f32,
    _pad: vec2<f32>,
};

struct LiquifyUniform {
    screen_size: vec2<f32>,
    max_warp: f32,
    brush_count: u32,
    brushes: array<LiquifyBrush, 16>,
};

@group(0) @binding(0)
var<uniform> u: LiquifyUniform;

@group(0) @binding(1)
var src_tex: texture_2d<f32>;

@group(0) @binding(2)
var src_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32((idx & 1u) << 1u);
    let y = f32((idx & 2u));
    out.uv = vec2<f32>(x, y);
    out.position = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

/// 液化「向前推」位移场函数（4 个可控参数）：
/// - `brush_pos`: 笔刷中心位置（屏幕逻辑像素坐标）
/// - `brush_radius`: 笔刷半径（屏幕逻辑像素）
/// - `push_dir`: 笔刷推动方向（单位向量）
/// - `brush_pressure`: 笔刷压力（推挤幅度，屏幕逻辑像素）
fn liquify_push(
    p: vec2<f32>,
    brush_pos: vec2<f32>,
    brush_radius: f32,
    push_dir: vec2<f32>,
    brush_pressure: f32,
) -> vec2<f32> {
    if (brush_pressure <= 0.0001 || brush_radius <= 0.0001) {
        return vec2<f32>(0.0, 0.0);
    }
    let d = length(p - brush_pos);
    let t = clamp(1.0 - d / brush_radius, 0.0, 1.0);
    let falloff = t * t * (3.0 - 2.0 * t);
    return push_dir * (brush_pressure * falloff);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let screen = max(u.screen_size, vec2<f32>(1.0, 1.0));
    let p = input.uv * screen;

    // 叠加多个液化笔刷的位移场（如夹在两个排斥引脚之间时自动叠加）
    var warp_raw = vec2<f32>(0.0, 0.0);
    let count = min(u.brush_count, 16u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let b = u.brushes[i];
        warp_raw = warp_raw + liquify_push(p, b.pos, b.radius, b.dir, b.pressure);
    }

    // 逐像素平滑饱和限幅（tanh）：防止双引脚夹击时形变过度压扁或内孔塌陷
    let warp_len = length(warp_raw);
    let max_w = max(u.max_warp, 0.001);
    var warp = warp_raw;
    if (warp_len > 0.0001) {
        let clamped_len = max_w * tanh(warp_len / max_w);
        warp = warp_raw * (clamped_len / warp_len);
    }

    let src_uv = clamp(input.uv - warp / screen, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return textureSampleLevel(src_tex, src_sampler, src_uv, 0.0);
}
