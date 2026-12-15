// All invocations of one XPBD color have disjoint endpoints. A separate
// dispatch is the global memory dependency between colors, not a WG barrier.
struct Particle {
    pos_w: vec4<f32>, // xyz and inverse mass
    prev: vec4<f32>,
    velocity: vec4<f32>,
}
struct Edge {
    i: u32,
    j: u32,
    rest: f32,
    compliance: f32,
    lambda: f32,
}
struct Params {
    range: vec4<u32>, // first, count, particle count, total edges
    sphere: vec4<f32>, // center and inflated radius
    integration: vec4<f32>, // h, 1/h^2, damping, friction
    floor: vec4<f32>, // inflated floor y, friction, gravity, unused
}
@group(0) @binding(0) var<storage, read_write> points: array<Particle>;
@group(0) @binding(1) var<storage, read_write> edges: array<Edge>;
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i < params.range.w { edges[i].lambda = 0.; }
    if i >= params.range.z { return; }
    let h = params.integration.x;
    let p = points[i].pos_w;
    let v = (points[i].velocity.xyz - vec3<f32>(0., params.floor.z * h, 0.)) * params.integration.z;
    points[i].prev = p;
    points[i].pos_w = vec4<f32>(p.xyz + h * v, p.w);
}

@compute @workgroup_size(64)
fn solve_edges(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.range.y { return; }
    let k = params.range.x + id.x;
    let edge = edges[k];
    let a = points[edge.i].pos_w;
    let b = points[edge.j].pos_w;
    let d = a.xyz - b.xyz;
    let len = length(d);
    if len < 1e-8 { return; }
    let alpha = edge.compliance * params.integration.y;
    let dl = (edge.rest - len - alpha * edge.lambda) / (a.w + b.w + alpha);
    let correction = d * (dl / len);
    edges[k].lambda = edge.lambda + dl;
    points[edge.i].pos_w = vec4<f32>(a.xyz + a.w * correction, a.w);
    points[edge.j].pos_w = vec4<f32>(b.xyz - b.w * correction, b.w);
}

fn project(pos:vec3<f32>, old:vec3<f32>, n:vec3<f32>, depth:f32, mu:f32) -> vec3<f32> {
    let projected = pos + n * depth;
    let displacement = projected - old;
    let tangent = displacement - n * dot(displacement, n);
    let max_slip = mu * depth;
    if dot(tangent,tangent) > max_slip * max_slip {
        // Match glam::Vec3::clamp_length_max's division then scaling. Tiny
        // changes to this order can select a different fold on impact.
        return projected - max_slip * (tangent / length(tangent));
    }
    return projected - tangent;
}

@compute @workgroup_size(64)
fn contacts(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.range.z { return; }
    let old = points[i].prev.xyz;
    let pw = points[i].pos_w;
    var p = pw.xyz;
    let d = p - params.sphere.xyz;
    let radius = params.sphere.w;
    if dot(d,d) < radius * radius {
        let distance = length(d);
        var n = vec3<f32>(0.,1.,0.);
        if distance > 0. { n = d * (1. / distance); }
        p = project(p, old, n, radius - distance, params.integration.w);
    }
    let depth = params.floor.x - p.y;
    if depth > 0. {
        p = project(p, old, vec3<f32>(0.,1.,0.), depth, params.floor.y);
    }
    points[i].pos_w = vec4<f32>(p, pw.w);
}

@compute @workgroup_size(64)
fn finish_velocity(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.range.z { return; }
    let p = points[i];
    points[i].velocity = vec4<f32>((p.pos_w.xyz - p.prev.xyz) / params.integration.x, 0.);
}
