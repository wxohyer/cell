//! GaussianSplats3D SplatBuffer 0.1: complete files, compression 0/1/2 and SH 0–2.
//! Format reference: https://github.com/mkkellogg/GaussianSplats3D/blob/main/src/loaders/SplatBuffer.js
use super::*;

const HEADER: usize = 4096;
const SECTION_HEADER: usize = 1024;
const MAX_SECTIONS: usize = 1024;

pub(super) fn declared_count(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<usize> {
    if bytes.len() < HEADER || bytes[2..4] != [0, 0] {
        return Err(bad("invalid KSplat 0.1 header"));
    }
    let count = u32_le(bytes, 12) as usize;
    check_count(count, limits)?;
    Ok(count)
}

pub(super) fn decode(bytes: &[u8], limits: GaussianDecodeLimits) -> Result<GaussianCloud> {
    let count = declared_count(bytes, limits)?;
    let sections = u32_le(bytes, 4) as usize;
    if sections == 0 || sections > MAX_SECTIONS {
        return Err(bad("KSplat 0.1 requires 1..=1024 sections"));
    }
    // Import complete offline files, never expose partially received streaming buffers.
    if u32_le(bytes, 8) as usize != sections || u32_le(bytes, 16) as usize != count {
        return Err(bad("KSplat 0.1 contains incomplete sections or splats"));
    }
    let compression = u16_le(bytes, 20);
    if compression > 2 {
        return Err(bad("KSplat 0.1 supports compression 0, 1 or 2"));
    }
    let compressed = compression != 0;
    let scalar_bytes = if compressed { 2 } else { 4 };
    let sh_bytes = if compression == 2 { 1 } else { scalar_bytes };
    let mut sh_min = f32_le(bytes, 36);
    let mut sh_max = f32_le(bytes, 40);
    // Zero denotes the official writer's default coefficient range.
    if sh_min == 0. {
        sh_min = -1.5;
    }
    if sh_max == 0. {
        sh_max = 1.5;
    }
    if !sh_min.is_finite()
        || !sh_max.is_finite()
        || sh_min > sh_max
        || sh_min.abs() > 1e6
        || sh_max.abs() > 1e6
    {
        return Err(bad("invalid KSplat SH quantization range"));
    }
    let mut section_base = HEADER + sections * SECTION_HEADER;
    if section_base > bytes.len() {
        return Err(bad("truncated KSplat section headers"));
    }
    // Even degree-zero records require this much payload. Check before reserving the
    // decoded cloud, so a tiny malformed file cannot trigger a large allocation.
    let minimum_payload = count * (scalar_bytes * 10 + 4);
    if bytes.len() - section_base < minimum_payload {
        return Err(bad(
            "KSplat payload is too short for its declared splat count",
        ));
    }
    let mut splats = Vec::with_capacity(count);
    let mut declared = 0usize;
    let mut sh_degree = 0;
    for section_index in 0..sections {
        let header = &bytes[HEADER + section_index * SECTION_HEADER..][..SECTION_HEADER];
        let section_count = u32_le(header, 4) as usize;
        if u32_le(header, 0) as usize != section_count || section_count > count - declared {
            return Err(bad("KSplat section count is incomplete or inconsistent"));
        }
        declared += section_count;
        let degree = u16_le(header, 40);
        if degree > 2 {
            return Err(bad("KSplat 0.1 supports SH degree 0, 1 or 2"));
        }
        sh_degree = sh_degree.max(degree as u8);
        let sh_components = [0, 9, 24][degree as usize];
        let row_bytes = scalar_bytes * 10 + 4 + sh_components * sh_bytes;
        let bucket_size = u32_le(header, 8) as usize;
        let bucket_count = u32_le(header, 12) as usize;
        let full_buckets = u32_le(header, 32) as usize;
        let partial_buckets = u32_le(header, 36) as usize;
        // Counts are bounded before multiplication, including on wasm32.
        if bucket_count > section_count
            || full_buckets > bucket_count
            || partial_buckets > bucket_count
        {
            return Err(bad("KSplat bucket count exceeds section count"));
        }
        let block = f32_le(header, 16);
        let range = match u32_le(header, 24) {
            0 => 32767,
            value => value,
        };
        if compressed {
            if bucket_size == 0
                || full_buckets + partial_buckets != bucket_count
                || u16_le(header, 20) != 12
                || !block.is_finite()
                || block <= 0.
                || !(1..=32767).contains(&range)
            {
                return Err(bad("invalid KSplat compressed bucket layout"));
            }
        } else if bucket_count != 0 || partial_buckets != 0 || u16_le(header, 20) != 0 {
            return Err(bad("uncompressed KSplat cannot contain buckets"));
        }
        let metadata_bytes = partial_buckets * 4;
        let bucket_bytes = bucket_count * 12;
        let section_bytes = metadata_bytes + bucket_bytes + section_count * row_bytes;
        let section_end = section_base
            .checked_add(section_bytes)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| bad("truncated KSplat section payload"))?;
        // Official preallocateUncompressed writes zero here, so it is optional.
        let declared_bytes = u32_le(header, 28) as usize;
        if declared_bytes != 0 && declared_bytes != section_bytes {
            return Err(bad("KSplat section storage size mismatch"));
        }
        let data = &bytes[section_base..section_end];
        let mut bucket_ends = Vec::with_capacity(bucket_count);
        let mut covered = 0usize;
        for bucket in 0..bucket_count {
            let length = if bucket < full_buckets {
                bucket_size
            } else {
                u32_le(data, (bucket - full_buckets) * 4) as usize
            };
            if length == 0 || length > bucket_size || length > section_count - covered {
                return Err(bad("invalid KSplat partial bucket length"));
            }
            covered += length;
            bucket_ends.push(covered);
        }
        if compressed && covered != section_count {
            return Err(bad("KSplat buckets do not cover all section splats"));
        }
        let buckets = &data[metadata_bytes..metadata_bytes + bucket_bytes];
        if buckets
            .as_chunks::<4>()
            .0
            .iter()
            .any(|value| !f32_le(value, 0).is_finite())
        {
            return Err(bad("KSplat bucket centers must be finite"));
        }
        let scalar = |row: &[u8], offset| {
            if compressed {
                half_to_f32(u16_le(row, offset))
            } else {
                f32_le(row, offset)
            }
        };
        let mut bucket_index = 0;
        for (index, row) in data[metadata_bytes + bucket_bytes..]
            .chunks_exact(row_bytes)
            .enumerate()
        {
            if compressed {
                while index >= bucket_ends[bucket_index] {
                    bucket_index += 1;
                }
            }
            let rgba = &row[scalar_bytes * 10..][..4];
            if rgba[3] == 0 {
                continue;
            }
            let mut point = empty_splat();
            for (axis, &channel) in rgba[..3].iter().enumerate() {
                point.position[axis] = if compressed {
                    let center = f32_le(buckets, bucket_index * 12 + axis * 4);
                    ((f64::from(u16_le(row, axis * 2)) - f64::from(range))
                        * (f64::from(block) / 2. / f64::from(range))
                        + f64::from(center)) as f32
                } else {
                    f32_le(row, axis * 4)
                };
                point.scale[axis] = scalar(row, (axis + 3) * scalar_bytes);
                point.sh[0][axis] = (f32::from(channel) / 255. - 0.5) / SH_DC;
            }
            point.rotation_wxyz =
                std::array::from_fn(|axis| scalar(row, (axis + 6) * scalar_bytes));
            point.opacity = f32::from(rgba[3]) / 255.;
            let sh = &row[scalar_bytes * 10 + 4..];
            // KSplat groups RGB channel blocks separately within each SH band.
            for coefficient in 0..sh_components / 3 {
                let (band_base, band_width, band_coefficient) = if coefficient < 3 {
                    (0, 3, coefficient)
                } else {
                    (9, 5, coefficient - 3)
                };
                for channel in 0..3 {
                    let offset = (band_base + channel * band_width + band_coefficient) * sh_bytes;
                    point.sh[coefficient + 1][channel] = if compression == 2 {
                        f32::from(sh[offset]) / 255. * (sh_max - sh_min) + sh_min
                    } else {
                        scalar(sh, offset)
                    };
                }
            }
            splats.push(point);
        }
        section_base = section_end;
    }
    if declared != count || section_base != bytes.len() {
        return Err(bad("KSplat total count or payload length mismatch"));
    }
    Ok(GaussianCloud::new(splats, sh_degree)?)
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

    // Two sections each contain one full two-point bucket and one one-point partial
    // bucket. Distinct RGB-band SH values expose accidental PLY channel ordering.
    fn fixture(compression: u16, degree: u16) -> Vec<u8> {
        let compressed = compression != 0;
        let scalar_bytes = if compressed { 2 } else { 4 };
        let sh_bytes = if compression == 2 { 1 } else { scalar_bytes };
        let components = [0, 9, 24][degree as usize];
        let stride = 10 * scalar_bytes + 4 + components * sh_bytes;
        let metadata = if compressed { 28 } else { 0 };
        let section_bytes = metadata + 3 * stride;
        let payload_base = HEADER + 2 * SECTION_HEADER;
        let mut bytes = vec![0; payload_base + 2 * section_bytes];
        bytes[1] = 1;
        put_u32(&mut bytes, 4, 2);
        put_u32(&mut bytes, 8, 2);
        put_u32(&mut bytes, 12, 6);
        put_u32(&mut bytes, 16, 6);
        bytes[20..22].copy_from_slice(&compression.to_le_bytes());
        put_f32(&mut bytes, 36, -1.);
        put_f32(&mut bytes, 40, 1.);
        for section in 0..2 {
            let header = HEADER + section * SECTION_HEADER;
            put_u32(&mut bytes, header, 3);
            put_u32(&mut bytes, header + 4, 3);
            bytes[header + 40..header + 42].copy_from_slice(&degree.to_le_bytes());
            let base = payload_base + section * section_bytes;
            if compressed {
                put_u32(&mut bytes, header + 8, 2);
                put_u32(&mut bytes, header + 12, 2);
                put_f32(&mut bytes, header + 16, 2.);
                bytes[header + 20] = 12;
                put_u32(&mut bytes, header + 24, 32767);
                put_u32(&mut bytes, header + 32, 1);
                put_u32(&mut bytes, header + 36, 1);
                put_u32(&mut bytes, base, 1);
                put_f32(&mut bytes, base + 4, section as f32 * 100.);
                put_f32(&mut bytes, base + 16, 10. + section as f32 * 100.);
            }
            for point in 0..3 {
                let row = base + metadata + point * stride;
                for component in 0..10 {
                    let offset = row + component * scalar_bytes;
                    if compressed {
                        let value: u16 = match component {
                            0..=2 => 32767,
                            3..=6 => 0x3c00,
                            _ => 0,
                        };
                        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
                    } else {
                        let value = match component {
                            0 => point as f32 + 100. * section as f32,
                            3..=6 => 1.,
                            _ => 0.,
                        };
                        put_f32(&mut bytes, offset, value);
                    }
                }
                bytes[row + 10 * scalar_bytes..row + 10 * scalar_bytes + 4]
                    .copy_from_slice(&[255, 128, 0, 128]);
                for component in 0..components {
                    let offset = row + 10 * scalar_bytes + 4 + component * sh_bytes;
                    match compression {
                        0 => put_f32(&mut bytes, offset, component as f32),
                        1 => bytes[offset..offset + 2]
                            .copy_from_slice(&(0x3c00_u16 + component as u16 * 32).to_le_bytes()),
                        _ => bytes[offset] = component as u8 * 10,
                    }
                }
            }
        }
        bytes
    }

    #[test]
    fn ksplat_v1_decodes_sections_partial_buckets_all_compressions_and_sh_bands() {
        for compression in 0..=2 {
            for degree in 0..=2 {
                let bytes = fixture(compression, degree);
                assert_eq!(
                    gaussian_splat_capacity(&bytes, GaussianFormat::Ksplat, Default::default())
                        .unwrap(),
                    6
                );
                let cloud =
                    decode_gaussian(&bytes, GaussianFormat::Ksplat, Default::default()).unwrap();
                assert_eq!(cloud.len(), 6);
                assert_eq!(cloud.sh_degree(), degree as u8);
                let points = cloud.splats();
                assert_eq!(points[0].rotation_wxyz, [1., 0., 0., 0.]);
                assert_eq!(points[0].opacity, 128. / 255.);
                assert_eq!(points[0].scale, [1.; 3]);
                assert_eq!(points[3].position, [100., 0., 0.]);
                assert_eq!(
                    points[2].position[0],
                    if compression == 0 { 2. } else { 10. }
                );
                let expected = |index: usize| match compression {
                    0 => index as f32,
                    1 => 1. + index as f32 / 32.,
                    _ => (index as f32 * 10.) / 255. * 2. - 1.,
                };
                if degree >= 1 {
                    assert_eq!(points[0].sh[2], [expected(1), expected(4), expected(7)]);
                }
                if degree >= 2 {
                    assert_eq!(points[0].sh[5], [expected(10), expected(15), expected(20)]);
                }
            }
        }
    }

    #[test]
    fn ksplat_v1_rejects_incomplete_invalid_and_over_budget_input() {
        let original = fixture(1, 2);
        for (offset, value) in [
            (4, u32::MAX),
            (8, 1),
            (12, u32::MAX),
            (16, 5),
            (20, 3),
            (HEADER, 2),
            (HEADER + 4, 7),
            (HEADER + 8, 0),
            (HEADER + 12, u32::MAX),
            (HEADER + 16, f32::NAN.to_bits()),
            (HEADER + 20, 4),
            (HEADER + 24, 65535),
            (HEADER + 28, 1),
            (HEADER + 32, 2),
            (HEADER + 36, 0),
            (HEADER + 40, 3),
            (HEADER + 2 * SECTION_HEADER, 0),
            (HEADER + 2 * SECTION_HEADER + 4, f32::INFINITY.to_bits()),
            (36, f32::NAN.to_bits()),
        ] {
            let mut bytes = original.clone();
            put_u32(&mut bytes, offset, value);
            assert!(
                decode(&bytes, Default::default()).is_err(),
                "offset {offset}"
            );
        }
        for length in [
            0,
            HEADER - 1,
            HEADER,
            HEADER + SECTION_HEADER,
            original.len() - 1,
        ] {
            assert!(
                decode_gaussian(
                    &original[..length],
                    GaussianFormat::Ksplat,
                    Default::default()
                )
                .is_err()
            );
        }
        let mut extra = original.clone();
        extra.push(0);
        assert!(decode(&extra, Default::default()).is_err());
        assert!(matches!(
            decode(
                &original,
                GaussianDecodeLimits {
                    max_splats: 5,
                    ..Default::default()
                }
            ),
            Err(GaussianDecodeError::Budget)
        ));
        assert!(matches!(
            decode_gaussian(
                &original,
                GaussianFormat::Ksplat,
                GaussianDecodeLimits {
                    max_source_bytes: original.len() - 1,
                    ..Default::default()
                }
            ),
            Err(GaussianDecodeError::Budget)
        ));
    }

    #[test]
    fn ksplat_v1_rejects_nonfinite_scales_zero_rotation_and_handles_transparency() {
        let original = fixture(0, 0);
        let row = HEADER + 2 * SECTION_HEADER;
        for (offset, value) in [(row, f32::NAN), (row + 12, 0.), (row + 24, 0.)] {
            let mut bytes = original.clone();
            put_f32(&mut bytes, offset, value);
            assert!(decode(&bytes, Default::default()).is_err());
        }
        let mut bytes = original;
        bytes[row..row + 44].fill(0);
        let cloud = decode(&bytes, Default::default()).unwrap();
        assert_eq!(cloud.len(), 5);
    }
}
