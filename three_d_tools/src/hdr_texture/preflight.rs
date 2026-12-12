//! Allocation-controlling header checks, adapted from Arena's bounded EXR profile.
//! This module is pure source parsing; Arena/renderer/Host are not dependencies.
use super::{HdrSourceFormat, HdrTextureEstimate};
use crate::{
    ImportControl, ImportError, ImportLimits, ImportResult,
    types::{invalid, require},
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_SOURCE: usize = 64 * 1024 * 1024;
const MAX_PIXELS: u64 = 4_194_304;
const MAX_DIMENSION: u32 = 8192;
const MAX_METADATA: usize = 2 * 1024 * 1024;
const STANDARD: [f32; 8] = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290];

pub(super) struct Header {
    pub estimate: HdrTextureEstimate,
    pub alpha_discarded: bool,
    pub assumed_primaries: bool,
}
struct Shape {
    format: HdrSourceFormat,
    width: u32,
    height: u32,
    header_bytes: u64,
    block_bytes: u64,
    block_count: u64,
    decoder_fixed_bytes: u64,
    alpha: bool,
    assumed_primaries: bool,
}
fn unsupported(message: &str) -> ImportError {
    ImportError::Unsupported(message.into())
}
fn plus(a: u64, b: u64) -> ImportResult<u64> {
    a.checked_add(b)
        .ok_or(ImportError::Budget("HDR size overflow"))
}
fn times(a: u64, b: u64) -> ImportResult<u64> {
    a.checked_mul(b)
        .ok_or(ImportError::Budget("HDR size overflow"))
}
fn dimensions(width: u32, height: u32, limits: &ImportLimits) -> ImportResult<u64> {
    require(width != 0 && height != 0, "HDR image is empty")?;
    if width > MAX_DIMENSION.min(limits.max_image_dimension)
        || height > MAX_DIMENSION.min(limits.max_image_dimension)
    {
        return Err(ImportError::Budget("HDR dimensions"));
    }
    let pixels = times(width as u64, height as u64)?;
    if pixels > limits.max_image_pixels {
        return Err(ImportError::Budget("HDR pixels"));
    }
    Ok(pixels)
}
pub(super) fn inspect(
    bytes: &[u8],
    limits: &ImportLimits,
    control: &ImportControl<'_>,
) -> ImportResult<Header> {
    inspect_with_pixel_cap(bytes, limits, control, MAX_PIXELS)
}

// A 4K equirectangular preview has 4096 × 2048 pixels. Project texture import retains
// its existing canonical-output limit; both paths use the same checked admission.
pub(super) fn inspect_environment(
    bytes: &[u8],
    limits: &ImportLimits,
    control: &ImportControl<'_>,
) -> ImportResult<Header> {
    inspect_with_pixel_cap(bytes, limits, control, 4096 * 2048)
}

fn inspect_with_pixel_cap(
    bytes: &[u8],
    limits: &ImportLimits,
    control: &ImportControl<'_>,
    pixel_cap: u64,
) -> ImportResult<Header> {
    let bounded = ImportLimits {
        max_image_pixels: limits.max_image_pixels.min(pixel_cap),
        ..limits.clone()
    };
    let limits = &bounded;
    control.check()?;
    require(!bytes.is_empty(), "empty HDR source")?;
    if bytes.len() > MAX_SOURCE
        || bytes.len() as u64 > limits.max_root_bytes
        || bytes.len() as u64 > limits.max_input_bytes
    {
        return Err(ImportError::Budget("HDR source bytes"));
    }
    // Reserve enough for the bounded borrowed-attribute inventory before parsing it.
    // Full decoder admission below includes its copied/typed metadata as well.
    if plus(bytes.len() as u64, 64 * 1024)? > limits.max_working_bytes {
        return Err(ImportError::Budget("HDR header working bytes"));
    }
    let shape = if bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        exr(bytes, limits, control)?
    } else {
        rgbe(bytes, limits, control)?
    };
    let pixels = dimensions(shape.width, shape.height, limits)?;
    let float_bytes = times(pixels, 12)?;
    let canonical_bytes = times(pixels, 8)?;
    let decoded_bytes = plus(float_bytes, canonical_bytes)?;
    if decoded_bytes > limits.max_decoded_bytes {
        return Err(ImportError::Budget("HDR decoded bytes"));
    }
    // The supplied source, its retained Sink copy, full RGB32 output, decoder RGB32
    // copy, codec block scratch, complete Sink pixel output and half/copy block overlap.
    // Third-party codec allocations remain a conservative admission, not a hard allocator.
    let pixel_block = (limits.block_bytes / 8) * 8;
    require(
        pixel_block != 0,
        "HDR output block must contain a complete pixel",
    )?;
    let pack_bytes = canonical_bytes.min(pixel_block as u64);
    let metadata_bytes = plus(times(shape.header_bytes, 8)?, times(shape.block_count, 32)?)?;
    let decoder_bytes = plus(times(shape.block_bytes, 8)?, shape.decoder_fixed_bytes)?;
    let mut working_bytes = [
        times(bytes.len() as u64, 2)?,
        times(float_bytes, 2)?,
        canonical_bytes,
        times(pack_bytes, 2)?,
        metadata_bytes,
        decoder_bytes,
    ]
    .into_iter()
    .try_fold(0, plus)?;
    let output_bytes = plus(bytes.len() as u64, canonical_bytes)?;
    let output_blocks = plus(
        (bytes.len() as u64).div_ceil(limits.block_bytes as u64),
        canonical_bytes.div_ceil(pixel_block as u64),
    )?;
    // Bound draft/chunk records, descriptor serialization and source retention records.
    working_bytes = plus(
        working_bytes,
        plus(times(output_blocks, 1024)?, 128 * 1024)?,
    )?;
    if working_bytes > limits.max_working_bytes {
        return Err(ImportError::Budget("HDR working bytes"));
    }
    if output_bytes > limits.max_output_bytes {
        return Err(ImportError::Budget("HDR output bytes"));
    }
    if output_blocks > limits.max_output_blocks as u64 {
        return Err(ImportError::Budget("HDR output blocks"));
    }
    if limits.max_assets == 0 || limits.max_objects == 0 {
        return Err(ImportError::Budget("HDR output assets/objects"));
    }
    Ok(Header {
        estimate: HdrTextureEstimate {
            format: shape.format,
            width: shape.width,
            height: shape.height,
            source_bytes: bytes.len() as u64,
            rgb32_bytes: float_bytes,
            canonical_bytes,
            decoded_bytes,
            working_bytes,
            output_bytes,
            output_blocks,
        },
        alpha_discarded: shape.alpha,
        assumed_primaries: shape.assumed_primaries,
    })
}
fn rgbe(bytes: &[u8], limits: &ImportLimits, control: &ImportControl<'_>) -> ImportResult<Shape> {
    let mut cursor = 0;
    let mut line = || -> ImportResult<&[u8]> {
        control.check()?;
        let end = bytes
            .get(cursor..)
            .and_then(|v| v.iter().take(16 * 1024).position(|b| *b == b'\n'))
            .ok_or_else(|| invalid("truncated or oversized RGBE header line"))?;
        let value = &bytes[cursor..cursor + end];
        cursor += end + 1;
        if cursor > 64 * 1024 || cursor as u64 > limits.max_json_bytes {
            return Err(ImportError::Budget("RGBE header bytes"));
        }
        require(
            !value.ends_with(b"\r"),
            "RGBE profile requires LF header lines",
        )?;
        Ok(value)
    };
    require(
        line()? == b"#?RADIANCE",
        "HDR input requires Radiance RGBE or OpenEXR signature",
    )?;
    let mut attributes = BTreeSet::new();
    let mut format = false;
    let mut primaries = false;
    let mut count = 0;
    loop {
        let raw = line()?;
        if raw.is_empty() {
            break;
        }
        count += 1;
        if count > 128 {
            return Err(ImportError::Budget("RGBE header attributes"));
        }
        if raw.starts_with(b"#") {
            continue;
        }
        let text = std::str::from_utf8(raw).map_err(|_| invalid("RGBE header must be UTF-8"))?;
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if matches!(
            key,
            "FORMAT" | "PRIMARIES" | "EXPOSURE" | "COLORCORR" | "PIXASPECT" | "GAMMA"
        ) && !attributes.insert(key)
        {
            return Err(invalid("duplicate RGBE color/profile attribute"));
        }
        match key {
            "FORMAT" => {
                if value != "32-bit_rle_rgbe" {
                    return Err(unsupported("HDR profile requires RGBE, not XYZE"));
                }
                format = true;
            }
            "PRIMARIES" => {
                standard_numbers(value)?;
                primaries = true;
            }
            "EXPOSURE" | "PIXASPECT" | "GAMMA" => {
                if value.parse::<f32>().ok() != Some(1.) {
                    return Err(unsupported(
                        "HDR profile requires unit exposure, pixel aspect and gamma",
                    ));
                }
            }
            "COLORCORR" => {
                let values = value
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| invalid("invalid RGBE COLORCORR"))?;
                if values != [1., 1., 1.] {
                    return Err(unsupported(
                        "HDR profile requires unit RGBE color correction",
                    ));
                }
            }
            _ => {}
        }
    }
    require(format, "RGBE header must declare FORMAT")?;
    let raw = line()?;
    let text = std::str::from_utf8(raw).map_err(|_| invalid("invalid RGBE dimensions"))?;
    let mut parts = text.split_whitespace();
    require(
        parts.next() == Some("-Y"),
        "RGBE requires top-left -Y +X orientation",
    )?;
    let height = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .ok_or_else(|| invalid("invalid RGBE height"))?;
    require(
        parts.next() == Some("+X"),
        "RGBE requires top-left -Y +X orientation",
    )?;
    let width = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .ok_or_else(|| invalid("invalid RGBE width"))?;
    require(parts.next().is_none(), "extra RGBE dimension fields")?;
    dimensions(width, height, limits)?;
    Ok(Shape {
        format: HdrSourceFormat::RadianceRgbe,
        width,
        height,
        header_bytes: cursor as u64,
        block_bytes: width as u64 * 4,
        block_count: height as u64,
        decoder_fixed_bytes: 1024 * 1024,
        alpha: false,
        assumed_primaries: !primaries,
    })
}
fn standard_numbers(value: &str) -> ImportResult<()> {
    let mut values = value.split_whitespace();
    for expected in STANDARD {
        let value = values
            .next()
            .and_then(|s| s.parse::<f32>().ok())
            .ok_or_else(|| invalid("invalid HDR primaries"))?;
        if !value.is_finite() || (value - expected).abs() > 1e-4 {
            return Err(unsupported(
                "HDR profile requires linear Rec.709/D65 RGB primaries",
            ));
        }
    }
    require(values.next().is_none(), "extra HDR primary coordinates")
}
fn exr(bytes: &[u8], limits: &ImportLimits, control: &ImportControl<'_>) -> ImportResult<Shape> {
    require(bytes.len() >= 9, "truncated EXR signature/version")?;
    let version = read_u32_le(&bytes[4..8])?;
    if version & 255 != 2 || version & !(255 | 0x200 | 0x400) != 0 {
        return Err(unsupported(
            "deep, multipart or unknown-version EXR is outside the HDR profile",
        ));
    }
    let tiled = version & 0x200 != 0;
    let mut cursor = 8;
    let mut attrs = BTreeMap::new();
    let mut metadata_items = 0;
    loop {
        control.check()?;
        let name = cstring(bytes, &mut cursor)?;
        if name.is_empty() {
            break;
        }
        let kind = cstring(bytes, &mut cursor)?;
        let count = read_u32_le(take(bytes, &mut cursor, 4)?)? as usize;
        if count > 1024 * 1024
            || cursor
                .checked_add(count)
                .is_none_or(|n| n > MAX_METADATA || n as u64 > limits.max_json_bytes)
            || attrs.len() >= 128
        {
            return Err(ImportError::Budget("EXR metadata"));
        }
        let value = take(bytes, &mut cursor, count)?;
        validate_attribute_payload(name, kind, value, &mut metadata_items, control)?;
        require(
            attrs.insert(name, (kind, value)).is_none(),
            "duplicate EXR attribute",
        )?;
    }
    let attribute = |name: &[u8], kind: &[u8]| -> ImportResult<&[u8]> {
        let (actual, value) = attrs
            .get(name)
            .ok_or_else(|| invalid("missing required EXR attribute"))?;
        require(*actual == kind, "invalid EXR attribute type")?;
        Ok(value)
    };
    let compression = attribute(b"compression", b"compression")?;
    if compression.len() != 1 || compression[0] > 7 {
        return Err(unsupported(
            "EXR DWA/HTJ2K/unknown compression is outside the bounded HDR profile",
        ));
    }
    let window = attribute(b"dataWindow", b"box2i")?;
    if window.len() != 16 || attribute(b"displayWindow", b"box2i")? != window {
        return Err(unsupported(
            "EXR data/display windows must coincide; implicit crop is unsupported",
        ));
    }
    let word = |at: usize| -> ImportResult<i64> { Ok(read_i32_le(&window[at..at + 4])? as i64) };
    let width =
        u32::try_from(word(8)? - word(0)? + 1).map_err(|_| invalid("EXR width overflow"))?;
    let height =
        u32::try_from(word(12)? - word(4)? + 1).map_err(|_| invalid("EXR height overflow"))?;
    dimensions(width, height, limits)?;
    let channels = attribute(b"channels", b"chlist")?;
    let mut at = 0;
    let mut names = BTreeSet::new();
    let mut pixel_bytes = 0;
    loop {
        control.check()?;
        let name = cstring(channels, &mut at)?;
        if name.is_empty() {
            break;
        }
        if !matches!(name, b"R" | b"G" | b"B" | b"A") || !names.insert(name) {
            return Err(unsupported("EXR requires unique unlayered RGB(A) channels"));
        }
        let record = take(channels, &mut at, 16)?;
        let sample = read_u32_le(&record[..4])?;
        if !matches!(sample, 1 | 2)
            || record[4] > 1
            || record[5..8] != [0; 3]
            || record[8..12] != 1u32.to_le_bytes()
            || record[12..16] != 1u32.to_le_bytes()
        {
            return Err(unsupported(
                "EXR channels must be full-resolution half/float",
            ));
        }
        pixel_bytes += if sample == 1 { 2 } else { 4 };
    }
    require(
        at == channels.len()
            && [b"R".as_slice(), b"G", b"B"]
                .iter()
                .all(|n| names.contains(n)),
        "EXR requires RGB channels",
    )?;
    let lines = match compression[0] {
        0..=2 => 1,
        3 | 5 => 16,
        _ => 32,
    };
    let mut tile_size = None;
    let (block_pixels, block_count) = if let Some((kind, tiles)) = attrs.get(b"tiles".as_slice()) {
        if !tiled || *kind != b"tiledesc" || tiles.len() != 9 || tiles[8] != 0 {
            return Err(unsupported(
                "EXR mip/rip levels or inconsistent tile flags are unsupported",
            ));
        }
        let tw = read_u32_le(&tiles[..4])? as u64;
        let th = read_u32_le(&tiles[4..8])? as u64;
        if tw == 0 || th == 0 || tw > 8192 || th > 8192 || tw * th > 262_144 {
            return Err(ImportError::Budget("EXR tile pixels"));
        }
        let count = (width as u64).div_ceil(tw) * (height as u64).div_ceil(th);
        if count > 65_536 {
            return Err(ImportError::Budget("EXR tile count"));
        }
        tile_size = Some((tw, th));
        (tw * th, count)
    } else {
        require(!tiled, "EXR tiled flag requires tile description")?;
        (width as u64 * lines, (height as u64).div_ceil(lines))
    };
    if let Some((kind, count)) = attrs.get(b"chunkCount".as_slice()) {
        require(
            *kind == b"int" && count.len() == 4 && read_u32_le(count)? as u64 == block_count,
            "EXR chunkCount differs from bounded layout",
        )?;
    }
    let order = attribute(b"lineOrder", b"lineOrder")?;
    require(order.len() == 1 && order[0] <= 2, "invalid EXR line order")?;
    let aspect = attribute(b"pixelAspectRatio", b"float")?;
    if aspect.len() != 4 || read_f32_le(aspect)? != 1. {
        return Err(unsupported("HDR profile requires square EXR pixels"));
    }
    if let Some((kind, value)) = attrs.get(b"type".as_slice()) {
        require(
            *kind == b"string"
                && *value
                    == if tiled {
                        b"tiledimage".as_slice()
                    } else {
                        b"scanlineimage".as_slice()
                    },
            "EXR image type does not match flat single-level profile",
        )?;
    }
    let primaries = attrs.get(b"chromaticities".as_slice());
    if let Some((kind, value)) = primaries
        && (*kind != b"chromaticities"
            || value.len() != 32
            || value.as_chunks::<4>().0.iter().zip(STANDARD).any(|(v, e)| {
                let v = f32::from_le_bytes(*v);
                !v.is_finite() || (v - e).abs() > 1e-4
            }))
    {
        return Err(unsupported(
            "EXR HDR profile requires linear Rec.709/D65 RGB",
        ));
    }
    // Validate table entries and each length/coordinate before the decoder can
    // allocate compressed blocks. Unique nonoverlapping chunks cannot silently
    // decode the same area twice and leave another area at zero.
    let table_bytes =
        usize::try_from(block_count * 8).map_err(|_| ImportError::Budget("EXR offset table"))?;
    if plus(plus(bytes.len() as u64, 64 * 1024)?, block_count * 16)? > limits.max_working_bytes {
        return Err(ImportError::Budget("EXR offset inventory working bytes"));
    }
    let table = take(bytes, &mut cursor, table_bytes)?;
    let mut ranges = Vec::new();
    ranges
        .try_reserve_exact(block_count as usize)
        .map_err(|_| ImportError::Budget("EXR offset inventory allocation"))?;
    for (index, offset) in table.as_chunks::<8>().0.iter().enumerate() {
        control.check()?;
        let offset = u64::from_le_bytes(*offset);
        require(
            offset >= cursor as u64 && offset < bytes.len() as u64,
            "EXR chunk offset outside source payload",
        )?;
        let mut at = offset as usize;
        let actual_pixels = if let Some((tw, th)) = tile_size {
            let coordinate = take(bytes, &mut at, 16)?;
            let x = read_u32_le(&coordinate[..4])? as u64;
            let y = read_u32_le(&coordinate[4..8])? as u64;
            let columns = (width as u64).div_ceil(tw);
            require(
                x == index as u64 % columns
                    && y == index as u64 / columns
                    && coordinate[8..] == [0; 8],
                "EXR tile coordinate or level differs from its offset-table slot",
            )?;
            (width as u64 - x * tw).min(tw) * (height as u64 - y * th).min(th)
        } else {
            let y = read_i32_le(take(bytes, &mut at, 4)?)? as i64;
            require(
                y == word(4)? + index as i64 * lines as i64,
                "EXR scanline differs from its offset-table slot",
            )?;
            width as u64 * (height as u64 - index as u64 * lines).min(lines)
        };
        let length = read_u32_le(take(bytes, &mut at, 4)?)? as u64;
        require(
            length > 0 && length <= block_pixels * pixel_bytes,
            "EXR compressed block exceeds bounded channel layout",
        )?;
        if compression[0] == 0 {
            require(
                length == actual_pixels * pixel_bytes,
                "EXR uncompressed block length differs from its channel layout",
            )?;
        }
        let payload = take(bytes, &mut at, length as usize)?;
        if compression[0] == 1 {
            validate_rle(payload, actual_pixels * pixel_bytes, control)?;
        }
        ranges.push((offset, at as u64));
    }
    ranges.sort_unstable();
    require(
        ranges.windows(2).all(|v| v[0].1 <= v[1].0),
        "EXR chunks overlap or repeat",
    )?;
    Ok(Shape {
        format: HdrSourceFormat::OpenExr,
        width,
        height,
        header_bytes: cursor as u64,
        block_bytes: block_pixels * pixel_bytes,
        block_count,
        // Locked exr 1.74.2, 64-bit Code=32/SmallVec=24:
        // encoding 524296 + decoding 524288 + lookup 131072 + bitmap 8192
        // = 1187848 bytes, plus <524296 for spilled long-code capacities.
        // Reserve 2 MiB independently of block scratch; no increase to limits.
        decoder_fixed_bytes: if compression[0] == 4 {
            2 * 1024 * 1024
        } else {
            1024 * 1024
        },
        alpha: names.contains(b"A".as_slice()),
        assumed_primaries: primaries.is_none(),
    })
}
// exr 1.74.2 RLE stops at `len == expected`, not `len >= expected`.
// A token that overshoots must be rejected before its decoder can grow a Vec.
fn validate_rle(payload: &[u8], expected: u64, control: &ImportControl<'_>) -> ImportResult<()> {
    if payload.len() as u64 == expected {
        return Ok(());
    } // specified raw fallback
    let mut at = 0;
    let mut decoded = 0u64;
    while at < payload.len() {
        control.check()?;
        let token = payload[at] as i8;
        at += 1;
        let amount = if token < 0 {
            let amount = -(token as i16) as usize;
            require(
                at.checked_add(amount)
                    .is_some_and(|end| end <= payload.len()),
                "truncated EXR RLE literal",
            )?;
            at += amount;
            amount as u64
        } else {
            require(at < payload.len(), "truncated EXR RLE repeat")?;
            at += 1;
            token as u64 + 1
        };
        decoded = decoded
            .checked_add(amount)
            .ok_or(ImportError::Budget("EXR RLE expanded bytes"))?;
        if decoded > expected {
            return Err(ImportError::Budget("EXR RLE expanded bytes"));
        }
    }
    require(
        decoded == expected,
        "EXR RLE output length differs from bounded pixel layout",
    )
}
// image/exr eagerly interprets typed optional metadata. In particular, tiny
// malformed preview/stringvector attributes must not authorize large Vecs.
fn validate_attribute_payload(
    name: &[u8],
    kind: &[u8],
    value: &[u8],
    metadata_items: &mut usize,
    control: &ImportControl<'_>,
) -> ImportResult<()> {
    match kind {
        b"preview" => {
            require(value.len() >= 8, "truncated EXR preview metadata")?;
            let width = read_u32_le(&value[..4])? as u64;
            let height = read_u32_le(&value[4..8])? as u64;
            let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4));
            require(
                width != 0 && height != 0 && bytes == Some(value.len() as u64 - 8),
                "EXR preview dimensions differ from bounded metadata payload",
            )?;
        }
        b"stringvector" => {
            let mut at = 0;
            while at < value.len() {
                control.check()?;
                *metadata_items += 1;
                if *metadata_items > 4096 {
                    return Err(ImportError::Budget("EXR metadata string items"));
                }
                let len = read_i32_le(take(value, &mut at, 4)?)?;
                require(len >= 0, "negative EXR metadata string length")?;
                take(value, &mut at, len as usize)?;
            }
        }
        b"chlist" if name != b"channels" => {
            return Err(unsupported(
                "additional EXR channel-list attributes are outside the HDR profile",
            ));
        }
        _ => {}
    }
    Ok(())
}
fn read_u32_le(slice: &[u8]) -> ImportResult<u32> {
    let bytes: [u8; 4] = slice
        .try_into()
        .map_err(|_| invalid("truncated EXR u32 field"))?;
    Ok(u32::from_le_bytes(bytes))
}
fn read_i32_le(slice: &[u8]) -> ImportResult<i32> {
    let bytes: [u8; 4] = slice
        .try_into()
        .map_err(|_| invalid("truncated EXR i32 field"))?;
    Ok(i32::from_le_bytes(bytes))
}
fn read_f32_le(slice: &[u8]) -> ImportResult<f32> {
    let bytes: [u8; 4] = slice
        .try_into()
        .map_err(|_| invalid("truncated EXR f32 field"))?;
    Ok(f32::from_le_bytes(bytes))
}
fn take<'a>(bytes: &'a [u8], cursor: &mut usize, count: usize) -> ImportResult<&'a [u8]> {
    let end = cursor
        .checked_add(count)
        .ok_or_else(|| invalid("HDR offset overflow"))?;
    let value = bytes
        .get(*cursor..end)
        .ok_or_else(|| invalid("truncated EXR metadata"))?;
    *cursor = end;
    Ok(value)
}
fn cstring<'a>(bytes: &'a [u8], cursor: &mut usize) -> ImportResult<&'a [u8]> {
    let count = bytes
        .get(*cursor..)
        .and_then(|v| v.iter().take(256).position(|v| *v == 0))
        .ok_or_else(|| invalid("EXR name exceeds 255 bytes or is truncated"))?;
    let value = take(bytes, cursor, count)?;
    take(bytes, cursor, 1)?;
    Ok(value)
}
