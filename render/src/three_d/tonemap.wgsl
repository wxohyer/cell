@group(1) @binding(0) var hdr: texture_2d<f32>;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u); let y = f32(index & 2u);
    return vec4<f32>(x*2.0-1.0, 1.0-y*2.0, 0.0, 1.0);
}
fn mapped_pixel(pixel: vec2<i32>) -> vec4<f32> {
    let position = vec2<f32>(pixel) + 0.5;
    if camera.content_rect.w > 0.0 && (any(position < camera.content_rect.xy)
        || any(position >= camera.content_rect.xy + camera.content_rect.zw)) {
        return vec4<f32>(0.008, 0.012, 0.018, 1.0);
    }
    let color = textureLoad(hdr, pixel, 0);
    if color.a <= 0.0 {
        if camera.display_background.w >= 0.0 { return camera.display_background; }
        return vec4<f32>(0.0);
    }
    var rgb = max(color.rgb / color.a, vec3<f32>(0.0));
    if camera.settings.x == 1.0 { rgb *= camera.settings.y; }
    if camera.settings.w > 0.0 {
        // Scene radiance is blended in linear HDR before this output-only shared curve.
        rgb = display_map(rgb, u32(camera.settings.w) - 1u);
    }
    if camera.display_background.w >= 0.0 {
        let coverage = clamp(color.a, 0.0, 1.0);
        let mapped = rgb * coverage + camera.display_background.rgb * (1.0 - coverage);
        let alpha = select(coverage, 1.0, camera.display_background.w > 0.0);
        return vec4<f32>(mapped, alpha);
    }
    return vec4<f32>(rgb * color.a, color.a);
}

@fragment fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return mapped_pixel(vec2<i32>(position.xy));
}

// Work in perceptual contrast to distinguish an edge from low-contrast surface texture.
// Checking coverage also preserves the silhouette of a dark transparent-background object.
fn edge_signal(color: vec4<f32>, alpha_edge: bool) -> f32 {
    if alpha_edge { return color.a; }
    return sqrt(max(dot(color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0));
}

// Both entry points specialize the same edge search. The split pass reads
// already mapped, display-linear premultiplied half floats, including bars.
fn aa_pixel(mapped: bool, pixel: vec2<i32>) -> vec4<f32> {
    if mapped { return textureLoad(hdr, pixel, 0); }
    return mapped_pixel(pixel);
}

fn edge_endpoint(mapped: bool, pixel: vec2<i32>, along: vec2<i32>, across: vec2<i32>,
                 lower: vec2<i32>, bounds: vec2<i32>, midpoint: f32,
                 threshold: f32, alpha_edge: bool) -> vec2<f32> {
    for (var distance = 1; distance <= 6; distance++) {
        let at = pixel + along * distance;
        let a = edge_signal(aa_pixel(mapped, clamp(at, lower, bounds)), alpha_edge);
        let b = edge_signal(aa_pixel(mapped, clamp(at + across, lower, bounds)), alpha_edge);
        let delta = 0.5 * (a + b) - midpoint;
        if abs(delta) >= threshold { return vec2<f32>(f32(distance), delta); }
    }
    return vec2<f32>(7.0, 0.0);
}

fn antialias(mapped: bool, position: vec4<f32>) -> vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    var lower = vec2<i32>(0);
    var bounds = vec2<i32>(textureDimensions(hdr)) - 1;
    let center = aa_pixel(mapped, pixel);
    if camera.content_rect.w > 0.0 && (any(position.xy < camera.content_rect.xy)
        || any(position.xy >= camera.content_rect.xy + camera.content_rect.zw)) { return center; }
    if camera.content_rect.w > 0.0 {
        // Do not pull fitted-preview letterbox pixels into the image. Coverage
        // uses pixel centers and a half-open rectangle, including fractional fits.
        lower = max(lower, vec2<i32>(ceil(camera.content_rect.xy - 0.5)));
        bounds = min(bounds, vec2<i32>(ceil(camera.content_rect.xy + camera.content_rect.zw - 0.5)) - 1);
    }
    let dx = vec2<i32>(1, 0);
    let dy = vec2<i32>(0, 1);
    let west = aa_pixel(mapped, max(pixel - dx, lower));
    let east = aa_pixel(mapped, min(pixel + dx, bounds));
    let north = aa_pixel(mapped, max(pixel - dy, lower));
    let south = aa_pixel(mapped, min(pixel + dy, bounds));
    let alpha_edge = max(max(abs(west.a - center.a), abs(east.a - center.a)),
                         max(abs(north.a - center.a), abs(south.a - center.a))) > 0.125;
    let m = edge_signal(center, alpha_edge);
    let w = edge_signal(west, alpha_edge);
    let e = edge_signal(east, alpha_edge);
    let n = edge_signal(north, alpha_edge);
    let s = edge_signal(south, alpha_edge);
    let light = max(m, max(max(w, e), max(n, s)));
    let contrast = light - min(m, min(min(w, e), min(n, s)));
    if contrast < max(0.045, light * 0.14) { return center; }

    let nw = edge_signal(aa_pixel(mapped, clamp(pixel - dx - dy, lower, bounds)), alpha_edge);
    let ne = edge_signal(aa_pixel(mapped, clamp(pixel + dx - dy, lower, bounds)), alpha_edge);
    let sw = edge_signal(aa_pixel(mapped, clamp(pixel - dx + dy, lower, bounds)), alpha_edge);
    let se = edge_signal(aa_pixel(mapped, clamp(pixel + dx + dy, lower, bounds)), alpha_edge);
    let horizontal = abs(nw - 2.0*w + sw) + 2.0*abs(n - 2.0*m + s) + abs(ne - 2.0*e + se)
                  >= abs(nw - 2.0*n + ne) + 2.0*abs(w - 2.0*m + e) + abs(sw - 2.0*s + se);
    let along = select(dy, dx, horizontal);
    var across = select(dx, dy, horizontal);
    var neighbor = select(east, south, horizontal);
    var neighbor_sig = select(e, s, horizontal);
    let other = select(west, north, horizontal);
    let other_sig = select(w, n, horizontal);
    if abs(other_sig - m) > abs(neighbor_sig - m) {
        across = -across;
        neighbor = other;
        neighbor_sig = other_sig;
    }
    let step = neighbor_sig - m;
    if abs(step) < 0.001 { return center; }
    let midpoint = m + 0.5*step;
    let left = edge_endpoint(mapped, pixel, -along, across, lower, bounds, midpoint, abs(step)*0.25, alpha_edge);
    let right = edge_endpoint(mapped, pixel, along, across, lower, bounds, midpoint, abs(step)*0.25, alpha_edge);
    let nearest = select(right, left, left.x <= right.x);
    var weight = 0.0;
    if nearest.y * step > 0.0 {
        weight = 0.5 - nearest.x / (left.x + right.x);
    }
    // Narrow diagonal features can end within one pixel on both sides.
    let mean = (2.0*(w+e+n+s) + nw+ne+sw+se) / 12.0;
    let local = smoothstep(0.0, 1.0, abs(mean-m)/contrast);
    weight = max(weight, 0.5*local*local);
    return mix(center, neighbor, weight);
}

@fragment fn fs_antialiased(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return antialias(false, position);
}

@fragment fn fs_aa_resolve(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return antialias(true, position);
}
