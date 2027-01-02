struct WireframeUniform {
    size: vec2<f32>,
    translation: vec2<f32>,
    color: vec4<f32>,
};

struct UiTransformSlot {
    offset: vec2<f32>,
    scale: vec2<f32>,
    origin: vec2<f32>,
    flags: u32,
    _pad: u32,
};

@group(0) @binding(0)
var<uniform> u_wireframe: WireframeUniform;

@group(1) @binding(2)
var<storage, read> transforms: array<UiTransformSlot>;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(7) transform_id: u32,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let xform = transforms[input.transform_id];
    let local_pos = (input.position - xform.origin) * xform.scale + xform.origin + xform.offset;
    let position = local_pos + u_wireframe.translation;
    let ndc = vec2<f32>(
        (position.x / u_wireframe.size.x) * 2.0 - 1.0,
        1.0 - (position.y / u_wireframe.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(u_wireframe.color.rgb * u_wireframe.color.a, u_wireframe.color.a);
}
