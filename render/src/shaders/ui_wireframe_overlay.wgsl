struct OverlayUniform {
    size_line: vec4<f32>,
    line_color: vec4<f32>,
    fill_color: vec4<f32>,
    translation: vec2<f32>,
    _padding: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> overlay: OverlayUniform;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) mode: f32,
    @location(4) clip_min: vec2<f32>,
    @location(5) clip_max: vec2<f32>,
    @location(6) data: vec4<f32>,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) clip_min: vec2<f32>,
    @location(1) clip_max: vec2<f32>,
    @location(2) barycentric: vec3<f32>,
    @location(3) screen_pos: vec2<f32>,
};

@vertex
fn vs_main(input: VSIn, @builtin(vertex_index) vertex_index: u32) -> VSOut {
    let position = input.position + overlay.translation;
    let ndc = vec2<f32>(
        (position.x / overlay.size_line.x) * 2.0 - 1.0,
        1.0 - (position.y / overlay.size_line.y) * 2.0,
    );

    var bary = vec3<f32>(0.0, 0.0, 0.0);
    let corner = vertex_index % 3u;
    if (corner == 0u) {
        bary = vec3<f32>(1.0, 0.0, 0.0);
    } else if (corner == 1u) {
        bary = vec3<f32>(0.0, 1.0, 0.0);
    } else {
        bary = vec3<f32>(0.0, 0.0, 1.0);
    }

    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.clip_min = input.clip_min + overlay.translation;
    out.clip_max = input.clip_max + overlay.translation;
    out.barycentric = bary;
    out.screen_pos = position;
    return out;
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    if (
        input.screen_pos.x < input.clip_min.x || input.screen_pos.x > input.clip_max.x ||
        input.screen_pos.y < input.clip_min.y || input.screen_pos.y > input.clip_max.y
    ) {
        discard;
    }

    let bary = input.barycentric;
    let min_edge = min(bary.x, min(bary.y, bary.z));
    let derivative = max(fwidth(min_edge), 1e-5);
    let width = overlay.size_line.z;
    let edge_mask = smoothstep(width, width + derivative, min_edge);

    let line_rgb = overlay.line_color.rgb;
    let line_alpha = overlay.line_color.a;
    let fill_rgb = overlay.fill_color.rgb;
    let fill_alpha = overlay.fill_color.a;

    let pm_rgb = line_rgb * line_alpha * (1.0 - edge_mask) + fill_rgb * fill_alpha * edge_mask;
    let alpha = line_alpha * (1.0 - edge_mask) + fill_alpha * edge_mask;

    return vec4<f32>(pm_rgb, alpha);
}
