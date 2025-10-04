struct ScreenUniform {
    size: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let ndc = vec2<f32>(
        (input.position.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (input.position.y / screen.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = input.color;
    return out;
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    return input.color;
}
