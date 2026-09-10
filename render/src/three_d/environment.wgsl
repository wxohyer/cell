struct Environment {
    inverse: mat4x4<f32>,
    view_projection: mat4x4<f32>,
    grid: vec4<f32>,
    phase: vec4<f32>,
    axes: vec4<f32>,
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> env: Environment;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2. - 1., y * 2. - 1., 0., 1.);
}
struct Ray { near: vec3<f32>, far: vec3<f32> };
fn ray_at(position: vec4<f32>) -> Ray {
    let ndc = vec2<f32>(position.x / env.viewport.x * 2. - 1., 1. - position.y / env.viewport.y * 2.);
    let a = env.inverse * vec4<f32>(ndc, 0., 1.);
    // A finite interior sample also works for infinite-far perspective projections.
    // Stay inside far, but far enough from near that subtracting camera-relative positions
    // does not amplify f32 cancellation with the editor's small near/distance ratio.
    let b = env.inverse * vec4<f32>(ndc, 0.999, 1.);
    return Ray(a.xyz / a.w, b.xyz / b.w);
}
fn linear(c: vec3<f32>) -> vec3<f32> {
    return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045));
}
@fragment fn sky_fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let ray = ray_at(position);
    let height = normalize(ray.far - ray.near).y;
    let horizon = vec3<f32>(0.23, 0.29, 0.35);
    let top = vec3<f32>(0.105, 0.155, 0.22);
    let bottom = vec3<f32>(0.105, 0.135, 0.17);
    let sky = mix(horizon, top, smoothstep(0., 0.85, max(height, 0.)));
    return vec4<f32>(linear(mix(sky, bottom, smoothstep(0., 0.8, max(-height, 0.)))), 1.);
}
fn coordinates(p: vec3<f32>) -> vec3<f32> {
    // u, v, normal; XZ ground, XY front, ZY side.
    if env.grid.w < 0.5 { return p.xzy; }
    if env.grid.w < 1.5 { return p.xyz; }
    return p.zyx;
}
fn world(p: vec3<f32>) -> vec3<f32> {
    if env.grid.w < 0.5 { return p.xzy; }
    if env.grid.w < 1.5 { return p.xyz; }
    return p.zyx;
}
fn coverage(uv: vec2<f32>, footprint: vec2<f32>, step: f32, width: f32) -> f32 {
    let cell = (uv + env.phase.xy) / step;
    let pixels = abs(fract(cell - 0.5) - 0.5) * step / footprint;
    let line = 1. - smoothstep(width * 0.4, width * 1.1, min(pixels.x, pixels.y));
    let density = step / max(footprint.x, footprint.y);
    return line * smoothstep(2., 10., density);
}
struct GridOutput { @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 };
@fragment fn grid_fs(@builtin(position) position: vec4<f32>) -> GridOutput {
    let ray = ray_at(position);
    let near = coordinates(ray.near);
    let direction = coordinates(ray.far - ray.near);
    let denom = select(-1., 1., direction.z >= 0.) * max(abs(direction.z), 0.00001);
    let t = (env.phase.z - near.z) / denom;
    let p = near + t * direction;
    let clip = env.view_projection * vec4<f32>(world(p), 1.);
    let depth = clip.z / max(clip.w, 0.000001);
    // Derivatives run uniformly before rejection, including horizon fragments.
    let footprint = max(fwidth(p.xy), vec2<f32>(0.000001));
    let width = max((env.viewport.z + env.viewport.w) * 0.5, 0.5);
    let minor = coverage(p.xy, footprint, env.grid.x, width);
    let major = coverage(p.xy, footprint, env.grid.x * 10., width);
    let axis_distance = abs(p.xy - env.axes.xy) / footprint;
    let axis = vec2<f32>(1.) - smoothstep(vec2<f32>(width * 0.6), vec2<f32>(width * 1.4), axis_distance);
    let distance = length(ray.near - world(p));
    let fade = 1. - smoothstep(env.grid.y * 0.25, env.grid.y, distance);
    if env.grid.z < 0.5 || abs(direction.z) < 0.00001 || t < 0. || clip.w <= 0. || depth < 0. || depth > 1. {
        discard;
    }
    var alpha = max(minor * 0.42, major * 0.66);
    var color = mix(vec3<f32>(0.34, 0.39, 0.45), vec3<f32>(0.44, 0.49, 0.55), major);
    let red = vec3<f32>(0.896, 0.467, 0.502);
    let green = vec3<f32>(0.475, 0.78, 0.612);
    let blue = vec3<f32>(0.475, 0.655, 0.91);
    var u_color = red;
    var v_color = blue;
    if env.grid.w > 0.5 { v_color = green; }
    if env.grid.w > 1.5 { u_color = blue; }
    color = mix(color, v_color, axis.x * 0.85);
    color = mix(color, u_color, axis.y * 0.85);
    alpha = max(alpha, max(axis.x, axis.y) * 0.8) * fade;
    return GridOutput(vec4<f32>(linear(color) * alpha, alpha), depth);
}
