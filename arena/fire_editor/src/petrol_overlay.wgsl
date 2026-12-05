struct OverlayVertex {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
};

const PETROL_IGNITION_CROWN = 3.255;
const PETROL_CHARGE_BLUE = vec3f(0.018, 0.13, 0.27);
const PETROL_BURN_GLOW = vec3f(0.30, 0.112, 0.028);

fn mounted_spark() -> bool {
    return length(frame.overlay.xyz - vec3f(0.0, 3.32, -0.02)) < 0.18;
}

@vertex
fn overlay_vertex(@builtin(vertex_index) index: u32) -> OverlayVertex {
    let corners = array<vec2f, 6>(vec2f(-1.,-1.), vec2f(1.,-1.), vec2f(-1.,1.),
        vec2f(-1.,1.), vec2f(1.,-1.), vec2f(1.,1.));
    let p = corners[index];
    var position = frame.overlay.xyz + frame.right.xyz * (p.x * 0.19)
        + frame.up.xyz * (p.y * 0.19) - frame.forward.xyz * 0.036;
    if frame.overlay.w > 1.0 || mounted_spark() {
        let top = PETROL_HEAD_CENTER.y + PETROL_HEAD_RADII.y;
        let crown = select(PETROL_IGNITION_CROWN, frame.overlay.x, frame.overlay.w > 1.0);
        let middle = 0.5 * (crown + top);
        position = vec3f(0.0, middle, -0.12) + frame.right.xyz * (p.x * 1.1)
            + frame.up.xyz * (p.y * (top - middle + 0.27));
    }
    return OverlayVertex(frame.projection * vec4f(position, 1.), p);
}

struct OverlayPixel {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

fn gas_quadratic(origin: vec3f, ray: vec3f) -> vec2f {
    let a = dot(ray, ray);
    let b = dot(origin, ray);
    let c = dot(origin, origin) - 1.0;
    if a < 0.00001 {
        return select(vec2f(1.0, -1.0), vec2f(-100.0, 100.0), c <= 0.0);
    }
    let d = b * b - a * c;
    if d <= 0.0 {
        return vec2f(1.0, -1.0);
    }
    let size = sqrt(d);
    return vec2f(-b - size, -b + size) / a;
}

fn gas_slab(origin: f32, ray: f32, low: f32, high: f32) -> vec2f {
    if abs(ray) < 0.0001 {
        return select(vec2f(1.0, -1.0), vec2f(-100.0, 100.0), origin >= low && origin <= high);
    }
    let a = (low - origin) / ray;
    let b = (high - origin) / ray;
    return vec2f(min(a, b), max(a, b));
}

fn gas_intersection(a: vec2f, b: vec2f) -> vec2f {
    return vec2f(max(a.x, b.x), min(a.y, b.y));
}

fn gas_depth(interval: vec2f, origin: vec3f, ray: vec3f, crown: f32, circulation: f32) -> f32 {
    let span = interval.y - interval.x;
    if span <= 0.0 {
        return 0.0;
    }
    var density = 0.0;
    // 同一团纹理在有效高度内被挤紧，避免混合气看起来是一整块纯色。
    for (var i = 0u; i < 4u; i++) {
        let p = origin + ray * (interval.x + span * (f32(i) + 0.5) * 0.25);
        let h = (p.y - crown) / max(0.1, 3.50 - crown);
        let eddy = sin(17.0 * p.x + 8.5 * h + circulation)
            * sin(15.0 * p.z - 9.0 * h + circulation * 0.64);
        let fine = sin(32.0 * p.x - 19.0 * p.z + 13.0 * h + circulation * 1.4);
        density += max(0.0, 0.45 + 0.26 * eddy + 0.09 * fine)
            * petrol_chamber_coverage(p, crown);
    }
    return density * span * 0.25;
}

fn chamber_fragment(direction: vec3f, crown: f32, color: vec3f, gain: f32) -> OverlayPixel {
    let eye = frame.eye.xyz;
    let clip = gas_intersection(vec2f(0.05, 250.0),
        gas_slab(eye.z, direction.z, -0.46, PETROL_SECTION - 0.009));
    let cylinder = gas_intersection(clip, gas_intersection(
        gas_quadratic(vec3f(eye.x / 0.314, 0.0, eye.z / 0.314),
            vec3f(direction.x / 0.314, 0.0, direction.z / 0.314)),
        gas_slab(eye.y, direction.y, crown + 0.009, PETROL_CYLINDER_ROOF)));
    let head = gas_intersection(clip, gas_quadratic(
        (eye - PETROL_HEAD_CENTER) / PETROL_HEAD_RADII, direction / PETROL_HEAD_RADII));
    let has_cylinder = cylinder.y > cylinder.x;
    let has_head = head.y > head.x;
    if !has_cylinder && !has_head {
        return OverlayPixel(vec4f(0.0), 1.0);
    }
    // 相交区只积分一次，剖面气体可以从上腔接到活塞上方。
    let time = frame.motion.x;
    let overlap = has_cylinder && has_head && min(cylinder.y, head.y) > max(cylinder.x, head.x);
    var optical = 0.0;
    if overlap {
        optical = gas_depth(vec2f(min(cylinder.x, head.x), max(cylinder.y, head.y)), eye, direction, crown, time * 4.1);
    } else {
        optical = gas_depth(cylinder, eye, direction, crown, time * 3.6)
            + gas_depth(head, eye, direction, crown, time * 5.1);
    }
    let distance = min(select(250.0, cylinder.x, has_cylinder), select(250.0, head.x, has_head));
    let hit = frame.projection * vec4f(eye + direction * distance, 1.0);
    let opacity = 1.0 - exp(-optical * gain);
    return OverlayPixel(vec4f(color * opacity, 0.0), clamp(hit.z / hit.w, 0.0, 1.0));
}

fn arc_distance(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let delta = b - a;
    return length(p - a - delta * clamp(dot(p - a, delta) / dot(delta, delta), 0., 1.));
}

fn spark_radiance(p: vec2f) -> vec3f {
    let bend = (1.0 - frame.overlay.w) * 0.14;
    let joint = vec2f(-0.055 + bend, -0.16);
    let arc = min(arc_distance(p, vec2f(0., 0.15), joint),
        min(arc_distance(p, joint, vec2f(0.14, -0.51)),
            arc_distance(p, joint, vec2f(-0.28, -0.32))));
    let core = exp(-850.0 * arc * arc) * 2.8;
    let halo = exp(-15.0 * dot(p, p)) * 1.15 + exp(-36.0 * arc * arc) * 0.72;
    let fade = frame.overlay.w * frame.overlay.w * (1.0 - smoothstep(0.66, 0.97, length(p)));
    return fade * (core * vec3f(0.72, 0.9, 1.0) + halo * vec3f(0.09, 0.34, 1.0));
}

@fragment
fn overlay_fragment(v: OverlayVertex) -> OverlayPixel {
    if frame.overlay.w <= 1.0 && !mounted_spark() {
        return OverlayPixel(vec4f(spark_radiance(v.local), 0.0), v.clip.z);
    }
    let ndc = 2.0 * v.clip.xy / vec2f(frame.control.yz) - 1.0;
    let ray = normalize(frame.forward.xyz + frame.right.xyz * ndc.x * frame.optics.x
        - frame.up.xyz * ndc.y * frame.optics.y);
    if frame.overlay.w > 1.0 {
        var color = PETROL_CHARGE_BLUE;
        var gain = 3.3 + 4.2 * frame.overlay.z;
        if frame.overlay.w == 3.0 {
            color = PETROL_BURN_GLOW;
            gain = 1.4;
        } else if frame.overlay.w == 4.0 {
            color = vec3f(0.13, 0.146, 0.165);
            gain = 3.3;
        }
        return chamber_fragment(ray, frame.overlay.x, color, gain * frame.overlay.y);
    }
    // 闪弧点亮的一瞬仍能看到被压紧的混合气，之后平滑交给燃烧表现。
    let heating = 1.0 - smoothstep(0.20, 1.0, frame.overlay.w);
    var gas = chamber_fragment(ray, PETROL_IGNITION_CROWN,
        mix(PETROL_CHARGE_BLUE, PETROL_BURN_GLOW, heating), mix(7.5, 1.4, heating));
    let spark_center = frame.overlay.xyz - frame.forward.xyz * 0.036;
    let distance = dot(spark_center - frame.eye.xyz, frame.forward.xyz) / dot(ray, frame.forward.xyz);
    let point = frame.eye.xyz + ray * distance;
    let delta = point - spark_center;
    let local = vec2f(dot(delta, frame.right.xyz), dot(delta, frame.up.xyz)) / 0.19;
    if length(local) < 0.97 {
        let hit = frame.projection * vec4f(point, 1.0);
        gas.color += vec4f(spark_radiance(local), 0.0);
        gas.depth = min(gas.depth, clamp(hit.z / hit.w, 0.0, 1.0));
    }
    return gas;
}
