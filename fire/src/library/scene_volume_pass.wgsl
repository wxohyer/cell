// 原着色器函数以独立的 wgpu 管线绘制预乘辐亮度，并读取场景深度。
struct SceneVolumeFrame {
    inverse_view_projection: mat4x4f,
    optical: vec4f,
    light: vec4f,
    smoke: vec4f,
    fire: vec4f,
    grid: vec4f,
    scene_light: vec4f,
    ambient_light: vec4f,
    sampling: vec4f,
    material_params: vec4f,
    viewport: vec4f,
    display: vec4f,
    divisors: vec4f,
    tint: vec4f,
};

@group(0) @binding(0) var<uniform> frame: SceneVolumeFrame;
@group(0) @binding(1) var fields: texture_3d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var incident: texture_3d<f32>;
@group(0) @binding(4) var occupancy: texture_3d<f32>;
@group(0) @binding(5) var spectrum: texture_2d<f32>;
@group(0) @binding(6) var slices: texture_3d<f32>;
@group(0) @binding(7) var pages: texture_2d<f32>;
@group(0) @binding(8) var boxes: texture_2d<f32>;
@group(0) @binding(9) var smoke_field: texture_3d<f32>;
@group(0) @binding(10) var velocity_field: texture_3d<f32>;
@group(0) @binding(11) var solver_field: texture_3d<f32>;
@group(0) @binding(12) var opaque_depth: texture_depth_2d;

@vertex
fn volume_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// 一条边同时贴近两个面。三个距离中的第二小值能排除面的内部。
fn brick_edge(point: vec3f, cell: vec3f, width: f32) -> bool {
    let local = clamp(point - cell, vec3f(0.0), vec3f(1.0));
    let d = min(local, 1.0 - local);
    let second = max(min(d.x, d.y), min(max(d.x, d.y), d.z));
    return second <= width;
}

// 逐砖块跨越网格，仅为已分配页画边线，并在不透明深度处截断。
fn brick_overlay(uv: vec2f, depth: f32) -> vec4f {
    let size = frame.grid.x * exp2(frame.grid.y);
    let ray = fireProRay(frame.inverse_view_projection, uv);
    let span = fireProSpan(ray, boxes, u32(frame.grid.z), size);
    if span.x >= span.y {
        return vec4f(0.0);
    }
    let end = fireProSceneDistance(frame.inverse_view_projection, uv, ray, span.y, depth);
    let safe = abs(ray.direction) > vec3f(0.000001);
    let direction = select(vec3f(1.0), ray.direction, safe);
    let exit_side = select(vec3f(0.0), vec3f(1.0), ray.direction > vec3f(0.0));
    let epsilon = size * 0.0001;
    var voxels = frame.divisors.w > 0.5;
    var grid_color = vec4f(0.0);
    var t = span.x;
    var cursor = FireProCursor(FireProBox(vec3i(0), 0, vec3i(0)), t);
    for (var i = 0u; i < 512u && t < end; i++) {
        if t >= cursor.exit {
            if !fireProEnter(&cursor, &t, ray, boxes, frame.grid) || t >= end {
                break;
            }
        }
        let p = (ray.origin + ray.direction * t) / size;
        let cell = floor(p + ray.direction * 0.0001);
        let side_distance = select(vec3f(1e20), (cell + exit_side - p) * size / direction, safe);
        let next = t + max(epsilon, min3(side_distance));
        if fireProPage(pages, cursor.box, vec3i(cell)) >= 0 {
            if voxels {
                // 仅在第一层分配页上画体素边线。入射面有一维恰好落在整数坐标上，
                // 另两维到最近整数的距离决定线宽。细到无法分辨时淡出。
                let q = (p - cell) * exp2(frame.grid.y);
                let d = abs(q - round(q));
                let edge = max(min(d.x, d.y), min(max(d.x, d.y), d.z));
                let neighbor = fireProRay(frame.inverse_view_projection, uv + vec2f(0.0, 1.0 / frame.viewport.y));
                let footprint = neighbor.origin - ray.origin + (neighbor.direction - ray.direction) * t;
                let pixel = max(0.001, length(footprint) / frame.grid.x);
                let alpha = 0.55 * (1.0 - smoothstep(0.15, 0.5, pixel))
                    * (1.0 - smoothstep(0.2 * pixel, 1.1 * pixel, edge));
                grid_color = vec4f(0.13, 0.65, 0.92, 1.0) * alpha;
                if frame.divisors.z < 0.5 {
                    return grid_color;
                }
                voxels = false;
            }
            let width = clamp(t / (size * frame.viewport.y), 0.006, 0.1);
            if brick_edge(p, cell, width) ||
                (next <= end && brick_edge(p + ray.direction * ((next - t) / size), cell, width)) {
                return vec4f(vec3f(0.19, 0.58, 0.51) * 0.6, 0.6);
            }
        }
        t = min(next, cursor.exit);
    }
    return grid_color;
}

@fragment
fn volume_fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let uv = pixel.xy / frame.viewport.xy;
    let depth = textureLoad(opaque_depth, vec2i(pixel.xy), 0);
    let integrated = fireProSceneVolume(
        fields, smoke_field, frame.divisors.x, frame.divisors.y, pages, boxes, frame.grid,
        frame.sampling.z, velocity_field, solver_field, linear_sampler, incident, occupancy,
        spectrum, slices, frame.display.w, frame.inverse_view_projection, frame.optical,
        frame.light, frame.smoke, frame.fire, frame.sampling.w, frame.sampling.xy,
        frame.viewport.xy, depth, uv, frame.scene_light, frame.ambient_light,
        frame.material_params, frame.display.x,
        frame.display.yz,
    );
    let color = vec4f(integrated.rgb * frame.tint.rgb, integrated.a) * frame.tint.a;
    if frame.divisors.z > 0.5 || frame.divisors.w > 0.5 {
        let overlay = brick_overlay(uv, depth);
        return overlay + color * (1.0 - overlay.a);
    }
    return color;
}
