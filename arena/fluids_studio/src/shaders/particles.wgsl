// 粒子球体 Impostor 调试渲染器（支持按速度或材质着色）。

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    eye: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    viewport: vec4<f32>,
};

struct ParticleRenderParams {
    radius: f32,
    start_index: u32,
    color_mode: u32, // 0=base color + speed tint, 1=velocity heatmap
    _pad: u32,
    base_color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<uniform> params: ParticleRenderParams;
@group(0) @binding(2) var<storage, read> positions: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> velocities: array<vec4<f32>>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) world_center: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let uv = quad[vid];
    let idx = params.start_index + iid;
    let center = positions[idx].xyz;
    let vel = velocities[idx].xyz;
    let speed = length(vel);

    let r = params.radius;
    let world_pos = center + (cam.right.xyz * uv.x + cam.up.xyz * uv.y) * r;

    var col = params.base_color.rgb;
    if (params.color_mode == 0u) {
        let foam = clamp(speed * 0.22, 0.0, 1.0);
        col = mix(col, vec3<f32>(0.88, 0.96, 1.0), foam * 0.55);
    } else {
        let t = clamp(speed * 0.35, 0.0, 1.0);
        col = mix(vec3<f32>(0.12, 0.42, 0.85), vec3<f32>(0.98, 0.42, 0.18), t);
    }

    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(world_pos, 1.0);
    out.local_uv = uv;
    out.world_center = center;
    out.color = col;
    return out;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VsOut) -> FsOut {
    let r2 = dot(in.local_uv, in.local_uv);
    if (r2 > 1.0) {
        discard;
    }
    let nz = sqrt(1.0 - r2);
    let n_world = normalize(
        cam.right.xyz * in.local_uv.x
        + cam.up.xyz * in.local_uv.y
        - cam.forward.xyz * nz
    );
    let hit_world = in.world_center + n_world * params.radius;
    let clip = cam.view_proj * vec4<f32>(hit_world, 1.0);
    let ndc_z = clamp(clip.z / max(clip.w, 1e-6), 0.0, 1.0);

    let light_dir = normalize(vec3<f32>(0.45, 0.82, 0.35));
    let view_dir = normalize(cam.eye.xyz - hit_world);
    let ndl = max(dot(n_world, light_dir), 0.0);
    let half_v = normalize(light_dir + view_dir);
    let spec = pow(max(dot(n_world, half_v), 0.0), 48.0) * 0.42;
    let fresnel = pow(1.0 - max(dot(n_world, view_dir), 0.0), 3.0) * 0.18;
    let ambient = 0.28 + 0.18 * (n_world.y * 0.5 + 0.5);
    let shaded = in.color * (ambient + ndl * 0.78) + vec3<f32>(spec + fresnel);

    var out: FsOut;
    out.color = vec4<f32>(shaded, 1.0);
    out.depth = ndc_z;
    return out;
}
