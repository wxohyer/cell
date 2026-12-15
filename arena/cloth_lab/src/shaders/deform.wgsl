// Particles use three vec4s per node; studio vertices are nine f32s.
// Rust checks both layouts. Stage geometry and UV/material stay unchanged.
struct Particle {
    pos_and_weight: vec4<f32>,
    previous: vec4<f32>,
    velocity: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> particles: array<Particle>;
@group(0) @binding(1) var<storage, read> links: array<u32>;
@group(0) @binding(2) var<storage, read_write> draw_vertices: array<f32>;

@compute @workgroup_size(64)
fn deform(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= links[0]) {
        return;
    }
    let begin = links[2u + i];
    let end = links[3u + i];
    var normal = vec3<f32>(0.0);
    for (var incident = begin; incident < end; incident += 3u) {
        let p = particles[links[incident]].pos_and_weight.xyz;
        let q = particles[links[incident + 1u]].pos_and_weight.xyz;
        let r = particles[links[incident + 2u]].pos_and_weight.xyz;
        normal += cross(q - p, r - p);
    }
    let norm_squared = dot(normal, normal);
    if (norm_squared > 1.17549435e-38) {
        normal *= inverseSqrt(norm_squared);
    } else {
        normal = vec3<f32>(0.0);
    }
    let pos = particles[i].pos_and_weight.xyz;
    let word = (links[1] + i) * 9u;
    draw_vertices[word] = pos.x;
    draw_vertices[word + 1u] = pos.y;
    draw_vertices[word + 2u] = pos.z;
    draw_vertices[word + 3u] = normal.x;
    draw_vertices[word + 4u] = normal.y;
    draw_vertices[word + 5u] = normal.z;
}
