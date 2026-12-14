// Store the angular mean, not a camera-dependent phase. Premultiply the
// source by extinction before filtering so vacuum cannot bleed light.
@group(0) @binding(2) var linearSampler: sampler;
@group(0) @binding(3) var outputLight: texture_storage_3d<rgba16float,write>;

fn gridPosition(id: vec3u, edge: u32) -> vec3f {
    let uv = (vec3f(vec3u(id.xy,id.z % edge)) + .5) / f32(edge);
    return (media.grids[id.z / edge].fromGrid * vec4f(uv,1.)).xyz;
}

@compute @workgroup_size(4,4,4)
fn inject(@builtin(global_invocation_id) id: vec3u) {
    let edge = textureDimensions(packedSmoke,0).x;
    let m = media.grids[id.z / edge];
    let sigma = min(60000., textureLoad(packedSmoke,id,0).x * m.albedoDensity.a);
    var mean = vec3f(0.);
    if sigma > 1e-5 {
        let p = gridPosition(id,edge);
        if any(scattering.irradiance.xyz > vec3f(0.)) {
            mean += scattering.irradiance.xyz * sunVisibility(p) * mediaVisibility(p,scattering.sun.xyz,1e20,0u);
        }
        for (var i = 0u; i < 4u; i++) {
            let lamp = scattering.lamps[i];
            if lamp.positionKind.w == 0. { break; }
            let delta = lamp.positionKind.xyz - p;
            let energy = sceneRadiance(lamp,delta);
            if any(energy > vec3f(0.)) {
                mean += energy * mediaVisibility(p,delta,1.,0u);
            }
        }
        for (var i = 0u; i < 4u; i++) {
            if scattering.kinds[i] == 0u { break; }
            let point = scattering.points[i];
            let delta = point.position_kind.xyz - p;
            let d2 = dot(delta,delta);
            let r = point.direction_range.w;
            if r <= 0. || d2 >= r*r { continue; }
            let ratio = d2 / (r*r);
            let falloff = (1.-ratio*ratio) / (d2 + m.softRadius.x);
            let visibility = mediaVisibility(p,delta,1.,0u) * pointVisibility(-delta,r,scattering.shadowSlots[i]);
            mean += point.color_intensity.rgb * (point.color_intensity.w * falloff * visibility);
        }
    }
    textureStore(outputLight,id,vec4f(min(vec3f(60000.),mean * (sigma / 12.566371)),sigma));
}

// Assemble the intervals of all participating grids along one direction.
// Split at entries and exits to skip empty gaps and integrate overlapping
// media as a mixture, independently of the order of the scene instances.
struct Chord {
    p: vec3f, d: vec3f, interval: vec2f, scale: f32,
}
fn gatherRay(pos: vec3f, ray: vec3f) -> vec3f {
    var chords: array<Chord,4>;
    var t = 1e20;
    for (var i = 0u; i < media.info.x; i++) {
        let m = media.grids[i];
        let p = (m.toGrid * vec4f(pos,1.)).xyz;
        let d = (m.toGrid * vec4f(ray,0.)).xyz;
        let span = mediumInterval(p,d,1e20);
        chords[i] = Chord(p,d,span,length(d*m.sizeShadow.xyz));
        if span.y > span.x { t = min(t,span.x); }
    }
    var result = vec3f(0.);
    var visibility = 1.;
    for (var event = 0u; event < 7u; event++) {
        var end = 1e20;
        var rate = 0.;
        for (var i = 0u; i < media.info.x; i++) {
            let c = chords[i];
            if c.interval.y <= max(t,c.interval.x) { continue; }
            if t < c.interval.x {
                end = min(end,c.interval.x);
            } else {
                end = min(end,c.interval.y);
                rate = max(rate,length(c.d));
            }
        }
        if end >= 1e20 { break; }
        if rate > 0. {
            let steps = u32(clamp(ceil(rate*(end-t)*f32(textureDimensions(scatteredLight,0).x)),1.,12.));
            let ds = (end-t)/f32(steps);
            for (var j = 0u; j < steps; j++) {
                let mid = t + (f32(j)+.5)*ds;
                var source = vec3f(0.);
                var sigma = 0.;
                for (var i = 0u; i < media.info.x; i++) {
                    let c = chords[i];
                    if t < c.interval.x || t >= c.interval.y { continue; }
                    let uv = slabUV(c.p + c.d*mid,i);
                    let s = textureSampleLevel(scatteredLight,linearSampler,uv,0.) * c.scale;
                    source += s.rgb * media.grids[i].albedoDensity.rgb;
                    sigma += s.a;
                }
                if sigma > 0. {
                    let tr = exp(-sigma*ds);
                    result += source * (visibility * (1.-tr) / sigma);
                    visibility *= tr;
                    if visibility < .002 { return result; }
                }
            }
        }
        t = end;
    }
    return result;
}

// 14-point spherical quadrature, axes and cube diagonals. The first
// bounce stores a new source. The second adds only orders two and three
// to the sparse renderer, which evaluates order one itself.
fn propagate(id: vec3u, last: bool) {
    let prev = textureLoad(scatteredLight,id,0);
    var mean = vec3f(0.);
    if prev.a > 1e-5 {
        let p = gridPosition(id,textureDimensions(scatteredLight,0).x);
        for (var i = 0u; i < 3u; i++) {
            var axis = vec3f(0.);
            axis[i] = 1.;
            mean += (gatherRay(p,axis) + gatherRay(p,-axis)) / 15.;
        }
        for (var i = 0u; i < 8u; i++) {
            let corner = vec3f(vec3u(i,i>>1u,i>>2u) & vec3u(1u))*2.-1.;
            mean += gatherRay(p,corner*.57735027) * .075;
        }
        if last { mean += prev.rgb / prev.a; }
        else if media.info.y == 3u { mean *= prev.a; }
    }
    textureStore(outputLight,id,vec4f(min(mean,vec3f(60000.)),prev.a));
}

@compute @workgroup_size(4,4,4)
fn secondOrder(@builtin(global_invocation_id) id: vec3u) { propagate(id,false); }
@compute @workgroup_size(4,4,4)
fn indirect(@builtin(global_invocation_id) id: vec3u) { propagate(id,true); }
