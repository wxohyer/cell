@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = 2.0 * vec2f(f32((index << 1u) & 2u), f32(index & 2u)) - 1.0;
    return vec4f(p, 0.0, 1.0);
}

fn box_interval(origin: vec3f, ray: vec3f) -> vec2f {
    // 极小方向分量使用近零值，避免求交时除零。
    let safe = select(vec3f(0.000001), ray, abs(ray) > vec3f(0.000001));
    let a = (FIELD_MIN - origin) / safe;
    let b = (FIELD_MIN + FIELD_SIZE - origin) / safe;
    let near = min(a, b);
    let far = max(a, b);
    return vec2f(max(max(near.x, near.y), near.z), min(min(far.x, far.y), far.z));
}

fn sphere_hit(ro: vec3f, rd: vec3f, radius: f32) -> f32 {
    let b = dot(ro, rd);
    let h = b * b - dot(ro, ro) + radius * radius;
    if h < 0.0 { return 1e6; }
    let t = -b - sqrt(h);
    return select(1e6, t, t > 0.0);
}

// 有限圆柱木柴的侧面与平端面。尺寸使用世界坐标。
fn log_hit(ro: vec3f, rd: vec3f, axis: vec3f, half_length: f32, radius: f32) -> vec2f {
    let o = dot(ro, axis);
    let d = dot(rd, axis);
    let off = ro - o * axis;
    let direction = rd - d * axis;
    let a = dot(direction, direction);
    let b = dot(off, direction);
    let h = b * b - a * (dot(off, off) - radius * radius);
    var hit = vec2f(1e6, 0.0);
    if h >= 0.0 && a > 1e-6 {
        let t = (-b - sqrt(h)) / a;
        if t > 0.0 && abs(o + t * d) <= half_length {
            hit.x = t;
        }
    }
    if abs(d) > 1e-6 {
        let cap = select(half_length, -half_length, d > 0.0);
        let t = (cap - o) / d;
        let radial = off + direction * t;
        if t > 0.0 && t < hit.x && dot(radial, radial) <= radius * radius {
            hit = vec2f(t, sign(cap));
        }
    }
    return hit;
}

struct Solid {
    depth: f32,
    normal: vec3f,
    color: vec3f,
    is_prop: bool,
};

fn scene(origin: vec3f, ray: vec3f) -> Solid {
    let ground = select(1e6, -origin.y / min(ray.y, -1e-6), ray.y < -1e-6);
    let floor_point = origin + ray * ground;
    let soil = noise(floor_point * 5.0) * 0.48 + noise(floor_point * 21.0) * 0.22;
    var hit = Solid(ground, vec3f(0, 1, 0), vec3f(0.055, 0.047, 0.043) * (0.65 + soil), false);

    if sphere_hit(origin - vec3f(0, 0.2, 0), ray, 1.65) >= hit.depth {
        return hit;
    }
    for (var i = 0u; i < 8u; i++) {
        let angle = f32(i) * 0.785398 + 0.09;
        let center = vec3f(cos(angle) * 1.03, 0.11, sin(angle) * 1.03);
        let scale = vec3f(1.0, 1.48, 1.0);
        let o = (origin - center) * scale;
        let r = ray * scale;
        let depth = sphere_hit(o, normalize(r), 0.22 + 0.08 * hash(vec3f(f32(i)))) / length(r);
        if depth < hit.depth {
            let p = o + r * depth;
            let shade = 0.62 + 0.58 * noise(p * 24.0 + f32(i));
            hit = Solid(depth, normalize(p * scale), vec3f(0.095, 0.088, 0.078) * shade, true);
        }
    }
    for (var i = 0u; i < 5u; i++) {
        let angle = f32(i) * 1.27;
        let axis = normalize(vec3f(cos(angle), 0.09, sin(angle)));
        let center = vec3f(sin(angle) * 0.21, 0.1 + f32(i) * 0.044, cos(angle) * 0.21);
        let o = origin - center;
        let t = log_hit(o, ray, axis, 0.73, 0.091);
        if t.x < hit.depth {
            let p = o + ray * t.x;
            let radial = p - dot(p, axis) * axis;
            let bark = noise(radial * 50.0 + dot(p, axis) * 3.0);
            let grain = 0.6 + 0.4 * sin(length(radial) * 340.0);
            let side = vec3f(0.075, 0.026, 0.011) * (0.48 + bark);
            let end = vec3f(0.125, 0.06, 0.026) * grain;
            let cap = t.y != 0.0;
            hit = Solid(t.x, select(normalize(radial), axis * t.y, cap), select(side, end, cap), true);
        }
    }
    return hit;
}

@group(0) @binding(3) var blackbody_spectrum: texture_2d<f32>;

// 将对流热量映射到光谱色，并恢复相对于 1800 K 的辐亮度。
fn flame_color(heat: f32) -> vec3f {
    let kelvin = 800.0 + heat / (heat + 2.0) * (3200.0 - 800.0);
    let width = f32(textureDimensions(blackbody_spectrum).x);
    let normalized = clamp((kelvin - 500.0) / 9500.0, 0.0, 1.0);
    let u = (normalized * (width - 1.0) + 0.5) / width;
    let spectrum = textureSampleLevel(blackbody_spectrum, linear_sampler, vec2f(u, 0.5), 0.0);
    return spectrum.rgb * exp2(clamp(spectrum.a, -24.0, 10.0));
}

fn debug_source(values: vec3f, mode: u32) -> vec4f {
    switch mode {
        case 1u: { return vec4f(2.9, 0.83, 0.09, values.z * 5.0); }
        case 2u: { return vec4f(0.37, 1.15, 2.2, values.x * 13.0); }
        default: { return vec4f(2.7, 0.21, 0.66, values.y * 0.83); }
    }
}

fn display_transform(color: vec3f) -> vec3f {
    return clamp((color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14),
        vec3f(0.0), vec3f(1.0));
}

@fragment
fn preview(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let uv = pixel.xy / vec2f(f32(frame.reset.y), f32(frame.reset.z));
    let plane = (2.0 * uv - 1.0) * vec2f(frame.optics.x, -frame.optics.y);
    let origin = frame.eye.xyz;
    let ray = normalize(frame.forward.xyz + plane.x * frame.right.xyz + plane.y * frame.up.xyz);
    let solid = scene(origin, ray);
    let point = origin + ray * solid.depth;
    let to_light = vec3f(0.0, 0.72, 0.0) - point;
    let light = frame.optics.w * max(0.0, dot(solid.normal, normalize(to_light)))
        / (0.37 + dot(to_light, to_light));
    let sky = vec3f(0.015, 0.021, 0.034) * (1.0 + 1.2 * max(0.0, ray.y));
    let ground_color = solid.color * (vec3f(0.40, 0.48, 0.63) + vec3f(2.2, 0.79, 0.30) * light);
    let surface = mix(ground_color, sky, smoothstep(11.0, 45.0, solid.depth));
    var color = vec3f(0.0);
    var transmittance = 1.0;

    let bounds = box_interval(origin, ray);
    let start = max(0.0, bounds.x);
    let finish = min(solid.depth, bounds.y);
    if finish > start {
        let steps = u32(clamp(ceil((finish - start) / 0.071), 1.0, 92.0));
        let ds = (finish - start) / f32(steps);
        let jitter = 0.3 + 0.4 * hash(vec3f(floor(pixel.xy), 0.0));
        var p = origin + ray * (start + ds * jitter);
        for (var i = 0u; i < steps; i++) {
            let values = sample_field(p);
            p += ray * ds;
            if all(values <= vec3f(0.0005)) { continue; }
            let flame = clamp(values.z * 5.0, 0.0, 1.0);
            let smoke = values.x * 7.11;
            var extinction = smoke + flame;
            var emission = flame_color(values.y) * (0.9 * flame)
                + smoke * vec3f(0.048, 0.057, 0.070);
            if frame.optics.z > 0.0 {
                let debug = debug_source(values, u32(frame.optics.z));
                extinction = debug.w;
                emission = debug.rgb * extinction;
            }
            let tau = ds * extinction;
            let attenuation = exp(-tau);
            let integral = select((1.0 - attenuation) / max(extinction, 1e-6),
                ds * (1.0 - 0.5 * tau + tau * tau / 6.0), tau < 0.001);
            color += transmittance * emission * integral;
            transmittance *= attenuation;
            if transmittance < 0.008 { break; }
        }
    }
    let background = select(surface, sky, solid.depth >= 1e6);
    return vec4f(display_transform(color + background * transmittance), 1.0);
}
