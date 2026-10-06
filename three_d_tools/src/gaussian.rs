//! Bounded Graphdeco PLY, 32-byte SPLAT and KSplat 0.0 / 0.1 conversion.
//! No file or project I/O.
use cell_3d::gaussian::{GaussianCloud, GaussianError, GaussianSplat, MAX_GAUSSIANS, SH_DC};
use std::collections::BTreeSet;

mod ksplat_v1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaussianFormat {
    Splat,
    Ply,
    Ksplat,
}
impl GaussianFormat {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "splat" => Some(Self::Splat),
            "ply" => Some(Self::Ply),
            "ksplat" => Some(Self::Ksplat),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GaussianDecodeLimits {
    pub max_source_bytes: usize,
    pub max_splats: usize,
}
impl Default for GaussianDecodeLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 128 * 1024 * 1024,
            max_splats: MAX_GAUSSIANS,
        }
    }
}
#[derive(Debug, thiserror::Error)]
pub enum GaussianDecodeError {
    #[error("Gaussian source exceeds 128 MiB or the configured count/byte budget")]
    Budget,
    #[error("Unsupported or malformed Gaussian source: {0}")]
    Format(&'static str),
    #[error(transparent)]
    Invalid(#[from] GaussianError),
}
type Result<T> = std::result::Result<T, GaussianDecodeError>;
fn bad(message: &'static str) -> GaussianDecodeError {
    GaussianDecodeError::Format(message)
}

/// Bounded allocation preflight using the same declared counts as the decoder.
/// This validates the header/count budget, not the full payload or point values.
/// The caller must still decode/validate and check actual retained capacity.
pub fn gaussian_splat_capacity(
    bytes: &[u8],
    format: GaussianFormat,
    limits: GaussianDecodeLimits,
) -> Result<usize> {
    if bytes.len() > limits.max_source_bytes.min(128 * 1024 * 1024) {
        return Err(GaussianDecodeError::Budget);
    }
    match format {
        GaussianFormat::Splat => splat_declared_count(bytes, limits),
        GaussianFormat::Ply => Ok(header(bytes, limits)?.count),
        GaussianFormat::Ksplat => ksplat_declared_count(bytes, limits),
    }
}

pub fn decode_gaussian(
    bytes: &[u8],
    format: GaussianFormat,
    limits: GaussianDecodeLimits,
) -> Result<GaussianCloud> {
    if bytes.len() > limits.max_source_bytes.min(128 * 1024 * 1024) {
        return Err(GaussianDecodeError::Budget);
    }
    match format {
        GaussianFormat::Splat => decode_splat(bytes, limits),
        GaussianFormat::Ply => decode_ply(bytes, limits),
        GaussianFormat::Ksplat => decode_ksplat(bytes, limits),
    }
}
fn check_count(count: usize, limits: GaussianDecodeLimits) -> Result<()> {
    if count == 0 {
        return Err(bad("empty cloud"));
    }
    if count > limits.max_splats.min(MAX_GAUSSIANS) {
        return Err(GaussianDecodeError::Budget);
    }
    Ok(())
}
fn empty_splat() -> GaussianSplat {
    GaussianSplat {
        position: [0.; 3],
        scale: [1.; 3],
        rotation_wxyz: [1., 0., 0., 0.],
        opacity: 1.,
        sh: [[0.; 3]; 16],
    }
}
fn splat_declared_count(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<usize> {
    if !bytes.len().is_multiple_of(32) {
        return Err(bad(".splat records must be exactly 32 bytes"));
    }
    let count = bytes.len() / 32;
    check_count(count, limits)?;
    Ok(count)
}
fn decode_splat(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<GaussianCloud> {
    let mut splats = Vec::with_capacity(splat_declared_count(bytes, limits)?);
    for row in bytes.as_chunks::<32>().0 {
        let mut point = empty_splat();
        for axis in 0..3 {
            point.position[axis] =
                f32::from_le_bytes(row[axis * 4..axis * 4 + 4].try_into().unwrap());
            point.scale[axis] =
                f32::from_le_bytes(row[12 + axis * 4..16 + axis * 4].try_into().unwrap());
            point.sh[0][axis] = (row[24 + axis] as f32 / 255. - 0.5) / SH_DC;
        }
        point.opacity = row[27] as f32 / 255.;
        point.rotation_wxyz = std::array::from_fn(|i| (row[28 + i] as f32 - 128.) / 128.);
        splats.push(point);
    }
    Ok(GaussianCloud::new(splats, 0)?)
}

const KSPLAT_HEADER_BYTES: usize = 1024;

/// Legacy SplatBuffer 0.0 stores separate position, scale, RGBA and wxyz arrays.
/// Compression 1 uses bucket-relative u16 positions and IEEE binary16 scales/rotations.
/// Version 0.1 uses the separate, section-based decoder.
fn ksplat_declared_count(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<usize> {
    if bytes.starts_with(&[0, 1]) {
        return ksplat_v1::declared_count(bytes, limits);
    }
    if bytes.len() < KSPLAT_HEADER_BYTES {
        return Err(bad("KSplat requires a 1024-byte header"));
    }
    if bytes[..3] != [0, 0, 0] || bytes[3] > 1 {
        return Err(bad(
            "supported KSplat versions: 0.0 (compression 0/1), 0.1 (compression 0/1/2)",
        ));
    }
    let count = u32_le(bytes, 4) as usize;
    // Validate declared allocation/iteration budgets even when every record is padding.
    check_count(count, limits)?;
    Ok(count)
}
fn decode_ksplat(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<GaussianCloud> {
    if bytes.starts_with(&[0, 1]) {
        return ksplat_v1::decode(bytes, limits);
    }
    let count = ksplat_declared_count(bytes, limits)?;
    let compressed = bytes[3] == 1;
    let bucket_size = u32_le(bytes, 8) as usize;
    let bucket_count = u32_le(bytes, 12) as usize;
    let block_size = f32_le(bytes, 16);
    let range = u32_le(bytes, 24);
    if compressed {
        if bucket_size == 0 || bucket_count == 0 || u32_le(bytes, 20) != 12 {
            return Err(bad("KSplat requires nonempty 12-byte position buckets"));
        }
        if !block_size.is_finite() || block_size <= 0. || !(1..=32767).contains(&range) {
            return Err(bad("invalid KSplat block size or quantization range"));
        }
        if bucket_size
            .checked_mul(bucket_count)
            .is_none_or(|n| n < count)
        {
            return Err(bad("KSplat bucket capacity is invalid"));
        }
    }
    let point_bytes = if compressed { 24 } else { 44 };
    let bucket_offset = count
        .checked_mul(point_bytes)
        .and_then(|n| n.checked_add(KSPLAT_HEADER_BYTES))
        .ok_or_else(|| bad("KSplat point byte count overflows"))?;
    let bucket_bytes = if compressed {
        bucket_count
            .checked_mul(12)
            .ok_or_else(|| bad("KSplat bucket byte count overflows"))?
    } else {
        0
    };
    if bucket_offset.checked_add(bucket_bytes) != Some(bytes.len()) {
        return Err(bad("KSplat length does not match its declared layout"));
    }
    if compressed {
        for bucket in bytes[bucket_offset..].as_chunks::<12>().0 {
            if (0..3).any(|axis| !f32_le(bucket, axis * 4).is_finite()) {
                return Err(bad("KSplat bucket center must be finite"));
            }
        }
    }
    let scalar_bytes = if compressed { 2 } else { 4 };
    let scale_offset = KSPLAT_HEADER_BYTES + count * scalar_bytes * 3;
    let color_offset = scale_offset + count * scalar_bytes * 3;
    let rotation_offset = color_offset + count * 4;
    let scalar = |offset| {
        if compressed {
            half_to_f32(u16_le(bytes, offset))
        } else {
            f32_le(bytes, offset)
        }
    };
    let mut splats = Vec::with_capacity(count);
    for index in 0..count {
        let rgba = &bytes[color_offset + index * 4..color_offset + index * 4 + 4];
        // Partial legacy buckets include alpha-zero padding with zero scale/quaternion.
        if rgba[3] == 0 {
            continue;
        }
        let mut point = empty_splat();
        for (axis, &channel) in rgba[..3].iter().enumerate() {
            let offset = KSPLAT_HEADER_BYTES + (index * 3 + axis) * scalar_bytes;
            point.position[axis] = if compressed {
                let center = f32_le(bytes, bucket_offset + (index / bucket_size) * 12 + axis * 4);
                ((f64::from(u16_le(bytes, offset)) - f64::from(range))
                    * (f64::from(block_size) / 2. / f64::from(range))
                    + f64::from(center)) as f32
            } else {
                f32_le(bytes, offset)
            };
            point.scale[axis] = scalar(scale_offset + (index * 3 + axis) * scalar_bytes);
            point.sh[0][axis] = (f32::from(channel) / 255. - 0.5) / SH_DC;
        }
        point.rotation_wxyz =
            std::array::from_fn(|axis| scalar(rotation_offset + (index * 4 + axis) * scalar_bytes));
        point.opacity = f32::from(rgba[3]) / 255.;
        splats.push(point);
    }
    Ok(GaussianCloud::new(splats, 0)?)
}

fn u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}
fn u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(u32_le(bytes, offset))
}
fn half_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = u32::from(bits & 0x03ff);
    match exponent {
        0 if mantissa == 0 => f32::from_bits(sign),
        0 => {
            let value = mantissa as f32 * 2.0_f32.powi(-24);
            if sign == 0 { value } else { -value }
        }
        31 => f32::from_bits(sign | 0x7f80_0000 | (mantissa << 13)),
        _ => f32::from_bits(sign | ((u32::from(exponent) + 112) << 23) | (mantissa << 13)),
    }
}

#[derive(Clone, Copy)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}
impl Scalar {
    fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return Err(bad("unsupported scalar or list property")),
        })
    }
    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }
    fn binary(self, bytes: &[u8]) -> f64 {
        match self {
            Self::I8 => bytes[0] as i8 as f64,
            Self::U8 => bytes[0] as f64,
            Self::I16 => i16::from_le_bytes(bytes.try_into().unwrap()) as f64,
            Self::U16 => u16::from_le_bytes(bytes.try_into().unwrap()) as f64,
            Self::I32 => i32::from_le_bytes(bytes.try_into().unwrap()) as f64,
            Self::U32 => u32::from_le_bytes(bytes.try_into().unwrap()) as f64,
            Self::F32 => f32::from_le_bytes(bytes.try_into().unwrap()) as f64,
            Self::F64 => f64::from_le_bytes(bytes.try_into().unwrap()),
        }
    }
    fn ascii(self, token: &str) -> Result<f64> {
        let number = token
            .parse::<f64>()
            .map_err(|_| bad("invalid numeric token"))?;
        let range = match self {
            Self::I8 => Some((i8::MIN as f64, i8::MAX as f64)),
            Self::U8 => Some((0., u8::MAX as f64)),
            Self::I16 => Some((i16::MIN as f64, i16::MAX as f64)),
            Self::U16 => Some((0., u16::MAX as f64)),
            Self::I32 => Some((i32::MIN as f64, i32::MAX as f64)),
            Self::U32 => Some((0., u32::MAX as f64)),
            _ => None,
        };
        if let Some((min, max)) = range
            && (number.fract() != 0. || number < min || number > max)
        {
            return Err(bad("integer property outside declared type"));
        }
        Ok(number)
    }
}

struct Header {
    binary: bool,
    count: usize,
    properties: Vec<(String, Scalar)>,
    body: usize,
}
fn header(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<Header> {
    let mut cursor = 0;
    let mut format = None;
    let mut count = None;
    let mut properties = Vec::new();
    let mut names = BTreeSet::new();
    let mut first = true;
    loop {
        let tail = bytes
            .get(cursor..bytes.len().min(64 * 1024))
            .ok_or_else(|| bad("PLY header exceeds 64 KiB"))?;
        let length = tail
            .iter()
            .position(|v| *v == b'\n')
            .ok_or_else(|| bad("missing PLY end_header"))?;
        let line = std::str::from_utf8(&tail[..length])
            .map_err(|_| bad("non-UTF8 PLY header"))?
            .trim();
        cursor += length + 1;
        if first {
            first = false;
            if line != "ply" {
                return Err(bad("missing PLY magic"));
            }
            continue;
        }
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["comment", ..] | ["obj_info", ..] => {}
            ["format", kind, "1.0"] if format.is_none() => {
                format = Some(match *kind {
                    "ascii" => false,
                    "binary_little_endian" => true,
                    _ => return Err(bad("only ASCII and binary little-endian PLY are supported")),
                });
            }
            ["element", "vertex", size] if count.is_none() => {
                let n = size.parse().map_err(|_| bad("invalid vertex count"))?;
                check_count(n, limits)?;
                count = Some(n);
            }
            ["property", kind, name] if count.is_some() => {
                if properties.len() >= 96 || name.len() > 128 {
                    return Err(bad("too many or oversized PLY properties"));
                }
                if !names.insert((*name).to_owned()) {
                    return Err(bad("duplicate PLY property"));
                }
                properties.push(((*name).to_owned(), Scalar::parse(kind)?));
            }
            ["end_header"] => break,
            _ => return Err(bad("expected one vertex element with scalar properties")),
        }
    }
    Ok(Header {
        binary: format.ok_or_else(|| bad("missing PLY format"))?,
        count: count.ok_or_else(|| bad("missing vertex element"))?,
        properties,
        body: cursor,
    })
}
fn decode_ply(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<GaussianCloud> {
    let h = header(bytes, limits)?;
    let property = |name: &str| {
        h.properties
            .iter()
            .position(|(n, _)| n == name)
            .ok_or_else(|| bad("not a Graphdeco Gaussian PLY: missing required property"))
    };
    let position = [property("x")?, property("y")?, property("z")?];
    let scales = [
        property("scale_0")?,
        property("scale_1")?,
        property("scale_2")?,
    ];
    let rotation = [
        property("rot_0")?,
        property("rot_1")?,
        property("rot_2")?,
        property("rot_3")?,
    ];
    let dc = [
        property("f_dc_0")?,
        property("f_dc_1")?,
        property("f_dc_2")?,
    ];
    let opacity = property("opacity")?;
    let rest_count = h
        .properties
        .iter()
        .filter(|(name, _)| name.starts_with("f_rest_"))
        .count();
    let degree = match rest_count {
        0 => 0,
        9 => 1,
        24 => 2,
        45 => 3,
        _ => return Err(bad("SH rest properties must encode degree 0, 1, 2 or 3")),
    };
    let rest = (0..rest_count)
        .map(|i| property(&format!("f_rest_{i}")))
        .collect::<Result<Vec<_>>>()?;
    let stride = h.properties.iter().map(|(_, t)| t.size()).sum::<usize>();
    let body = &bytes[h.body..];
    if h.binary && h.count.checked_mul(stride) != Some(body.len()) {
        return Err(bad(
            "binary PLY payload length differs from declared records",
        ));
    }
    let mut ascii = if h.binary {
        ""
    } else {
        std::str::from_utf8(body).map_err(|_| bad("non-UTF8 ASCII PLY body"))?
    }
    .split_whitespace();
    if !h.binary && h.count.checked_mul(h.properties.len()) != Some(ascii.clone().count()) {
        return Err(bad("ASCII PLY value count differs from declared records"));
    }
    let mut values = vec![0f32; h.properties.len()];
    let mut splats = Vec::with_capacity(h.count);
    let mut offset = 0;
    for _ in 0..h.count {
        for (index, (_, kind)) in h.properties.iter().enumerate() {
            let value = if h.binary {
                let v = kind.binary(&body[offset..offset + kind.size()]);
                offset += kind.size();
                v
            } else {
                kind.ascii(
                    ascii
                        .next()
                        .ok_or_else(|| bad("truncated ASCII PLY body"))?,
                )?
            };
            if !value.is_finite() || !(value as f32).is_finite() {
                return Err(bad("non-finite PLY property"));
            }
            values[index] = value as f32;
        }
        let mut point = empty_splat();
        point.position = position.map(|i| values[i]);
        point.scale = scales.map(|i| values[i].exp());
        point.rotation_wxyz = rotation.map(|i| values[i]);
        // Stable sigmoid avoids overflow for finite, large-magnitude logits.
        let logit = values[opacity];
        point.opacity = if logit >= 0. {
            1. / (1. + (-logit).exp())
        } else {
            let e = logit.exp();
            e / (1. + e)
        };
        point.sh[0] = dc.map(|i| values[i]);
        for channel in 0..3 {
            for coefficient in 0..rest_count / 3 {
                point.sh[coefficient + 1][channel] =
                    values[rest[channel * (rest_count / 3) + coefficient]];
            }
        }
        splats.push(point);
    }
    if !h.binary && ascii.next().is_some() {
        return Err(bad("unexpected trailing ASCII PLY data"));
    }
    Ok(GaussianCloud::new(splats, degree)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn put_f32(bytes: &mut [u8], offset: usize, value: f32) {
        put_u32(bytes, offset, value.to_bits());
    }
    fn legacy_ksplat(compressed: bool) -> Vec<u8> {
        let count = 4;
        let scalar_bytes = if compressed { 2 } else { 4 };
        let mut bytes = vec![
            0;
            KSPLAT_HEADER_BYTES
                + count * (scalar_bytes * 10 + 4)
                + if compressed { 24 } else { 0 }
        ];
        bytes[3] = u8::from(compressed);
        put_u32(&mut bytes, 4, count as u32);
        if compressed {
            put_u32(&mut bytes, 8, 2);
            put_u32(&mut bytes, 12, 2);
            put_f32(&mut bytes, 16, 2.);
            put_u32(&mut bytes, 20, 12);
            put_u32(&mut bytes, 24, 32767);
        }
        let scale = KSPLAT_HEADER_BYTES + count * 3 * scalar_bytes;
        let color = scale + count * 3 * scalar_bytes;
        let rotation = color + count * 4;
        for point in 0..3 {
            for axis in 0..3 {
                let p = KSPLAT_HEADER_BYTES + (point * 3 + axis) * scalar_bytes;
                let s = scale + (point * 3 + axis) * scalar_bytes;
                if compressed {
                    let quantized: u16 = if point == 2 && axis == 0 {
                        65534
                    } else {
                        32767
                    };
                    bytes[p..p + 2].copy_from_slice(&quantized.to_le_bytes());
                    bytes[s..s + 2].copy_from_slice(&0x3c00_u16.to_le_bytes());
                } else {
                    put_f32(&mut bytes, p, (point * 3 + axis) as f32);
                    put_f32(&mut bytes, s, 1.);
                }
            }
            let r = rotation + point * 4 * scalar_bytes;
            if compressed {
                bytes[r..r + 2].copy_from_slice(&0x3c00_u16.to_le_bytes());
            } else {
                put_f32(&mut bytes, r, 2.);
            }
            bytes[color + point * 4..color + point * 4 + 4].copy_from_slice(&[255, 128, 0, 128]);
        }
        if compressed {
            let bucket_base = KSPLAT_HEADER_BYTES + count * 24;
            put_f32(&mut bytes, bucket_base, 10.);
            put_f32(&mut bytes, bucket_base + 12, -10.);
        }
        bytes
    }

    #[test]
    fn ksplat_legacy_decodes_compression_buckets_padding_opacity_and_rotation() {
        assert_eq!(
            GaussianFormat::from_extension(".KSPLAT"),
            Some(GaussianFormat::Ksplat)
        );
        for compressed in [false, true] {
            let bytes = legacy_ksplat(compressed);
            assert_eq!(
                gaussian_splat_capacity(&bytes, GaussianFormat::Ksplat, Default::default())
                    .unwrap(),
                4
            );
            let cloud =
                decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).unwrap();
            assert_eq!(cloud.len(), 3);
            assert_eq!(cloud.sh_degree(), 0);
            let points = cloud.splats();
            assert_eq!(points[0].scale, [1.; 3]);
            assert_eq!(points[0].rotation_wxyz, [1., 0., 0., 0.]);
            assert_eq!(points[0].opacity, 128. / 255.);
            assert!((points[0].color(0, [0.; 3])[0] - 1.).abs() < 1e-6);
            assert_eq!(
                points[0].position,
                if compressed {
                    [10., 0., 0.]
                } else {
                    [0., 1., 2.]
                }
            );
            assert_eq!(
                points[2].position,
                if compressed {
                    [-9., 0., 0.]
                } else {
                    [6., 7., 8.]
                }
            );
        }
    }

    #[test]
    fn ksplat_legacy_rejects_malformed_layout_before_allocation() {
        let original = legacy_ksplat(true);
        for (offset, value) in [
            (4, u32::MAX),
            (8, 0),
            (12, 1),
            (16, f32::NAN.to_bits()),
            (20, 4),
            (24, 0),
            (24, 32768),
            (KSPLAT_HEADER_BYTES + 4 * 24, f32::INFINITY.to_bits()),
        ] {
            let mut bytes = original.clone();
            put_u32(&mut bytes, offset, value);
            assert!(decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).is_err());
        }
        for index in [0, 1, 2, 3] {
            let mut bytes = original.clone();
            bytes[index] = 9;
            assert!(decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).is_err());
        }
        for length in [0, 1023, original.len() - 1] {
            assert!(
                decode_gaussian(
                    &original[..length],
                    GaussianFormat::Ksplat,
                    Default::default()
                )
                .is_err()
            );
        }
        let mut extra = original;
        extra.push(0);
        assert!(decode_gaussian(&extra, GaussianFormat::Ksplat, Default::default()).is_err());
    }

    #[test]
    fn ksplat_half_values_preserve_subnormals_sign_and_nonfinite_validation() {
        assert_eq!(half_to_f32(0x8000).to_bits(), (-0_f32).to_bits());
        assert_eq!(half_to_f32(1), 2_f32.powi(-24));
        assert_eq!(half_to_f32(0xbc00), -1.);
        assert_eq!(half_to_f32(0x7bff), 65504.);
        assert!(half_to_f32(0x7e00).is_nan());
        let mut bytes = legacy_ksplat(true);
        let scale = KSPLAT_HEADER_BYTES + 4 * 6;
        bytes[scale..scale + 2].copy_from_slice(&0x7c00_u16.to_le_bytes());
        assert!(decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).is_err());
    }

    /// Optional local reference data is not redistributed with Cell.
    #[test]
    #[ignore = "requires Gaussian Arena reference models downloaded by fetch_models.py"]
    fn ksplat_downloaded_materials_and_ficus_decode_with_expected_counts() {
        for (name, expected) in [("materials", 223_716), ("ficus", 176_624)] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../arena/gaussian_splatting/assets/downloaded/{name}.ksplat"
            ));
            let bytes = std::fs::read(path).unwrap();
            let cloud =
                decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).unwrap();
            assert_eq!(cloud.len(), expected);
            assert!(
                cloud
                    .bounds
                    .min
                    .iter()
                    .chain(&cloud.bounds.max)
                    .all(|value| value.is_finite())
            );
        }
    }
    fn ply(binary: bool, rest: usize) -> Vec<u8> {
        let mut names = vec![
            "x".into(),
            "y".into(),
            "z".into(),
            "scale_0".into(),
            "scale_1".into(),
            "scale_2".into(),
            "rot_0".into(),
            "rot_1".into(),
            "rot_2".into(),
            "rot_3".into(),
            "opacity".into(),
            "f_dc_0".into(),
            "f_dc_1".into(),
            "f_dc_2".into(),
        ];
        names.extend((0..rest).map(|i| format!("f_rest_{i}")));
        let encoding = if binary {
            "binary_little_endian"
        } else {
            "ascii"
        };
        let mut out = format!("ply\nformat {encoding} 1.0\nelement vertex 1\n").into_bytes();
        for name in &names {
            out.extend(format!("property float {name}\n").bytes());
        }
        out.extend(b"end_header\n");
        for (i, _) in names.iter().enumerate() {
            let value = if i == 6 {
                1.
            } else if i >= 14 {
                (i - 14) as f32 / 100.
            } else {
                0.
            };
            if binary {
                out.extend(value.to_le_bytes());
            } else {
                out.extend(format!("{value} ").bytes());
            }
        }
        out
    }
    #[test]
    fn ascii_binary_all_sh_degrees_match_and_rest_is_channel_major() {
        for (degree, rest) in [0, 9, 24, 45].into_iter().enumerate() {
            for binary in [false, true] {
                assert_eq!(
                    gaussian_splat_capacity(
                        &ply(binary, rest),
                        GaussianFormat::Ply,
                        Default::default()
                    )
                    .unwrap(),
                    1
                );
            }
            let a = decode_gaussian(&ply(false, rest), GaussianFormat::Ply, Default::default())
                .unwrap();
            let b =
                decode_gaussian(&ply(true, rest), GaussianFormat::Ply, Default::default()).unwrap();
            assert_eq!(a.splats(), b.splats());
            assert_eq!(a.sh_degree(), degree as u8);
            assert_eq!(a.splats()[0].opacity, 0.5);
            assert_eq!(a.splats()[0].scale, [1.; 3]);
            if rest > 0 {
                assert_eq!(a.splats()[0].sh[1][1], (rest / 3) as f32 / 100.);
            }
        }
    }
    #[test]
    fn allocation_preflight_rejects_unbounded_and_truncated_headers() {
        for (bytes, format) in [
            (vec![0; 32], GaussianFormat::Splat),
            (ply(true, 0), GaussianFormat::Ply),
            (legacy_ksplat(false), GaussianFormat::Ksplat),
        ] {
            assert!(
                gaussian_splat_capacity(
                    &bytes,
                    format,
                    GaussianDecodeLimits {
                        max_splats: 0,
                        ..Default::default()
                    }
                )
                .is_err()
            );
            assert!(gaussian_splat_capacity(&bytes[..2], format, Default::default()).is_err());
        }
        assert!(
            gaussian_splat_capacity(
                b"ply\nformat ascii 1.0\nelement vertex 4294967295\nend_header\n",
                GaussianFormat::Ply,
                Default::default()
            )
            .is_err()
        );
        let mut header = legacy_ksplat(false);
        header[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            gaussian_splat_capacity(&header, GaussianFormat::Ksplat, Default::default()).is_err()
        );
    }
    #[test]
    fn rejects_truncation_extra_data_count_budget_and_plain_point_cloud() {
        let mut bytes = ply(true, 0);
        bytes.pop();
        assert!(decode_gaussian(&bytes, GaussianFormat::Ply, Default::default()).is_err());
        let mut bytes = ply(false, 0);
        bytes.extend(b" 7");
        assert!(decode_gaussian(&bytes, GaussianFormat::Ply, Default::default()).is_err());
        assert!(
            decode_gaussian(
                &ply(true, 0),
                GaussianFormat::Ply,
                GaussianDecodeLimits {
                    max_splats: 0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            decode_gaussian(
                b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nend_header\n0",
                GaussianFormat::Ply,
                Default::default()
            )
            .is_err()
        );
        assert!(decode_gaussian(&ply(true, 1), GaussianFormat::Ply, Default::default()).is_err());
    }
    #[test]
    fn splat_layout_normalizes_rotation_and_rejects_nan_and_zero_quaternion() {
        let mut bytes = vec![0u8; 32];
        for i in 3..6 {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&1f32.to_le_bytes());
        }
        bytes[24..28].copy_from_slice(&[255, 0, 128, 255]);
        bytes[28..].copy_from_slice(&[255, 128, 128, 128]);
        let cloud = decode_gaussian(&bytes, GaussianFormat::Splat, Default::default()).unwrap();
        assert_eq!(cloud.splats()[0].rotation_wxyz, [1., 0., 0., 0.]);
        assert!((cloud.splats()[0].color(0, [0.; 3])[0] - 1.).abs() < 1e-6);
        bytes[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode_gaussian(&bytes, GaussianFormat::Splat, Default::default()).is_err());
        bytes[..4].fill(0);
        bytes[28..].fill(128);
        assert!(decode_gaussian(&bytes, GaussianFormat::Splat, Default::default()).is_err());
    }
}
