struct SmokeRegion { to_grid: mat4x4f, size_density: vec4f }
struct ShadowParameters {
    matrix: mat4x4f, params: vec4f, point_indices: vec4u,
    flags: vec4u, // active grids, point depth resolution, reserved
    smoke: array<SmokeRegion,4>,
}
@group(3) @binding(0) var shadow_depth: texture_depth_2d;
@group(3) @binding(1) var shadow_sampler: sampler_comparison;
@group(3) @binding(2) var<uniform> shadow: ShadowParameters;
@group(3) @binding(3) var point_depth: texture_depth_2d_array;
@group(3) @binding(4) var smoke_density: texture_3d<f32>;
@group(3) @binding(5) var smoke_sampler: sampler;

// Clip the *unbiased* light-to-receiver segment. Smoke beyond the surface
// or between the camera and the surface is not part of this optical path.
fn smoke_depth(origin: vec3f, delta: vec3f, slot: u32) -> f32 {
    let grid = shadow.smoke[slot];
    let start = (grid.to_grid * vec4f(origin, 1.)).xyz;
    let ray = (grid.to_grid * vec4f(delta, 0.)).xyz;
    let parallel = abs(ray) < vec3f(1e-7);
    if any(parallel & ((start < vec3f(0.)) | (start > vec3f(1.)))) { return 0.; }
    let inv = 1. / select(ray, vec3f(1.), parallel);
    let a = -start * inv;
    let b = (vec3f(1.) - start) * inv;
    let lo = select(min(a,b), vec3f(0.), parallel);
    let hi = select(max(a,b), vec3f(1.), parallel);
    let t0 = max(0., max(lo.x,max(lo.y,lo.z)));
    let t1 = min(1., min(hi.x,min(hi.y,hi.z)));
    if t1 <= t0 { return 0.; }

    let edge = f32(textureDimensions(smoke_density,0).x);
    let span = ray * (t1 - t0);
    let steps = u32(clamp(ceil(length(span)*edge), 1., 24.));
    let step = span / f32(steps);
    let ds = length(step * grid.size_density.xyz) * grid.size_density.w;
    let first = start + t0 * ray + 0.5 * step;
    let half_cell = 0.5 / edge;
    var tau = 0.;
    for (var i = 0u; i < steps; i++) {
        var uvw = first + f32(i) * step;
        // The sampler must never interpolate across two independent Z slabs.
        uvw.z = (clamp(uvw.z, half_cell, 1. - half_cell) + f32(slot)) / f32(shadow.flags.x);
        tau += textureSampleLevel(smoke_density, smoke_sampler, uvw, 0.).x * ds;
        if tau >= 10. { break; }
    }
    return tau;
}

fn point_face(d: vec3f) -> u32 {
    let a = abs(d);
    if a.x >= max(a.y,a.z) { return select(1u,0u,d.x >= 0.); }
    if a.y >= a.z { return select(3u,2u,d.y >= 0.); }
    return select(5u,4u,d.z >= 0.);
}

fn point_visibility(world: vec3f, normal: vec3f, l: vec3f, index: u32, slot: u32) -> f32 {
    let source = camera.lights[index];
    let delta = world - source.position_kind.xyz;
    let range = source.direction_range.w;
    if range <= 0. || dot(delta,delta) >= range*range { return 1.; }
    var visibility = 1.;
    if shadow.flags.y != 0u {
        visibility = point_depth_visibility(delta,normal,l,range,slot);
    }
    if visibility == 0. || shadow.flags.x == 0u { return visibility; }
    var tau = 0.;
    for (var i = 0u; i < shadow.flags.x; i++) {
        tau += smoke_depth(source.position_kind.xyz, delta, i);
        if tau >= 10. { return 0.; }
    }
    return visibility * exp(-tau);
}

fn point_depth_visibility(delta: vec3f, normal: vec3f, l: vec3f, range: f32, slot: u32) -> f32 {
    let near = point_near(range);
    let texel = 1. / f32(textureDimensions(point_depth,0).x);
    // Bias scales with the projected footprint. A constant depth offset
    // would detach the shadow at distance under perspective projection.
    let offset = 2. * texel * length(delta) * (1. - clamp(dot(normal,l),0.,1.));
    let ray = delta + normal * offset;
    let face = point_face(ray);
    let p = transpose(point_basis(face)) * ray;
    if p.z <= near { return 1.; }
    let uv = vec2f(0.5) + vec2f(0.5,-0.5) * (p.xy * POINT_FACE_SCALE / p.z);
    let depth = 1. - near * (1. + 0.65 * texel) / p.z;
    let layer = i32(slot*6u + face);
    var sum = 0.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(point_depth, shadow_sampler,
                uv + vec2f(f32(x),f32(y))*texel, layer, depth);
        }
    }
    return sum/9.;
}

fn direct_shadow(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>,index:u32,receive:f32)->f32 {
    if receive < 0.5 { return 1.; }
    if shadow.params.w > 0. && shadow.params.x >= 0. && index == u32(shadow.params.x) {
        return shadow_visibility(world,normal,light);
    }
    let same = shadow.point_indices == vec4u(index);
    if !any(same) { return 1.; }
    // Exactly one component matches a camera slot.
    let slot = dot(vec4u(same), vec4u(0u,1u,2u,3u));
    return point_visibility(world,normal,light,index,slot);
}
fn environment_visibility(world:vec3<f32>, normal:vec3<f32>, receive:f32)->f32 {
    if receive < 0.5 || shadow.params.x >= 0.0 {return 1.0;}
    let light=-normalize(vec3<f32>(shadow.matrix[0].z,shadow.matrix[1].z,shadow.matrix[2].z));
    let weight=(-shadow.params.x)*smoothstep(-0.32,0.3,dot(normal,light));
    if weight < 0.001 {return 1.0;}
    // A single lobe is not a complete environment shadow. Use it as a
    // local visibility correction; a distant first blocker must not blacken
    // a whole connected assembly. Range is a fraction of the fitted map depth.
    let position=shadow.matrix*vec4<f32>(world,1.0);
    let uv=vec2<f32>(position.x*0.5+0.5,0.5-position.y*0.5);
    if any(uv<vec2<f32>(0.0))||any(uv>=vec2<f32>(1.0))||position.z<0.0||position.z>1.0{return 1.0;}
    let depth=position.z-shadow.params.y-shadow.params.z*(1.0-max(dot(normal,light),0.0));
    let size=vec2<i32>(textureDimensions(shadow_depth,0));
    let pixel=vec2<i32>(uv*vec2<f32>(size));
    var blocked=0.0;
    for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){
        let tap=clamp(pixel+vec2<i32>(x,y),vec2<i32>(0),size-vec2<i32>(1));
        let separation=depth-textureLoad(shadow_depth,tap,0);
        blocked+=select(0.0,1.0-smoothstep(0.10,0.32,separation),separation>0.0);
    }}
    return 1.0-weight*blocked/9.0;
}
fn shadow_visibility(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>)->f32 {
    let position=shadow.matrix*vec4<f32>(world,1.0);
    let uv=vec2<f32>(position.x*0.5+0.5,0.5-position.y*0.5);
    if any(uv<vec2<f32>(0.0))||any(uv>vec2<f32>(1.0))||position.z<0.0||position.z>1.0{return 1.0;}
    let depth=position.z-shadow.params.y-shadow.params.z*(1.0-max(dot(normal,light),0.0));
    var sum=0.0;
    for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){
        sum+=textureSampleCompareLevel(shadow_depth,shadow_sampler,uv+vec2<f32>(f32(x),f32(y))*shadow.params.w,depth);
    }}
    return sum/9.0;
}
