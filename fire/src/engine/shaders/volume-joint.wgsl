// Integrate disjoint sparse boxes in a common metric. All interval endpoints
// are distances from the near plane in camera-relative scene metres.
struct JointDomain {
    toLocal: mat4x4f,
    optical: vec4f,
    light: vec4f,
    smoke: vec4f,
    fire: vec4f,
    grid: vec4f,
    sceneLight: vec4f,
    ambientLight: vec4f,
    sampling: vec4f,
    materialParams: vec4f,
    tint: vec4f,
    indices: vec4u, // first box, box count
};
struct JointFrame {
    clipToScene: mat4x4f,
    viewport: vec4f, // full extent and reduced extent
    info: vec4u, // domain count, resolution divisor
    domains: array<JointDomain, 4>,
};
@group(0) @binding(0) var<uniform> frame: JointFrame;
@group(0) @binding(1) var<storage, read> boxes: array<FireProBox>;
@group(0) @binding(2) var linearSampler: sampler;
@group(0) @binding(3) var pages: texture_2d<f32>;
@group(0) @binding(4) var lut: texture_2d<f32>;
@group(0) @binding(5) var field0: texture_3d<f32>;
@group(0) @binding(6) var smoke0: texture_3d<f32>;
@group(0) @binding(7) var light0: texture_3d<f32>;
@group(0) @binding(8) var field1: texture_3d<f32>;
@group(0) @binding(9) var smoke1: texture_3d<f32>;
@group(0) @binding(10) var light1: texture_3d<f32>;
@group(0) @binding(11) var field2: texture_3d<f32>;
@group(0) @binding(12) var smoke2: texture_3d<f32>;
@group(0) @binding(13) var light2: texture_3d<f32>;
@group(0) @binding(14) var field3: texture_3d<f32>;
@group(0) @binding(15) var smoke3: texture_3d<f32>;
@group(0) @binding(16) var light3: texture_3d<f32>;
@group(1) @binding(0) var opaqueDepth: texture_depth_2d;
@group(1) @binding(1) var reduced: texture_2d<f32>;

struct DomainRay {
    ray: FireProRay,
    metres: f32, // local metres per metre along this camera ray
    stepSize: f32,
    jitter: f32,
    direct: vec3f,
};
struct Interval {
    start: f32,
    end: f32,
    index: u32,
};

// A ray parallel to a shared face belongs only to the positive-side box.
// Clamp the near plane to zero, including cameras inside a participating medium.
fn jointHit(ray: DomainRay, box: FireProBox, side: f32) -> vec2f {
    let lo = vec3f(box.origin) * side - ray.ray.origin;
    let hi = vec3f(box.origin + box.size) * side - ray.ray.origin;
    let dir = ray.ray.direction;
    let parallel = abs(dir) < vec3f(1e-12);
    if any(parallel & ((lo > vec3f(0)) | (hi <= vec3f(0)))) {
        return vec2f(0);
    }
    let safe = select(dir, vec3f(1), parallel);
    let a = lo / safe;
    let b = hi / safe;
    let near = select(min(a, b), vec3f(-1e30), parallel);
    let far = select(max(a, b), vec3f(1e30), parallel);
    return vec2f(max(0.0, max(near.x, max(near.y, near.z))), min3(far)) / ray.metres;
}

// Boxes never overlap within one domain. Store just the current or next
// interval per medium so disconnected clusters consume no sampling budget.
fn jointNext(ray: DomainRay, d: JointDomain, t: f32, end: f32) -> Interval {
    var result = Interval(end, end, 0u);
    let side = d.grid.x * exp2(d.grid.y);
    for (var i = d.indices.x; i < d.indices.x + d.indices.y; i++) {
        let hit = jointHit(ray, boxes[i], side);
        if hit.y > max(t, hit.x) && hit.x < result.start {
            result = Interval(hit.x, min(hit.y, end), i);
        }
    }
    return result;
}

fn jointSample(
    field: texture_3d<f32>, smoke: texture_3d<f32>, light: texture_3d<f32>,
    ray: DomainRay, d: JointDomain, box: FireProBox, p: vec3f, cell: vec3f,
) -> vec4f {
    let shift = u32(d.grid.y);
    let f = fireProRenderField(field, smoke, linearSampler, pages, box, shift, cell, d.sampling.z);
    if f.x + fireProGlow(f.z) <= .002 {
        return vec4f(0);
    }
    let lightShift = fireProPoolShift(textureDimensions(field).x, textureDimensions(light).x, shift);
    let ratio = f32(1u << (shift - lightShift));
    let source = fireProShade(
        f, cell, ray.direct, light, linearSampler, pages, box, lightShift, ratio, lut,
        d.optical, d.smoke, d.fire, d.sampling.w, d.ambientLight, p, d.materialParams,
    );
    return source * vec4f(d.tint.rgb, 1) * ray.metres;
}

fn jointIntegrate(uv: vec2f, pixel: vec2u, depth: f32) -> vec4f {
    let scene = fireProRay(frame.clipToScene, uv);
    let end = fireProSceneDistance(frame.clipToScene, uv, scene, 1e30, depth);
    if end <= 0.0 {
        return vec4f(0);
    }
    let count = frame.info.x;
    var rays: array<DomainRay, 4>;
    var hits: array<Interval, 4>;
    var lastExit = vec4f(0);
    var remaining = vec4f(1);
    var t = end;
    var events = 0u;
    for (var i = 0u; i < count; i++) {
        let d = frame.domains[i];
        let v = (d.toLocal * vec4f(scene.direction, 0)).xyz;
        let ratio = length(v);
        let local = FireProRay((d.toLocal * vec4f(scene.origin, 1)).xyz, v / ratio);
        var ray = DomainRay(local, ratio, 0.0, 0.0, vec3f(0));
        var first = Interval(end, end, 0u);
        var span = 0.0;
        let side = d.grid.x * exp2(d.grid.y);
        // The step lattice depends on the *unclipped* length through every
        // box. Find the first visible interval in this same ordered scan.
        for (var j = d.indices.x; j < d.indices.x + d.indices.y; j++) {
            let hit = jointHit(ray, boxes[j], side);
            span += max(0.0, hit.y - hit.x);
            if hit.y > hit.x && hit.x < end {
                let exit = min(hit.y, end);
                if hit.x < first.start {
                    first = Interval(hit.x, exit, j);
                }
                lastExit[i] = max(lastExit[i], exit);
                events += 2u;
            }
        }
        hits[i] = first;
        if first.start < end {
            ray.stepSize = fireProStep(d.grid, span * ratio, d.sampling.x) / ratio;
            ray.direct = fireProDirect(local.direction, d.optical, d.light, d.sceneLight);
            ray.jitter = fireProJitter(pixel, d.sampling.y);
            rays[i] = ray;
            t = min(t, first.start);
        }
    }

    var transmittance = 1.0;
    var radiance = vec3f(0);
    // The endpoint sweep consumes at least one entry or exit on every iteration.
    // Opening and closing events at the same distance are handled together.
    for (var event = 0u; event < events && t < end && transmittance >= .008; event++) {
        var until = end;
        var stepSize = 1e30;
        var participating = 0u;
        for (var i = 0u; i < count; i++) {
            // No more intervals: in particular, never rescan a single-box domain.
            if t >= lastExit[i] {
                continue;
            }
            if hits[i].end <= t {
                hits[i] = jointNext(rays[i], frame.domains[i], t, end);
            }
            if hits[i].start <= t {
                until = min(until, hits[i].end);
                stepSize = min(stepSize, rays[i].stepSize);
                participating |= 1u << i;
            } else {
                until = min(until, hits[i].start);
            }
        }
        if until <= t {
            break;
        }
        if participating != 0u {
            // In an overlap the finest admitted lattice wins. A boundary can
            // add one partial step, never a gap, even for very thin clips.
            let steps = u32(clamp(ceil((until - t) / stepSize), 1.0, 1024.0));
            let ds = (until - t) / f32(steps);
            for (var k = 0u; k < steps && transmittance >= .008; k++) {
                var medium = vec4f(0);
                // Visit only participating domains, still in increasing slot order.
                for (var live = participating; live != 0u; live &= live - 1u) {
                    let i = firstTrailingBit(live);
                    let d = frame.domains[i];
                    let r = rays[i];
                    let b = boxes[hits[i].index];
                    let distance = t + (f32(k) + r.jitter) * ds;
                    let p = r.ray.origin + r.ray.direction * (distance * r.metres);
                    let cell = p / d.grid.x;
                    // Empty bricks do not dispatch any of the four texture paths.
                    // Their optical depth is zero, including for faded instances.
                    if fireProPage(pages, b, vec3i(floor(cell)) >> vec3u(u32(d.grid.y))) < 0 {
                        continue;
                    }
                    var sample = vec4f(0);
                    switch i {
                        case 0u: { sample = jointSample(field0, smoke0, light0, r, d, b, p, cell); }
                        case 1u: { sample = jointSample(field1, smoke1, light1, r, d, b, p, cell); }
                        case 2u: { sample = jointSample(field2, smoke2, light2, r, d, b, p, cell); }
                        default: { sample = jointSample(field3, smoke3, light3, r, d, b, p, cell); }
                    }
                    // Instance opacity fades the whole medium. Convert that
                    // fade to a local coefficient using T' = (1-a) + a*T.
                    if d.tint.a < 1.0 {
                        let tau = sample.a * ds;
                        let lit = remaining[i] * d.tint.a;
                        let weight = lit / (1.0 - d.tint.a + lit);
                        let attenuation = exp(-tau);
                        remaining[i] *= attenuation;
                        var scale = weight;
                        if tau > .001 {
                            scale = -log(max(1e-30, 1.0 - weight * (1.0 - attenuation))) / tau;
                        }
                        sample *= scale;
                    }
                    medium += sample;
                }
                if all(medium == vec4f(0)) {
                    continue;
                }
                // Sum coefficients before applying Beer-Lambert, including
                // the optically thin limit of a purely emissive segment.
                let tau = medium.a * ds;
                let attenuation = exp(-tau);
                var integral = ds * (1.0 - .5 * tau + tau * tau / 6.0);
                if tau >= .001 {
                    integral = (1.0 - attenuation) / medium.a;
                }
                radiance += transmittance * medium.rgb * integral;
                transmittance *= attenuation;
            }
        }
        t = until;
    }
    return vec4f(radiance, 1.0 - transmittance);
}

@vertex
fn jointVertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn jointReduced(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return jointIntegrate(pixel.xy / frame.viewport.zw, vec2u(pixel.xy), 1.0);
}

@fragment
fn jointComposite(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let uv = pixel.xy / frame.viewport.xy;
    let depth = textureLoad(opaqueDepth, vec2i(pixel.xy), 0);
    if frame.info.y > 1u {
        if depth >= 1.0 {
            return textureSampleLevel(reduced, linearSampler, uv, 0);
        }
        // Reuse the reduced-resolution integral whenever opaque geometry lies behind
        // every participating volume box (or misses all boxes completely).
        let scene = fireProRay(frame.clipToScene, uv);
        let end = fireProSceneDistance(frame.clipToScene, uv, scene, 1e30, depth);
        if end <= 0.0 {
            return vec4f(0);
        }
        let count = frame.info.x;
        var maxExit = 0.0;
        for (var i = 0u; i < count; i++) {
            let d = frame.domains[i];
            let v = (d.toLocal * vec4f(scene.direction, 0)).xyz;
            let ratio = length(v);
            let local = FireProRay((d.toLocal * vec4f(scene.origin, 1)).xyz, v / ratio);
            let ray = DomainRay(local, ratio, 0.0, 0.0, vec3f(0));
            let side = d.grid.x * exp2(d.grid.y);
            for (var j = d.indices.x; j < d.indices.x + d.indices.y; j++) {
                let hit = jointHit(ray, boxes[j], side);
                if hit.y > hit.x {
                    maxExit = max(maxExit, hit.y);
                }
            }
        }
        if maxExit <= 0.0 {
            return vec4f(0);
        }
        if end >= maxExit {
            return textureSampleLevel(reduced, linearSampler, uv, 0);
        }
    }
    // Only pixels where opaque geometry genuinely intersects a volume box re-integrate
    // at full resolution up to their exact scene depth.
    return jointIntegrate(uv, vec2u(pixel.xy), depth);
}
