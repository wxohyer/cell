//! Bounded, read-only decoding of Gaussian model data.
//!
//! Positions retain the source coordinate system. Colors are sRGBA; only the
//! spherical-harmonic DC coefficient is decoded from Gaussian PLY files.
//! Legacy KSplat 0.0 follows the reference demo's `SplatBuffer` layout:
//! <https://niujinshuchong.github.io/mip-splatting-demo/lib/gaussian-splats-3d.module.js>.

use std::{collections::HashSet, error::Error, fmt};

const SH_C0: f64 = 0.282_094_791_773_878_14;
const KSPLAT_HEADER_BYTES: usize = 1024;
const MAX_PLY_HEADER_BYTES: usize = 64 * 1024;
const MAX_PLY_PROPERTIES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaussian {
    pub position: [f32; 3],
    /// Positive standard deviations, with logarithms already decoded.
    pub scale: [f32; 3],
    /// A unit quaternion in xyzw order.
    pub rotation: [f32; 4],
    /// RGB in the source sRGB encoding, followed by linear opacity.
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceFormat {
    Splat,
    Ply,
    KSplat,
}

impl fmt::Display for SourceFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Splat => "SPLAT",
            Self::Ply => "Gaussian PLY (SH DC)",
            Self::KSplat => "legacy KSplat 0.0",
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LoadLimits {
    pub max_points: usize,
    pub max_bytes: usize,
}

impl Default for LoadLimits {
    fn default() -> Self {
        Self {
            max_points: 2_000_000,
            max_bytes: 512 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GaussianCloud {
    pub gaussians: Vec<Gaussian>,
    /// Axis-aligned bounds of the Gaussian centers, excluding transparent padding.
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub source_format: SourceFormat,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadError(String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for LoadError {}

type LoadResult<T> = Result<T, LoadError>;

fn invalid(message: impl Into<String>) -> LoadError {
    LoadError(message.into())
}

impl GaussianCloud {
    /// Detects PLY or a structurally recognizable legacy KSplat header, otherwise
    /// decodes raw SPLAT. Raw SPLAT and legacy KSplat have no unique magic bytes;
    /// prefer `from_bytes_with_format` when a filename extension is available.
    pub fn from_bytes(bytes: &[u8]) -> LoadResult<Self> {
        let format = if bytes.starts_with(b"ply") {
            SourceFormat::Ply
        } else if looks_like_legacy_ksplat(bytes) {
            SourceFormat::KSplat
        } else {
            SourceFormat::Splat
        };
        Self::from_bytes_with_format(bytes, format, LoadLimits::default())
    }

    pub fn from_bytes_with_format(
        bytes: &[u8],
        format: SourceFormat,
        limits: LoadLimits,
    ) -> LoadResult<Self> {
        if bytes.len() > limits.max_bytes {
            return Err(invalid(format!(
                "model has {} bytes, exceeding the {} byte limit",
                bytes.len(),
                limits.max_bytes
            )));
        }
        match format {
            SourceFormat::Splat => decode_splat(bytes, limits),
            SourceFormat::Ply => decode_ply(bytes, limits),
            SourceFormat::KSplat => decode_ksplat(bytes, limits),
        }
    }
}

fn looks_like_legacy_ksplat(bytes: &[u8]) -> bool {
    if bytes.len() < KSPLAT_HEADER_BYTES || bytes[..3] != [0, 0, 0] || bytes[3] > 1 {
        return false;
    }
    let count = u32_le(bytes, 4) as usize;
    if bytes[3] == 0 {
        return count > 0
            && count
                .checked_mul(44)
                .and_then(|n| n.checked_add(KSPLAT_HEADER_BYTES))
                == Some(bytes.len());
    }
    count > 0 && u32_le(bytes, 8) > 0 && u32_le(bytes, 12) > 0 && u32_le(bytes, 20) == 12
}

struct CloudBuilder {
    cloud: GaussianCloud,
}

impl CloudBuilder {
    fn new(count: usize, format: SourceFormat, limits: LoadLimits) -> LoadResult<Self> {
        if count == 0 {
            return Err(invalid("model contains no Gaussian records"));
        }
        if count > limits.max_points {
            return Err(invalid(format!(
                "model has {count} records, exceeding the {} point limit",
                limits.max_points
            )));
        }
        let mut gaussians = Vec::new();
        gaussians
            .try_reserve_exact(count)
            .map_err(|_| invalid("cannot allocate the bounded Gaussian model"))?;
        Ok(Self {
            cloud: GaussianCloud {
                gaussians,
                bounds_min: [f32::INFINITY; 3],
                bounds_max: [f32::NEG_INFINITY; 3],
                source_format: format,
            },
        })
    }

    fn push(&mut self, mut gaussian: Gaussian, point: usize) -> LoadResult<()> {
        if gaussian.position.iter().any(|v| !v.is_finite()) {
            return Err(invalid(format!("point {point}: position must be finite")));
        }
        if gaussian.scale.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(invalid(format!(
                "point {point}: decoded scale must be finite and positive"
            )));
        }
        if gaussian
            .color
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(invalid(format!("point {point}: sRGBA must be in [0, 1]")));
        }
        let norm_squared: f64 = gaussian
            .rotation
            .iter()
            .map(|v| f64::from(*v).powi(2))
            .sum();
        if !norm_squared.is_finite() || norm_squared == 0.0 {
            return Err(invalid(format!(
                "point {point}: quaternion must be finite and nonzero"
            )));
        }
        let inverse_norm = norm_squared.sqrt().recip();
        for value in &mut gaussian.rotation {
            *value = (f64::from(*value) * inverse_norm) as f32;
        }
        for axis in 0..3 {
            self.cloud.bounds_min[axis] = self.cloud.bounds_min[axis].min(gaussian.position[axis]);
            self.cloud.bounds_max[axis] = self.cloud.bounds_max[axis].max(gaussian.position[axis]);
        }
        self.cloud.gaussians.push(gaussian);
        Ok(())
    }

    fn finish(self) -> LoadResult<GaussianCloud> {
        if self.cloud.gaussians.is_empty() {
            return Err(invalid("model contains only transparent padding"));
        }
        Ok(self.cloud)
    }
}

fn decode_splat(bytes: &[u8], limits: LoadLimits) -> LoadResult<GaussianCloud> {
    if !bytes.len().is_multiple_of(32) {
        return Err(invalid("SPLAT data length must be a multiple of 32 bytes"));
    }
    let mut builder = CloudBuilder::new(bytes.len() / 32, SourceFormat::Splat, limits)?;
    for (point, row) in bytes.as_chunks::<32>().0.iter().enumerate() {
        let quaternion = |axis: usize| (f32::from(row[28 + axis]) - 128.0) / 128.0;
        builder.push(
            Gaussian {
                position: std::array::from_fn(|axis| f32_le(row, axis * 4)),
                scale: std::array::from_fn(|axis| f32_le(row, 12 + axis * 4)),
                color: std::array::from_fn(|axis| f32::from(row[24 + axis]) / 255.0),
                rotation: [quaternion(1), quaternion(2), quaternion(3), quaternion(0)],
            },
            point,
        )?;
    }
    builder.finish()
}

fn decode_ksplat(bytes: &[u8], limits: LoadLimits) -> LoadResult<GaussianCloud> {
    if bytes.len() < KSPLAT_HEADER_BYTES {
        return Err(invalid("KSplat data is shorter than its 1024-byte header"));
    }
    if bytes[..3] != [0, 0, 0] || bytes[3] > 1 {
        return Err(invalid(format!(
            "unsupported KSplat version {}.{} extra={} compression={}; expected legacy 0.0 with compression 0 or 1",
            bytes[0], bytes[1], bytes[2], bytes[3]
        )));
    }
    let compressed = bytes[3] == 1;
    let count = u32_le(bytes, 4) as usize;
    let bucket_size = u32_le(bytes, 8) as usize;
    let bucket_count = u32_le(bytes, 12) as usize;
    let block_size = f32_le(bytes, 16);
    let bytes_per_bucket = u32_le(bytes, 20);
    let range = u32_le(bytes, 24);
    if compressed {
        if bucket_size == 0 || bucket_count == 0 || bytes_per_bucket != 12 {
            return Err(invalid(
                "compressed KSplat requires nonempty buckets of 12 bytes",
            ));
        }
        if !block_size.is_finite() || block_size <= 0.0 || !(1..=32767).contains(&range) {
            return Err(invalid(
                "compressed KSplat block size or quantization range is invalid",
            ));
        }
        let capacity = bucket_size
            .checked_mul(bucket_count)
            .ok_or_else(|| invalid("KSplat bucket capacity overflows"))?;
        if capacity < count {
            return Err(invalid("KSplat buckets do not cover every point"));
        }
    }
    let point_bytes = if compressed { 24 } else { 44 };
    let bucket_bytes = if compressed {
        bucket_count
            .checked_mul(12)
            .ok_or_else(|| invalid("KSplat bucket byte count overflows"))?
    } else {
        0
    };
    let bucket_offset = count
        .checked_mul(point_bytes)
        .and_then(|n| n.checked_add(KSPLAT_HEADER_BYTES))
        .ok_or_else(|| invalid("KSplat point byte count overflows"))?;
    let expected = bucket_offset
        .checked_add(bucket_bytes)
        .ok_or_else(|| invalid("KSplat total byte count overflows"))?;
    if bytes.len() != expected {
        return Err(invalid(format!(
            "KSplat length mismatch: expected {expected} bytes, got {}",
            bytes.len()
        )));
    }
    let mut builder = CloudBuilder::new(count, SourceFormat::KSplat, limits)?;
    let scalar_bytes = if compressed { 2 } else { 4 };
    let scale_offset = KSPLAT_HEADER_BYTES + count * scalar_bytes * 3;
    let color_offset = scale_offset + count * scalar_bytes * 3;
    let rotation_offset = color_offset + count * 4;
    if compressed {
        for bucket in 0..bucket_count {
            for axis in 0..3 {
                if !f32_le(bytes, bucket_offset + bucket * 12 + axis * 4).is_finite() {
                    return Err(invalid(format!(
                        "KSplat bucket {bucket}: center must be finite"
                    )));
                }
            }
        }
    }
    for point in 0..count {
        // The legacy compressor fills partial buckets with alpha=0 records
        // whose scale is exactly zero. They are padding, not malformed splats.
        let color_base = color_offset + point * 4;
        if bytes[color_base + 3] == 0 {
            continue;
        }
        let scalar = |offset| {
            if compressed {
                half_to_f32(u16_le(bytes, offset))
            } else {
                f32_le(bytes, offset)
            }
        };
        let position = std::array::from_fn(|axis| {
            let offset = KSPLAT_HEADER_BYTES + (point * 3 + axis) * scalar_bytes;
            if compressed {
                let quantized = f64::from(u16_le(bytes, offset)) - f64::from(range);
                let bucket_center = f64::from(f32_le(
                    bytes,
                    bucket_offset + (point / bucket_size) * 12 + axis * 4,
                ));
                (quantized * (f64::from(block_size) / 2.0 / f64::from(range)) + bucket_center)
                    as f32
            } else {
                f32_le(bytes, offset)
            }
        });
        let quaternion: [f32; 4] =
            std::array::from_fn(|axis| scalar(rotation_offset + (point * 4 + axis) * scalar_bytes));
        builder.push(
            Gaussian {
                position,
                scale: std::array::from_fn(|axis| {
                    scalar(scale_offset + (point * 3 + axis) * scalar_bytes)
                }),
                color: std::array::from_fn(|axis| f32::from(bytes[color_base + axis]) / 255.0),
                rotation: [quaternion[1], quaternion[2], quaternion[3], quaternion[0]],
            },
            point,
        )?;
    }
    builder.finish()
}

#[derive(Clone, Copy)]
enum ScalarType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl ScalarType {
    fn parse(name: &str) -> LoadResult<Self> {
        match name {
            "char" | "int8" => Ok(Self::I8),
            "uchar" | "uint8" => Ok(Self::U8),
            "short" | "int16" => Ok(Self::I16),
            "ushort" | "uint16" => Ok(Self::U16),
            "int" | "int32" => Ok(Self::I32),
            "uint" | "uint32" => Ok(Self::U32),
            "float" | "float32" => Ok(Self::F32),
            "double" | "float64" => Ok(Self::F64),
            _ => Err(invalid(format!("unsupported PLY scalar type {name}"))),
        }
    }

    fn byte_size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn binary(self, bytes: &[u8], offset: usize) -> f64 {
        match self {
            Self::I8 => f64::from(bytes[offset] as i8),
            Self::U8 => f64::from(bytes[offset]),
            Self::I16 => f64::from(i16::from_le_bytes([bytes[offset], bytes[offset + 1]])),
            Self::U16 => f64::from(u16_le(bytes, offset)),
            Self::I32 => f64::from(i32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])),
            Self::U32 => f64::from(u32_le(bytes, offset)),
            Self::F32 => f64::from(f32_le(bytes, offset)),
            Self::F64 => f64::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]),
        }
    }

    fn ascii(self, token: &str) -> LoadResult<f64> {
        let result = match self {
            Self::I8 => token.parse::<i8>().map(f64::from).map_err(|_| ()),
            Self::U8 => token.parse::<u8>().map(f64::from).map_err(|_| ()),
            Self::I16 => token.parse::<i16>().map(f64::from).map_err(|_| ()),
            Self::U16 => token.parse::<u16>().map(f64::from).map_err(|_| ()),
            Self::I32 => token.parse::<i32>().map(f64::from).map_err(|_| ()),
            Self::U32 => token.parse::<u32>().map(f64::from).map_err(|_| ()),
            Self::F32 => token.parse::<f32>().map(f64::from).map_err(|_| ()),
            Self::F64 => token.parse::<f64>().map_err(|_| ()),
        };
        result.map_err(|_| invalid("PLY value does not match its declared scalar type"))
    }
}

struct Property {
    name: String,
    scalar_type: ScalarType,
}

struct Element {
    name: String,
    count: usize,
    properties: Vec<Property>,
}

struct PlyHeader {
    ascii: bool,
    data_offset: usize,
    count: usize,
    properties: Vec<Property>,
}

fn ply_header(bytes: &[u8], limits: LoadLimits) -> LoadResult<PlyHeader> {
    let mut cursor = 0;
    let mut ascii = None;
    let mut elements: Vec<Element> = Vec::new();
    let mut names = HashSet::new();
    let mut property_count = 0;
    loop {
        let header_end = bytes.len().min(MAX_PLY_HEADER_BYTES);
        if cursor >= header_end {
            return Err(invalid(
                "PLY end_header is missing or exceeds the 64 KiB header limit",
            ));
        }
        let line_length = bytes[cursor..header_end]
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| invalid("PLY header line is truncated or exceeds the header limit"))?;
        let line = std::str::from_utf8(&bytes[cursor..cursor + line_length])
            .map_err(|_| invalid("PLY header is not UTF-8/ASCII"))?;
        let first_line = cursor == 0;
        cursor += line_length + 1;
        let words: Vec<&str> = line.split_ascii_whitespace().collect();
        if first_line {
            if words != ["ply"] {
                return Err(invalid("PLY magic line is missing"));
            }
            continue;
        }
        match words.as_slice() {
            [] | ["comment", ..] | ["obj_info", ..] => {}
            ["format", encoding, "1.0"] => {
                if ascii.is_some() {
                    return Err(invalid("PLY format is declared more than once"));
                }
                ascii = Some(match *encoding {
                    "ascii" => true,
                    "binary_little_endian" => false,
                    _ => {
                        return Err(invalid(
                            "only ASCII and binary little-endian PLY are supported",
                        ));
                    }
                });
            }
            ["element", name, count] => {
                if elements.len() >= 32 || !names.insert((*name).to_owned()) {
                    return Err(invalid(
                        "PLY contains duplicate elements or more than 32 elements",
                    ));
                }
                let count = count
                    .parse::<usize>()
                    .map_err(|_| invalid("PLY element count is not a bounded unsigned integer"))?;
                if count > limits.max_points {
                    return Err(invalid("PLY element count exceeds the point limit"));
                }
                if *name != "vertex" && count != 0 {
                    return Err(invalid(format!(
                        "nonempty PLY element {name} is unsupported for Gaussian models"
                    )));
                }
                elements.push(Element {
                    name: (*name).to_owned(),
                    count,
                    properties: Vec::new(),
                });
            }
            ["property", "list", ..] => {
                return Err(invalid(
                    "PLY list properties are unsupported for Gaussian models",
                ));
            }
            ["property", scalar_type, name] => {
                property_count += 1;
                if property_count > MAX_PLY_PROPERTIES {
                    return Err(invalid("PLY exceeds the 256 property limit"));
                }
                let element = elements
                    .last_mut()
                    .ok_or_else(|| invalid("PLY property has no element"))?;
                if element
                    .properties
                    .iter()
                    .any(|property| property.name == *name)
                {
                    return Err(invalid(format!(
                        "PLY property {name} is declared more than once"
                    )));
                }
                element.properties.push(Property {
                    name: (*name).to_owned(),
                    scalar_type: ScalarType::parse(scalar_type)?,
                });
            }
            ["end_header"] => break,
            _ => return Err(invalid("malformed or unsupported PLY header directive")),
        }
    }
    let ascii = ascii.ok_or_else(|| invalid("PLY format declaration is missing"))?;
    let vertex = elements
        .into_iter()
        .find(|element| element.name == "vertex")
        .ok_or_else(|| invalid("PLY vertex element is missing"))?;
    Ok(PlyHeader {
        ascii,
        data_offset: cursor,
        count: vertex.count,
        properties: vertex.properties,
    })
}

fn decode_ply(bytes: &[u8], limits: LoadLimits) -> LoadResult<GaussianCloud> {
    let header = ply_header(bytes, limits)?;
    const REQUIRED: [&str; 14] = [
        "x", "y", "z", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        "f_dc_0", "f_dc_1", "f_dc_2", "opacity",
    ];
    let mut indices = [0; 14];
    for (slot, name) in REQUIRED.iter().enumerate() {
        indices[slot] = header
            .properties
            .iter()
            .position(|property| property.name == *name)
            .ok_or_else(|| invalid(format!("Gaussian PLY requires property {name}")))?;
    }
    let stride: usize = header
        .properties
        .iter()
        .map(|p| p.scalar_type.byte_size())
        .sum();
    let payload = &bytes[header.data_offset..];
    if !header.ascii {
        let expected = header
            .count
            .checked_mul(stride)
            .ok_or_else(|| invalid("PLY payload size overflows"))?;
        if payload.len() != expected {
            return Err(invalid(format!(
                "PLY payload length mismatch: expected {expected} bytes, got {}",
                payload.len()
            )));
        }
    } else {
        // Even single-digit tokens need one byte, and adjacent tokens need a
        // separator. Check a conservative lower bound before allocating points.
        let minimum = header
            .count
            .checked_mul(header.properties.len())
            .ok_or_else(|| invalid("PLY value count overflows"))?;
        if payload.len() < minimum {
            return Err(invalid("ASCII PLY payload is truncated"));
        }
    }
    let mut builder = CloudBuilder::new(header.count, SourceFormat::Ply, limits)?;
    let text = if header.ascii {
        std::str::from_utf8(payload).map_err(|_| invalid("ASCII PLY payload is not UTF-8/ASCII"))?
    } else {
        ""
    };
    let mut tokens = text.split_ascii_whitespace();
    let mut values = vec![0.0; header.properties.len()];
    let mut cursor = 0;
    for point in 0..header.count {
        for (index, property) in header.properties.iter().enumerate() {
            let value = if header.ascii {
                let token = tokens
                    .next()
                    .ok_or_else(|| invalid(format!("ASCII PLY point {point} is truncated")))?;
                property.scalar_type.ascii(token)?
            } else {
                let value = property.scalar_type.binary(payload, cursor);
                cursor += property.scalar_type.byte_size();
                value
            };
            if !value.is_finite() {
                return Err(invalid(format!(
                    "PLY point {point}: {} must be finite",
                    property.name
                )));
            }
            values[index] = value;
        }
        let get = |slot: usize| values[indices[slot]];
        let opacity_logit = get(13);
        let opacity = if opacity_logit >= 0.0 {
            1.0 / (1.0 + (-opacity_logit).exp())
        } else {
            let exp = opacity_logit.exp();
            exp / (1.0 + exp)
        };
        builder.push(
            Gaussian {
                position: std::array::from_fn(|axis| get(axis) as f32),
                scale: std::array::from_fn(|axis| get(3 + axis).exp() as f32),
                rotation: [get(7) as f32, get(8) as f32, get(9) as f32, get(6) as f32],
                color: [
                    (0.5 + SH_C0 * get(10)).clamp(0.0, 1.0) as f32,
                    (0.5 + SH_C0 * get(11)).clamp(0.0, 1.0) as f32,
                    (0.5 + SH_C0 * get(12)).clamp(0.0, 1.0) as f32,
                    opacity as f32,
                ],
            },
            point,
        )?;
    }
    if header.ascii && tokens.next().is_some() {
        return Err(invalid("ASCII PLY contains unexpected trailing values"));
    }
    builder.finish()
}

fn u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(u32_le(bytes, offset))
}

/// IEEE 754 binary16 to binary32, including subnormals and nonfinite values.
/// The caller rejects nonfinite decoded model attributes.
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

#[cfg(test)]
mod tests {
    use super::*;

    const PLY_NAMES: [&str; 14] = [
        "x", "y", "z", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        "f_dc_0", "f_dc_1", "f_dc_2", "opacity",
    ];

    fn splat() -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [1.0_f32, -2.0, 3.0, 0.1, 0.2, 0.3] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([255, 128, 0, 192, 255, 128, 128, 128]);
        bytes
    }

    fn ply(ascii: bool, names: &[&str], values: &[f32]) -> Vec<u8> {
        let encoding = if ascii {
            "ascii"
        } else {
            "binary_little_endian"
        };
        let mut header = format!("ply\nformat {encoding} 1.0\nelement vertex 1\n");
        for name in names {
            header.push_str(&format!("property float {name}\n"));
        }
        header.push_str("end_header\n");
        let mut bytes = header.into_bytes();
        if ascii {
            for value in values {
                bytes.extend(format!("{value} ").as_bytes());
            }
        } else {
            for value in values {
                bytes.extend(value.to_le_bytes());
            }
        }
        bytes
    }

    fn ply_values() -> [f32; 14] {
        [
            1.0,
            -2.0,
            3.0,
            0.0,
            2.0_f32.ln(),
            -1.0,
            2.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            -1.0,
            0.0,
        ]
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_f32(bytes: &mut [u8], offset: usize, value: f32) {
        put_u32(bytes, offset, value.to_bits());
    }

    fn compressed_ksplat() -> Vec<u8> {
        let count = 4;
        let mut bytes = vec![0; KSPLAT_HEADER_BYTES + count * 24 + 2 * 12];
        bytes[3] = 1;
        put_u32(&mut bytes, 4, count as u32);
        put_u32(&mut bytes, 8, 2);
        put_u32(&mut bytes, 12, 2);
        put_f32(&mut bytes, 16, 5.0);
        put_u32(&mut bytes, 20, 12);
        put_u32(&mut bytes, 24, 32767);
        let scale_offset = KSPLAT_HEADER_BYTES + count * 6;
        let color_offset = scale_offset + count * 6;
        let rotation_offset = color_offset + count * 4;
        for point in 0..count {
            for axis in 0..3 {
                let offset = KSPLAT_HEADER_BYTES + (point * 3 + axis) * 2;
                let encoded = if point == 2 && axis == 0 {
                    65534_u16
                } else {
                    32767_u16
                };
                bytes[offset..offset + 2].copy_from_slice(&encoded.to_le_bytes());
                let offset = scale_offset + (point * 3 + axis) * 2;
                bytes[offset..offset + 2].copy_from_slice(&0x3c00_u16.to_le_bytes());
            }
            bytes[color_offset + point * 4..color_offset + point * 4 + 4]
                .copy_from_slice(&[255, 128, 0, 255]);
            let offset = rotation_offset + point * 8;
            bytes[offset..offset + 2].copy_from_slice(&0x3c00_u16.to_le_bytes());
        }
        let bucket_offset = KSPLAT_HEADER_BYTES + count * 24;
        for (axis, value) in [10.0, 20.0, 30.0, -10.0, -20.0, -30.0]
            .into_iter()
            .enumerate()
        {
            put_f32(&mut bytes, bucket_offset + axis * 4, value);
        }
        // The final row is legacy bucket padding, with zero scale and opacity.
        bytes[color_offset + 3 * 4 + 3] = 0;
        bytes[scale_offset + 3 * 6..scale_offset + 4 * 6].fill(0);
        bytes
    }

    #[test]
    fn splat_decodes_order_color_and_normalizes_quaternion() {
        let cloud = GaussianCloud::from_bytes(&splat()).unwrap();
        assert_eq!(cloud.source_format, SourceFormat::Splat);
        let g = cloud.gaussians[0];
        assert_eq!(g.position, [1.0, -2.0, 3.0]);
        assert_eq!(g.scale, [0.1, 0.2, 0.3]);
        assert_eq!(g.rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(g.color, [1.0, 128.0 / 255.0, 0.0, 192.0 / 255.0]);
        assert_eq!(cloud.bounds_min, g.position);
        assert_eq!(cloud.bounds_max, g.position);
    }

    #[test]
    fn rejects_truncation_budgets_and_nonfinite_or_degenerate_splats() {
        let mut bytes = splat();
        assert!(GaussianCloud::from_bytes(&bytes[..31]).is_err());
        for limits in [
            LoadLimits {
                max_points: 0,
                max_bytes: 32,
            },
            LoadLimits {
                max_points: 1,
                max_bytes: 31,
            },
        ] {
            assert!(
                GaussianCloud::from_bytes_with_format(&bytes, SourceFormat::Splat, limits).is_err()
            );
        }
        put_f32(&mut bytes, 0, f32::NAN);
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
        bytes = splat();
        put_f32(&mut bytes, 12, 0.0);
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
        bytes = splat();
        bytes[28..32].fill(128);
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
    }

    #[test]
    fn ply_ascii_and_reordered_binary_have_equivalent_decoded_values() {
        let values = ply_values();
        let ascii = GaussianCloud::from_bytes(&ply(true, &PLY_NAMES, &values)).unwrap();
        let reversed_names: Vec<&str> = PLY_NAMES.iter().copied().rev().collect();
        let reversed_values: Vec<f32> = values.into_iter().rev().collect();
        let binary =
            GaussianCloud::from_bytes(&ply(false, &reversed_names, &reversed_values)).unwrap();
        assert_eq!(ascii.gaussians, binary.gaussians);
        let g = ascii.gaussians[0];
        assert_eq!(g.position, [1.0, -2.0, 3.0]);
        assert_eq!(g.rotation, [0.0, 0.0, 0.0, 1.0]);
        assert!((g.scale[1] - 2.0).abs() < 1e-6);
        assert!((g.scale[2] - (-1.0_f32).exp()).abs() < 1e-6);
        assert!((g.color[0] - (0.5 + SH_C0) as f32).abs() < 1e-6);
        assert_eq!(g.color[3], 0.5);
    }

    #[test]
    fn ply_rejects_duplicates_missing_fields_truncation_and_overflow() {
        let values = ply_values();
        let mut names = PLY_NAMES.to_vec();
        names.push("x");
        let mut extended_values = values.to_vec();
        extended_values.push(1.0);
        assert!(GaussianCloud::from_bytes(&ply(false, &names, &extended_values)).is_err());
        assert!(GaussianCloud::from_bytes(&ply(false, &PLY_NAMES[..13], &values[..13])).is_err());
        let binary = ply(false, &PLY_NAMES, &values);
        assert!(GaussianCloud::from_bytes(&binary[..binary.len() - 1]).is_err());
        let mut overflow = values;
        overflow[3] = 1000.0;
        assert!(GaussianCloud::from_bytes(&ply(true, &PLY_NAMES, &overflow)).is_err());
        overflow[3] = -1000.0;
        assert!(GaussianCloud::from_bytes(&ply(true, &PLY_NAMES, &overflow)).is_err());
        overflow = values;
        overflow[0] = f32::INFINITY;
        assert!(GaussianCloud::from_bytes(&ply(false, &PLY_NAMES, &overflow)).is_err());
    }

    #[test]
    fn ply_validates_ignored_harmonics_and_declared_scalar_types() {
        let mut names = PLY_NAMES.to_vec();
        names.push("f_rest_0");
        let mut values = ply_values().to_vec();
        values.push(f32::NAN);
        assert!(GaussianCloud::from_bytes(&ply(false, &names, &values)).is_err());
        let ascii = String::from_utf8(ply(true, &PLY_NAMES, &ply_values())).unwrap();
        let invalid_integer = ascii
            .replace("property float x", "property uchar x")
            .replace("1 -2", "256 -2");
        assert!(GaussianCloud::from_bytes(invalid_integer.as_bytes()).is_err());
        let mut trailing = ascii.into_bytes();
        trailing.extend(b" 42");
        assert!(GaussianCloud::from_bytes(&trailing).is_err());
    }

    #[test]
    fn legacy_ksplat_decodes_bucket_boundaries_half_values_and_padding() {
        let cloud = GaussianCloud::from_bytes(&compressed_ksplat()).unwrap();
        assert_eq!(cloud.source_format, SourceFormat::KSplat);
        assert_eq!(cloud.gaussians.len(), 3);
        assert_eq!(cloud.gaussians[0].position, [10.0, 20.0, 30.0]);
        assert_eq!(cloud.gaussians[2].position, [-7.5, -20.0, -30.0]);
        assert_eq!(cloud.gaussians[2].scale, [1.0; 3]);
        assert_eq!(cloud.gaussians[2].rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(cloud.bounds_min, [-7.5, -20.0, -30.0]);
        assert_eq!(cloud.bounds_max, [10.0, 20.0, 30.0]);
    }

    #[test]
    fn legacy_ksplat_rejects_invalid_layout_and_numeric_data() {
        let original = compressed_ksplat();
        for (offset, value) in [(8, 0), (12, 1), (20, 16), (24, 0), (24, 32768)] {
            let mut bytes = original.clone();
            put_u32(&mut bytes, offset, value);
            assert!(
                GaussianCloud::from_bytes_with_format(
                    &bytes,
                    SourceFormat::KSplat,
                    LoadLimits::default()
                )
                .is_err()
            );
        }
        for length in [27, 1023, original.len() - 1] {
            assert!(
                GaussianCloud::from_bytes_with_format(
                    &original[..length],
                    SourceFormat::KSplat,
                    LoadLimits::default()
                )
                .is_err()
            );
        }
        let mut bytes = original.clone();
        put_f32(&mut bytes, 16, f32::NAN);
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
        let mut bytes = original.clone();
        put_f32(&mut bytes, KSPLAT_HEADER_BYTES + 4 * 24, f32::INFINITY);
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
        let mut bytes = original;
        let scale_offset = KSPLAT_HEADER_BYTES + 4 * 6;
        bytes[scale_offset..scale_offset + 2].copy_from_slice(&0x7c00_u16.to_le_bytes());
        assert!(GaussianCloud::from_bytes(&bytes).is_err());
    }

    #[test]
    fn legacy_uncompressed_ksplat_needs_no_bucket_metadata() {
        let mut bytes = vec![0; KSPLAT_HEADER_BYTES + 44];
        put_u32(&mut bytes, 4, 1);
        for (axis, value) in [1.0, 2.0, 3.0, 0.25, 0.5, 1.0].into_iter().enumerate() {
            put_f32(&mut bytes, KSPLAT_HEADER_BYTES + axis * 4, value);
        }
        bytes[KSPLAT_HEADER_BYTES + 24..KSPLAT_HEADER_BYTES + 28]
            .copy_from_slice(&[32, 64, 128, 255]);
        put_f32(&mut bytes, KSPLAT_HEADER_BYTES + 28, 2.0);
        let cloud = GaussianCloud::from_bytes(&bytes).unwrap();
        assert_eq!(cloud.gaussians[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(cloud.gaussians[0].rotation, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn half_decode_covers_subnormals_sign_and_nonfinite_values() {
        assert_eq!(half_to_f32(0), 0.0);
        assert_eq!(half_to_f32(0x8000).to_bits(), (-0.0_f32).to_bits());
        assert_eq!(half_to_f32(1), 2.0_f32.powi(-24));
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xbc00), -1.0);
        assert_eq!(half_to_f32(0x7bff), 65504.0);
        assert!(half_to_f32(0x7c00).is_infinite());
        assert!(half_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn no_partial_cloud_is_returned_when_a_late_record_is_invalid() {
        let mut bytes = splat();
        bytes.extend(splat());
        put_f32(&mut bytes, 32, f32::NAN);
        let error = GaussianCloud::from_bytes(&bytes).unwrap_err();
        assert!(error.to_string().contains("point 1"));
    }
}
