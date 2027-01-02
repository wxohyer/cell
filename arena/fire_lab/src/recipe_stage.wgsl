// 独立舞台保留各示例的主要道具，火焰和烟雾仍由三维稀疏求解器合成。
struct RecipeStageOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

fn recipe_box(
    hit: ptr<function, Solid>, ro: vec3f, rd: vec3f, center: vec3f,
    half: vec3f, color: vec3f,
) {
    let local = ro - center;
    let reciprocal = 1.0 / select(vec3f(1e-6), rd, abs(rd) > vec3f(1e-6));
    let lo = (-half - local) * reciprocal;
    let hi = (half - local) * reciprocal;
    let near = min(lo, hi);
    let far = max(lo, hi);
    let t = max(near.x, max(near.y, near.z));
    if t > 0.0 && t < (*hit).depth && t <= min(far.x, min(far.y, far.z)) {
        let p = local + t * rd;
        let n = select(vec3f(0), sign(p), abs(near - vec3f(t)) < vec3f(1e-5));
        let shade = 0.8 + 0.24 * noise(p * 19.0);
        *hit = Solid(t, normalize(n), color * shade, true);
    }
}

fn recipe_cylinder(
    hit: ptr<function, Solid>, ro: vec3f, rd: vec3f, center: vec3f,
    axis: vec3f, half_height: f32, radius: f32, color: vec3f,
) {
    let local = ro - center;
    let distance = log_hit(local, rd, axis, half_height, radius);
    if distance.x < (*hit).depth {
        let p = local + rd * distance.x;
        let radial = p - dot(p, axis) * axis;
        let n = select(normalize(radial), axis * distance.y, distance.y != 0.0);
        *hit = Solid(distance.x, n, color * (0.83 + 0.23 * noise(p * 22.0)), true);
    }
}

fn recipe_sphere(
    hit: ptr<function, Solid>, ro: vec3f, rd: vec3f, center: vec3f,
    radius: f32, color: vec3f,
) {
    if radius <= 0.0 { return; }
    let local = ro - center;
    let t = sphere_hit(local, rd, radius);
    if t < (*hit).depth {
        let p = local + t * rd;
        *hit = Solid(t, normalize(p), color * (0.82 + 0.25 * noise(p * 22.0)), true);
    }
}

fn recipe_props(recipe: u32, ro: vec3f, rd: vec3f, daytime: bool) -> Solid {
    let ground = select(1e6, -ro.y / min(rd.y, -1e-6), rd.y < -1e-6);
    let point = ro + rd * ground;
    let concrete = noise(point * 4.0) * 0.43 + noise(point * 30.0) * 0.20;
    let floor_color = select(vec3f(0.060, 0.051, 0.046), vec3f(0.17, 0.17, 0.18), daytime);
    var hit = Solid(ground, vec3f(0, 1, 0), floor_color * (0.72 + concrete), false);
    let support = vec3f(0.17, 0.20, 0.23);
    let pipe = vec3f(0.15, 0.19, 0.21);
    let y = vec3f(0, 1, 0);
    let p = vec3f(frame.eye.w, frame.up.w, frame.right.w);

    switch recipe {
        case 2u: {
            // 程序化 FIRE 笔划和发射表面使用相同的像素轮廓。
            if sphere_hit(ro - vec3f(0, 0.65, 0), rd, 2.1) < hit.depth {
                let strokes = array<u32, 20>(7,4,6,4,4, 7,2,2,2,7, 6,5,6,5,5, 7,4,6,4,7);
                for (var i = 0u; i < 20u; i++) {
                    for (var j = 0u; j < 3u; j++) {
                        if (strokes[i] & (1u << (2u - j))) != 0u {
                            let x = (f32(4u * (i / 5u) + j) - 7.0) * 0.255;
                            let h = (f32(4u - i % 5u) + 0.51) * 0.255;
                            recipe_box(&hit, ro, rd, vec3f(x, h, 0), vec3f(0.128, 0.128, 0.13), support);
                        }
                    }
                }
            }
        }
        case 3u: {
            let stone = vec3f(0.29, 0.24, 0.19);
            recipe_box(&hit, ro, rd, vec3f(0, 2.7, -1.55), vec3f(5.5, 2.7, 0.13), vec3f(0.19, 0.063, 0.045));
            recipe_box(&hit, ro, rd, vec3f(0, 0.11, -0.1), vec3f(1.8, 0.11, 1), stone);
            recipe_box(&hit, ro, rd, vec3f(-1.42, 1.27, -0.55), vec3f(0.26, 1.05, 0.55), stone);
            recipe_box(&hit, ro, rd, vec3f(1.42, 1.27, -0.55), vec3f(0.26, 1.05, 0.55), stone);
            recipe_box(&hit, ro, rd, vec3f(0, 2.47, -0.55), vec3f(1.75, 0.15, 0.75), stone * 1.2);
            for (var i = 0u; i < 4u; i++) {
                let angle = vec2f(f32(i) * 0.31 + 0.6, f32(i) * 0.68);
                recipe_cylinder(&hit, ro, rd, vec3f((f32(i) - 1.5) * 0.26, 0.43, -0.18),
                    normalize(vec3f(cos(angle.x), 0.03, sin(angle.y))), 0.57, 0.09, vec3f(0.11, 0.047, 0.018));
            }
        }
        case 4u: {
            recipe_box(&hit, ro, rd, vec3f(0, 0.125, 0), vec3f(1.2, 0.125, 1.2), support * 0.8);
            recipe_box(&hit, ro, rd, vec3f(0, 0.8, 0), vec3f(0.7, 0.60, 0.7), support);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 1.90, 0), y, 0.59, 0.32, pipe);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 2.48, 0), y, 0.045, 0.39, support * 1.4);
        }
        case 5u: {
            let stone = vec3f(0.15, 0.12, 0.23);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 0.09, 0), y, 0.09, 1.15, stone);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 0.45, 0), y, 0.28, 0.73, stone);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 0.78, 0), y, 0.06, 0.95, stone * 1.35);
            for (var i = 0u; i < 6u; i++) {
                let angle = f32(i) * 1.0472;
                recipe_sphere(&hit, ro, rd, vec3f(cos(angle) * 1.2, 0.22, sin(angle) * 1.2),
                    0.17, vec3f(0.25, 0.20, 0.34));
            }
        }
        case 6u: {
            recipe_cylinder(&hit, ro, rd, vec3f(0, 0.075, 0), y, 0.075, 1.25, support);
            recipe_cylinder(&hit, ro, rd, vec3f(0, 0.29, 0), y, 0.14, 0.15, pipe);
            for (var i = 0u; i < 2u; i++) {
                let x = select(-1.4, 1.4, i == 0u);
                recipe_box(&hit, ro, rd, vec3f(x, 0.35, 0), vec3f(0.04, 0.35, 0.04), support);
                recipe_box(&hit, ro, rd, vec3f(x, 0.72, 0), vec3f(0.07, 0.04, 0.07), vec3f(0.35, 0.21, 0.10));
            }
        }
        case 7u, 8u: {
            recipe_box(&hit, ro, rd, vec3f(-3.85, 0.08, 0), vec3f(0.47, 0.08, 0.47), support);
            recipe_cylinder(&hit, ro, rd, vec3f(-3.85, 0.54, 0), y, 0.42, 0.12, pipe);
            let yaw = select(0.0, sin(frame.simulation.x * 0.85) * 0.38, recipe == 8u);
            let axis = vec3f(cos(yaw), 0, -sin(yaw));
            recipe_cylinder(&hit, ro, rd, vec3f(-3.85, 1.05, 0), axis, 0.43, 0.17, support);
            if recipe == 7u {
                recipe_box(&hit, ro, rd, vec3f(3.6, 1.25, 0), vec3f(0.15, 1.25, 1.4), support * 1.4);
                recipe_sphere(&hit, ro, rd, p, frame.forward.w, vec3f(1.7, 0.32, 0.06));
            }
        }
        case 9u: {
            if sphere_hit(ro - vec3f(0, 0.2, 0), rd, 1.9) < hit.depth {
                for (var i = 0u; i < 15u; i++) {
                    let angle = f32(i) * 0.418879;
                    recipe_sphere(&hit, ro, rd, vec3f(cos(angle) * 1.55, 0.08, sin(angle) * 1.55),
                        0.23 + 0.06 * hash(vec3f(f32(i))), vec3f(0.18, 0.16, 0.13));
                }
            }
        }
        case 11u, 12u: {
            recipe_sphere(&hit, ro, rd, p, frame.forward.w, vec3f(0.8, 0.20, 0.055));
        }
        default: {}
    }
    return hit;
}

@fragment
fn opaque_recipe_stage(@builtin(position) pixel: vec4f) -> RecipeStageOutput {
    let uv = pixel.xy / vec2f(f32(frame.reset.y), f32(frame.reset.z));
    let plane = (2.0 * uv - 1.0) * vec2f(frame.optics.x, -frame.optics.y);
    let origin = frame.eye.xyz;
    let ray = normalize(frame.forward.xyz + plane.x * frame.right.xyz + plane.y * frame.up.xyz);
    let recipe = (frame.reset.w >> 1u) & 127u;
    let daytime = (frame.reset.w & 256u) != 0u;
    let solid = recipe_props(recipe, origin, ray, daytime);
    let distant = solid.depth >= 1e6;
    let point = origin + ray * solid.depth;
    let to_light = frame.stage_light.xyz - point;
    let glow = frame.stage_light.w * max(0.0, dot(solid.normal, normalize(to_light)))
        / (0.37 + dot(to_light, to_light));
    let sun = max(0.0, dot(solid.normal, normalize(vec3f(0.44, 1.0, 0.51))));
    let base = select(vec3f(0.40, 0.48, 0.63), vec3f(0.45, 0.49, 0.56) + sun * 0.48, daytime);
    let sky = select(vec3f(0.015, 0.021, 0.034), mix(vec3f(0.30, 0.42, 0.51),
        vec3f(0.075, 0.20, 0.42), clamp(max(0.0, ray.y), 0.0, 1.0)), daytime);
    let ground = solid.color * (base + vec3f(2.2, 0.79, 0.30) * glow);
    let surface = mix(ground, sky, smoothstep(14.0, 50.0, solid.depth));
    let depth = (100.0 / 99.95) * (1.0 - 0.05 / max(0.05, dot(ray, frame.forward.xyz) * solid.depth));
    let occludes = solid.is_prop || (frame.reset.w & 1u) == 0u;
    return RecipeStageOutput(vec4f(display_transform(select(surface, sky, distant)), 1.0),
        select(1.0, clamp(depth, 0.0, 1.0), occludes && !distant));
}
