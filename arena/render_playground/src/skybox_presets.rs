use math::Vec3;

const PI: f32 = std::f32::consts::PI;

/// Generate procedural cubemap faces using a simple analytic sky model.
pub fn procedural_cubemap(size: u32) -> [Vec<u8>; 6] {
    std::array::from_fn(|face| {
        let mut data = vec![0u8; (size as usize) * (size as usize) * 4];
        for y in 0..size {
            for x in 0..size {
                let dir = cube_direction(face, x, y, size).normalize_or_zero();
                let color = sky_color(dir);
                let idx = ((y * size + x) * 4) as usize;
                data[idx] = (color.x.clamp(0.0, 1.0) * 255.0) as u8;
                data[idx + 1] = (color.y.clamp(0.0, 1.0) * 255.0) as u8;
                data[idx + 2] = (color.z.clamp(0.0, 1.0) * 255.0) as u8;
                data[idx + 3] = 255;
            }
        }
        data
    })
}

/// Generate a procedural HDR panorama encoded as RGBA32F data.
pub fn procedural_hdr_equirect(width: u32, height: u32) -> Vec<f32> {
    let mut data = vec![0.0f32; (width as usize) * (height as usize) * 4];
    let sun_dir = Vec3::new(0.25, 0.85, 0.45).normalize_or_zero();
    for y in 0..height {
        for x in 0..width {
            let dir = equirect_direction(x, y, width, height).normalize_or_zero();
            let mut color = sky_color(dir) * 1.2;
            let ground_mix = (-dir.y).max(0.0);
            let ground_color = Vec3::new(0.18, 0.15, 0.12);
            color = color.lerp(ground_color, ground_mix.powf(0.35));

            let sun_intensity = dir.dot(sun_dir).max(0.0).powf(64.0) * 12.0;
            color += Vec3::splat(sun_intensity);

            let idx = ((y * width + x) * 4) as usize;
            data[idx] = color.x;
            data[idx + 1] = color.y;
            data[idx + 2] = color.z;
            data[idx + 3] = 1.0;
        }
    }
    data
}

fn sky_color(dir: Vec3) -> Vec3 {
    let horizon = Vec3::new(0.45, 0.55, 0.65);
    let zenith = Vec3::new(0.08, 0.15, 0.35);
    if dir.y >= 0.0 {
        let blend = dir.y.powf(0.55);
        zenith.lerp(horizon, (1.0 - blend).clamp(0.0, 1.0))
    } else {
        let ground = Vec3::new(0.22, 0.21, 0.25);
        horizon.lerp(ground, (-dir.y).powf(0.45))
    }
}

fn cube_direction(face: usize, x: u32, y: u32, size: u32) -> Vec3 {
    let s = (x as f32 + 0.5) / size as f32;
    let t = (y as f32 + 0.5) / size as f32;
    let u = 2.0 * s - 1.0;
    let v = 2.0 * t - 1.0;
    match face {
        0 => Vec3::new(1.0, v, -u),  // +X
        1 => Vec3::new(-1.0, v, u),  // -X
        2 => Vec3::new(u, 1.0, -v),  // +Y
        3 => Vec3::new(u, -1.0, v),  // -Y
        4 => Vec3::new(u, v, 1.0),   // +Z
        5 => Vec3::new(-u, v, -1.0), // -Z
        _ => Vec3::ZERO,
    }
}

fn equirect_direction(x: u32, y: u32, width: u32, height: u32) -> Vec3 {
    let u = (x as f32 + 0.5) / width as f32;
    let v = (y as f32 + 0.5) / height as f32;
    let theta = (u - 0.5) * 2.0 * PI;
    let phi = (0.5 - v) * PI;
    let cos_phi = phi.cos();
    Vec3::new(cos_phi * theta.cos(), phi.sin(), cos_phi * theta.sin())
}
