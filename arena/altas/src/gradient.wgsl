struct GradientParams {
    size: vec2<f32>,
    kind: u32,
    _padding: u32,
    color_a: vec4<f32>,
    color_b: vec4<f32>,
};

@group(0)
@binding(0)
var gradient_output: texture_storage_2d<rgba8unorm, write>;

@group(0)
@binding(1)
var<uniform> params: GradientParams;

@compute
@workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) global_id: vec3<u32>) {
    if (global_id.x >= u32(params.size.x) || global_id.y >= u32(params.size.y)) {
        return;
    }

    let resolution = vec2<f32>(params.size);
    let uv = (vec2<f32>(global_id.xy) + vec2<f32>(0.5, 0.5)) / resolution;

    var t = 0.0;
    switch params.kind {
        case 0u: { // Horizontal
            t = clamp(uv.x, 0.0, 1.0);
        }
        case 1u: { // Vertical
            t = clamp(uv.y, 0.0, 1.0);
        }
        case 2u: { // Radial
            let center = vec2<f32>(0.5, 0.5);
            t = clamp(distance(uv, center) / 0.5, 0.0, 1.0);
        }
        case 3u: { // Diagonal
            let dir = normalize(vec2<f32>(1.0, 1.0));
            t = clamp(dot(uv, dir), 0.0, 1.0);
        }
        default: {
            t = 0.0;
        }
    }

    let blended = mix(params.color_a, params.color_b, vec4<f32>(t, t, t, t));
    textureStore(gradient_output, vec2<i32>(global_id.xy), blended);
}
