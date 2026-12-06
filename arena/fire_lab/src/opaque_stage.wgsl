// 先绘制不透明营地和深度，再把稀疏烟火合成到这张画面。
struct OpaqueStageOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn opaque_stage(@builtin(position) pixel: vec4f) -> OpaqueStageOutput {
    let uv = pixel.xy / vec2f(f32(frame.reset.y), f32(frame.reset.z));
    let plane = (2.0 * uv - 1.0) * vec2f(frame.optics.x, -frame.optics.y);
    let origin = frame.eye.xyz;
    let ray = normalize(frame.forward.xyz + plane.x * frame.right.xyz + plane.y * frame.up.xyz);
    let solid = scene(origin, ray);
    let distant = solid.depth >= 1e6;
    let point = origin + ray * solid.depth;
    let to_light = frame.stage_light.xyz - point;
    let light = frame.stage_light.w * max(0.0, dot(solid.normal, normalize(to_light)))
        / (0.37 + dot(to_light, to_light));
    let sky = vec3f(0.015, 0.021, 0.034) * (1.0 + 1.2 * max(0.0, ray.y));
    let ground_color = solid.color * (vec3f(0.40, 0.48, 0.63) + vec3f(2.2, 0.79, 0.30) * light);
    let surface = mix(ground_color, sky, smoothstep(11.0, 45.0, solid.depth));
    let near = 0.05;
    let far = 100.0;
    let distance = max(near, dot(ray, frame.forward.xyz) * solid.depth);
    let depth = far / (far - near) * (1.0 - near / distance);
    // 封闭地面以下没有烟火。只有柴堆和围石需要截断体积积分。
    let shades_volume = solid.is_prop || frame.reset.w == 0u;
    return OpaqueStageOutput(vec4f(display_transform(select(surface, sky, distant)), 1.0),
        select(1.0, clamp(depth, 0.0, 1.0), shades_volume && !distant));
}
