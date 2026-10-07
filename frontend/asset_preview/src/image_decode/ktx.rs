//! Bounded, two-dimensional KTX 1/2 display projections.
//!
//! Container rules: https://registry.khronos.org/KTX/specs/1.0/ktxspec.v1.html
//! and https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html .
//! DFD format enumerants/layouts follow Khronos KTX-Software's dfdutils.

use super::block::{BlockFormat, decode_blocks};
use super::{DecodedImage, checked_rgba_len};
use std::collections::BTreeSet;
use std::ops::Range;

const KTX1: &[u8; 12] = b"\xabKTX 11\xbb\r\n\x1a\n";
const KTX2: &[u8; 12] = b"\xabKTX 20\xbb\r\n\x1a\n";
const ASTC_SIZES: [(u8, u8); 14] = [
    (4, 4),
    (5, 4),
    (5, 5),
    (6, 5),
    (6, 6),
    (8, 5),
    (8, 6),
    (8, 8),
    (10, 5),
    (10, 6),
    (10, 8),
    (10, 10),
    (12, 10),
    (12, 12),
];

#[derive(Clone, Copy)]
enum Encoding {
    Bytes { channels: u8, bgr: bool },
    Blocks(BlockFormat),
}

#[derive(Clone, Copy)]
struct Format {
    encoding: Encoding,
    srgb: bool,
    opaque_bc1: bool,
    name: &'static str,
}

impl Format {
    fn bytes(channels: u8, bgr: bool, srgb: bool) -> Self {
        Self {
            encoding: Encoding::Bytes { channels, bgr },
            srgb,
            opaque_bc1: false,
            name: match (channels, bgr) {
                (3, false) => "RGB8",
                (3, true) => "BGR8",
                (4, false) => "RGBA8",
                _ => "BGRA8",
            },
        }
    }

    fn blocks(block: BlockFormat, srgb: bool, opaque_bc1: bool) -> Self {
        Self {
            encoding: Encoding::Blocks(block),
            srgb,
            opaque_bc1,
            name: match block {
                BlockFormat::Bc1 => "BC1",
                BlockFormat::Bc2 => "BC2",
                BlockFormat::Bc3 => "BC3",
                BlockFormat::Bc4 { signed: false } => "BC4 UNORM",
                BlockFormat::Bc4 { signed: true } => "BC4 SNORM",
                BlockFormat::Bc5 { signed: false } => "BC5 UNORM",
                BlockFormat::Bc5 { signed: true } => "BC5 SNORM",
                BlockFormat::Bc6 { signed: false } => "BC6H UFLOAT",
                BlockFormat::Bc6 { signed: true } => "BC6H SFLOAT",
                BlockFormat::Bc7 => "BC7",
                BlockFormat::Etc1 => "ETC1",
                BlockFormat::Etc2Rgb => "ETC2 RGB",
                BlockFormat::Etc2Rgba1 => "ETC2 RGB+A1",
                BlockFormat::Etc2Rgba8 => "ETC2 RGBA8",
                BlockFormat::EacR { signed: false } => "EAC R UNORM",
                BlockFormat::EacR { signed: true } => "EAC R SNORM",
                BlockFormat::EacRg { signed: false } => "EAC RG UNORM",
                BlockFormat::EacRg { signed: true } => "EAC RG SNORM",
                BlockFormat::Astc { .. } => "ASTC LDR",
            },
        }
    }

    fn geometry(self) -> (usize, usize, usize) {
        match self.encoding {
            Encoding::Bytes { channels, .. } => (1, 1, channels as usize),
            Encoding::Blocks(block) => match block {
                BlockFormat::Astc { width, height } => (width as usize, height as usize, 16),
                BlockFormat::Bc1
                | BlockFormat::Bc4 { .. }
                | BlockFormat::Etc1
                | BlockFormat::Etc2Rgb
                | BlockFormat::Etc2Rgba1
                | BlockFormat::EacR { .. } => (4, 4, 8),
                _ => (4, 4, 16),
            },
        }
    }

    fn level_len(self, width: u32, height: u32, ktx1: bool) -> Result<usize, String> {
        let (bw, bh, size) = self.geometry();
        let row = (width as usize)
            .div_ceil(bw)
            .checked_mul(size)
            .ok_or("KTX 行长度溢出")?;
        let stride = if ktx1 { align(row, 4)? } else { row };
        stride
            .checked_mul((height as usize).div_ceil(bh))
            .ok_or_else(|| "KTX 图像长度溢出".into())
    }

    fn decode(self, bytes: &[u8], width: u32, height: u32, ktx1: bool) -> Result<Vec<u8>, String> {
        if bytes.len() != self.level_len(width, height, ktx1)? {
            return Err("KTX 图像长度与格式、尺寸不一致".into());
        }
        let mut rgba = match self.encoding {
            Encoding::Blocks(block) => decode_blocks(bytes, width, height, block)?,
            Encoding::Bytes { channels, bgr } => {
                let mut output = vec![0; checked_rgba_len(width, height)?];
                let row = width as usize * channels as usize;
                let stride = if ktx1 { align(row, 4)? } else { row };
                for (source, destination) in bytes
                    .chunks_exact(stride)
                    .zip(output.chunks_exact_mut(width as usize * 4))
                {
                    for (src, dst) in source[..row]
                        .chunks_exact(channels as usize)
                        .zip(destination.as_chunks_mut::<4>().0)
                    {
                        dst.copy_from_slice(&[
                            src[if bgr { 2 } else { 0 }],
                            src[1],
                            src[if bgr { 0 } else { 2 }],
                            if channels == 4 { src[3] } else { 255 },
                        ]);
                    }
                }
                output
            }
        };
        if self.opaque_bc1 {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
        // The shared BC4 viewer projection is grayscale. KTX component mapping
        // instead requires absent green/blue channels to be zero, including
        // when KTXswizzle subsequently refers to them.
        if matches!(self.encoding, Encoding::Blocks(BlockFormat::Bc4 { .. })) {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel[1] = 0;
                pixel[2] = 0;
            }
        }
        Ok(rgba)
    }
}

#[derive(Default)]
struct Metadata {
    flip_x: bool,
    flip_y: bool,
    orientation_present: bool,
    swizzle: Option<[u8; 4]>,
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.starts_with(KTX1) {
        decode_v1(bytes)
    } else if bytes.starts_with(KTX2) {
        decode_v2(bytes)
    } else {
        Err("KTX 标识无效或文件已截断".into())
    }
}

fn decode_v1(bytes: &[u8]) -> Result<DecodedImage, String> {
    let header = slice(bytes, 0, 64)?;
    let big = match &header[12..16] {
        [1, 2, 3, 4] => false,
        [4, 3, 2, 1] => true,
        _ => return Err("KTX1 endianness 标记无效".into()),
    };
    let u = |offset| read_u32(header, offset, big);
    let (width, height) = (u(36)?, u(40)?);
    validate_2d(width, height, u(44)?, u(48)?, u(52)?)?;
    let format = gl_format(u(16)?, u(20)?, u(24)?, u(28)?, u(32)?)?;
    let levels = validate_levels(width, height, u(56)?)?;
    let kv_len = u(60)? as usize;
    let metadata = metadata(slice(bytes, 64, kv_len)?, big, true)?;
    let mut cursor = 64usize
        .checked_add(kv_len)
        .ok_or("KTX1 metadata 长度溢出")?;
    let mut base = 0..0;
    for level in 0..levels {
        let size = read_u32(bytes, cursor, big)? as usize;
        cursor = cursor.checked_add(4).ok_or("KTX1 mip 偏移溢出")?;
        let expected = format.level_len((width >> level).max(1), (height >> level).max(1), true)?;
        if size != expected {
            return Err(format!("KTX1 mip {level} 长度与尺寸不一致"));
        }
        let end = range(bytes, cursor, size)?.end;
        if level == 0 {
            base = cursor..end;
        }
        cursor = align(end, 4)?;
        zero_padding(bytes, end, cursor)?;
    }
    if cursor != bytes.len() {
        return Err("KTX1 包含未声明的尾随数据".into());
    }
    finish(format, &bytes[base], width, height, true, metadata, levels)
}

fn decode_v2(bytes: &[u8]) -> Result<DecodedImage, String> {
    let header = slice(bytes, 0, 80)?;
    let u = |offset| read_u32(header, offset, false);
    let vk = u(12)?;
    if u(44)? != 0 {
        return Err(
            "不支持 KTX2 超压缩（BasisLZ、Zstd、Zlib 等）；请导出未超压缩的二维纹理".into(),
        );
    }
    if vk == 0 {
        return Err("不支持 KTX2 BasisU / ETC1S / UASTC 或自定义 vkFormat".into());
    }
    let format = vk_format(vk)?;
    if u(16)? != 1 {
        return Err("KTX2 typeSize 与格式不一致".into());
    }
    let (width, height) = (u(20)?, u(24)?);
    validate_2d(width, height, u(28)?, u(32)?, u(36)?)?;
    let raw_levels = u(40)?;
    if raw_levels == 0 && matches!(format.encoding, Encoding::Blocks(_)) {
        return Err("KTX2 块压缩纹理的 levelCount 不能为 0".into());
    }
    let levels = validate_levels(width, height, raw_levels)?;
    let index_end = 80 + levels as usize * 24;
    slice(bytes, 80, levels as usize * 24)?;
    let (dfd_offset, dfd_len) = (u(48)? as usize, u(52)? as usize);
    if dfd_offset != index_end || dfd_len % 4 != 0 {
        return Err("KTX2 DFD 偏移或对齐无效".into());
    }
    let dfd = range(bytes, dfd_offset, dfd_len)?;
    validate_dfd(&bytes[dfd.clone()], format)?;
    let (kv_offset, kv_len) = (u(56)? as usize, u(60)? as usize);
    let (meta, mut cursor) = if kv_len == 0 {
        if kv_offset != 0 {
            return Err("KTX2 空 metadata 的 offset 必须为 0".into());
        }
        (Metadata::default(), dfd.end)
    } else {
        if kv_offset != dfd.end {
            return Err("KTX2 metadata 与 DFD 不连续或范围重叠".into());
        }
        let kv = range(bytes, kv_offset, kv_len)?;
        (metadata(&bytes[kv.clone()], false, false)?, kv.end)
    };
    if read_u64(header, 64)? != 0 || read_u64(header, 72)? != 0 {
        return Err("KTX2 未超压缩纹理不能包含 supercompression global data".into());
    }
    // The mip array is physically smallest-first. Validate every range, including
    // levels that will not be decoded, before allocating the base projection.
    let texel_size = format.geometry().2;
    let alignment = if texel_size == 3 {
        12
    } else {
        texel_size.max(4)
    };
    let mut base = 0..0;
    for level in (0..levels).rev() {
        let index = 80 + level as usize * 24;
        let offset =
            usize::try_from(read_u64(bytes, index)?).map_err(|_| "KTX2 mip 偏移超出平台范围")?;
        let size = usize::try_from(read_u64(bytes, index + 8)?)
            .map_err(|_| "KTX2 mip 长度超出平台范围")?;
        let uncompressed = read_u64(bytes, index + 16)?;
        let expected =
            format.level_len((width >> level).max(1), (height >> level).max(1), false)?;
        if size != expected || uncompressed != size as u64 {
            return Err(format!("KTX2 mip {level} 长度与格式、尺寸不一致"));
        }
        let aligned = align(cursor, alignment)?;
        if offset != aligned {
            return Err("KTX2 mip 偏移、对齐、顺序或范围重叠无效".into());
        }
        zero_padding(bytes, cursor, aligned)?;
        let mip = range(bytes, offset, size)?;
        cursor = mip.end;
        if level == 0 {
            base = mip;
        }
    }
    if cursor != bytes.len() {
        return Err("KTX2 包含未声明的尾随数据".into());
    }
    finish(format, &bytes[base], width, height, false, meta, levels)
}

fn validate_2d(width: u32, height: u32, depth: u32, layers: u32, faces: u32) -> Result<(), String> {
    if height == 0 || depth != 0 || layers != 0 || faces != 1 {
        return Err("仅支持 KTX 二维纹理；不支持 1D、volume、array 或 cubemap".into());
    }
    checked_rgba_len(width, height)?;
    Ok(())
}

fn validate_levels(width: u32, height: u32, levels: u32) -> Result<u32, String> {
    let maximum = 32 - width.max(height).leading_zeros();
    if levels.max(1) > maximum {
        return Err("KTX mip 数量超出图像尺寸允许范围".into());
    }
    Ok(levels.max(1))
}

fn finish(
    format: Format,
    data: &[u8],
    width: u32,
    height: u32,
    ktx1: bool,
    meta: Metadata,
    levels: u32,
) -> Result<DecodedImage, String> {
    let mut rgba = format.decode(data, width, height, ktx1)?;
    if rgba.len() != checked_rgba_len(width, height)? {
        return Err("KTX 解码输出长度无效".into());
    }
    let stride = width as usize * 4;
    if meta.flip_y {
        for y in 0..height as usize / 2 {
            let (top, bottom) = rgba.split_at_mut((height as usize - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
    }
    if meta.flip_x {
        for row in rgba.chunks_exact_mut(stride) {
            for x in 0..width as usize / 2 {
                for channel in 0..4 {
                    row.swap(x * 4 + channel, (width as usize - x - 1) * 4 + channel);
                }
            }
        }
    }
    if let Some(swizzle) = meta.swizzle {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let original = [pixel[0], pixel[1], pixel[2], pixel[3], 0, 255];
            for (target, source) in pixel.iter_mut().zip(swizzle) {
                *target = original[source as usize];
            }
        }
    }
    let hdr = matches!(format.encoding, Encoding::Blocks(BlockFormat::Bc6 { .. }));
    let mut note = format!("二维 base mip（共 {levels} 层）");
    if hdr {
        note.push_str("；HDR 色调映射显示投影");
    } else if !format.srgb {
        note.push_str("；原始纹理通道预览，不推测材质色彩用途");
    }
    if !meta.orientation_present {
        note.push_str("；未声明方向，按左上原点显示");
    }
    if meta.flip_x || meta.flip_y {
        note.push_str("；已应用方向元数据");
    }
    if meta.swizzle.is_some() {
        note.push_str("；已应用通道映射");
    }
    Ok(DecodedImage {
        rgba,
        width,
        height,
        format: format!("{} · {}", if ktx1 { "KTX" } else { "KTX2" }, format.name),
        color_info: if hdr {
            "HDR → RGBA8".into()
        } else if format.srgb {
            "sRGB · RGBA8 显示投影".into()
        } else {
            "Linear / 数据纹理 · RGBA8 显示投影".into()
        },
        note,
    })
}

fn gl_format(
    ty: u32,
    type_size: u32,
    external: u32,
    internal: u32,
    base: u32,
) -> Result<Format, String> {
    if type_size != 1 {
        return Err("仅支持 KTX1 8-bit 或白名单内块压缩格式".into());
    }
    if ty != 0 {
        if ty != 0x1401 {
            return Err("仅支持 KTX1 UNSIGNED_BYTE 未压缩像素".into());
        }
        let (channels, bgr) = match external {
            0x1907 => (3, false),
            0x1908 => (4, false),
            0x80e0 => (3, true),
            0x80e1 => (4, true),
            _ => return Err("不支持此 KTX1 未压缩通道排列".into()),
        };
        let expected_base = if channels == 3 { 0x1907 } else { 0x1908 };
        let srgb = match (channels, internal) {
            (3, 0x1907 | 0x8051) | (4, 0x1908 | 0x8058) => false,
            (3, 0x8c41) | (4, 0x8c43) => true,
            _ => return Err("KTX1 internal format 与 8-bit 通道排列不一致".into()),
        };
        if base != expected_base {
            return Err("KTX1 base internal format 不一致".into());
        }
        return Ok(Format::bytes(channels, bgr, srgb));
    }
    if external != 0 {
        return Err("KTX1 压缩图像的 glFormat 必须为 0".into());
    }
    use BlockFormat::*;
    let (block, srgb, expected_base, opaque) = match internal {
        0x83f0 => (Bc1, false, 0x1907, true),
        0x83f1 => (Bc1, false, 0x1908, false),
        0x83f2 => (Bc2, false, 0x1908, false),
        0x83f3 => (Bc3, false, 0x1908, false),
        0x8c4c => (Bc1, true, 0x1907, true),
        0x8c4d => (Bc1, true, 0x1908, false),
        0x8c4e => (Bc2, true, 0x1908, false),
        0x8c4f => (Bc3, true, 0x1908, false),
        0x8dbb => (Bc4 { signed: false }, false, 0x1903, false),
        0x8dbc => (Bc4 { signed: true }, false, 0x1903, false),
        0x8dbd => (Bc5 { signed: false }, false, 0x8227, false),
        0x8dbe => (Bc5 { signed: true }, false, 0x8227, false),
        0x8e8e => (Bc6 { signed: true }, false, 0x1907, false),
        0x8e8f => (Bc6 { signed: false }, false, 0x1907, false),
        0x8e8c => (Bc7, false, 0x1908, false),
        0x8e8d => (Bc7, true, 0x1908, false),
        0x8d64 => (Etc1, false, 0x1907, false),
        0x9270 => (EacR { signed: false }, false, 0x1903, false),
        0x9271 => (EacR { signed: true }, false, 0x1903, false),
        0x9272 => (EacRg { signed: false }, false, 0x8227, false),
        0x9273 => (EacRg { signed: true }, false, 0x8227, false),
        0x9274 => (Etc2Rgb, false, 0x1907, false),
        0x9275 => (Etc2Rgb, true, 0x1907, false),
        0x9276 => (Etc2Rgba1, false, 0x1908, false),
        0x9277 => (Etc2Rgba1, true, 0x1908, false),
        0x9278 => (Etc2Rgba8, false, 0x1908, false),
        0x9279 => (Etc2Rgba8, true, 0x1908, false),
        0x93b0..=0x93bd | 0x93d0..=0x93dd => {
            let srgb = internal >= 0x93d0;
            let (width, height) =
                ASTC_SIZES[(internal - if srgb { 0x93d0 } else { 0x93b0 }) as usize];
            (Astc { width, height }, srgb, 0x1908, false)
        }
        _ => return Err(format!("不支持 KTX1 压缩格式 0x{internal:x}")),
    };
    if base != expected_base {
        return Err("KTX1 压缩格式与 base internal format 不一致".into());
    }
    Ok(Format::blocks(block, srgb, opaque))
}

fn vk_format(vk: u32) -> Result<Format, String> {
    use BlockFormat::*;
    let blocks = |block, srgb| Format::blocks(block, srgb, false);
    Ok(match vk {
        23 | 29 => Format::bytes(3, false, vk == 29),
        30 | 36 => Format::bytes(3, true, vk == 36),
        37 | 43 => Format::bytes(4, false, vk == 43),
        44 | 50 => Format::bytes(4, true, vk == 50),
        131..=134 => Format::blocks(Bc1, vk.is_multiple_of(2), vk <= 132),
        135 | 136 => blocks(Bc2, vk == 136),
        137 | 138 => blocks(Bc3, vk == 138),
        139 | 140 => blocks(Bc4 { signed: vk == 140 }, false),
        141 | 142 => blocks(Bc5 { signed: vk == 142 }, false),
        143 | 144 => blocks(Bc6 { signed: vk == 144 }, false),
        145 | 146 => blocks(Bc7, vk == 146),
        147 | 148 => blocks(Etc2Rgb, vk == 148),
        149 | 150 => blocks(Etc2Rgba1, vk == 150),
        151 | 152 => blocks(Etc2Rgba8, vk == 152),
        153 | 154 => blocks(EacR { signed: vk == 154 }, false),
        155 | 156 => blocks(EacRg { signed: vk == 156 }, false),
        157..=184 => {
            let (width, height) = ASTC_SIZES[((vk - 157) / 2) as usize];
            blocks(Astc { width, height }, vk.is_multiple_of(2))
        }
        _ => {
            return Err(format!(
                "不支持 KTX2 vkFormat {vk}（包括 ASTC HDR、自定义和多平面格式）"
            ));
        }
    })
}

// (bit offset, bit length minus one, channel plus datatype flags, lower, upper).
type Sample = (u16, u8, u8, u32, u32);

fn dfd_samples(format: Format) -> (u8, Vec<Sample>) {
    let mut samples = Vec::with_capacity(4);
    if let Encoding::Bytes { channels, bgr } = format.encoding {
        for n in 0..channels {
            let channel = if n == 3 {
                15
            } else if bgr && n != 1 {
                2 - n
            } else {
                n
            };
            samples.push((
                n as u16 * 8,
                7,
                channel
                    | if format.srgb && channel == 15 {
                        0x10
                    } else {
                        0
                    },
                0,
                255,
            ));
        }
        return (1, samples);
    }
    let Encoding::Blocks(block) = format.encoding else {
        unreachable!()
    };
    use BlockFormat::*;
    let (model, first, second, bits, signed, float) = match block {
        Bc1 => (
            128,
            if format.opaque_bc1 { 0 } else { 1 },
            None,
            64,
            false,
            false,
        ),
        Bc2 => (129, 15, Some((64, 0)), 64, false, false),
        Bc3 => (130, 15, Some((64, 0)), 64, false, false),
        Bc4 { signed } => (131, 0, None, 64, signed, false),
        Bc5 { signed } => (132, 0, Some((64, 1)), 64, signed, false),
        Bc6 { signed } => (133, 0, None, 128, signed, true),
        Bc7 => (134, 0, None, 128, false, false),
        Etc1 => (160, 0, None, 64, false, false),
        Etc2Rgb => (161, 2, None, 64, false, false),
        Etc2Rgba1 => (161, 2, Some((0, 15)), 64, false, false),
        Etc2Rgba8 => (161, 15, Some((64, 2)), 64, false, false),
        EacR { signed } => (161, 0, None, 64, signed, false),
        EacRg { signed } => (161, 0, Some((64, 1)), 64, signed, false),
        Astc { .. } => (162, 0, None, 128, false, false),
    };
    let (lower, upper) = if float {
        (
            if signed { (-1.0f32).to_bits() } else { 0 },
            1.0f32.to_bits(),
        )
    } else if signed {
        (0x80000000, 0x7fffffff)
    } else {
        (0, u32::MAX)
    };
    let flags: u8 = (if signed { 0x40 } else { 0 }) | if float { 0x80 } else { 0 };
    let channel = |c: u8| c | flags | if format.srgb && c == 15 { 0x10 } else { 0 };
    samples.push((0, bits - 1, channel(first), lower, upper));
    if let Some((offset, second)) = second {
        samples.push((offset, bits - 1, channel(second), lower, upper));
    }
    (model, samples)
}

fn validate_dfd(bytes: &[u8], format: Format) -> Result<(), String> {
    slice(bytes, 0, 28)?;
    let size = read_u32(bytes, 0, false)? as usize;
    let block = read_u32(bytes, 8, false)?;
    let (model, expected) = dfd_samples(format);
    if size != bytes.len()
        || read_u32(bytes, 4, false)? != 0
        || block & 0xffff != 2
        || (block >> 16) as usize != size - 4
        || size != 28 + 16 * expected.len()
    {
        return Err("KTX2 DFD 必须是匹配格式的单个 Khronos v2 basic descriptor".into());
    }
    if bytes[12] != model {
        return Err("KTX2 DFD color model 与 vkFormat 不一致".into());
    }
    if bytes[13] > 1 {
        return Err("不支持此 KTX2 DFD 色域；请导出 BT.709 / sRGB".into());
    }
    if bytes[14] != if format.srgb { 2 } else { 1 } {
        return Err("KTX2 DFD transfer function 与支持的 Linear / sRGB 格式不一致".into());
    }
    if bytes[15] != 0 {
        return Err("不支持 KTX2 预乘 alpha 或未知 DFD flags".into());
    }
    let (bw, bh, block_bytes) = format.geometry();
    if bytes[16..20] != [(bw - 1) as u8, (bh - 1) as u8, 0, 0]
        || bytes[20] as usize != block_bytes
        || bytes[21..28].iter().any(|b| *b != 0)
    {
        return Err("KTX2 DFD block geometry / bytesPlane 与 vkFormat 不一致".into());
    }
    let mut seen = 0u8;
    for sample in bytes[28..].as_chunks::<16>().0 {
        let actual = (
            u16::from_le_bytes([sample[0], sample[1]]),
            sample[2],
            sample[3],
            read_u32(sample, 8, false)?,
            read_u32(sample, 12, false)?,
        );
        if sample[4..8].iter().any(|b| *b != 0) {
            return Err("不支持 KTX2 非标准 DFD sample position".into());
        }
        let Some(index) = expected.iter().position(|s| *s == actual) else {
            return Err("KTX2 DFD sample layout 与 vkFormat 不一致".into());
        };
        if seen & (1 << index) != 0 {
            return Err("KTX2 DFD sample 重复".into());
        }
        seen |= 1 << index;
    }
    Ok(())
}

fn metadata(bytes: &[u8], big: bool, v1: bool) -> Result<Metadata, String> {
    if bytes.len() > 1024 * 1024 || !bytes.len().is_multiple_of(4) {
        return Err("KTX metadata 超过 1 MiB 或未按 4-byte 对齐".into());
    }
    let mut result = Metadata::default();
    let mut cursor = 0;
    let mut keys = BTreeSet::new();
    let mut previous = None;
    while cursor < bytes.len() {
        if keys.len() >= 4096 {
            return Err("KTX metadata 条目超限".into());
        }
        let size = read_u32(bytes, cursor, big)? as usize;
        cursor += 4;
        let item = slice(bytes, cursor, size)?;
        let separator = item
            .iter()
            .position(|b| *b == 0)
            .ok_or("KTX metadata key 缺少终止符")?;
        let key =
            std::str::from_utf8(&item[..separator]).map_err(|_| "KTX metadata key 不是 UTF-8")?;
        if key.is_empty() || key.starts_with('\u{feff}') || !keys.insert(key) {
            return Err("KTX metadata key 为空、含 BOM 或重复".into());
        }
        if !v1 && previous.is_some_and(|last| last > key) {
            return Err("KTX2 metadata key 未排序".into());
        }
        previous = Some(key);
        let value = &item[separator + 1..];
        match key {
            "KTXorientation" => {
                let text = text_value(value)?;
                let orientation = if v1 {
                    match text {
                        "S=r,T=d" => b"rd",
                        "S=r,T=u" => b"ru",
                        "S=l,T=d" => b"ld",
                        "S=l,T=u" => b"lu",
                        _ => return Err("不支持或无效的 KTX1 二维方向元数据".into()),
                    }
                } else {
                    match text {
                        "rd" => b"rd",
                        "ru" => b"ru",
                        "ld" => b"ld",
                        "lu" => b"lu",
                        _ => return Err("无效的 KTX2 二维方向元数据".into()),
                    }
                };
                result.flip_x = orientation[0] == b'l';
                result.flip_y = orientation[1] == b'u';
                result.orientation_present = true;
            }
            "KTXswizzle" => {
                let value = text_value(value)?.as_bytes();
                if value.len() != 4 {
                    return Err("KTXswizzle 必须含 4 个 rgba01 通道".into());
                }
                let mut swizzle = [0; 4];
                for (out, channel) in swizzle.iter_mut().zip(value) {
                    *out = match channel {
                        b'r' => 0,
                        b'g' => 1,
                        b'b' => 2,
                        b'a' => 3,
                        b'0' => 4,
                        b'1' => 5,
                        _ => return Err("KTXswizzle 含未知通道".into()),
                    };
                }
                result.swizzle = Some(swizzle);
            }
            "KTXwriter" | "KTXwriterScParams" => {}
            _ if key.starts_with("KTX") || key.starts_with("ktx") => {
                return Err(format!("不支持 KTX 保留元数据 {key}"));
            }
            _ => {}
        }
        cursor = cursor.checked_add(size).ok_or("KTX metadata 偏移溢出")?;
        let aligned = align(cursor, 4)?;
        zero_padding(bytes, cursor, aligned)?;
        cursor = aligned;
    }
    Ok(result)
}

fn text_value(bytes: &[u8]) -> Result<&str, String> {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    if bytes.contains(&0) {
        return Err("KTX metadata 文本含嵌入终止符".into());
    }
    std::str::from_utf8(bytes).map_err(|_| "KTX metadata 文本不是 UTF-8".into())
}

fn align(value: usize, alignment: usize) -> Result<usize, String> {
    value
        .checked_add((alignment - value % alignment) % alignment)
        .ok_or_else(|| "KTX 对齐溢出".into())
}

fn range(bytes: &[u8], offset: usize, len: usize) -> Result<Range<usize>, String> {
    let end = offset.checked_add(len).ok_or("KTX 范围溢出")?;
    if end > bytes.len() {
        return Err("KTX 文件截断或范围超出文件长度".into());
    }
    Ok(offset..end)
}

fn slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], String> {
    Ok(&bytes[range(bytes, offset, len)?])
}

fn read_u32(bytes: &[u8], offset: usize, big: bool) -> Result<u32, String> {
    let word = slice(bytes, offset, 4)?;
    let word = [word[0], word[1], word[2], word[3]];
    Ok(if big {
        u32::from_be_bytes(word)
    } else {
        u32::from_le_bytes(word)
    })
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let word = slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        word[0], word[1], word[2], word[3], word[4], word[5], word[6], word[7],
    ]))
}

fn zero_padding(bytes: &[u8], start: usize, end: usize) -> Result<(), String> {
    if slice(bytes, start, end - start)?.iter().any(|b| *b != 0) {
        return Err("KTX 对齐 padding 必须为 0".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::decode;

    fn u32_at(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn u64_at(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn kv(entries: &[(&str, &str)], big: bool) -> Vec<u8> {
        let mut output = Vec::new();
        for (key, value) in entries {
            let length = (key.len() + value.len() + 2) as u32;
            output.extend(if big {
                length.to_be_bytes()
            } else {
                length.to_le_bytes()
            });
            output.extend_from_slice(key.as_bytes());
            output.push(0);
            output.extend_from_slice(value.as_bytes());
            output.push(0);
            while output.len() % 4 != 0 {
                output.push(0);
            }
        }
        output
    }

    // The payload is caller-owned actual texels/blocks; only wire headers are
    // assembled here. Expected pixels never use the production format table.
    fn v1(
        dimensions: [u32; 2],
        external: u32,
        internal: u32,
        base: u32,
        data: &[u8],
        entries: &[(&str, &str)],
        big: bool,
    ) -> Vec<u8> {
        let [width, height] = dimensions;
        let metadata = kv(entries, big);
        let mut file = b"\xabKTX 11\xbb\r\n\x1a\n".to_vec();
        for word in [
            0x04030201,
            if external == 0 { 0 } else { 0x1401 },
            1,
            external,
            internal,
            base,
            width,
            height,
            0,
            0,
            1,
            1,
            metadata.len() as u32,
        ] {
            file.extend(if big {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            });
        }
        file.extend(metadata);
        file.extend(if big {
            (data.len() as u32).to_be_bytes()
        } else {
            (data.len() as u32).to_le_bytes()
        });
        file.extend_from_slice(data);
        while !file.len().is_multiple_of(4) {
            file.push(0);
        }
        file
    }

    // Standard Khronos basic DFD descriptors, expressed directly as wire words.
    // These deliberately do not call dfd_samples/vk_format. Source rules:
    // KTX-Software/external/dfdutils/createdfd.c createDFDCompressed and
    // compModelMapping/compFirstChannel/compSecondChannel/compChannelBits.
    fn rgba_dfd() -> Vec<u8> {
        [
            92u32, 0, 0x00580002, 0x00010101, 0, 4, 0, 0x00070000, 0, 0, 255, 0x01070008, 0, 0,
            255, 0x02070010, 0, 0, 255, 0x0f070018, 0, 0, 255,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    fn rgb_dfd() -> Vec<u8> {
        [
            76u32, 0, 0x00480002, 0x00010101, 0, 3, 0, 0x00070000, 0, 0, 255, 0x01070008, 0, 0,
            255, 0x02070010, 0, 0, 255,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    fn bc1_dfd() -> Vec<u8> {
        [
            44u32, 0, 0x00280002, 0x00010180, 0x00000303, 8, 0, 0x013f0000, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    fn etc2_dfd() -> Vec<u8> {
        [
            44u32, 0, 0x00280002, 0x000101a1, 0x00000303, 8, 0, 0x023f0000, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    fn v2(
        width: u32,
        height: u32,
        vk: u32,
        dfd: &[u8],
        levels: &[&[u8]],
        alignment: usize,
        entries: &[(&str, &str)],
    ) -> Vec<u8> {
        let metadata = kv(entries, false);
        let index_end = 80 + 24 * levels.len();
        let mut file = vec![0u8; index_end];
        file[..12].copy_from_slice(b"\xabKTX 20\xbb\r\n\x1a\n");
        for (offset, word) in [
            (12, vk),
            (16, 1),
            (20, width),
            (24, height),
            (36, 1),
            (40, levels.len() as u32),
            (48, index_end as u32),
            (52, dfd.len() as u32),
        ] {
            u32_at(&mut file, offset, word);
        }
        if !metadata.is_empty() {
            u32_at(&mut file, 56, (index_end + dfd.len()) as u32);
            u32_at(&mut file, 60, metadata.len() as u32);
        }
        file.extend_from_slice(dfd);
        file.extend(metadata);
        for (index, data) in levels.iter().enumerate().rev() {
            while !file.len().is_multiple_of(alignment) {
                file.push(0);
            }
            let offset = file.len() as u64;
            u64_at(&mut file, 80 + index * 24, offset);
            u64_at(&mut file, 88 + index * 24, data.len() as u64);
            u64_at(&mut file, 96 + index * 24, data.len() as u64);
            file.extend_from_slice(data);
        }
        file
    }

    fn error(file: &[u8]) -> String {
        match decode(file) {
            Ok(_) => panic!("invalid fixture unexpectedly decoded"),
            Err(error) => error,
        }
    }

    #[test]
    fn ktx1_rgb_row_padding_is_skipped_and_header_endianness_is_honored() {
        for big in [false, true] {
            let image = decode(&v1(
                [1, 2],
                0x1907,
                0x8051,
                0x1907,
                &[255, 0, 0, 91, 0, 255, 0, 73],
                &[],
                big,
            ))
            .unwrap();
            assert_eq!((image.width, image.height), (1, 2));
            assert_eq!(image.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
        }
    }

    #[test]
    fn ktx1_bgra_and_both_axis_orientation_produce_logical_top_left_pixels() {
        let image = decode(&v1(
            [2, 2],
            0x80e1,
            0x8058,
            0x1908,
            &[
                30, 20, 10, 40, 70, 60, 50, 80, 110, 100, 90, 120, 150, 140, 130, 160,
            ],
            &[("KTXorientation", "S=l,T=u")],
            false,
        ))
        .unwrap();
        assert_eq!(
            image.rgba,
            [
                130, 140, 150, 160, 90, 100, 110, 120, 50, 60, 70, 80, 10, 20, 30, 40
            ]
        );
    }

    #[test]
    fn ktx1_bc1_alpha_and_opaque_rgb_are_distinct() {
        let transparent_block = [0, 0, 0, 0, 255, 255, 255, 255];
        let alpha = decode(&v1(
            [3, 2],
            0,
            0x83f1,
            0x1908,
            &transparent_block,
            &[],
            false,
        ))
        .unwrap();
        assert_eq!(alpha.rgba, [0u8; 24]);
        let opaque = decode(&v1(
            [3, 2],
            0,
            0x83f0,
            0x1907,
            &transparent_block,
            &[],
            false,
        ))
        .unwrap();
        assert!(
            opaque
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 255])
        );
    }

    #[test]
    fn ktx1_astc_void_extent_ldr_block_decodes_real_red_pixels() {
        // ASTC constant-color LDR void extent, all extent bits set, RGBA16 UNORM.
        let red = [
            0xfc, 0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff,
        ];
        let image = decode(&v1([5, 4], 0, 0x93b1, 0x1908, &red, &[], false)).unwrap();
        assert_eq!(image.rgba.len(), 5 * 4 * 4);
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [255, 0, 0, 255])
        );
    }

    #[test]
    fn ktx_swizzle_reads_missing_bc4_components_as_zero() {
        let white_red_channel = [255, 255, 0, 0, 0, 0, 0, 0];
        let image = decode(&v1(
            [4, 4],
            0,
            0x8dbb,
            0x1903,
            &white_red_channel,
            &[("KTXswizzle", "ggg1")],
            false,
        ))
        .unwrap();
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 255])
        );
    }

    #[test]
    fn ktx2_rgb_rows_are_tightly_packed_and_mip_data_uses_twelve_byte_alignment() {
        let file = v2(1, 2, 23, &rgb_dfd(), &[&[255, 0, 0, 0, 255, 0]], 12, &[]);
        let image = decode(&file).unwrap();
        assert_eq!(image.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn ktx2_orientation_and_swizzle_are_applied_after_decoding() {
        let file = v2(
            1,
            2,
            37,
            &rgba_dfd(),
            &[&[10, 20, 30, 40, 50, 60, 70, 80]],
            4,
            &[("KTXorientation", "ru"), ("KTXswizzle", "bg01")],
        );
        let image = decode(&file).unwrap();
        assert_eq!(image.rgba, [70, 60, 0, 255, 30, 20, 0, 255]);
        assert!(image.note.contains("已应用通道映射"));
    }

    #[test]
    fn ktx2_base_mip_comes_from_index_zero_not_first_physical_image() {
        let red = [
            255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ];
        let green = [0, 255, 0, 255];
        let file = v2(2, 2, 37, &rgba_dfd(), &[&red, &green], 4, &[]);
        let image = decode(&file).unwrap();
        assert_eq!(image.rgba, red);
        assert!(image.note.contains("共 2 层"));
    }

    #[test]
    fn ktx2_bc1_alpha_and_etc2_blocks_decode_with_matching_dfd() {
        let alpha = decode(&v2(
            4,
            4,
            133,
            &bc1_dfd(),
            &[&[0, 0, 0, 0, 255, 255, 255, 255]],
            8,
            &[],
        ))
        .unwrap();
        assert_eq!(alpha.rgba, [0u8; 64]);
        let etc = decode(&v2(4, 4, 147, &etc2_dfd(), &[&[0; 8]], 8, &[])).unwrap();
        assert!(
            etc.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [2, 2, 2, 255])
        );
    }

    #[test]
    fn ktx_software_bc7_srgb_dfd_keeps_128_bit_sample_and_alpha() {
        // BC7 is model 134, one 128-bit COLOR sample, unsigned limits [0, UINT_MAX].
        // Unlike ETC2 A8, its combined color/alpha sample has no LINEAR flag.
        let dfd: Vec<u8> = [
            44u32, 0, 0x00280002, 0x00020186, 0x00000303, 16, 0, 0x007f0000, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        // BC7 mode 6, identical endpoints, RGBA = [253, 1, 1, 129].
        let block = [
            0x40, 0xbf, 0x1f, 0x00, 0x00, 0x00, 0x80, 0xc0, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ];
        let file = v2(4, 4, 146, &dfd, &[&block], 16, &[]);
        let image = decode(&file).unwrap();
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [253, 1, 1, 129])
        );
        assert!(image.color_info.contains("sRGB"));
    }

    #[test]
    fn ktx_software_bc1_rgb_srgb_dfd_uses_color_channel_without_alpha_sample() {
        let dfd: Vec<u8> = [
            44u32, 0, 0x00280002, 0x00020180, 0x00000303, 8, 0, 0x003f0000, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        let block = [0, 0, 0, 0, 255, 255, 255, 255];
        let file = v2(4, 4, 132, &dfd, &[&block], 8, &[]);
        let image = decode(&file).unwrap();
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 255])
        );
        let mut mismatch = file;
        // A BC1 ALPHAPRESENT sample cannot be substituted for the RGB format.
        mismatch[104 + 31] = 1;
        assert!(error(&mismatch).contains("sample layout"));
    }

    #[test]
    fn ktx_software_etc2_srgb_alpha_dfd_has_separate_linear_alpha_sample() {
        let rgba8_dfd: Vec<u8> = [
            60u32, 0, 0x00380002, 0x000201a1, 0x00000303, 16, 0, 0x1f3f0000, 0, 0, 0xffffffff,
            0x023f0040, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        let rgba1_dfd: Vec<u8> = [
            60u32, 0, 0x00380002, 0x000201a1, 0x00000303, 8, 0, 0x023f0000, 0, 0, 0xffffffff,
            0x1f3f0000, 0, 0, 0xffffffff,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        // EAC alpha base 128 / multiplier 0; ETC2 individual mode RGB modifier +2.
        let rgba8 = [128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let image = decode(&v2(4, 4, 152, &rgba8_dfd, &[&rgba8], 16, &[])).unwrap();
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [2, 2, 2, 128])
        );
        // Opaque ETC2 differential block; A1 COLOR and ALPHA share the same bits.
        let rgba1 = [0, 0, 0, 2, 0, 0, 0, 0];
        let image = decode(&v2(4, 4, 150, &rgba1_dfd, &[&rgba1], 8, &[])).unwrap();
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [2, 2, 2, 255])
        );

        // Sample ordering does not alter component layout; permit a writer to
        // list RGB first while retaining its bit offset, then list alpha.
        let mut reordered = rgba8_dfd;
        let (header_and_first, second) = reordered.split_at_mut(44);
        header_and_first[28..44].swap_with_slice(&mut second[..16]);
        assert!(decode(&v2(4, 4, 152, &reordered, &[&rgba8], 16, &[])).is_ok());
    }

    #[test]
    fn ktx2_rejects_overlapping_or_misaligned_indices_and_false_lengths() {
        let original = v2(2, 2, 37, &rgba_dfd(), &[&[0; 16], &[0; 4]], 4, &[]);
        for (offset, value) in [
            (80, 80u64),
            (80, u64::MAX),
            (80, 225),
            (104, 80),
            (88, 15),
            (96, 17),
        ] {
            let mut bad = original.clone();
            u64_at(&mut bad, offset, value);
            assert!(decode(&bad).is_err(), "offset {offset}, value {value}");
        }
    }

    #[test]
    fn ktx2_dfd_is_validated_even_when_vk_format_and_payload_are_valid() {
        let original = v2(1, 1, 37, &rgba_dfd(), &[&[1, 2, 3, 4]], 4, &[]);
        // DFD total/block size, model, primaries, transfer, alpha flags, geometry,
        // byte plane, bit length, channel, sample position and numeric range.
        for (relative, value) in [
            (0, 91),
            (4, 1),
            (8, 1),
            (10, 84),
            (12, 161),
            (13, 9),
            (14, 2),
            (15, 1),
            (16, 3),
            (20, 3),
            (21, 1),
            (30, 6),
            (31, 2),
            (32, 1),
            (40, 254),
        ] {
            let mut bad = original.clone();
            bad[104 + relative] = value;
            assert!(decode(&bad).is_err(), "DFD relative byte {relative}");
        }
    }

    #[test]
    fn ktx_rejects_unsupported_shapes_basis_supercompression_and_metadata() {
        let original = v2(1, 1, 37, &rgba_dfd(), &[&[1, 2, 3, 4]], 4, &[]);
        for (offset, value) in [
            (24, 0),
            (28, 1),
            (32, 1),
            (36, 6),
            (12, 0),
            (44, 1),
            (44, 2),
            (44, 3),
            (12, 1000066000),
            (40, 32),
        ] {
            let mut bad = original.clone();
            u32_at(&mut bad, offset, value);
            assert!(decode(&bad).is_err());
        }
        for entries in [
            vec![("KTXorientation", "rdi")],
            vec![("KTXswizzle", "rxyz")],
            vec![("KTXpremultipliedAlpha", "1")],
            vec![("KTXorientation", "rd"), ("KTXorientation", "rd")],
        ] {
            assert!(decode(&v2(1, 1, 37, &rgba_dfd(), &[&[0; 4]], 4, &entries)).is_err());
        }
        let mut bad = original;
        u64_at(&mut bad, 64, 1);
        assert!(error(&bad).contains("global data"));
    }

    #[test]
    fn every_truncated_prefix_and_huge_dimensions_fail_without_panicking() {
        let files = [
            v1([1, 1], 0x1908, 0x8058, 0x1908, &[1, 2, 3, 4], &[], false),
            v2(1, 1, 37, &rgba_dfd(), &[&[1, 2, 3, 4]], 4, &[]),
        ];
        for (kind, file) in files.iter().enumerate() {
            for end in 0..file.len() {
                assert!(decode(&file[..end]).is_err(), "kind {kind}, prefix {end}");
            }
            let mut bomb = file.clone();
            u32_at(&mut bomb, if kind == 0 { 36 } else { 20 }, u32::MAX);
            u32_at(&mut bomb, if kind == 0 { 40 } else { 24 }, u32::MAX);
            assert!(decode(&bomb).is_err());
        }
    }

    #[test]
    fn zero_level_uncompressed_ktx2_is_valid_but_compressed_is_rejected() {
        let mut file = v2(1, 1, 37, &rgba_dfd(), &[&[1, 2, 3, 4]], 4, &[]);
        u32_at(&mut file, 40, 0);
        assert_eq!(decode(&file).unwrap().rgba, [1, 2, 3, 4]);
        let mut block = v2(4, 4, 133, &bc1_dfd(), &[&[0; 8]], 8, &[]);
        u32_at(&mut block, 40, 0);
        assert!(error(&block).contains("levelCount"));
    }

    #[test]
    fn metadata_padding_and_trailing_data_are_not_accepted_as_pixels() {
        let mut file = v1(
            [1, 1],
            0x1908,
            0x8058,
            0x1908,
            &[1, 2, 3, 4],
            &[("x", "y")],
            false,
        );
        // A malformed key/value length must never consume the mip size field.
        u32_at(&mut file, 64, u32::MAX);
        assert!(decode(&file).is_err());
        let mut file = v2(1, 1, 37, &rgba_dfd(), &[&[1, 2, 3, 4]], 4, &[]);
        file.push(0);
        assert!(error(&file).contains("尾随"));
    }
}
