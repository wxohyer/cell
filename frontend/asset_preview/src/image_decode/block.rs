//! Fixed-block adapters. Input/output sizes are checked before third-party code is entered.

use super::{checked_rgba_len, display_hdr_channel};

#[derive(Clone, Copy, Debug)]
pub(super) enum BlockFormat {
    Bc1,
    Bc2,
    Bc3,
    Bc4 { signed: bool },
    Bc5 { signed: bool },
    Bc6 { signed: bool },
    Bc7,
    Etc1,
    Etc2Rgb,
    Etc2Rgba1,
    Etc2Rgba8,
    EacR { signed: bool },
    EacRg { signed: bool },
    Astc { width: u8, height: u8 },
}

impl BlockFormat {
    pub(super) fn layout(self) -> Result<(usize, usize, usize), String> {
        Ok(match self {
            Self::Bc1
            | Self::Bc4 { .. }
            | Self::Etc1
            | Self::Etc2Rgb
            | Self::Etc2Rgba1
            | Self::EacR { .. } => (4, 4, 8),
            Self::Astc { width, height } => {
                if !matches!(
                    (width, height),
                    (4, 4)
                        | (5, 4)
                        | (5, 5)
                        | (6, 5)
                        | (6, 6)
                        | (8, 5)
                        | (8, 6)
                        | (8, 8)
                        | (10, 5)
                        | (10, 6)
                        | (10, 8)
                        | (10, 10)
                        | (12, 10)
                        | (12, 12)
                ) {
                    return Err("不支持的 ASTC LDR 块尺寸".into());
                }
                (usize::from(width), usize::from(height), 16)
            }
            _ => (4, 4, 16),
        })
    }
}

pub(super) fn encoded_len(width: u32, height: u32, format: BlockFormat) -> Result<usize, String> {
    checked_rgba_len(width, height)?;
    let (bw, bh, bytes) = format.layout()?;
    (width as usize)
        .div_ceil(bw)
        .checked_mul((height as usize).div_ceil(bh))
        .and_then(|n| n.checked_mul(bytes))
        .ok_or_else(|| "压缩贴图块长度溢出".into())
}

pub(super) fn decode_blocks(
    data: &[u8],
    width: u32,
    height: u32,
    format: BlockFormat,
) -> Result<Vec<u8>, String> {
    let output_len = checked_rgba_len(width, height)?;
    if data.len() != encoded_len(width, height, format)? {
        return Err("压缩贴图数据长度与块数量不一致".into());
    }
    let (bw, bh, block_len) = format.layout()?;
    let width = width as usize;
    let height = height as usize;
    let nx = width.div_ceil(bw);
    let mut output = vec![0; output_len];
    for (index, input) in data.chunks_exact(block_len).enumerate() {
        let bx = (index % nx) * bw;
        let by = (index / nx) * bh;
        let mut rgba = [0u8; 144 * 4];
        match format {
            BlockFormat::Bc1 => bcdec_rs::bc1(input, &mut rgba[..64], 16),
            BlockFormat::Bc2 => bcdec_rs::bc2(input, &mut rgba[..64], 16),
            BlockFormat::Bc3 => bcdec_rs::bc3(input, &mut rgba[..64], 16),
            BlockFormat::Bc7 => bcdec_rs::bc7(input, &mut rgba[..64], 16),
            BlockFormat::Bc4 { signed } => {
                let mut r = [0.0; 16];
                bcdec_rs::bc4_float(input, &mut r, 4, signed);
                for (dest, value) in rgba[..64].as_chunks_mut::<4>().0.iter_mut().zip(r) {
                    let value = normalized_channel(value, signed);
                    dest.copy_from_slice(&[value, value, value, 255]);
                }
            }
            BlockFormat::Bc5 { signed } => {
                let mut rg = [0.0; 32];
                bcdec_rs::bc5_float(input, &mut rg, 8, signed);
                for (dest, value) in rgba[..64]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(rg.as_chunks::<2>().0)
                {
                    // Show stored channels, not an invented normal Z component.
                    dest.copy_from_slice(&[
                        normalized_channel(value[0], signed),
                        normalized_channel(value[1], signed),
                        0,
                        255,
                    ]);
                }
            }
            BlockFormat::Bc6 { signed } => {
                let mut rgb = [0.0; 48];
                bcdec_rs::bc6h_float(input, &mut rgb, 12, signed);
                for (dest, value) in rgba[..64]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(rgb.as_chunks::<3>().0)
                {
                    dest.copy_from_slice(&[
                        display_hdr_channel(value[0]),
                        display_hdr_channel(value[1]),
                        display_hdr_channel(value[2]),
                        255,
                    ]);
                }
            }
            _ => {
                let mut bgra = [0xff00_0000u32; 144];
                match format {
                    BlockFormat::Etc1 => {
                        texture2ddecoder::decode_etc1_block(input, &mut bgra[..16])
                    }
                    BlockFormat::Etc2Rgb => {
                        texture2ddecoder::decode_etc2_rgb_block(input, &mut bgra[..16])
                    }
                    BlockFormat::Etc2Rgba1 => {
                        texture2ddecoder::decode_etc2_rgba1_block(input, &mut bgra[..16])
                    }
                    BlockFormat::Etc2Rgba8 => {
                        texture2ddecoder::decode_etc2_rgb_block(&input[8..], &mut bgra[..16]);
                        apply_eac_channel(&input[..8], &mut bgra[..16], EacChannel::Alpha);
                    }
                    BlockFormat::EacR { signed } => {
                        apply_eac_channel(input, &mut bgra[..16], EacChannel::Red { signed })
                    }
                    BlockFormat::EacRg { signed } => {
                        apply_eac_channel(&input[..8], &mut bgra[..16], EacChannel::Red { signed });
                        apply_eac_channel(
                            &input[8..],
                            &mut bgra[..16],
                            EacChannel::Green { signed },
                        );
                    }
                    BlockFormat::Astc { .. } => decode_astc(input, bw, bh, &mut bgra)?,
                    _ => unreachable!("BC formats handled above"),
                }
                for (dest, pixel) in rgba[..bw * bh * 4]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(bgra)
                {
                    let [b, g, r, a] = pixel.to_le_bytes();
                    dest.copy_from_slice(&[r, g, b, a]);
                }
            }
        }
        for y in 0..bh.min(height - by) {
            let copy_len = bw.min(width - bx) * 4;
            let source = y * bw * 4;
            let dest = ((by + y) * width + bx) * 4;
            output[dest..dest + copy_len].copy_from_slice(&rgba[source..source + copy_len]);
        }
    }
    Ok(output)
}

fn normalized_channel(value: f32, signed: bool) -> u8 {
    let value = if signed { value * 0.5 + 0.5 } else { value };
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

enum EacChannel {
    Alpha,
    Red { signed: bool },
    Green { signed: bool },
}

// ETC2/EAC modifier values from the Khronos Data Format specification, table 3.17.
// Keep selectors as u64: upstream texture2ddecoder 0.1.2 casts them to usize,
// truncating the high selectors on wasm32. The bit stream is big endian on every host.
const EAC_MODIFIERS: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

fn apply_eac_channel(input: &[u8], output: &mut [u32], channel: EacChannel) {
    let selectors = u64::from_be_bytes(input.try_into().expect("checked EAC block length"));
    let table = &EAC_MODIFIERS[usize::from(input[1] & 15)];
    let multiplier = i32::from(input[1] >> 4);
    for x in 0..4 {
        for y in 0..4 {
            let selector = ((selectors >> (45 - (x * 4 + y) * 3)) & 7) as usize;
            let modifier = table[selector];
            let (byte, shift) = match channel {
                EacChannel::Alpha => (
                    (i32::from(input[0]) + modifier * multiplier).clamp(0, 255) as u8,
                    24,
                ),
                EacChannel::Red { signed } | EacChannel::Green { signed } => {
                    let multiplier = if multiplier == 0 { 1 } else { multiplier * 8 };
                    let value = if signed {
                        let base = i32::from(input[0] as i8).max(-127) * 8;
                        normalized_channel(
                            (base + modifier * multiplier).clamp(-1023, 1023) as f32 / 1023.0,
                            true,
                        )
                    } else {
                        let value =
                            (i32::from(input[0]) * 8 + 4 + modifier * multiplier).clamp(0, 2047);
                        ((value * 255 + 1023) / 2047) as u8
                    };
                    (
                        value,
                        if matches!(channel, EacChannel::Red { .. }) {
                            16
                        } else {
                            8
                        },
                    )
                }
            };
            let pixel = &mut output[y * 4 + x];
            *pixel = (*pixel & !(255 << shift)) | (u32::from(byte) << shift);
        }
    }
}

fn decode_astc(input: &[u8], bw: usize, bh: usize, output: &mut [u32; 144]) -> Result<(), String> {
    let input: &[u8; 16] = input.try_into().map_err(|_| "ASTC 块长度必须为 16 字节")?;
    // layout() restricts this to supported nonzero footprints. The decoder checks
    // block modes, weight budgets and endpoint bit counts and reports illegal encodings.
    let footprint = astc_decode::Footprint::new(bw as u32, bh as u32);
    let valid = astc_decode::astc_decode_block(input, footprint, |x, y, [r, g, b, a]| {
        output[y as usize * bw + x as usize] = u32::from_le_bytes([b, g, r, a]);
    });
    if valid {
        Ok(())
    } else {
        Err("ASTC 数据块编码无效或包含不支持的 HDR 变体".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put_bits(block: &mut [u8; 16], offset: &mut usize, value: u32, bits: usize) {
        for bit in 0..bits {
            block[*offset / 8] |= (((value >> bit) & 1) as u8) << (*offset % 8);
            *offset += 1;
        }
    }
    #[test]
    fn bc7_mode_six_retains_nontrivial_color_and_alpha() {
        let mut input = [0; 16];
        let mut bit = 0;
        put_bits(&mut input, &mut bit, 64, 7); // mode 6
        for channel in [126, 126, 0, 0, 0, 0, 64, 64] {
            put_bits(&mut input, &mut bit, channel, 7);
        }
        put_bits(&mut input, &mut bit, 1, 1);
        put_bits(&mut input, &mut bit, 1, 1);
        let pixels = decode_blocks(&input, 4, 4, BlockFormat::Bc7).unwrap();
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [253, 1, 1, 129])
        );
    }
    #[test]
    fn bc6h_values_above_one_reach_hdr_display_mapping() {
        let mut input = [0; 16];
        let mut bit = 0;
        put_bits(&mut input, &mut bit, 3, 5); // unsigned mode 11
        for endpoint in [512, 384, 256, 512, 384, 256] {
            put_bits(&mut input, &mut bit, endpoint, 10);
        }
        let pixels = decode_blocks(&input, 4, 4, BlockFormat::Bc6 { signed: false }).unwrap();
        assert!(pixels[0] > 190 && pixels[0] < 250);
        assert!(pixels[0] > pixels[1] && pixels[1] > pixels[2]);
        assert_eq!(pixels[3], 255);
    }
    #[test]
    fn etc2_alpha_high_selectors_survive_32_bit_hosts() {
        let mut block = [0; 16];
        block[0] = 100;
        block[1] = 0x10;
        // First column's first selector is in bits 45..47, above wasm usize width.
        block[2] = 0b1000_0000; // selector 4: +2
        let pixels = decode_blocks(&block, 4, 4, BlockFormat::Etc2Rgba8).unwrap();
        assert_eq!(pixels[3], 102);
        assert_eq!(pixels[7], 97);
        assert_eq!(pixels[15 * 4 + 3], 97);
    }
    #[test]
    fn eac_high_selector_and_signed_range_are_platform_independent() {
        let block = [0, 0x10, 0b1000_0000, 0, 0, 0, 0, 0];
        let pixels = decode_blocks(&block, 4, 4, BlockFormat::EacR { signed: true }).unwrap();
        assert_eq!(pixels[0], 129);
        assert_eq!(pixels[4], 125);
        assert_eq!(pixels[3], 255);
    }
    #[test]
    fn astc_void_extent_ldr_and_illegal_mode_have_distinct_results() {
        let block = [
            0xfc, 0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff,
        ];
        let pixels = decode_blocks(
            &block,
            5,
            5,
            BlockFormat::Astc {
                width: 5,
                height: 5,
            },
        )
        .unwrap();
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [255, 0, 0, 255])
        );
        assert!(
            decode_blocks(
                &[0; 16],
                4,
                4,
                BlockFormat::Astc {
                    width: 4,
                    height: 4
                }
            )
            .is_err()
        );
        assert!(
            decode_blocks(
                &block,
                4,
                4,
                BlockFormat::Astc {
                    width: 0,
                    height: 4
                }
            )
            .is_err()
        );
    }
    #[test]
    fn malformed_and_random_fixed_blocks_do_not_panic() {
        let formats = [
            BlockFormat::Bc1,
            BlockFormat::Bc2,
            BlockFormat::Bc3,
            BlockFormat::Bc4 { signed: true },
            BlockFormat::Bc5 { signed: true },
            BlockFormat::Bc6 { signed: true },
            BlockFormat::Bc6 { signed: false },
            BlockFormat::Bc7,
            BlockFormat::Etc1,
            BlockFormat::Etc2Rgb,
            BlockFormat::Etc2Rgba1,
            BlockFormat::Etc2Rgba8,
            BlockFormat::EacR { signed: true },
            BlockFormat::EacRg { signed: false },
            BlockFormat::Astc {
                width: 4,
                height: 4,
            },
            BlockFormat::Astc {
                width: 12,
                height: 12,
            },
        ];
        let mut seed = 0x6719_baf5u32;
        for format in formats {
            let (w, h, n) = format.layout().unwrap();
            for _ in 0..2048 {
                let mut data = [0; 16];
                for byte in &mut data {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    *byte = seed as u8;
                }
                let _ = decode_blocks(&data[..n], w as u32, h as u32, format);
            }
            for n in 0..n {
                assert!(decode_blocks(&[0; 16][..n], w as u32, h as u32, format).is_err());
            }
        }
    }
}
