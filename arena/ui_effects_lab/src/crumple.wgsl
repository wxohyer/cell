// 揉纸删除：原样移植草稿 paper-crumple-webgpu.html 的算法。
// compute 布料（Verlet 积分 + 12 邻居约束 + 空间哈希自碰撞）与绘制
// （绕 z/y 旋转、透视缩放、导数法线明暗、背面纸色）均与 demo 一致；
// 仅卡面纹理由 demo 的 canvas 贴图改为等价程序化绘制 / 拖放图片采样，
// 另加合成 pass 复刻 demo 的 CSS drop-shadow。

struct U {
    nx: f32, ny: f32, dt: f32, damp: f32,
    stretch: f32, shear: f32, bend: f32, radius: f32,
    pull: f32, amp: f32, freq: f32, seed: f32,
    twist: f32, k: f32, sx: f32, sy: f32,
    th: f32, fric: f32, coll: f32, pad: f32,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> src: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> dst: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> prev: array<vec4f>;
// head 与 chain 合并为单个 hash buffer：[0, 65536) 桶头、[65536, ..) 链。
// 宿主 device 默认 max_storage_buffers_per_shader_stage = 4，demo 原布局
// src/dst/prev/head/chain 共 5 个在 macOS 本机超限崩溃；合并后 4 个，
// 算法与遍历顺序不变（chain 槽位无竞争，原子读写等价于普通读写）。
@group(0) @binding(4) var<storage, read_write> hash: array<atomic<i32>>;

fn bucket(c: vec3i) -> u32 {
    let q = bitcast<vec3u>(c) * vec3u(73856093u, 19349663u, 83492791u);
    return (q.x ^ q.y ^ q.z) & 65535u;
}

@compute @workgroup_size(64)
fn insert(@builtin(global_invocation_id) g: vec3u) {
    if (g.x >= u32(u.nx) * u32(u.ny)) { return; }
    atomicStore(&hash[65536u + g.x],
                atomicExchange(&hash[bucket(vec3i(floor(src[g.x].xyz / u.th)))], i32(g.x) + 1));
}

fn h(p: vec2f) -> f32 { return fract(sin(dot(p, vec2f(127.1, 311.7)) + u.seed) * 43758.5453); }
fn vn(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(h(i), h(i + vec2f(1.0, 0.0)), s.x),
               mix(h(i + vec2f(0.0, 1.0)), h(i + vec2f(1.0, 1.0)), s.x), s.y) * 2.0 - 1.0;
}

@compute @workgroup_size(64)
fn integrate(@builtin(global_invocation_id) g: vec3u) {
    let i = g.x;
    let nx = u32(u.nx);
    if (i >= nx * u32(u.ny)) { return; }
    let p = src[i].xyz;
    let v = (p - prev[i].xyz) * u.damp;
    let q = vec2f(f32(i % nx) * u.sx, f32(i / nx) * u.sy) * u.freq;
    let active_ = step(0.001, u.k) * (1.0 - 0.7 * u.k);
    var a = vec3f(vn(q + 17.0) * 0.35, vn(q + 41.0) * 0.35,
                  vn(q) + 0.5 * vn(q * 2.3 + 5.0)) * u.amp * active_;
    a += vec3f(-p.y, p.x, 0.0) * u.twist * active_;
    prev[i] = vec4f(p, 1.0);
    dst[i] = vec4f(p + v + a * u.dt * u.dt, 1.0);
}

var<private> O = array<vec2i, 12>(
    vec2i(1, 0), vec2i(-1, 0), vec2i(0, 1), vec2i(0, -1),
    vec2i(1, 1), vec2i(-1, -1), vec2i(1, -1), vec2i(-1, 1),
    vec2i(2, 0), vec2i(-2, 0), vec2i(0, 2), vec2i(0, -2));

@compute @workgroup_size(64)
fn solve(@builtin(global_invocation_id) g: vec3u) {
    let i = i32(g.x);
    let nx = i32(u.nx);
    let ny = i32(u.ny);
    if (i >= nx * ny) { return; }
    var p = src[i].xyz;
    let c = vec2i(i % nx, i / nx);
    var sum = vec3f(0.0);
    for (var n = 0; n < 12; n++) {
        let t = c + O[n];
        if (t.x < 0 || t.y < 0 || t.x >= nx || t.y >= ny) { continue; }
        let d = src[t.y * nx + t.x].xyz - p;
        let len = max(length(d), 1e-6);
        let rest = length(vec2f(O[n]) * vec2f(u.sx, u.sy));
        var s = u.stretch;
        if (n >= 4) { s = u.shear; }
        if (n >= 8) { s = u.bend; }
        sum += d * (1.0 - rest / len) * 0.5 * s;
    }
    p += sum * 0.25;
    let r = length(p);
    if (u.k > 0.0 && r > u.radius) {
        p -= p / r * min((r - u.radius) * u.pull, u.th * 0.06);
    }
    if (u.coll > 0.0) {
        let me = src[i].xyz;
        let old = prev[i].xyz;
        let c0 = vec3i(floor(me / u.th));
        var psh = vec3f(0.0);
        var cnt = 0.0;
        for (var x = -1; x <= 1; x++) {
            for (var y = -1; y <= 1; y++) {
                for (var z = -1; z <= 1; z++) {
                    var j = atomicLoad(&hash[bucket(c0 + vec3i(x, y, z))]) - 1;
                    for (var m = 0; j >= 0 && m < 32; m++) {
                        let o = c - vec2i(j % nx, j / nx);
                        if (max(abs(o.x), abs(o.y)) > 2) {
                            let q = src[j].xyz;
                            let d = me - q;
                            let len = length(d);
                            if (len < u.th && len > 1e-6) {
                                psh += d / len * (u.th - len) * 0.5
                                     + (q - prev[j].xyz - (me - old)) * u.fric;
                                cnt += 1.0;
                            }
                        }
                        j = atomicLoad(&hash[65536u + u32(j)]) - 1;
                    }
                }
            }
        }
        p += psh / max(cnt * 0.5, 1.0);
        let mv = p - old;
        let l = length(mv);
        if (l > u.th * 0.5) { p = old + mv * (u.th * 0.5 / l); }
    }
    dst[i] = vec4f(p, 1.0);
}

// ---------- 绘制（demo DRAW 原样，纹理改为程序化卡面 / 拖放图片） ----------
struct R {
    org: vec2f, res: vec2f,
    size: f32, scale: f32, rot: f32, art: f32,
    nx: f32, ny: f32, image_aspect: f32, dissolve: f32, // 消解阶段 0..1（仅揉团消解）
    normal_smooth: f32, // 法线柔和 0=逐面硬法线 1=插值平滑法线
    normal_radius: f32, // 法线采样半径（格）
    light_wrap: f32,    // 光照包裹：光绕到背光面，阴影更软
    ember: f32,         // 余烬强度（揉团消解）
}
@group(0) @binding(0) var<uniform> ru: R;
@group(0) @binding(1) var<storage, read> pos: array<vec4f>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var tex: texture_2d<f32>;

// demo art(false)：日落渐变 + 太阳 + 四层山脊（360x500 canvas 坐标归一化）
fn art_sunset(uv: vec2f) -> vec3f {
    var col = mix(vec3f(0.239, 0.169, 0.271), vec3f(0.898, 0.604, 0.384),
                  smoothstep(0.0, 0.5, uv.y));
    col = mix(col, vec3f(0.420, 0.247, 0.314), smoothstep(0.5, 1.0, uv.y));
    let sun = vec2f(235.0 / 360.0, 215.0 / 500.0);
    let sd = length((uv - sun) * vec2f(360.0, 500.0));
    col = mix(col, vec3f(1.0, 0.890, 0.690), smoothstep(25.0, 23.0, sd));
    let ridges = array<vec3f, 4>(
        vec3f(0.663, 0.392, 0.416), vec3f(0.455, 0.267, 0.337),
        vec3f(0.294, 0.176, 0.259), vec3f(0.129, 0.086, 0.122));
    for (var i = 0; i < 4; i++) {
        let fi = f32(i);
        var ridge = 280.0 + fi * 55.0
            + sin(uv.x * 360.0 * 0.025 + fi * 2.0) * 28.0
            + sin(uv.x * 360.0 * 0.07 + fi) * 10.0;
        ridge /= 500.0;
        col = mix(col, ridges[i], smoothstep(ridge - 0.003, ridge + 0.003, uv.y));
    }
    return col;
}

// demo art(true)：文档卡面（标题 + 文本行条纹）
fn art_doc(uv: vec2f) -> vec3f {
    let px = uv * vec2f(360.0, 500.0);
    var col = vec3f(0.984, 0.980, 0.969);
    // 标题 "Riya Kapoor" 以深色条代字形（位置/尺寸同 canvas 排版）
    if (px.x > 28.0 && px.x < 205.0 && px.y > 30.0 && px.y < 58.0) {
        col = vec3f(0.133);
    }
    for (var i = 0; i < 22; i++) {
        let y = 86.0 + f32(i) * 18.0;
        if (y >= 470.0) { break; }
        if (i % 6 == 0) {
            if (px.x > 28.0 && px.x < 138.0 && px.y > y && px.y < y + 9.0) {
                col = vec3f(0.2);
            }
        } else {
            let w = 190.0 + f32((i * 67) % 110);
            if (px.x > 28.0 && px.x < 28.0 + w && px.y > y && px.y < y + 5.0) {
                col = vec3f(0.667);
            }
        }
    }
    return col;
}

fn art_color(uv: vec2f) -> vec3f {
    if (ru.art > 1.5) {
        // 拖放图片 cover 裁切到卡面宽高比 1.44:2
        let card_aspect = 0.72;
        var t = uv;
        if (ru.image_aspect > card_aspect) {
            t.x = 0.5 + (uv.x - 0.5) * (card_aspect / ru.image_aspect);
        } else {
            t.y = 0.5 + (uv.y - 0.5) * (ru.image_aspect / card_aspect);
        }
        return textureSample(tex, smp, t).rgb;
    }
    if (ru.art > 0.5) { return art_doc(uv); }
    return art_sunset(uv);
}

struct V {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f,
    @location(1) w: vec3f,
    @location(2) n: vec3f, // 顶点平滑法线（邻居中心差分，插值后与面法线混合）
}

fn rotate(q0: vec3f) -> vec3f {
    var q = q0;
    let c = cos(ru.rot);
    let s = sin(ru.rot);
    q = vec3f(c * q.x - s * q.y, s * q.x + c * q.y, q.z);
    let cb = cos(ru.rot * 0.7);
    let sb = sin(ru.rot * 0.7);
    return vec3f(cb * q.x + sb * q.z, q.y, cb * q.z - sb * q.x);
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    let q = rotate(pos[i].xyz);
    let px = ru.org + vec2f(q.x, -q.y) * ru.size * ru.scale * (1.0 + q.z * 0.12);
    let nx = i32(ru.nx);
    let ny = i32(ru.ny);
    let cx = i32(i) % nx;
    let cy = i32(i) / nx;
    // 法线采样半径：取相隔 r 格的邻居做中心差分，r 越大明暗过渡越宽越柔，
    // 折痕处的逐面硬边被摊到数格宽的渐变里，不再锐利
    let r = max(i32(ru.normal_radius + 0.5), 1);
    let xl = pos[u32(cy * nx + max(cx - r, 0))].xyz;
    let xr = pos[u32(cy * nx + min(cx + r, nx - 1))].xyz;
    let yu = pos[u32(max(cy - r, 0) * nx + cx)].xyz;
    let yd = pos[u32(min(cy + r, ny - 1) * nx + cx)].xyz;
    // 网格 y 向下、卡面法线朝 +z：cross(下-上, 右-左) 朝外
    var n = cross(yd - yu, xr - xl);
    let nl = length(n);
    n = select(vec3f(0.0, 0.0, 1.0), n / max(nl, 1e-6), nl > 1e-6);
    var o: V;
    o.p = vec4f(px.x / ru.res.x * 2.0 - 1.0, 1.0 - px.y / ru.res.y * 2.0, 0.5 - q.z * 0.2, 1.0);
    o.uv = vec2f(f32(cx) / (ru.nx - 1.0), f32(cy) / (ru.ny - 1.0));
    o.w = q;
    o.n = rotate(n);
    return o;
}

// 消解阈值场：与 shader.wgsl dissolve_field(e==9) 同公式同 hash，
// 纸团表面啃食前沿与颗粒出生时刻严格衔接。
fn dhash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}
fn dnoise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(dhash(i), dhash(i + vec2f(1.0, 0.0)), u.x),
               mix(dhash(i + vec2f(0.0, 1.0)), dhash(i + vec2f(1.0, 1.0)), u.x), u.y);
}
fn dfbm(p: vec2f) -> f32 {
    return dnoise(p) * 0.55 + dnoise(p * 2.13 + 7.0) * 0.28 + dnoise(p * 4.41 + 13.0) * 0.17;
}
fn dissolve_field(uv: vec2f) -> f32 {
    let raw = dfbm(uv * 6.0) * 0.55 + dfbm(uv * 13.0 + 31.0) * 0.45;
    return clamp((raw - 0.5) * 1.9 + 0.5, 0.0, 1.0);
}

@fragment
fn fs(v: V, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    // 逐面导数法线（硬边网格痕迹来源）与插值顶点法线按「法线柔和」混合
    var flat_n = normalize(cross(dpdx(v.w), dpdy(v.w)));
    if (flat_n.z < 0.0) { flat_n = -flat_n; }
    var smooth_n = normalize(v.n);
    if (dot(smooth_n, flat_n) < 0.0) { smooth_n = -smooth_n; }
    let n = normalize(mix(flat_n, smooth_n, clamp(ru.normal_smooth, 0.0, 1.0)));
    let t = art_color(v.uv);
    var col = select(mix(vec3f(0.93), t, 0.08), t, front);
    // 光照包裹（wrap lighting）：dot 经 (x+wrap)/(1+wrap) 软化，
    // 明暗交界不再是锐利折线，背光面也有柔和过渡
    let wrap = clamp(ru.light_wrap, 0.0, 1.0);
    let ndl = clamp((dot(n, normalize(vec3f(-0.5, 0.6, 0.7))) + wrap) / (1.0 + wrap), 0.0, 1.0);
    let l = 0.58 + 0.62 * pow(ndl, 1.25);
    col *= l;
    var alpha = 1.0;
    if (ru.dissolve > 0.0) {
        let field = dissolve_field(v.uv);
        let front_d = ru.dissolve * 1.15 - 0.05;
        if (field < front_d) { discard; }
        // 余烬前沿：啃食边缘烧亮
        let ember = exp(-abs(field - front_d) * 34.0);
        col += vec3f(1.0, 0.45, 0.12) * ember * 1.1 * ru.ember; // 余烬强度
        alpha = 1.0 - smoothstep(0.86, 1.0, ru.dissolve);
    }
    return vec4f(col, alpha);
}

// ---------- 合成：MSAA 离屏 -> 舞台，复刻 CSS drop-shadow(8px 16px 12px #0004) ----------
@group(0) @binding(0) var<uniform> cu: R;
@group(0) @binding(1) var ctex: texture_2d<f32>;
@group(0) @binding(2) var csmp: sampler;

struct COut {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_composite(@builtin(vertex_index) vi: u32) -> COut {
    var corners = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let c = corners[vi];
    var o: COut;
    o.p = vec4f(c, 0.0, 1.0);
    o.uv = vec2f(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    return o;
}

@fragment
fn fs_composite(in: COut) -> @location(0) vec4f {
    let main = textureSample(ctex, csmp, in.uv);
    // 阴影：alpha 在偏移 (8,16) 逻辑像素处多 tap 模糊采样
    let off = vec2f(8.0, 16.0) / cu.res;
    let blur = 12.0 / cu.res;
    var sa = textureSample(ctex, csmp, in.uv - off).a * 0.25;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7853982;
        let d = vec2f(cos(a), sin(a)) * blur;
        sa += textureSample(ctex, csmp, in.uv - off + d).a * 0.09375;
    }
    sa *= 0.25 * (1.0 - cu.dissolve * 0.9); // #0004；消解时阴影同步消失
    let alpha = main.a + sa * (1.0 - main.a);
    if (alpha <= 0.001) { discard; }
    let rgb = main.rgb * main.a / alpha;
    return vec4f(rgb, alpha);
}
