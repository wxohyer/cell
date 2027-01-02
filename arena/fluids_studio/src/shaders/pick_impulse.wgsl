// 鼠标点击射线/中心点脉冲交互（支持水球炸裂与液体泼溅）

struct ImpulseUniform {
    count: u32,
    mode: u32, // 0 = ray push, 1 = radial burst from center
    _pad0: u32,
    _pad1: u32,
    origin: vec4<f32>, // xyz = ray origin or burst center, w = radius
    dir: vec4<f32>,    // xyz = ray dir, w = strength
};

@group(0) @binding(0) var<uniform> u: ImpulseUniform;
@group(0) @binding(1) var<storage, read> positions: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> velocities: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> inv_mass: array<f32>;

@compute @workgroup_size(64)
fn apply_impulse(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.count || inv_mass[i] <= 0.0) {
        return;
    }
    let p = positions[i].xyz;
    let radius = max(u.origin.w, 1e-4);
    let strength = u.dir.w;

    if (u.mode == 1u) {
        let diff = p - u.origin.xyz;
        let dist = length(diff);
        if (dist < radius) {
            // 与原型 liquids.ts:238 对齐：平滑四次衰减 (1 - (d/r)^2)^2，炸出饱满水瓣而非散乱碎雾
            let q = dist / radius;
            let f1 = 1.0 - q * q;
            let falloff = f1 * f1;
            let n = select(vec3<f32>(0.0, 1.0, 0.0), diff / dist, dist > 1e-5);
            velocities[i] = vec4<f32>(velocities[i].xyz + n * (strength * falloff), velocities[i].w);
        }
    } else {
        let ro = u.origin.xyz;
        let rd = normalize(u.dir.xyz);
        let t = max(dot(p - ro, rd), 0.0);
        let closest = ro + rd * t;
        let diff = p - closest;
        let dist = length(diff);
        if (dist < radius) {
            let falloff = 1.0 - dist / radius;
            let push = normalize(diff + rd * 0.35 + vec3<f32>(0.0, 0.25, 0.0));
            velocities[i] = vec4<f32>(velocities[i].xyz + push * (strength * falloff), velocities[i].w);
        }
    }
}
