struct ScreenUniform {
    size: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

@group(1) @binding(0)
var glyph_texture: texture_2d<f32>;

@group(1) @binding(1)
var glyph_sampler: sampler;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) mode: f32,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) mode: f32,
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
    out.uv = input.uv;
    out.mode = input.mode;
    return out;
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    if (input.mode > 0.5) {
        let alpha = textureSample(glyph_texture, glyph_sampler, input.uv).r;
        return vec4<f32>(input.color.rgb, input.color.a * alpha);
    }
    return input.color;
}
