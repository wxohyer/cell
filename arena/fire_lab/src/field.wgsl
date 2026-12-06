// 寿命与热量模型参考 Fire Pro，来源许可见试炼 README。
struct Frame {
    eye: vec4f,
    forward: vec4f,
    right: vec4f,
    up: vec4f,
    optics: vec4f, // 相机半视角正切 x/y、调试通道、地面光照
    simulation: vec4f, // 模拟时间、固定步长、发射器开关、横风
    reset: vec4u,
    stage_light: vec4f, // 稀疏体积归约得到的光源位置和强度
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var field: texture_3d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

const FIELD_MIN = vec3f(-1.92, 0.0, -1.92);
const FIELD_SIZE = vec3f(3.84, 5.76, 3.84);
const LIFESPAN = 0.65;

fn sample_field(p: vec3f) -> vec3f {
    let uvw = (p - FIELD_MIN) / FIELD_SIZE;
    if any(uvw <= vec3f(0.0)) || any(uvw >= vec3f(1.0)) {
        return vec3f(0.0);
    }
    return textureSampleLevel(field, linear_sampler, uvw, 0.0).xyz;
}

fn hash(p: vec3f) -> f32 {
    let q = fract(p * 0.1031);
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn noise(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i), hash(i + vec3f(1, 0, 0)), u.x);
    let b = mix(hash(i + vec3f(0, 1, 0)), hash(i + vec3f(1, 1, 0)), u.x);
    let c = mix(hash(i + vec3f(0, 0, 1)), hash(i + vec3f(1, 0, 1)), u.x);
    let d = mix(hash(i + vec3f(0, 1, 1)), hash(i + vec3f(1, 1, 1)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}
