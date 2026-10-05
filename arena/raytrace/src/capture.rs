//! Host-only numeric QA captures in the standard NumPy .npy interchange format.
//! These derived buffers are not Cell author documents or project resources.
use crate::tracer::TraceImage;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

pub fn capture_snapshot(directory: &Path, image: &TraceImage) -> std::io::Result<()> {
    if image.invalid_samples != 0 {
        return Err(invalid("capture contains invalid shader samples"));
    }
    let count = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or_else(|| invalid("capture dimensions overflow"))?;
    if count == 0 || image.pixels.len() != count {
        return Err(invalid("capture pixel count"));
    }
    for channel in [&image.albedo, &image.normals].into_iter().flatten() {
        if channel.len() != count || channel.iter().flatten().any(|value| !value.is_finite()) {
            return Err(invalid("capture guide count or non-finite value"));
        }
    }
    if image
        .pixels
        .iter()
        .flatten()
        .any(|value| !value.is_finite())
    {
        return Err(invalid("capture non-finite radiance"));
    }
    // A snapshot is one generation. Refuse reuse so absent guides cannot inherit older files.
    if let Some(parent) = directory.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir(directory)?;
    write_npy(
        &directory.join("beauty-rgba.npy"),
        image.width,
        image.height,
        4,
        image.pixels.iter().flatten().copied(),
    )?;
    if let Some(albedo) = &image.albedo {
        write_npy(
            &directory.join("albedo-rgb.npy"),
            image.width,
            image.height,
            3,
            albedo.iter().flatten().copied(),
        )?;
    }
    if let Some(normals) = &image.normals {
        write_npy(
            &directory.join("normal-rgb.npy"),
            image.width,
            image.height,
            3,
            normals.iter().flatten().copied(),
        )?;
    }
    Ok(())
}
fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}
fn write_npy(
    path: &Path,
    width: u32,
    height: u32,
    channels: usize,
    values: impl Iterator<Item = f32>,
) -> std::io::Result<()> {
    let description = format!(
        "{{'descr': '<f4', 'fortran_order': False, 'shape': ({height}, {width}, {channels}), }}"
    );
    // NumPy v1: magic(6), version(2), little-endian header length(2), ASCII header.
    let padding = (64 - (10 + description.len() + 1) % 64) % 64;
    let header = format!("{description}{}\n", " ".repeat(padding));
    let length = u16::try_from(header.len()).map_err(|_| invalid("capture header too large"))?;
    let mut output = BufWriter::new(File::create(path)?);
    output.write_all(b"\x93NUMPY\x01\x00")?;
    output.write_all(&length.to_le_bytes())?;
    output.write_all(header.as_bytes())?;
    for value in values {
        output.write_all(&value.to_le_bytes())?;
    }
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn image() -> TraceImage {
        TraceImage {
            width: 1,
            height: 1,
            epoch: 1,
            pixels: vec![[0.25, 0.5, 1., 1.]],
            albedo: Some(vec![[1., 1., 1.]]),
            normals: Some(vec![[0., 1., 0.]]),
            samples: vec![16],
            invalid_samples: 0,
            debug_mode: 0,
            background_mode: 4,
        }
    }

    fn directory() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "cell-raytrace-capture-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn numpy_header_and_little_endian_values_match_the_interchange_format() {
        let directory = directory();
        capture_snapshot(&directory, &image()).unwrap();
        let bytes = std::fs::read(directory.join("beauty-rgba.npy")).unwrap();
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let header_len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        assert_eq!((10 + header_len) % 64, 0);
        let header = std::str::from_utf8(&bytes[10..10 + header_len]).unwrap();
        assert!(header.contains("'descr': '<f4'"));
        assert!(header.contains("'shape': (1, 1, 4)"));
        assert_eq!(
            &bytes[10 + header_len..14 + header_len],
            &0.25f32.to_le_bytes()
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn reuse_is_rejected_so_absent_guides_cannot_mix_generations() {
        let directory = directory();
        let mut frame = image();
        capture_snapshot(&directory, &frame).unwrap();
        frame.albedo = None;
        frame.normals = None;
        let error = capture_snapshot(&directory, &frame).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_samples_do_not_create_a_capture() {
        let directory = directory();
        let mut frame = image();
        frame.invalid_samples = 1;
        assert!(capture_snapshot(&directory, &frame).is_err());
        assert!(!directory.exists());
    }
}
