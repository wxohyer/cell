// Half-resolution representative point from this step's sparse density and
// flame. Only the closest contributing domain owns the motion estimate.
struct Params {
    inverse: mat4x4f,
    current: mat4x4f,
    previous: mat4x4f,
    grid: vec4f,
    frame: vec4f,
}
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var pages: texture_2d<f32>;
@group(0) @binding(2) var boxes: texture_2d<f32>;
@group(0) @binding(3) var field: texture_3d<f32>;
@group(0) @binding(4) var smoke: texture_3d<f32>;
@group(0) @binding(5) var velocity: texture_3d<f32>;
@group(0) @binding(6) var opaque: texture_depth_2d;
@group(0) @binding(7) var linearSampler: sampler;

@vertex fn fullscreen(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    return vec4f(2.0 * vec2f(f32((i << 1u) & 2u),f32(i & 2u)) - 1.0,0,1);
}

struct Motion {
    @location(0) vector: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment fn main(@builtin(position) p:vec4f) -> Motion {
    let uv = p.xy / u.frame.xy;
    let pixel = vec2i(uv * vec2f(textureDimensions(opaque)));
    let z = textureLoad(opaque,pixel,0);
    let clip = uv * vec2f(2,-2) + vec2f(-1,1);
    let near = u.inverse * vec4f(clip,0,1);
    let start = near.xyz / near.w;
    let ray = normalize(u.inverse[2].xyz - u.inverse[2].w * start);
    let inv = 1.0 / select(vec3f(1e-7),ray,abs(ray)>vec3f(1e-7));
    let surface = u.inverse * vec4f(clip,z,1);
    let end = select(1e20,dot(surface.xyz / surface.w - start,ray),surface.w > 0.0);
    let shift = u32(u.grid.y);
    let brick = u.grid.x * exp2(u.grid.y);
    let smokeShift = shift - u32(log2(u.grid.z));
    var winner = vec3f(0);
    var best = 0.002;
    var boxId = 0u;
    // Budget all boxes together. Missed fine features retain their exact current sample.
    var remaining = 24u;
    for (var k = 0u; k < u32(u.frame.z) && remaining != 0u; k++) {
        let b = fireProBox(boxes,k);
        let t0 = (vec3f(b.origin)*brick-start)*inv;
        let t1 = (vec3f(b.origin+b.size)*brick-start)*inv;
        let lo = min(t0,t1);
        let hi = max(t0,t1);
        let a = max(0.0,max(lo.x,max(lo.y,lo.z)));
        let f = min(end,min(hi.x,min(hi.y,hi.z)));
        if a >= f {continue;}
        let n = min(remaining,clamp(u32(ceil((f-a)/(u.grid.x*2.0))),2u,12u));
        remaining -= n;
        for (var i = 0u; i < n; i++) {
            let local = start + ray * mix(a,f,(f32(i)+0.5)/f32(n));
            let cell = local / u.grid.x;
            let flame = fireProLoad(field,pages,b,shift,vec3i(floor(cell))).z;
            let density = fireProLoad(smoke,pages,b,smokeShift,vec3i(floor(cell/u.grid.z))).x;
            let strength = max(flame,density);
            if strength > best {
                best = strength;
                winner = local;
                boxId = k;
            }
        }
    }
    if best <= 0.002 { discard; }
    let b = fireProBox(boxes,boxId);
    let vShift = shift - u32(log2(u.grid.w));
    let q = winner / (u.grid.x*u.grid.w);
    // The solver stores each positive face at the cell with the smaller coordinate.
    let flow = vec3f(
        fireProField(velocity,linearSampler,pages,b,vShift,q-vec3f(.5,0,0)).x,
        fireProField(velocity,linearSampler,pages,b,vShift,q-vec3f(0,.5,0)).y,
        fireProField(velocity,linearSampler,pages,b,vShift,q-vec3f(0,0,.5)).z
    );
    let now = u.current * vec4f(winner,1);
    let old = u.previous * vec4f(winner-u.frame.w*flow,1);
    let d = now.z/now.w;
    if now.w <= 0.0 || d < 0.0 || d >= z { discard; }
    let last = old.z/old.w;
    let prevUV = old.xy/old.w*vec2f(.5,-.5)+.5;
    // Log of reverse depth avoids half-float quantisation near the far plane.
    let oldDepth = select(0.0,log2(max(1e-7,1-last))-1,old.w>0 && last>=0 && last<1);
    return Motion(vec4f(clamp(prevUV-uv,vec2f(-2),vec2f(2)),oldDepth,log2(max(1e-7,1-d))-1),d);
}
