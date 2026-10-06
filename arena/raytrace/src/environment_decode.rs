//! Bounded, scene-linear environment decoding. Host bytes are never author resources.
use crate::input::{TraceEnvironment, TraceResult};
use image::ImageDecoder;
use std::io::Cursor;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_PIXELS: u64 = 4_194_304;

pub fn import_hdr(bytes: &[u8]) -> TraceResult<TraceEnvironment> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("HDR source exceeds byte budget or is empty".into());
    }
    decode(image::codecs::hdr::HdrDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?)
}

pub fn import_environment(bytes: &[u8]) -> TraceResult<TraceEnvironment> {
    if bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        preflight_exr(bytes)?;
        decode(
            image::codecs::openexr::OpenExrDecoder::with_alpha_preference(
                Cursor::new(bytes),
                Some(false),
            )
            .map_err(|e| e.to_string())?,
        )
    } else {
        import_hdr(bytes)
    }
}

fn decode(decoder: impl ImageDecoder) -> TraceResult<TraceEnvironment> {
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width as u64 * height as u64 > MAX_PIXELS
        || decoder.total_bytes() > MAX_BYTES as u64
    {
        return Err("Environment pixel budget exceeded".into());
    }
    let image = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| e.to_string())?
        .into_rgb32f();
    let pixels: Vec<_> = image.pixels().map(|p| p.0).collect();
    if pixels.iter().flatten().any(|v| !v.is_finite() || *v < 0.) {
        return Err("Non-finite or negative environment radiance".into());
    }
    Ok(TraceEnvironment {
        width,
        height,
        pixels,
        intensity: 1.,
        rotation: 0.,
    })
}

/// Inspect all allocation-controlling attributes before the EXR library reads metadata.
/// One RGB(A) layer, full-resolution channels, coincident windows, single mip only.
pub fn preflight_exr(bytes: &[u8]) -> TraceResult<()> {
    if bytes.len() < 9 || bytes.len() > MAX_BYTES || !bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        return Err("Invalid EXR byte budget or signature".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version & 255 != 2 || version & !(255 | 0x200 | 0x400) != 0 {
        return Err("Deep or multipart EXR is not an environment input".into());
    }
    let mut cursor = 8;
    let mut attrs = std::collections::BTreeMap::new();
    loop {
        let name = cstring(bytes, &mut cursor)?;
        if name.is_empty() {
            break;
        }
        let kind = cstring(bytes, &mut cursor)?;
        let count = u32::from_le_bytes(take(bytes, &mut cursor, 4)?.try_into().unwrap()) as usize;
        if count > 1024 * 1024
            || cursor
                .checked_add(count)
                .is_none_or(|end| end > 2 * 1024 * 1024)
            || attrs.len() >= 128
        {
            return Err("EXR metadata budget exceeded".into());
        }
        let value = take(bytes, &mut cursor, count)?;
        if attrs.insert(name, (kind, value)).is_some() {
            return Err("Duplicate EXR attribute".into());
        }
    }
    let attribute = |name: &str, kind: &str| -> TraceResult<&[u8]> {
        let (actual, value) = attrs
            .get(name.as_bytes())
            .ok_or_else(|| format!("EXR missing {name}"))?;
        if *actual != kind.as_bytes() {
            return Err(format!("Invalid EXR {name} type"));
        }
        Ok(value)
    };
    let compression = attribute("compression", "compression")?;
    if compression.len() != 1 || compression[0] > 7 {
        return Err("EXR DWA/HTJ2K compression is outside the bounded environment profile".into());
    }
    let window = attribute("dataWindow", "box2i")?;
    if window.len() != 16 || attribute("displayWindow", "box2i")? != window {
        return Err("EXR windows must coincide; implicit crop is unsupported".into());
    }
    let words: Vec<_> = window
        .chunks_exact(4)
        .map(|v| i32::from_le_bytes(v.try_into().unwrap()) as i64)
        .collect();
    let width = words[2] - words[0] + 1;
    let height = words[3] - words[1] + 1;
    if width <= 0
        || height <= 0
        || width > 8192
        || height > 8192
        || width
            .checked_mul(height)
            .is_none_or(|n| n > MAX_PIXELS as i64)
    {
        return Err("EXR data window exceeds pixel budget".into());
    }
    let channels = attribute("channels", "chlist")?;
    let mut at = 0;
    let mut names = std::collections::BTreeSet::new();
    loop {
        let name = cstring(channels, &mut at)?;
        if name.is_empty() {
            break;
        }
        if !matches!(name, b"R" | b"G" | b"B" | b"A") || !names.insert(name) {
            return Err("EXR requires unique RGB(A) channels".into());
        }
        let record = take(channels, &mut at, 16)?;
        let pixel_type = u32::from_le_bytes(record[..4].try_into().unwrap());
        if !matches!(pixel_type, 1 | 2)
            || record[8..12] != 1u32.to_le_bytes()
            || record[12..16] != 1u32.to_le_bytes()
        {
            return Err("EXR channels must be full-resolution half/float".into());
        }
    }
    if at != channels.len()
        || ![b"R".as_slice(), b"G", b"B"]
            .iter()
            .all(|name| names.contains(name))
    {
        return Err("EXR requires RGB channels".into());
    }
    if let Some((kind, tiles)) = attrs.get(b"tiles".as_slice()) {
        if *kind != b"tiledesc" || tiles.len() != 9 || tiles[8] != 0 {
            return Err("EXR mip/rip maps are unsupported for environment input".into());
        }
        let tile_width = u32::from_le_bytes(tiles[..4].try_into().unwrap()) as u64;
        let tile_height = u32::from_le_bytes(tiles[4..8].try_into().unwrap()) as u64;
        if tile_width == 0
            || tile_height == 0
            || tile_width > 8192
            || tile_height > 8192
            || tile_width * tile_height > 262_144
            || (width as u64).div_ceil(tile_width) * (height as u64).div_ceil(tile_height) > 65_536
        {
            return Err("EXR tile/block metadata budget exceeded".into());
        }
    }
    if let Some((kind, value)) = attrs.get(b"chromaticities".as_slice()) {
        let standard = [0.64f32, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290];
        if *kind != b"chromaticities"
            || value.len() != 32
            || value.chunks_exact(4).zip(standard).any(|(v, expected)| {
                (f32::from_le_bytes(v.try_into().unwrap()) - expected).abs() > 1e-4
                    || !f32::from_le_bytes(v.try_into().unwrap()).is_finite()
            })
        {
            return Err("EXR environment must use linear Rec.709/D65 RGB".into());
        }
    }
    Ok(())
}
fn take<'a>(bytes: &'a [u8], cursor: &mut usize, count: usize) -> TraceResult<&'a [u8]> {
    let end = cursor.checked_add(count).ok_or("EXR offset overflow")?;
    let value = bytes.get(*cursor..end).ok_or("Truncated EXR metadata")?;
    *cursor = end;
    Ok(value)
}
fn cstring<'a>(bytes: &'a [u8], cursor: &mut usize) -> TraceResult<&'a [u8]> {
    let remaining = bytes.get(*cursor..).ok_or("Truncated EXR name")?;
    let count = remaining
        .iter()
        .take(256)
        .position(|v| *v == 0)
        .ok_or("EXR name exceeds 255 bytes")?;
    let value = take(bytes, cursor, count)?;
    take(bytes, cursor, 1)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn exr(values: &[f32]) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        image::ImageEncoder::write_image(
            image::codecs::openexr::OpenExrEncoder::new(&mut buffer),
            bytemuck::cast_slice(values),
            2,
            1,
            image::ExtendedColorType::Rgb32F,
        )
        .unwrap();
        buffer.into_inner()
    }
    #[test]
    fn exr_retains_float_range_and_rejects_invalid_radiance() {
        let env = import_environment(&exr(&[0.25, 1., 16., 0., 4., 2.])).unwrap();
        assert_eq!((env.width, env.height), (2, 1));
        assert_eq!(env.pixels[0], [0.25, 1., 16.]);
        for v in [f32::NAN, f32::INFINITY, -1.] {
            assert!(import_environment(&exr(&[v, 0., 0., 0., 0., 0.])).is_err());
        }
    }
    #[test]
    fn exr_header_budgets_precede_pixel_allocation() {
        let valid = exr(&[1.; 6]);
        for cut in [0, 7, 8, 20, valid.len() / 2] {
            assert!(import_environment(&valid[..cut]).is_err());
        }
        let mut dwa = valid.clone();
        let compression_at = dwa
            .windows(b"compression\0compression\0".len())
            .position(|v| v == b"compression\0compression\0")
            .unwrap()
            + b"compression\0compression\0".len()
            + 4;
        dwa[compression_at] = 8;
        assert!(preflight_exr(&dwa).unwrap_err().contains("DWA"));
        let mut multipart = valid.clone();
        multipart[5] |= 0x10;
        assert!(preflight_exr(&multipart).is_err());
        let mut large = valid.clone();
        let needle = b"dataWindow\0box2i\0";
        let at = large
            .windows(needle.len())
            .position(|v| v == needle)
            .unwrap()
            + needle.len()
            + 4;
        large[at + 8..at + 12].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(preflight_exr(&large).is_err());
        // A tiny data window must not authorize gigabyte-size compressed tile allocations.
        let mut tiled = valid.clone();
        tiled[5] |= 2;
        if let Some(at) = tiled.windows(6).position(|v| v == b"tiles\0") {
            let payload = at + b"tiles\0tiledesc\0".len() + 4;
            tiled[payload..payload + 4].copy_from_slice(&100_000u32.to_le_bytes());
            tiled[payload + 4..payload + 8].copy_from_slice(&100_000u32.to_le_bytes());
        } else {
            let mut attr = b"tiles\0tiledesc\0".to_vec();
            attr.extend_from_slice(&9u32.to_le_bytes());
            attr.extend_from_slice(&100_000u32.to_le_bytes());
            attr.extend_from_slice(&100_000u32.to_le_bytes());
            attr.push(0);
            tiled.splice(8..8, attr);
        }
        assert!(preflight_exr(&tiled).is_err());
    }
}
