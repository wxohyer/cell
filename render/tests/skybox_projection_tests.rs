use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

use anyhow::Result;
use image::{Rgb, Rgba, RgbaImage, codecs::hdr::HdrEncoder};
use render::playground::{
    SKYBOX_CUBEMAP_FACE_NAMES, SkyboxProjectionSettings, cubemap_to_equirectangular_hdr,
    cubemap_to_equirectangular_rgba8, equirectangular_to_cubemap_rgba8,
};
use tempfile::tempdir;

fn uv_to_pixel(uv: [f32; 2], width: u32, height: u32) -> (u32, u32) {
    let mut fx = uv[0] - uv[0].floor();
    if fx < 0.0 {
        fx += 1.0;
    }
    let fy = uv[1].clamp(0.0, 1.0);
    let x = ((fx * width as f32).floor() as u32).min(width - 1);
    let y = ((fy * height as f32).floor() as u32).min(height - 1);
    (x, y)
}

#[test]
fn save_cubemap_faces_from_panorama() -> Result<()> {
    let settings = SkyboxProjectionSettings::default();
    let width = 64;
    let height = 32;
    let mut panorama = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let direction = settings.uv_to_direction(uv);
            let color = [
                ((direction[0] * 0.5 + 0.5) * 255.0).round() as u8,
                ((direction[1] * 0.5 + 0.5) * 255.0).round() as u8,
                ((direction[2] * 0.5 + 0.5) * 255.0).round() as u8,
                255,
            ];
            panorama.put_pixel(x, y, Rgba(color));
        }
    }

    let face_size = 32;
    let faces = equirectangular_to_cubemap_rgba8(&panorama, face_size, settings);
    let output_dir = tempdir()?;
    for (index, face) in faces.iter().enumerate() {
        let file_path = output_dir.path().join(format!(
            "{}_{}.png",
            index, SKYBOX_CUBEMAP_FACE_NAMES[index]
        ));
        face.save(&file_path)?;
        assert!(
            file_path.exists(),
            "face image not written: {}",
            file_path.display()
        );
    }

    let expected_dirs = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    for (face, expected) in faces.iter().zip(expected_dirs) {
        let center = face.get_pixel(face_size / 2, face_size / 2).0;
        let decoded = [
            center[0] as f32 / 255.0 * 2.0 - 1.0,
            center[1] as f32 / 255.0 * 2.0 - 1.0,
            center[2] as f32 / 255.0 * 2.0 - 1.0,
        ];
        for (component, expected_value) in decoded.into_iter().zip(expected) {
            assert!(
                (component - expected_value).abs() < 0.1,
                "decoded direction {:?} deviates from expected {:?}",
                decoded,
                expected
            );
        }
    }

    Ok(())
}

fn make_base_color(face_index: usize) -> [u8; 3] {
    match face_index {
        0 => [220, 80, 80],
        1 => [80, 220, 80],
        2 => [80, 120, 230],
        3 => [220, 220, 110],
        4 => [120, 200, 220],
        5 => [220, 110, 220],
        _ => unreachable!(),
    }
}

fn make_hdr_color(face_index: usize) -> [f32; 3] {
    let base = make_base_color(face_index);
    [
        base[0] as f32 / 255.0 * 4.0 + 0.5,
        base[1] as f32 / 255.0 * 4.0 + 0.5,
        base[2] as f32 / 255.0 * 4.0 + 0.5,
    ]
}

#[test]
fn save_panorama_and_hdr_from_cubemap() -> Result<()> {
    let settings = SkyboxProjectionSettings::default();
    let face_size = 16;
    let face_images: [RgbaImage; 6] = std::array::from_fn(|face_index| {
        let mut image = RgbaImage::new(face_size, face_size);
        let base = make_base_color(face_index);
        for y in 0..face_size {
            for x in 0..face_size {
                let brightness = (y as f32 / face_size as f32 * 80.0).round() as u8;
                let color = [
                    base[0].saturating_add(brightness / 4),
                    base[1].saturating_add(brightness / 5),
                    base[2].saturating_add(brightness / 6),
                    255,
                ];
                image.put_pixel(x, y, Rgba(color));
            }
        }
        image
    });
    let face_refs: [&RgbaImage; 6] = [
        &face_images[0],
        &face_images[1],
        &face_images[2],
        &face_images[3],
        &face_images[4],
        &face_images[5],
    ];

    let panorama_width = 96;
    let panorama_height = 48;
    let panorama =
        cubemap_to_equirectangular_rgba8(face_refs, panorama_width, panorama_height, settings);
    let output_dir = tempdir()?;
    let panorama_path = output_dir.path().join("procedural_panorama.png");
    panorama.save(&panorama_path)?;
    assert!(panorama_path.exists());

    let check_dirs = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    for (dir, face_index) in check_dirs.iter().zip(0..6) {
        let uv = settings.direction_to_uv(*dir);
        let (px, py) = uv_to_pixel(uv, panorama_width, panorama_height);
        let pixel = panorama.get_pixel(px, py).0;
        let base = make_base_color(face_index);
        for (value, expected) in pixel[0..3].iter().zip(base.iter()) {
            let diff = i32::from(*value) - i32::from(*expected);
            assert!(
                diff.abs() <= 12,
                "panorama sample mismatch at face {}: {} vs {}",
                face_index,
                value,
                expected
            );
        }
    }

    let hdr_faces: [Vec<f32>; 6] = std::array::from_fn(|face_index| {
        let base = make_hdr_color(face_index);
        let mut data = Vec::with_capacity((face_size * face_size * 3) as usize);
        for _ in 0..(face_size * face_size) {
            data.extend_from_slice(&base);
        }
        data
    });
    let hdr_refs: [&[f32]; 6] = [
        &hdr_faces[0],
        &hdr_faces[1],
        &hdr_faces[2],
        &hdr_faces[3],
        &hdr_faces[4],
        &hdr_faces[5],
    ];

    let panorama_hdr = cubemap_to_equirectangular_hdr(
        hdr_refs,
        face_size,
        panorama_width,
        panorama_height,
        settings,
    );
    let hdr_path = output_dir.path().join("building_capture.hdr");
    write_hdr(&hdr_path, panorama_width, panorama_height, &panorama_hdr)?;
    assert!(hdr_path.exists());

    for (dir, face_index) in check_dirs.iter().zip(0..6) {
        let uv = settings.direction_to_uv(*dir);
        let (px, py) = uv_to_pixel(uv, panorama_width, panorama_height);
        let idx = ((py * panorama_width + px) * 3) as usize;
        let sample = &panorama_hdr[idx..idx + 3];
        let expected = make_hdr_color(face_index);
        for (value, expected_value) in sample.iter().zip(expected.iter()) {
            assert!(
                (value - expected_value).abs() < 1.0e-3,
                "hdr sample mismatch at face {}: {:?} vs {:?}",
                face_index,
                sample,
                expected
            );
        }
    }

    Ok(())
}

fn write_hdr(path: &Path, width: u32, height: u32, data: &[f32]) -> Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    let encoder = HdrEncoder::new(&mut writer);
    assert_eq!(
        data.len(),
        (width as usize) * (height as usize) * 3,
        "hdr data length mismatch"
    );
    let pixels: Vec<Rgb<f32>> = data
        .chunks_exact(3)
        .map(|chunk| Rgb([chunk[0], chunk[1], chunk[2]]))
        .collect();
    encoder.encode(&pixels, width as usize, height as usize)?;
    writer.flush()?;
    Ok(())
}
