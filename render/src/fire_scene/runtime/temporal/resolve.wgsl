@group(0) @binding(0) var<uniform> control: vec4u;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var opaque: texture_depth_2d;
@group(0) @binding(4) var previous: texture_2d<f32>;
@group(0) @binding(5) var lastMotion: texture_2d<f32>;
@group(0) @binding(6) var lastOpaque: texture_depth_2d;
@group(0) @binding(7) var linearSampler: sampler;

@vertex fn fullscreen(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    return vec4f(2.0 * vec2f(f32((i << 1u) & 2u),f32(i & 2u)) - 1.0,0,1);
}

struct Result {
    @location(0) history: vec4f,
    @location(1) overlay: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment fn main(@builtin(position) p:vec4f) -> Result {
    let pixel = vec2i(p.xy);
    let sampleNow = textureLoad(current,pixel,0);
    let z = textureLoad(opaque,pixel,0);
    let reject = Result(sampleNow,sampleNow,z);
    if control.x == 0u || all(abs(sampleNow) < vec4f(0.0001)) { return reject; }
    let size = vec2f(textureDimensions(current));
    let halfSize = vec2f(textureDimensions(motion));
    let uv = p.xy/size;
    let m = textureLoad(motion,vec2i(uv*halfSize),0);
    let prev = uv + m.xy;
    let speed = length(m.xy*size);
    if m.z >= 0 || m.w >= 0 || any(prev < vec2f(0)) || any(prev >= vec2f(1)) || speed > 24.0 {
        return reject;
    }
    let before = textureLoad(lastMotion,vec2i(prev*halfSize),0);
    let oldZ = textureLoad(lastOpaque,vec2i(prev*size),0);
    // Reject both newly exposed surfaces and pixels at an occluder boundary.
    if before.w >= 0 || abs(m.z-before.w) > .2 ||
        abs(z-oldZ) > max(0.000001,.08 * min(1.0-z,1.0-oldZ)) ||
        (1.0-z) > exp2(m.w+1.0)*1.02 || (1.0-oldZ) > exp2(m.z+1.0)*1.02 {
        return reject;
    }
    let history = textureSampleLevel(previous,linearSampler,prev,0);
    if abs(history.a-sampleNow.a) > .12 { return reject; }
    var lo = sampleNow;
    var hi = sampleNow;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(pixel+vec2i(x,y),vec2i(0),vec2i(size)-1);
            let sampleAt = textureLoad(current,q,0);
            lo = min(lo,sampleAt);
            hi = max(hi,sampleAt);
        }
    }
    let bound = clamp(history,lo,hi);
    let err = length(bound.rgb-sampleNow.rgb) / (.02+length(sampleNow.rgb));
    let weight = .62 * (1.0-smoothstep(.1,.7,err)) * (1.0-smoothstep(1.0,24.0,speed));
    let filtered = mix(sampleNow,bound,weight);
    return Result(filtered,filtered,z);
}
