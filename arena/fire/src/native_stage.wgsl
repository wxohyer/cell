// 原始模型先写入颜色和深度，体积烟火按深度裁剪。
struct PointLight {
    position_inverse_range_squared: vec4f,
    radiance: vec4f,
};

struct Frame {
    projection: mat4x4f,
    eye: vec4f,
    forward: vec4f,
    right: vec4f,
    up: vec4f,
    optics: vec4f,
    point_lights: array<PointLight, 4>,
    motion: vec4f,
    control: vec4u,
};

struct Surface {
    base_color: vec4f,
    emissive_cutoff: vec4f,
    properties: vec4f,
    uv_transform: vec4f,
    uv_rotation: vec4f,
    uv_sets: vec4u,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var sky_texture: texture_cube<f32>;
@group(0) @binding(2) var sky_sampler: sampler;

@group(1) @binding(0) var<uniform> surface: Surface;
@group(1) @binding(1) var map_sampler: sampler;
@group(1) @binding(2) var base_map: texture_2d<f32>;
@group(1) @binding(3) var normal_map: texture_2d<f32>;
@group(1) @binding(4) var rough_map: texture_2d<f32>;
@group(1) @binding(5) var ao_map: texture_2d<f32>;
@group(1) @binding(6) var emissive_map: texture_2d<f32>;

fn environment(direction: vec3f) -> vec3f {
    return textureSampleLevel(sky_texture, sky_sampler,
        vec3f(-direction.x, direction.yz), 0.0).rgb;
}

fn sky_radiance(direction: vec3f) -> vec3f {
    if (frame.control.w & 256u) == 0u {
        return vec3f(0.00605, 0.00913, 0.01444);
    }
    return environment(direction) * 0.45;
}

fn environment_diffuse(n: vec3f) -> vec3f {
    // 对原始日光立方图积分二阶球谐，并预卷积余弦核。
    return max(vec3f(0.0), vec3f(0.21130031, 0.34589290, 0.51763714)
        + vec3f(-0.02242125, -0.03199429, -0.04739316) * n.x
        + vec3f(0.03235680, 0.07198493, 0.15946419) * n.y
        + vec3f(0.02802608, 0.03999156, 0.05924221) * n.z
        + vec3f(-0.01632725, -0.02311268, -0.03626696) * (n.x * n.y)
        + vec3f(0.02040904, 0.02889051, 0.04533377) * (n.y * n.z)
        + vec3f(0.01583547, 0.02388910, 0.02688133) * (3.0 * n.z * n.z - 1.0)
        + vec3f(-0.02758887, -0.03884428, -0.04968076) * (n.x * n.z)
        + vec3f(0.04129939, 0.06292758, 0.06946505) * (n.x * n.x - n.y * n.y));
}

@vertex
fn sky_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let points = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
    return vec4f(points[index], 1., 1.);
}

@fragment
fn sky_fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let ndc = 2.0 * pixel.xy / vec2f(frame.control.yz) - 1.0;
    let ray = normalize(frame.forward.xyz
        + frame.right.xyz * ndc.x * frame.optics.x
        - frame.up.xyz * ndc.y * frame.optics.y);
    return vec4f(sky_radiance(ray), 1.);
}

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) uv2: vec2f,
    @location(4) world_x: vec4f,
    @location(5) world_y: vec4f,
    @location(6) world_z: vec4f,
    @location(7) world_t: vec4f,
    @location(8) normal_x: vec4f,
    @location(9) normal_y: vec4f,
    @location(10) normal_z: vec4f,
    @location(11) pivot: vec4f,
};

struct Interpolants {
    @builtin(position) clip: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) uv2: vec2f,
    @location(4) @interpolate(flat) flags: u32,
};

fn yaw(v: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    let s = sin(angle);
    return vec3f(c * v.x + s * v.z, v.y, c * v.z - s * v.x);
}

@vertex
fn mesh_vertex(v: Vertex) -> Interpolants {
    let world = mat4x4f(v.world_x, v.world_y, v.world_z, v.world_t);
    let normals = mat3x3f(v.normal_x.xyz, v.normal_y.xyz, v.normal_z.xyz);
    var position = (world * vec4f(v.position, 1.0)).xyz;
    var normal = normalize(normals * v.normal);
    let flags = u32(v.pivot.w);
    let pose = frame.motion.yzw;
    if flags == 2u {
        let angle = sin(frame.motion.x * 0.85) * 0.38;
        position = v.pivot.xyz + yaw(position - v.pivot.xyz, angle);
        normal = yaw(normal, angle);
    } else if flags == 3u {
        position = pose + (position - v.pivot.xyz) * max(0.001, frame.forward.w);
    } else if flags == 4u {
        position = pose + position - v.pivot.xyz;
    }
    var clip = frame.projection * vec4f(position, 1.);
    if flags == 4u && frame.forward.w == 0. {
        // 飞行段之外不绘制发光球，也不写入深度。
        clip = vec4f(2., 2., 2., 1.);
    }
    return Interpolants(clip, position, normal, v.uv, v.uv2, flags);
}

fn uv_for(v: Interpolants, uv_set: u32) -> vec2f {
    let uv = select(v.uv, v.uv2, uv_set == 1u) * surface.uv_transform.xy;
    let rotated = vec2f(
        dot(uv, vec2f(surface.uv_rotation.x, -surface.uv_rotation.y)),
        dot(uv, surface.uv_rotation.yx));
    return rotated + surface.uv_transform.zw;
}

fn normal_from_map(v: Interpolants, geometric: vec3f, uv: vec2f, sampled: vec3f) -> vec3f {
    // 从原始 UV 与世界坐标求切线基，保留模型的镜像 UV 方向。
    let p_x = dpdx(v.position);
    let p_y = dpdy(v.position);
    let uv_x = dpdx(uv);
    let uv_y = dpdy(uv);
    let perpendicular_y = cross(p_y, geometric);
    let perpendicular_x = cross(geometric, p_x);
    let tangent = perpendicular_y * uv_x.x + perpendicular_x * uv_y.x;
    let bitangent = perpendicular_y * uv_x.y + perpendicular_x * uv_y.y;
    let inverse_length = inverseSqrt(max(1e-15, max(dot(tangent, tangent), dot(bitangent, bitangent))));
    let tangent_normal = (sampled * 2.0 - 1.0) * vec3f(vec2f(surface.properties.z), 1.0);
    return normalize(mat3x3f(tangent * inverse_length, bitangent * inverse_length, geometric) * tangent_normal);
}

fn reflectance(n: vec3f, view: vec3f, light: vec3f, albedo: vec3f,
    metallic: f32, alpha: f32) -> vec3f {
    let h = normalize(view + light);
    let nl = max(0., dot(n, light));
    let nv = max(0.001, dot(n, view));
    let nh = max(0., dot(n, h));
    let vh = max(0., dot(view, h));
    let a2 = alpha * alpha;
    let d = (nh * a2 - nh) * nh + 1.;
    let distribution = a2 / (3.14159265 * d * d);
    let visibility = 0.5 / max(0.001,
        nl * sqrt(nv * nv * (1. - a2) + a2) + nv * sqrt(nl * nl * (1. - a2) + a2));
    let f0 = mix(vec3f(0.04), albedo, metallic);
    let edge = 1. - vh;
    let f = mix(f0, vec3f(1.), edge * edge * edge * edge * edge);
    return (albedo * ((1. - metallic) / 3.14159265) + f * (distribution * visibility)) * nl;
}

@fragment
fn mesh_fragment(v: Interpolants, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let base = textureSample(base_map, map_sampler, uv_for(v, surface.uv_sets.x)) * surface.base_color;
    let mr = textureSample(rough_map, map_sampler, uv_for(v, surface.uv_sets.z));
    let ao = textureSample(ao_map, map_sampler, uv_for(v, surface.uv_sets.w)).r;
    let normal_uv = uv_for(v, surface.uv_sets.y);
    let normal = textureSample(normal_map, map_sampler, normal_uv).rgb;
    let n = normal_from_map(v, normalize(select(-v.normal, v.normal, front)), normal_uv, normal);
    let emission = textureSample(emissive_map, map_sampler, uv_for(v, surface.uv_sets.x)).rgb;
    if base.a < surface.emissive_cutoff.w { discard; }
    let roughness = max(0.07, mr.g * surface.properties.x);
    let metallic = mr.b * surface.properties.y;
    let alpha = roughness * roughness;
    let view = normalize(frame.eye.xyz - v.position);
    let daylight = (frame.control.w & 256u) != 0u;
    let diffuse = base.rgb * (1. - metallic);
    var color = vec3f(0.0);
    if daylight {
        let sun = vec3f(0.39036, 0.78072, 0.48795);
        let fill = normalize(vec3f(4.0, 7.0, 6.0));
        let fill_color = vec3f(0.55834, 0.66539, 0.79130);
        let hemi = mix(vec3f(0.03190, 0.03071, 0.04374), fill_color, 0.5 + 0.5 * n.y);
        color = diffuse * (environment_diffuse(n) + hemi * (0.7 / 3.14159265));
        color *= mix(1.0, ao, surface.properties.w);
        color += reflectance(n, view, sun, base.rgb, metallic, alpha) * 3.0;
        color += fill_color * reflectance(n, view, fill, base.rgb, metallic, alpha) * 1.5;
        let reflected = mix(environment(reflect(-view, n)), environment_diffuse(n), roughness);
        color += reflected * mix(vec3f(0.04), base.rgb, metallic) * (1.0 - roughness * 0.4);
    }
    for (var i = 0u; i < frame.control.x; i++) {
        let point = frame.point_lights[i];
        let delta = point.position_inverse_range_squared.xyz - v.position;
        let radius_squared = dot(delta, delta);
        let k = radius_squared * point.position_inverse_range_squared.w;
        // 与网页点光源相同，平方反比衰减乘上截止距离的平滑窗。
        let cutoff = clamp(1.0 - k * k, 0.0, 1.0);
        let attenuation = cutoff * cutoff / max(radius_squared, 0.01);
        let light = delta * inverseSqrt(max(radius_squared, 1e-12));
        color += reflectance(n, view, light, base.rgb, metallic, alpha)
            * point.radiance.rgb * attenuation;
    }
    color += mix(vec3f(1.), emission, surface.uv_rotation.z) * surface.emissive_cutoff.rgb;
    if v.flags == 1u {
        let sky = sky_radiance(-view);
        color = mix(color, sky, smoothstep(50., 70., distance(frame.eye.xyz, v.position)));
    }
    return vec4f(color, 1.);
}
