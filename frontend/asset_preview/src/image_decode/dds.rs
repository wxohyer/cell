//! DDS two-dimensional base-mip reader, including legacy and DX10 headers.

use super::block::{BlockFormat, decode_blocks, encoded_len};
use super::{DecodedImage, checked_rgba_len};

#[derive(Clone, Copy)]
enum Encoding {
    Block(BlockFormat),
    Rgba,
    Bgra,
    Rgbx,
    Bgrx,
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 128 || !bytes.starts_with(b"DDS ") {
        return Err("DDS 文件头缺失或截断".into());
    }
    if u32_at(bytes, 4)? != 124 || u32_at(bytes, 76)? != 32 {
        return Err("DDS 文件头长度无效".into());
    }
    let flags = u32_at(bytes, 8)?;
    let height = u32_at(bytes, 12)?;
    let width = u32_at(bytes, 16)?;
    let pitch = u32_at(bytes, 20)? as usize;
    checked_rgba_len(width, height)?;
    if u32_at(bytes, 112)? & (0xfe00 | 0x20_0000) != 0
        || u32_at(bytes, 24)? > 1
        || flags & 0x80_0000 != 0
    {
        return Err("DDS 暂不支持 cubemap 或 volume；仅预览二维贴图".into());
    }
    let mip_count = u32_at(bytes, 28)?.max(1);
    if mip_count > width.max(height).ilog2() + 1 {
        return Err("DDS mip 数量超过图片尺寸允许范围".into());
    }
    let pixel_flags = u32_at(bytes, 80)?;
    let fourcc = &bytes[84..88];
    let mut offset = 128usize;
    let mut opaque = false;
    let (encoding, name, color) = if pixel_flags & 4 != 0 && fourcc == b"DX10" {
        if bytes.len() < 148 {
            return Err("DDS DX10 文件头截断".into());
        }
        offset = 148;
        if u32_at(bytes, 132)? != 3 || u32_at(bytes, 136)? & 4 != 0 || u32_at(bytes, 140)? != 1 {
            return Err("DDS DX10 暂不支持 array、cubemap 或 volume".into());
        }
        let alpha_mode = u32_at(bytes, 144)?;
        if !matches!(alpha_mode, 0 | 1 | 3) {
            return Err("DDS 暂不支持预乘或自定义 alpha 模式".into());
        }
        opaque = alpha_mode == 3;
        dxgi_encoding(u32_at(bytes, 128)?)?
    } else if pixel_flags & 4 != 0 {
        match fourcc {
            b"DXT1" => (Encoding::Block(BlockFormat::Bc1), "BC1", "RGBA8"),
            b"DXT3" => (Encoding::Block(BlockFormat::Bc2), "BC2", "RGBA8"),
            b"DXT5" => (Encoding::Block(BlockFormat::Bc3), "BC3", "RGBA8"),
            b"ATI1" | b"BC4U" => (
                Encoding::Block(BlockFormat::Bc4 { signed: false }),
                "BC4",
                "R UNORM",
            ),
            b"BC4S" => (
                Encoding::Block(BlockFormat::Bc4 { signed: true }),
                "BC4",
                "R SNORM",
            ),
            b"ATI2" | b"BC5U" => (
                Encoding::Block(BlockFormat::Bc5 { signed: false }),
                "BC5",
                "RG UNORM",
            ),
            b"BC5S" => (
                Encoding::Block(BlockFormat::Bc5 { signed: true }),
                "BC5",
                "RG SNORM",
            ),
            b"DXT2" | b"DXT4" => return Err("DDS 暂不支持 DXT2/DXT4 预乘 alpha".into()),
            _ => {
                return Err(format!(
                    "DDS 尚不支持 FourCC {}",
                    String::from_utf8_lossy(fourcc)
                ));
            }
        }
    } else if pixel_flags & 0x40 != 0 && u32_at(bytes, 88)? == 32 {
        let masks = [
            u32_at(bytes, 92)?,
            u32_at(bytes, 96)?,
            u32_at(bytes, 100)?,
            u32_at(bytes, 104)?,
        ];
        let encoding = match masks {
            [0xff, 0xff00, 0xff0000, 0xff000000] => Encoding::Rgba,
            [0xff0000, 0xff00, 0xff, 0xff000000] => Encoding::Bgra,
            [0xff, 0xff00, 0xff0000, 0] => Encoding::Rgbx,
            [0xff0000, 0xff00, 0xff, 0] => Encoding::Bgrx,
            _ => return Err("DDS 未压缩图片仅支持标准 RGBA8/BGRA8 位排列".into()),
        };
        (encoding, "RGBA8/BGRA8", "RGBA8")
    } else {
        return Err("DDS 暂不支持此像素格式".into());
    };
    let raw = !matches!(encoding, Encoding::Block(_));
    let row_bytes = width as usize * 4;
    let row_pitch = if raw && flags & 8 != 0 {
        pitch
    } else {
        row_bytes
    };
    if raw && (row_pitch < row_bytes || (mip_count > 1 && row_pitch != row_bytes)) {
        return Err("DDS 行跨度无效，或带 mip 的非紧密行排列暂不支持".into());
    }
    let mut base_len = 0;
    let mut full_len = 0usize;
    for level in 0..mip_count {
        let w = (width >> level).max(1);
        let h = (height >> level).max(1);
        let size = match encoding {
            Encoding::Block(format) => encoded_len(w, h, format)?,
            _ if level == 0 => row_pitch.checked_mul(h as usize).ok_or("DDS 行长度溢出")?,
            _ => checked_rgba_len(w, h)?,
        };
        if level == 0 {
            base_len = size;
        }
        full_len = full_len.checked_add(size).ok_or("DDS mip 总长度溢出")?;
    }
    if bytes.len().checked_sub(offset) != Some(full_len) {
        return Err("DDS 像素或 mip 数据长度与文件头不一致".into());
    }
    let payload = &bytes[offset..offset + base_len];
    let mut rgba = match encoding {
        Encoding::Block(format) => decode_blocks(payload, width, height, format)?,
        _ => {
            let mut rgba = Vec::with_capacity(checked_rgba_len(width, height)?);
            for row in payload.chunks_exact(row_pitch) {
                for pixel in row[..row_bytes].as_chunks::<4>().0 {
                    let (r, g, b) = if matches!(encoding, Encoding::Bgra | Encoding::Bgrx) {
                        (pixel[2], pixel[1], pixel[0])
                    } else {
                        (pixel[0], pixel[1], pixel[2])
                    };
                    let alpha = if matches!(encoding, Encoding::Rgbx | Encoding::Bgrx) {
                        255
                    } else {
                        pixel[3]
                    };
                    rgba.extend_from_slice(&[r, g, b, alpha]);
                }
            }
            rgba
        }
    };
    if opaque {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    let mut note = format!("二维 base mip · 共 {mip_count} 级");
    match encoding {
        Encoding::Block(BlockFormat::Bc6 { .. }) => {
            note.push_str("；HDR 显示：0 EV · Reinhard → sRGB")
        }
        Encoding::Block(BlockFormat::Bc4 { signed: true } | BlockFormat::Bc5 { signed: true }) => {
            note.push_str("；SNORM [-1,1] 映射为 [0,1] 显示")
        }
        _ => {}
    }
    Ok(DecodedImage {
        rgba,
        width,
        height,
        format: format!("DDS · {name}"),
        color_info: color.into(),
        note,
    })
}

fn dxgi_encoding(value: u32) -> Result<(Encoding, &'static str, &'static str), String> {
    use BlockFormat::*;
    let (encoding, name, color) = match value {
        28 => (Encoding::Rgba, "RGBA8", "RGBA UNORM"),
        29 => (Encoding::Rgba, "RGBA8", "RGBA sRGB"),
        87 => (Encoding::Bgra, "BGRA8", "BGRA UNORM"),
        91 => (Encoding::Bgra, "BGRA8", "BGRA sRGB"),
        71 | 72 => (
            Encoding::Block(Bc1),
            "BC1",
            if value == 72 {
                "RGBA sRGB"
            } else {
                "RGBA UNORM"
            },
        ),
        74 | 75 => (
            Encoding::Block(Bc2),
            "BC2",
            if value == 75 {
                "RGBA sRGB"
            } else {
                "RGBA UNORM"
            },
        ),
        77 | 78 => (
            Encoding::Block(Bc3),
            "BC3",
            if value == 78 {
                "RGBA sRGB"
            } else {
                "RGBA UNORM"
            },
        ),
        80 | 81 => (
            Encoding::Block(Bc4 {
                signed: value == 81,
            }),
            "BC4",
            if value == 81 { "R SNORM" } else { "R UNORM" },
        ),
        83 | 84 => (
            Encoding::Block(Bc5 {
                signed: value == 84,
            }),
            "BC5",
            if value == 84 { "RG SNORM" } else { "RG UNORM" },
        ),
        95 | 96 => (
            Encoding::Block(Bc6 {
                signed: value == 96,
            }),
            "BC6H",
            if value == 96 {
                "RGB SFLOAT"
            } else {
                "RGB UFLOAT"
            },
        ),
        98 | 99 => (
            Encoding::Block(Bc7),
            "BC7",
            if value == 99 {
                "RGBA sRGB"
            } else {
                "RGBA UNORM"
            },
        ),
        _ => return Err(format!("DDS 尚不支持 DXGI 格式 {value}")),
    };
    Ok((encoding, name, color))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, String> {
    bytes
        .get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| "DDS 文件头截断".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn word(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn dx10(format: u32, width: u32, height: u32, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 148];
        bytes[..4].copy_from_slice(b"DDS ");
        for (offset, value) in [
            (4, 124),
            (8, 0x81007),
            (12, height),
            (16, width),
            (28, 1),
            (76, 32),
            (80, 4),
            (108, 0x1000),
            (128, format),
            (132, 3),
            (140, 1),
        ] {
            word(&mut bytes, offset, value);
        }
        bytes[84..88].copy_from_slice(b"DX10");
        bytes.extend_from_slice(data);
        bytes
    }
    #[test]
    fn bc1_alpha_and_partial_edge_survive() {
        let block = [0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        let decoded = decode(&dx10(71, 3, 2, &block)).unwrap();
        assert_eq!(decoded.rgba.len(), 24);
        assert!(decoded.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0));
    }
    #[test]
    fn bc5_snorm_uses_signed_endpoints() {
        let block = [0x81, 0x7f, 0, 0, 0, 0, 0, 0, 0x7f, 0x81, 0, 0, 0, 0, 0, 0];
        let signed = decode(&dx10(84, 4, 4, &block)).unwrap();
        let unsigned = decode(&dx10(83, 4, 4, &block)).unwrap();
        assert_eq!(&signed.rgba[..4], &[0, 255, 0, 255]);
        assert_ne!(&signed.rgba[..4], &unsigned.rgba[..4]);
    }
    #[test]
    fn dx10_rejects_cube_array_truncation_and_unknown_formats() {
        let original = dx10(71, 4, 4, &[0; 8]);
        for (offset, value) in [
            (136, 4),
            (140, 2),
            (132, 4),
            (128, 70),
            (144, 2),
            (28, 33),
            (16, u32::MAX),
        ] {
            let mut bytes = original.clone();
            word(&mut bytes, offset, value);
            assert!(decode(&bytes).is_err(), "{offset}");
        }
        for length in 0..original.len() {
            assert!(decode(&original[..length]).is_err());
        }
    }
    #[test]
    fn uncompressed_bgra_and_row_padding() {
        let mut bytes = dx10(
            87,
            1,
            2,
            &[30, 20, 10, 40, 0, 0, 0, 0, 3, 2, 1, 255, 0, 0, 0, 0],
        );
        word(&mut bytes, 8, 0x100f);
        word(&mut bytes, 20, 8);
        let image = decode(&bytes).unwrap();
        assert_eq!(image.rgba, [10, 20, 30, 40, 1, 2, 3, 255]);
    }
    #[test]
    fn mip_tail_is_validated_even_though_only_base_is_displayed() {
        let mut bytes = dx10(71, 4, 4, &[0; 16]);
        word(&mut bytes, 28, 2);
        let image = decode(&bytes).unwrap();
        assert!(image.note.contains("2 级"));
        bytes.pop();
        assert!(decode(&bytes).is_err());
    }
}
