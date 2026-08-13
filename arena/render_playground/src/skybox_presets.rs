use math::Vec3;
use std::path::Path;

const PI: f32 = std::f32::consts::PI;

/// Generate procedural cubemap faces using a simple analytic sky model.
// 基于简单的天空解析模型，为六个立方体贴图面生成程序化的天空纹理数据。
pub fn procedural_cubemap(size: u32) -> [Vec<u8>; 6] {
    std::array::from_fn(|face| {
        let mut data = vec![0u8; (size as usize) * (size as usize) * 4];
        for y in 0..size {
            for x in 0..size {
                let dir = cube_direction(face, x, y, size).normalize_or_zero();
                let color = sky_color(dir);
                let idx = ((y * size + x) * 4) as usize;
                data[idx] = linear_to_srgb_u8(color.x);
                data[idx + 1] = linear_to_srgb_u8(color.y);
                data[idx + 2] = linear_to_srgb_u8(color.z);
                data[idx + 3] = 255;
            }
        }
        data
    })
}

fn linear_to_srgb_u8(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Generate a procedural HDR panorama encoded as RGBA32F data.
// 生成程序化的 HDR 全景图，并以 RGBA32F 浮点格式存储。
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

/// 粗略估计等距矩形全景的地平线所在行，并返回需要的俯仰角（单位：度）。
pub fn estimate_horizon_pitch_degrees(path: &Path) -> Option<f32> {
    let reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let image = reader.decode().ok()?.into_rgba32f();
    let width = image.width() as usize;
    let height = image.height() as usize;
    if height < 2 || width == 0 {
        return None;
    }

    let data = image.into_raw();
    let row_stride = width * 4;
    let mut strongest = 0.0f32;
    let mut best_row = None;

    for y in 0..height - 1 {
        let row_start = y * row_stride;
        let next_start = (y + 1) * row_stride;
        let mut sum = 0.0f32;
        for x in 0..width {
            let idx = row_start + x * 4;
            let idx_next = next_start + x * 4;
            let l0 = luminance(&data[idx..idx + 3]);
            let l1 = luminance(&data[idx_next..idx_next + 3]);
            sum += (l0 - l1).abs();
        }
        let average = sum / width as f32;
        if average > strongest {
            strongest = average;
            best_row = Some(y as f32 + 0.5);
        }
    }

    let row = best_row?;
    if strongest <= f32::EPSILON {
        return None;
    }

    let v = row / height as f32;
    let phi = (0.5 - v) * PI;
    Some((-phi).to_degrees())
}

fn luminance(rgb: &[f32]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

// 根据给定的方向向量计算天空颜色。
fn sky_color(dir: Vec3) -> Vec3 {
    // 根据方向向量插值天空颜色：上半球趋向天顶色，下半球与地面色过渡。
    let horizon = Vec3::new(0.45, 0.55, 0.65);
    // 地平线
    let zenith = Vec3::new(0.08, 0.15, 0.35);
    if dir.y >= 0.0 {
        // 上半球
        let blend = dir.y.powf(0.55);
        zenith.lerp(horizon, (1.0 - blend).clamp(0.0, 1.0))
    } else {
        // 下半球
        let ground = Vec3::new(0.22, 0.21, 0.25);
        horizon.lerp(ground, (-dir.y).powf(0.45))
    }
}

fn cube_direction(face: usize, x: u32, y: u32, size: u32) -> Vec3 {
    // 将面索引与像素坐标映射到立方体的朝向向量。
    let s = (x as f32 + 0.5) / size as f32;
    let t = (y as f32 + 0.5) / size as f32;
    let u = 2.0 * s - 1.0;
    let v = 2.0 * t - 1.0;
    match face {
        0 => Vec3::new(1.0, -v, -u),  // +X
        1 => Vec3::new(-1.0, -v, u),  // -X
        2 => Vec3::new(u, 1.0, v),    // +Y
        3 => Vec3::new(u, -1.0, -v),  // -Y
        4 => Vec3::new(u, -v, 1.0),   // +Z
        5 => Vec3::new(-u, -v, -1.0), // -Z
        _ => Vec3::ZERO,
    }
}

fn equirect_direction(x: u32, y: u32, width: u32, height: u32) -> Vec3 {
    // 将等距矩形投影中的像素坐标转换为单位球面方向。
    let u = (x as f32 + 0.5) / width as f32;
    let v = (y as f32 + 0.5) / height as f32;
    let theta = (u - 0.5) * 2.0 * PI;
    let phi = (0.5 - v) * PI;
    let cos_phi = phi.cos();
    Vec3::new(cos_phi * theta.cos(), phi.sin(), cos_phi * theta.sin())
}

#[cfg(test)]
mod tests {
    // 将生成的天空纹理写入文件，方便人工检查和回归测试。
    use super::{procedural_cubemap, procedural_hdr_equirect};
    use image::{ColorType, Rgb, codecs::hdr::HdrEncoder};
    use std::{
        fs::{self, File},
        io::{BufWriter, Write},
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn create_output_dir(test_name: &str) -> PathBuf {
        // Keep generated verification assets outside the source tree so a
        // normal test run never dirties the worktree.
        let mut dir = std::env::temp_dir();
        dir.push("cell_render_playground");

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();

        dir.push(format!("{test_name}_{timestamp}"));
        fs::create_dir_all(&dir)
            .expect("failed to create output directory for skybox presets test");
        dir
    }

    #[test]
    fn saves_procedural_cubemap_faces() {
        let face_size = 64;
        let faces = procedural_cubemap(face_size);
        let output_dir = create_output_dir("procedural_cubemap");
        let names = ["px", "nx", "py", "ny", "pz", "nz"];

        for (face_index, face_data) in faces.into_iter().enumerate() {
            let face_path = output_dir.join(format!(
                "procedural_cubemap_{name}_{size}.png",
                name = names[face_index],
                size = face_size
            ));

            image::save_buffer(
                &face_path,
                &face_data,
                face_size,
                face_size,
                ColorType::Rgba8,
            )
            .expect("failed to save procedural cubemap face");

            assert!(
                face_path.exists(),
                "expected cubemap face to be written: {}",
                face_path.display()
            );
        }

        fs::remove_dir_all(&output_dir).expect("failed to remove cubemap test output");
    }

    #[test]
    fn saves_procedural_hdr_equirect() {
        let width = 512;
        let height = 256;
        let data = procedural_hdr_equirect(width, height);
        assert_eq!(
            data.len(),
            (width as usize) * (height as usize) * 4,
            "unexpected HDR buffer length"
        );

        let output_dir = create_output_dir("procedural_hdr_equirect");
        let hdr_path = output_dir.join(format!("procedural_hdr_equirect_{width}x{height}.hdr"));

        let file = File::create(&hdr_path).expect("failed to create HDR output file");
        let mut writer = BufWriter::new(file);
        let rgb: Vec<Rgb<f32>> = data
            .chunks_exact(4)
            .map(|c| Rgb([c[0], c[1], c[2]]))
            .collect();
        let encoder = HdrEncoder::new(&mut writer);
        encoder
            .encode(&rgb, width as usize, height as usize)
            .expect("failed to encode HDR panorama");
        writer.flush().expect("failed to flush HDR buffer to disk");

        assert!(
            hdr_path.exists(),
            "expected HDR panorama to be written: {}",
            hdr_path.display()
        );

        // Quick tonemapped preview for easier manual inspection without HDR tooling.
        let preview_path = output_dir.join(format!(
            "procedural_hdr_equirect_{width}x{height}_preview.png"
        ));
        let mut preview = vec![0u8; (width as usize) * (height as usize) * 4];
        for (dst, src) in preview.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
            let tonemap = |v: f32| -> u8 {
                let mapped = v / (1.0 + v);
                (mapped.clamp(0.0, 1.0) * 255.0).round() as u8
            };
            dst[0] = tonemap(src[0]);
            dst[1] = tonemap(src[1]);
            dst[2] = tonemap(src[2]);
            dst[3] = 255;
        }

        image::save_buffer(&preview_path, &preview, width, height, ColorType::Rgba8)
            .expect("failed to save HDR preview image");

        assert!(
            preview_path.exists(),
            "expected preview image to be written: {}",
            preview_path.display()
        );

        fs::remove_dir_all(&output_dir).expect("failed to remove HDR test output");
    }
}
