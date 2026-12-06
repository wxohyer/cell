@group(0) @binding(0) var<uniform> view_projection: mat4x4f;

@vertex
fn vertex(@location(0) position: vec3f) -> @builtin(position) vec4f {
    return view_projection * vec4f(position, 1.0);
}

@fragment
fn fragment() -> @location(0) vec4f {
    // 网页线框颜色为 #ed925e，在线性空间以 65% 不透明度混合。
    let srgb = vec3f(237.0, 146.0, 94.0) / 255.0;
    let linear = pow((srgb + 0.055) / 1.055, vec3f(2.4));
    return vec4f(linear, 0.65);
}
