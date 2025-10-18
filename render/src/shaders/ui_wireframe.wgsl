struct WireframeUniform {
    size: vec2<f32>,
    color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_wireframe: WireframeUniform;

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
};

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let ndc = vec2<f32>(
        (input.position.x / u_wireframe.size.x) * 2.0 - 1.0,
        1.0 - (input.position.y / u_wireframe.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return u_wireframe.color;
}
