// UI 特效实验室：一个渲染核。
// 坐标系：像素，左上原点。卡片网格 160x120，形变全是解析场（无布料模拟）。
// 果冻锐角修法：权重 = 圆角矩形 SDF 距离（等值线与轮廓平行、梯度连续）
// + 五次 smootherstep(C2) + 沿 SDF 法线位移 + fwidth 解析 AA。

struct Uniforms {
    a: vec4f, // resolution.xy, time, effect
    b: vec4f, // card_center.xy, card_size.xy
    c: vec4f, // vel.xy, amp, phase
    d: vec4f, // progress, dark, art, selected_param
    e: vec4f, // grab_uv.xy, canvas_offset.xy
    f: vec4f, // trash.xy, param0, param1
    g: vec4f, // param2, param3, param_count, mouse_down
    h: vec4f, // image_aspect, dissolve_phase（揉团消解）, reserved
    p: vec4f, // param4..7
    q: vec4f, // param8..11
    r: vec4f, // param12..15
}
@group(0) @binding(0) var<uniform> U: Uniforms;
@group(0) @binding(1) var card_image: texture_2d<f32>;
@group(0) @binding(2) var card_sampler: sampler;

fn res() -> vec2f { return U.a.xy; }
fn effect() -> i32 { return i32(U.a.w + 0.5); }
fn to_ndc(p: vec2f) -> vec4f {
    let r = res();
    return vec4f(2.0 * p.x / r.x - 1.0, 1.0 - 2.0 * p.y / r.y, 0.0, 1.0);
}
fn hash1(n: f32) -> f32 { return fract(sin(n * 127.1) * 43758.5453); }
fn hash2(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}
fn vnoise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(i), hash2(i + vec2f(1.0, 0.0)), u.x),
               mix(hash2(i + vec2f(0.0, 1.0)), hash2(i + vec2f(1.0, 1.0)), u.x), u.y);
}
fn fbm(p: vec2f) -> f32 {
    return vnoise(p) * 0.55 + vnoise(p * 2.13 + 7.0) * 0.28 + vnoise(p * 4.41 + 13.0) * 0.17;
}
fn smootherstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}
fn sd_round_box(p: vec2f, half: vec2f, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
fn sd_seg(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}
fn aa(d: f32) -> f32 {
    let w = max(fwidth(d), 0.75);
    return clamp(0.5 - d / w, 0.0, 1.0);
}

// ---------- 卡面美术：程序化日落 / UI 卡片，可切换 ----------
fn art_sunset(uv: vec2f) -> vec3f {
    var col = mix(vec3f(0.16, 0.20, 0.42), vec3f(0.98, 0.55, 0.28),
                  smootherstep(0.0, 0.68, uv.y));
    col = mix(col, vec3f(0.99, 0.78, 0.45), smootherstep(0.45, 0.72, uv.y) * 0.55);
    // 太阳与辉光
    let sun = vec2f(0.68, 0.44);
    let sd = length((uv - sun) * vec2f(1.45, 1.0));
    col += vec3f(1.0, 0.62, 0.30) * exp(-sd * 5.5) * 0.55;
    col = mix(col, vec3f(1.0, 0.88, 0.62), smootherstep(0.085, 0.075, sd));
    // 四层山脊（正弦+噪声脊线，越近越暗）
    for (var i = 0; i < 4; i++) {
        let fi = f32(i);
        let base = 0.52 + fi * 0.115;
        let ridge = base
            + sin(uv.x * (5.0 + fi * 2.7) + fi * 1.9) * 0.028
            + (vnoise(vec2f(uv.x * (7.0 + fi * 4.0), fi * 3.7)) - 0.5) * 0.055;
        let m = smootherstep(ridge - 0.004, ridge + 0.004, uv.y);
        let shade = mix(vec3f(0.36, 0.28, 0.44), vec3f(0.07, 0.08, 0.16), fi / 3.0);
        col = mix(col, shade, m);
    }
    // 前景水面微光
    let water = smootherstep(0.86, 0.92, uv.y);
    col += vec3f(1.0, 0.6, 0.35) * water * pow(vnoise(vec2f(uv.x * 90.0, uv.y * 160.0)), 6.0) * 0.5;
    col += (hash2(uv * 913.0) - 0.5) * 0.035; // 细颗粒
    return col;
}

fn art_ui_card(uv: vec2f) -> vec3f {
    let p = uv * U.b.zw; // 像素空间画 UI 元素
    var col = vec3f(0.965, 0.972, 0.984);
    let accent = vec3f(0.145, 0.388, 0.922);
    // 头部色带
    col = mix(col, accent, step(uv.y, 0.16));
    col = mix(col, vec3f(1.0), aa(sd_round_box(p - vec2f(52.0, 28.0), vec2f(17.0, 17.0), 9.0)) * 0.92);
    col = mix(col, vec3f(1.0), aa(sd_round_box(p - vec2f(150.0, 28.0), vec2f(62.0, 7.0), 7.0)) * 0.85);
    // 文本行
    for (var i = 0; i < 3; i++) {
        let y = 96.0 + f32(i) * 34.0;
        let w = 190.0 - f32(i) * 38.0;
        col = mix(col, vec3f(0.78, 0.81, 0.87),
                  aa(sd_round_box(p - vec2f(34.0 + w, y), vec2f(w, 8.0), 8.0)));
    }
    // 柱状图
    for (var i = 0; i < 7; i++) {
        let fi = f32(i);
        let hgt = 26.0 + hash1(fi * 3.1) * 62.0;
        let x = 52.0 + fi * 34.0;
        let bar = sd_round_box(p - vec2f(x, 292.0 - hgt * 0.5), vec2f(11.0, hgt * 0.5), 5.0);
        col = mix(col, mix(accent, vec3f(0.55, 0.72, 1.0), fi / 6.0), aa(bar));
    }
    // 开关与按钮
    col = mix(col, vec3f(0.20, 0.78, 0.45),
              aa(sd_round_box(p - vec2f(U.b.z - 66.0, 96.0), vec2f(26.0, 15.0), 15.0)));
    col = mix(col, vec3f(1.0), aa(length(p - vec2f(U.b.z - 54.0, 96.0)) - 11.0));
    col = mix(col, accent,
              aa(sd_round_box(p - vec2f(U.b.z - 78.0, U.b.w - 42.0), vec2f(52.0, 19.0), 10.0)));
    col = mix(col, vec3f(1.0),
              aa(sd_round_box(p - vec2f(U.b.z - 78.0, U.b.w - 42.0), vec2f(26.0, 5.0), 5.0)) * 0.9);
    return col;
}

fn art_image(uv: vec2f) -> vec3f {
    // cover 裁切：按图片/卡片宽高比居中取景
    let card_aspect = U.b.z / U.b.w;
    var t = uv;
    if (U.h.x > card_aspect) {
        let w = card_aspect / U.h.x;
        t.x = 0.5 + (uv.x - 0.5) * w;
    } else {
        let h = U.h.x / card_aspect;
        t.y = 0.5 + (uv.y - 0.5) * h;
    }
    return textureSample(card_image, card_sampler, t).rgb;
}
fn art_color(uv: vec2f) -> vec3f {
    if (U.d.z > 1.5) { return art_image(uv); }
    if (U.d.z > 0.5) { return art_ui_card(uv); }
    return art_sunset(uv);
}
// 顶点阶段不能用 fwidth：颗粒采样用无 AA 的近似色
fn art_color_vertex(uv: vec2f) -> vec3f {
    if (U.d.z > 1.5) {
        let card_aspect = U.b.z / U.b.w;
        var t = uv;
        if (U.h.x > card_aspect) { t.x = 0.5 + (uv.x - 0.5) * (card_aspect / U.h.x); }
        else { t.y = 0.5 + (uv.y - 0.5) * (U.h.x / card_aspect); }
        return textureSampleLevel(card_image, card_sampler, t, 0.0).rgb;
    }
    if (U.d.z > 0.5) {
        if (uv.y < 0.16) { return vec3f(0.145, 0.388, 0.922); }
        if (uv.y > 0.62 && uv.x < 0.72) {
            return mix(vec3f(0.145, 0.388, 0.922), vec3f(0.55, 0.72, 1.0), uv.x);
        }
        return vec3f(0.94, 0.95, 0.97);
    }
    return art_sunset(uv);
}

// 消散阈值场：卡片 fragment 与颗粒共用，保证衔接
fn dissolve_field(uv: vec2f) -> f32 {
    let e = effect();
    if (e == 7) { return uv.x * 0.84 + fbm(uv * 6.0) * 0.16; }        // ash 左->右
    if (e == 6) { return fbm(uv * 5.0) * 0.78 + (uv.x + uv.y) * 0.11; } // dust 噪声
    // 揉团消解：与 crumple.wgsl dissolve_field 同公式，颗粒与纸团啃食衔接
    if (e == 9) { let raw = fbm(uv * 6.0) * 0.55 + fbm(uv * 13.0 + 31.0) * 0.45;
    return clamp((raw - 0.5) * 1.9 + 0.5, 0.0, 1.0); }
    return uv.x * 0.52 + fbm(uv * 7.0) * 0.48;                          // swipe
}

// ================= 背景 / 画廊 / 垃圾桶 / 节点画布 =================
struct BgOut {
    @builtin(position) pos: vec4f,
    @location(0) px: vec2f,
}
@vertex
fn vs_bg(@builtin(vertex_index) vi: u32) -> BgOut {
    var corners = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let c = corners[vi];
    var out: BgOut;
    out.pos = vec4f(c, 0.0, 1.0);
    out.px = vec2f((c.x * 0.5 + 0.5) * res().x, (0.5 - c.y * 0.5) * res().y);
    return out;
}

// part: 0=全部 1=桶盖(揉纸时在纸团之下) 2=桶身(揉纸时在纸团之上，demo z 序)
fn trash_can(p: vec2f, glow: f32, dark: f32, part: i32) -> vec4f {
    let e = effect();
    let c = U.f.xy;
    // 揉纸桶尺寸同 demo（72x84），其余特效用大桶
    let scale = select(1.0, 0.85, e == 8);
    let q = (p - c) / scale;
    // 梯形桶身：x 随 y 收窄
    let taper = 1.0 - clamp((q.y + 46.0) / 104.0, 0.0, 1.0) * 0.22;
    let body = sd_round_box(vec2f(q.x / taper, q.y - 8.0), vec2f(42.0, 52.0), 9.0);
    // demo 桶盖飞行时上移 38px 打开（u=(t-1.1)/0.55，0.15<u<1.545）
    var open = 0.0;
    if (e == 8) {
        let u = (U.d.x * 2.35 - 1.1) / 0.55;
        open = smoothstep(0.15, 0.6, u) * (1.0 - smoothstep(1.3, 1.545, u));
    }
    let lid_y = select(-56.0, -50.0, e == 8) - 45.0 * open;
    let lid = sd_round_box(q - vec2f(0.0, lid_y), vec2f(50.0, 9.0), 8.0);
    let handle = abs(sd_round_box(q - vec2f(0.0, -72.0), vec2f(18.0, 9.0), 8.0)) - 3.5;
    let metal = mix(vec3f(0.62, 0.65, 0.70), vec3f(0.42, 0.44, 0.48), dark);
    var col = metal * (0.82 + 0.18 * clamp(1.0 - abs(q.x) / 46.0, 0.0, 1.0));
    // 竖纹
    let ribs = smoothstep(0.35, 0.0, abs(fract(q.x / 17.0) - 0.5)) * step(abs(q.y - 8.0), 46.0);
    col *= 1.0 - ribs * 0.16;
    var a = 0.0;
    if (part != 1) { a = max(a, aa(body)); }
    if (part != 2) {
        a = max(a, aa(lid));
        if (e != 8) { a = max(a, aa(handle)); }
    }
    // 桶口辉光（吸入/入桶时）
    if (part != 1) {
        let mouth = exp(-abs(q.y + 48.0) * 0.05) * exp(-abs(q.x) * 0.018);
        col += vec3f(1.0, 0.55, 0.22) * mouth * glow;
        a = max(a, mouth * glow * 0.55);
    }
    return vec4f(col, a);
}

fn node_canvas(p: vec2f, dark: f32) -> vec4f {
    let center = vec2f(190.0 + (res().x - 190.0) * 0.47, res().y * 0.48);
    let half = vec2f(min(400.0, (res().x - 230.0) * 0.5), min(268.0, res().y * 0.36));
    let off = U.e.zw;
    var col = mix(vec3f(0.985, 0.98, 0.965), vec3f(0.13, 0.13, 0.14), dark);
    var alpha = aa(sd_round_box(p - center, half, 18.0));
    // 点阵
    let g = abs(fract((p - center - off) / 26.0) - 0.5) * 26.0;
    col *= 1.0 - smoothstep(2.2, 0.8, length(g)) * 0.10;
    // 节点定义：位置(相对画布中心), 半宽高, 头部色
    var nodes = array<vec4f, 4>(
        vec4f(-0.62, -0.42, 92.0, 54.0),
        vec4f(-0.05, 0.28, 104.0, 60.0),
        vec4f(0.58, -0.38, 92.0, 54.0),
        vec4f(0.52, 0.48, 84.0, 48.0),
    );
    var heads = array<vec3f, 4>(
        vec3f(0.145, 0.388, 0.922), vec3f(0.55, 0.30, 0.90),
        vec3f(0.08, 0.65, 0.55), vec3f(0.95, 0.55, 0.16),
    );
    var centers: array<vec2f, 4>;
    for (var i = 0; i < 4; i++) {
        let n = nodes[i];
        let base = center + n.xy * half;
        // bow 场：偏移在画布中部最大、角部最小，与边框形变同源
        let fall = (1.0 - n.x * n.x * 0.55) * (1.0 - n.y * n.y * 0.55);
        centers[i] = base + off * fall;
    }
    // 贝塞尔连线（分段距离）
    let accent = vec3f(0.145, 0.388, 0.922);
    var links = array<vec2i, 3>(vec2i(0, 1), vec2i(1, 2), vec2i(1, 3));
    for (var l = 0; l < 3; l++) {
        let a = centers[links[l].x] + vec2f(nodes[links[l].x].z, 0.0);
        let b = centers[links[l].y] - vec2f(nodes[links[l].y].z, 0.0);
        let c1 = a + vec2f(90.0, 0.0);
        let c2 = b - vec2f(90.0, 0.0);
        var d = 1e5;
        var prev = a;
        for (var s = 1; s <= 20; s++) {
            let t = f32(s) / 20.0;
            let mt = 1.0 - t;
            let pt = mt * mt * mt * a + 3.0 * mt * mt * t * c1
                   + 3.0 * mt * t * t * c2 + t * t * t * b;
            d = min(d, sd_seg(p, prev, pt));
            prev = pt;
        }
        col = mix(col, accent, aa(d - U.p.y) * 0.85); // 连线线宽
    }
    // 节点卡
    for (var i = 0; i < 4; i++) {
        let n = nodes[i];
        let c = centers[i];
        let q = p - c;
        let shadow = exp(-max(sd_round_box(q - vec2f(0.0, 7.0), n.zw, 12.0), 0.0) * 0.09);
        col *= 1.0 - shadow * U.p.z * aa(sd_round_box(q, n.zw + 26.0, 20.0)); // 节点阴影
        let body = aa(sd_round_box(q, n.zw, 12.0));
        let surf = mix(vec3f(1.0), vec3f(0.19, 0.19, 0.21), dark);
        col = mix(col, surf, body);
        let head = aa(sd_round_box(q - vec2f(0.0, -n.w + 15.0),
                                    vec2f(n.z, 15.0), 12.0)) * step(q.y, -n.w + 30.0);
        col = mix(col, heads[i], head * body);
        for (var r = 0; r < 2; r++) {
            let y = -6.0 + f32(r) * 24.0;
            col = mix(col, mix(vec3f(0.80, 0.83, 0.88), vec3f(0.34, 0.35, 0.38), dark),
                      aa(sd_round_box(q - vec2f(-8.0, y), vec2f(n.z - 34.0, 6.0), 6.0)) * body);
        }
        // 端口
        col = mix(col, heads[i], aa(length(q - vec2f(-n.z, 0.0)) - 6.0));
        col = mix(col, vec3f(1.0), aa(length(q - vec2f(-n.z, 0.0)) - 2.6));
        col = mix(col, heads[i], aa(length(q - vec2f(n.z, 0.0)) - 6.0));
        col = mix(col, vec3f(1.0), aa(length(q - vec2f(n.z, 0.0)) - 2.6));
    }
    // 边框：bow 形变 —— 边中点随偏移外鼓、角部几乎不动
    let qn = (p - center) / half;
    let bow_off = off * vec2f(1.0 - qn.y * qn.y, 1.0 - qn.x * qn.x) * 0.34 * U.g.x; // params[2]=border_bow
    let frame_d = abs(sd_round_box(p - center - bow_off, half, 18.0)) - U.p.x; // 边框线宽
    col = mix(col, accent, aa(frame_d));
    alpha = max(alpha, aa(frame_d));
    return vec4f(col, alpha);
}

@fragment
fn fs_bg(in: BgOut) -> @location(0) vec4f {
    let p = in.px;
    let r = res();
    let dark = U.d.y;
    let e = effect();
    // 暖灰纸面渐变 + 点阵 + 暗角
    var col = mix(mix(vec3f(0.925, 0.914, 0.886), vec3f(0.965, 0.957, 0.933), p.y / r.y),
                  mix(vec3f(0.145, 0.145, 0.14), vec3f(0.19, 0.19, 0.185), p.y / r.y), dark);
    let g = abs(fract(p / 28.0) - 0.5) * 28.0;
    col *= 1.0 - smoothstep(2.0, 0.7, length(g)) * mix(0.07, 0.16, dark);
    let vig = length((p / r - 0.5) * vec2f(1.25, 1.0));
    col *= 1.0 - smootherstep(0.55, 1.05, vig) * 0.16;

    // 卡片软阴影（SDF，随进度收缩；rubberband 无卡片）
    if (e != 2 && e != 8 && e != 9) {
        let shrink = 1.0 - U.d.x * select(0.0, 0.92, e == 3 || e == 4);
        let sd = sd_round_box(p - U.b.xy - vec2f(0.0, 26.0), U.b.zw * 0.5 * shrink, 42.0);
        col *= 1.0 - exp(-max(sd, 0.0) * 0.028) * 0.30 * (1.0 - U.d.x * select(0.0, 0.92, e >= 3));
    }

    // 节点画布 / 垃圾桶
    if (e == 2) {
        let nc = node_canvas(p, dark);
        col = mix(col, nc.rgb, nc.a);
    }
    if (e == 3 || e == 4 || e == 8) {
        let glow = smootherstep(0.55, 0.95, U.d.x);
        // demo 版揉纸只画桶盖，桶身在纸团合成后由 fs_trash 叠加（demo z 序）
        let tc = trash_can(p, glow, dark, select(0, 1, e == 8));
        col = mix(col, tc.rgb, tc.a);
    }

    return vec4f(col, 1.0);
}

@fragment
fn fs_trash(in: BgOut) -> @location(0) vec4f {
    let glow = smootherstep(0.55, 0.95, U.d.x);
    let tc = trash_can(in.px, glow, U.d.y, 2);
    if (tc.a <= 0.001) { discard; }
    return tc;
}

// ================= 卡片网格 =================
struct CardOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) shade: f32,
}

@vertex
fn vs_card(@location(0) uv: vec2f) -> CardOut {
    let e = effect();
    let center = U.b.xy;
    let size = U.b.zw;
    let half = size * 0.5;
    let radius = min(size.x, size.y) * select(0.12, U.p.x, e == 0); // jelly 圆角半径比例
    var rel = (uv - 0.5) * size;
    var pos = center + rel;
    var shade = 1.0;
    let progress = U.d.x;

    // 圆角矩形 SDF 距离与法线（果冻权重/法线来源）
    let q = abs(rel) - half + radius;
    let sdf = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    let depth = max(-sdf, 0.0);
    var normal = normalize(rel / half + vec2f(1e-4));
    if (q.x > 0.0 || q.y > 0.0) {
        normal = sign(rel) * normalize(max(q, vec2f(0.0)) + vec2f(1e-4));
    }

    if (e == 2 || e == 8 || e == 9) {
        pos = vec2f(-10000.0); // 节点画布隐藏卡片；demo 版揉纸走 crumple 布料管线
    } else if (e == 0) {
        // 果冻：SDF 距离权重 + smootherstep + 沿法线行波
        let edge_w = U.g.x; // params[2] edge_width
        let w = 1.0 - smootherstep(0.0, edge_w, depth);
        let wave = sin(U.c.w - depth * 0.045 + (uv.x * 2.2 - uv.y * 1.7) * 2.4);
        pos += normal * U.c.z * w * wave;
        // 切向微涟漪，避免纯径向的机械感
        let tangent = vec2f(-normal.y, normal.x);
        pos += tangent * U.c.z * U.p.y * w * sin(U.c.w * 1.31 + (uv.x + uv.y) * 9.0); // 切向涟漪
        shade = 1.0 + U.c.z * U.p.z * w * cos(U.c.w - depth * 0.045 + (uv.x * 2.2 - uv.y * 1.7) * 2.4); // 明暗强度
    } else if (e == 1) {
        // 软拖拽：抓握高斯滞后 + 体积守恒挤压 + 边缘微震
        let grab = center + (U.e.xy - 0.5) * size;
        let d2 = dot(pos - grab, pos - grab);
        let gauss = exp(-d2 / (2.0 * U.p.x * U.p.x)); // 抓握影响半径
        pos -= U.c.xy * 0.075 * U.g.x * gauss; // params[2]=trail
        let speed = length(U.c.xy);
        if (speed > 1.0) {
            let dir = U.c.xy / speed;
            let along = dot(rel, dir);
            let perp = rel - dir * along;
            let squash = min(speed * 0.00016 * U.p.y, 0.15 * max(U.p.y, 0.01)); // 速度挤压
            pos = center + dir * along * (1.0 - squash) + perp * (1.0 + squash * 0.85)
                - U.c.xy * 0.075 * U.g.x * gauss;
            shade = 1.0 + squash * 0.9;
        }
        let w = 1.0 - smootherstep(0.0, 80.0, depth);
        pos += normal * U.c.z * 0.7 * w * sin(U.c.w - depth * 0.05);
    } else if (e == 3) {
        // 拽角吸入：解析漏斗，右下角领先，逐点延迟
        let t = smootherstep(0.0, 1.0, progress);
        let lead = uv.x * 0.58 + (1.0 - uv.y) * 0.42;
        let lt = clamp(t * 1.45 - (1.0 - lead) * 0.45, 0.0, 1.0);
        let le = lt * lt * (3.0 - 2.0 * lt);
        let mouth = U.f.xy + vec2f(0.0, -U.p.z); // 桶口高度偏移
        let lift = sin(le * 3.14159) * U.g.x; // params[2]=lift
        let wrinkle = (fbm(uv * U.p.y + progress * 3.0) - 0.5) * 46.0 * U.f.w * le * (1.0 - le); // 褶皱频率
        var suck_target = mouth + vec2f(wrinkle, -lift * 0.25);
        pos = mix(pos, suck_target, le);
        // 收窄：越接近桶口横向越细
        pos.x = mix(pos.x, mouth.x + (pos.x - mouth.x) * U.p.x, le * le); // 收窄程度
        pos.y -= lift * (1.0 - le);
        shade = 1.0 - le * 0.25 + wrinkle * 0.004;
    } else if (e == 4) {
        // 揉纸（解析版）：折痕噪声同时驱动位移与明暗；两段时序
        let crumple = smootherstep(0.0, U.p.x, progress); // 揉皱阶段占比
        let throw_t = smootherstep(U.p.x, 1.0, progress);
        let n = fbm(uv * U.p.w); // 折痕频率
        let n2 = fbm(uv * 13.0 + 31.0);
        let ang = (n - 0.5) * 0.55 * crumple;
        let rot = mat2x2f(cos(ang), -sin(ang), sin(ang), cos(ang));
        let scale = mix(1.0, U.g.x * 1.55, crumple); // params[2]=ball_size
        var local = rot * rel * scale;
        local += vec2f(n - 0.5, n2 - 0.5) * 24.0 * U.f.w * crumple * (1.0 - throw_t * 0.6);
        let mouth = U.f.xy + vec2f(0.0, -46.0);
        let arc_center = mix(center, mouth, throw_t)
            + vec2f(0.0, -sin(throw_t * 3.14159) * U.p.y); // 抛物线高度
        let spin = throw_t * U.p.z; // 飞行翻滚
        let srot = mat2x2f(cos(spin), -sin(spin), sin(spin), cos(spin));
        pos = arc_center + srot * local * mix(1.0, 0.42, throw_t);
        shade = mix(1.0, 0.42 + n * 1.05 + (n2 - 0.5) * 0.5, crumple);
    } else {
        // 消散类：轻微旋转/缩放，主体在 fragment 阈值 + 颗粒
        let rot_a = select(0.0, progress * 0.16, e == 5);
        let rot = mat2x2f(cos(rot_a), -sin(rot_a), sin(rot_a), cos(rot_a));
        pos = center + rot * rel;
        let w = 1.0 - smootherstep(0.0, 70.0, depth);
        pos += normal * U.c.z * 0.5 * w * sin(U.c.w - depth * 0.05) * (1.0 - progress);
    }

    var out: CardOut;
    out.pos = to_ndc(pos);
    out.uv = uv;
    out.shade = shade;
    return out;
}

@fragment
fn fs_card(in: CardOut) -> @location(0) vec4f {
    let e = effect();
    let size = U.b.zw;
    let half = size * 0.5;
    let radius = min(size.x, size.y) * select(0.12, U.p.x, e == 0);
    let rel = (in.uv - 0.5) * size;
    let sdf = sd_round_box(rel, half, radius);
    var alpha = aa(sdf);
    if (alpha <= 0.001) { discard; }
    var col = art_color(in.uv) * in.shade;

    // 消散阈值 + 余烬前沿
    if (e >= 5 && U.d.x > 0.0) {
        let field = dissolve_field(in.uv);
        let front = U.d.x * 1.12 - 0.04;
        if (field < front) { discard; }
        let ember_strength = select(1.0, U.g.x, e == 5); // swipe params[2]=ember
        let ember = exp(-abs(field - front) * select(40.0, U.p.z, e == 5)) * ember_strength; // 余烬锐度
        col += vec3f(1.0, 0.45, 0.12) * ember * 0.85;
        alpha *= 1.0 - smootherstep(0.92, 1.0, U.d.x);
    }
    if ((e == 3 || e == 4) && U.d.x > 0.97) {
        alpha *= 1.0 - smootherstep(0.97, 1.0, U.d.x);
    }
    // 内描边高光 + 斜向光泽扫过
    let rim = smootherstep(-7.0, -1.0, sdf) * (1.0 - smootherstep(-1.0, 0.5, sdf));
    col += vec3f(1.0) * rim * 0.20;
    let gloss_pos = fract(U.a.z * 0.045);
    let gloss = exp(-pow((in.uv.x + in.uv.y * 0.55 - gloss_pos * 1.9 + 0.25) * 3.4, 2.0));
    col += vec3f(1.0) * gloss * 0.07;
    return vec4f(col, alpha);
}

// ================= 确定性颗粒 =================
struct ParticleOut {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) color: vec4f,
}
@vertex
fn vs_particle(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> ParticleOut {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0));
    let corner = corners[vi];
    let e = effect();
    let id = f32(ii);
    // 120x75 网格 + 抖动 = 9000 颗粒，位置是进度的纯函数（可拖回放）
    let gx = f32(ii % 120u);
    let gy = f32(ii / 120u);
    let jitter = vec2f(hash1(id * 1.7), hash1(id * 2.9 + 40.0)) - 0.5;
    let uv = (vec2f(gx, gy) + 0.5 + jitter * 0.85) / vec2f(120.0, 75.0);
    let field = dissolve_field(uv);
    var front = U.d.x * 1.12 - 0.04;
    if (e == 9) {
        // 消解阶段由 CPU 按可调分段时长算好（U.h.y），与 crumple.wgsl 前沿一致
        front = U.h.y * 1.15 - 0.05;
    }
    let age = clamp((front - field) / 0.34, 0.0, 1.0);
    var size_px = 2.6;
    var wind = 150.0;
    var rise = 1.0;
    var ember_k = 1.0;
    if (e == 6) { size_px = U.f.w; wind = U.f.z; rise = U.p.x; ember_k = U.p.y; } // dust 上升/余烬
    if (e == 7) { wind = U.f.z; size_px = U.p.x; rise = U.p.y; ember_k = U.p.z; } // ash 颗粒/上升/余烬
    if (e == 5) { wind = -U.c.x * 0.22; size_px = U.p.y; }                        // swipe 颗粒大小
    if (e == 9) { size_px = 2.6; wind = 175.0; ember_k = U.r.w; } // 揉团消解：余烬颗粒随风右上散，余烬强度=params[15]
    var density_ok = select(1.0, step(hash1(id * 4.3 + 9.0), U.f.w), e == 7);
    if (e == 6) { density_ok = step(hash1(id * 4.3 + 9.0), U.p.z); } // dust 颗粒密度
    if (e == 9) { density_ok = step(hash1(id * 4.3 + 9.0), 0.55); }
    let alive = step(0.001, age) * (1.0 - step(0.999, age)) * density_ok
        * select(0.0, 1.0, e >= 5);
    var start = U.b.xy + (uv - 0.5) * U.b.zw;
    let h1 = hash1(id * 5.1 + 3.0);
    let h2 = hash1(id * 6.7 + 17.0);
    if (e == 9) {
        // 出生点在纸团圆盘内（U.f.xy=舞台中心，U.f.z=radius 参数），
        // 随消解上浮与纸团同步（-26px）
        let dp = U.h.y;
        let size = min(res().x * 0.24, res().y * 0.29);
        let ball_r = U.f.z * size * 1.12;
        let ang = h1 * 6.28318;
        let rr = ball_r * sqrt(h2);
        start = U.f.xy + vec2f(cos(ang), sin(ang)) * rr - vec2f(0.0, dp * U.q.x); // 消解上浮高度=params[8]
    }
    let drift = vec2f(
        wind * (0.55 + h1 * 0.9) * age + sin(age * 9.0 + h2 * 6.28) * 22.0 * age,
        (-36.0 - h2 * 85.0) * rise * age + age * age * 95.0);
    let center = start + drift;
    let r = size_px * (0.6 + h1 * 0.9) * (1.0 - age * 0.55) * alive;
    var out: ParticleOut;
    out.pos = to_ndc(center + corner * r);
    out.local = corner;
    var col = art_color_vertex(uv);
    col = mix(col, vec3f(1.0, 0.48, 0.14), clamp(exp(-age * 7.0) * 0.75 * ember_k, 0.0, 1.0)); // 余烬
    out.color = vec4f(col, (1.0 - age) * 0.95 * alive);
    return out;
}
@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4f {
    let d = length(in.local);
    let a = smoothstep(1.0, 0.25, d) * in.color.a;
    if (a <= 0.003) { discard; }
    return vec4f(in.color.rgb, a);
}
