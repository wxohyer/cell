// Each slab has its own affine frame. Distances in the solver are local,
// while angular quadrature and the light positions are camera-relative.
struct Medium {
    toGrid: mat4x4f,
    fromGrid: mat4x4f,
    sizeShadow: vec4f,
    albedoDensity: vec4f,
    softRadius: vec4f,
}
struct Media {
    info: vec4u,
    grids: array<Medium, 4>,
}
@group(0) @binding(19) var<uniform> media: Media;
@group(0) @binding(20) var packedSmoke: texture_3d<f32>;
@group(0) @binding(21) var scatteredLight: texture_3d<f32>;

fn slabUV(p: vec3f, slot: u32) -> vec3f {
    let dim = textureDimensions(packedSmoke, 0);
    let edge = f32(dim.x);
    let z = clamp(p.z * edge, .5, edge - .5) + edge * f32(slot);
    return vec3f(p.xy, z / f32(dim.z));
}

// Parametric ray against the unit box. Keep exact parallel rays outside
// the slab out, and never integrate past a finite emitter.
fn mediumInterval(p: vec3f, d: vec3f, limit: f32) -> vec2f {
    let parallel = abs(d) < vec3f(1e-10);
    if any(parallel & ((p < vec3f(0.)) | (p > vec3f(1.)))) { return vec2f(0.); }
    let inv = 1. / select(d,vec3f(1.),parallel);
    let a = -p * inv;
    let b = (1. - p) * inv;
    let lo = select(min(a,b),vec3f(0.),parallel);
    let hi = select(max(a,b),vec3f(limit),parallel);
    return vec2f(max(0.,max(lo.x,max(lo.y,lo.z))), min(limit,min(hi.x,min(hi.y,hi.z))));
}

// skip is one-based: the final sparse pass has already integrated its own
// high-resolution grid. The diffuse source pass includes every slab.
fn mediaVisibility(pos: vec3f, ray: vec3f, limit: f32, skip: u32) -> f32 {
    var tau = 0.;
    for (var i = 0u; i < media.info.x; i++) {
        if i + 1u == skip || media.grids[i].sizeShadow.w <= 0. { continue; }
        let m = media.grids[i];
        let p = (m.toGrid * vec4f(pos,1.)).xyz;
        let d = (m.toGrid * vec4f(ray,0.)).xyz;
        let interval = mediumInterval(p,d,limit);
        if interval.y <= interval.x { continue; }
        let span = d * (interval.y - interval.x);
        let n = u32(clamp(ceil(length(span)*f32(textureDimensions(packedSmoke,0).x)),1.,24.));
        let step = span / f32(n);
        let ds = length(step * m.sizeShadow.xyz) * m.sizeShadow.w;
        let start = p + interval.x * d;
        for (var j = 0u; j < n; j++) {
            let uv = slabUV(start + (f32(j)+.5)*step,i);
            tau += textureSampleLevel(packedSmoke,linearSampler,uv,0.).x * ds;
            if tau > 9. { return 0.; }
        }
    }
    return exp(-tau);
}
