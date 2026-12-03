//! Derived rendering levels. Consecutive authored levels are decoded verbatim;
//! base-only inputs use an area box in the binding's linear color/vector/data space.
use super::*;

pub(super) type TextureKey = (usize, u8, bool);

pub(super) fn purpose(usage: usize) -> u8 {
    match usage {
        0 | 3 | 5 => 0,
        2 => 1,
        _ => 2,
    }
}

/// Runtime-only layout and eligibility, shared by every binding of this cached
/// purpose/chain. It does not attest how authored mip levels were generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextureLayout {
    pub offset: u32,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub normal_aa_certified: bool,
}
pub(super) fn key(
    binding: &TraceTextureBinding,
    usage: usize,
    texture: &TraceTexture,
) -> TextureKey {
    // Normal and linear data remain distinct even where this box kernel coincides.
    (
        binding.texture,
        purpose(usage),
        texture.authored_mips().is_some_and(|mips| mips.len() == 1)
            && binding.sampler.mip.is_some(),
    )
}

pub(super) fn decode(rgba: &[u8; 4], purpose: u8) -> [f32; 4] {
    let mut value = std::array::from_fn(|k| f32::from(rgba[k]) / 255.);
    if purpose == 0 {
        static SRGB: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
        let srgb = SRGB.get_or_init(|| {
            std::array::from_fn(|byte| {
                let v = byte as f32 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            })
        });
        for i in 0..3 {
            value[i] = srgb[rgba[i] as usize];
        }
    }
    value
}

pub(super) fn box_interval(source: u32, target: u32, index: u32) -> [f64; 2] {
    [
        index as f64 * source as f64 / target as f64,
        (index + 1) as f64 * source as f64 / target as f64,
    ]
}

/// 同一面积核用于正式 float mip 与预览行缓存；每一级仍先舍入为 f32。
pub(super) fn area_box(
    [xa, xb]: [f64; 2],
    [ya, yb]: [f64; 2],
    source: impl Fn(u32, u32) -> [f32; 4],
) -> [f32; 4] {
    let mut sum = [0f64; 4];
    for sy in ya.floor() as u32..yb.ceil() as u32 {
        for sx in xa.floor() as u32..xb.ceil() as u32 {
            let weight = (yb.min((sy + 1) as f64) - ya.max(sy as f64))
                * (xb.min((sx + 1) as f64) - xa.max(sx as f64));
            let value = source(sx, sy);
            for k in 0..4 {
                sum[k] += value[k] as f64 * weight;
            }
        }
    }
    let area = (xb - xa) * (yb - ya);
    // Affine encoding preserves the signed normal mean, including its length.
    sum.map(|v| (v / area) as f32)
}

pub(super) fn dimensions(
    texture: &TraceTexture,
    generate: bool,
) -> TraceResult<([u32; 2], u32, usize)> {
    let mips = match texture {
        TraceTexture::Authored { mips } => mips,
        TraceTexture::Interactive(texture) => {
            return Ok((texture.size, texture.levels, texture.texels.len()));
        }
    };
    if mips.is_empty() || mips.len() > 15 {
        return Err("texture mip count invalid".into());
    }
    let base = &mips[0];
    if base.width == 0 || base.height == 0 || base.width > 16384 || base.height > 16384 {
        return Err("texture dimensions invalid".into());
    }
    let mut size = [base.width, base.height];
    let mut count = 0usize;
    for (i, mip) in mips.iter().enumerate() {
        if mip.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err("RGBA16F material texture is unsupported by the pathtrace material profile; use the separate linear environment input".into());
        }
        if i > 0 {
            if size == [1, 1] {
                return Err("extra mip after 1x1".into());
            }
            size = size.map(|n| (n / 2).max(1));
        }
        let pixels = (size[0] as usize)
            .checked_mul(size[1] as usize)
            .ok_or("texture overflow")?;
        if [mip.width, mip.height] != size
            || mip.bytes().len() != pixels.checked_mul(4).ok_or("texture overflow")?
        {
            return Err("texture mip dimensions/bytes invalid".into());
        }
        count = count.checked_add(pixels).ok_or("texture overflow")?;
    }
    let mut levels = mips.len() as u32;
    // Never rebuild or complete an explicit multi-level source chain.
    if mips.len() == 1 && generate {
        while size != [1, 1] {
            size = size.map(|n| (n / 2).max(1));
            count = count
                .checked_add(size[0] as usize * size[1] as usize)
                .ok_or("texture overflow")?;
            levels += 1;
        }
    }
    Ok(([base.width, base.height], levels, count))
}

pub(super) fn append(
    texture: &TraceTexture,
    purpose: u8,
    generate: bool,
    texels: &mut Vec<[f32; 4]>,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<TextureLayout> {
    let (size, levels, count) = dimensions(texture, generate)?;
    if texels
        .len()
        .checked_add(count)
        .is_none_or(|n| n > MAX_TEXELS || n > texels.capacity())
    {
        return Err("texture chain exceeds admitted texel budget".into());
    }
    let offset = texels.len();
    if let TraceTexture::Interactive(texture) = texture {
        if purpose != texture.purpose {
            return Err("interactive texture role differs from its prepared texels".into());
        }
        for chunk in texture.texels.chunks(4096) {
            check()?;
            texels.extend_from_slice(chunk);
        }
        return Ok(TextureLayout {
            offset: offset as u32,
            width: size[0],
            height: size[1],
            levels,
            normal_aa_certified: false,
        });
    }
    let TraceTexture::Authored { mips } = texture else {
        unreachable!("interactive data was handled above")
    };
    let mut normal_aa_certified = purpose == 1 && mips.len() == 1 && generate && levels > 1;
    // One signed RGBA8 component has a half-step uncertainty of 1/255.
    // Check the actual decoded float values without modifying or normalizing
    // them. This runs inside the one cache-miss decode pass, never per binding.
    let unit_tolerance = 3f64.sqrt() / 255.;
    for mip in mips {
        for (i, rgba) in mip.bytes().as_chunks::<4>().0.iter().enumerate() {
            if i % 4096 == 0 {
                check()?;
            }
            let value = decode(rgba, purpose);
            if normal_aa_certified {
                let squared_length = value[..3]
                    .iter()
                    .map(|v| (2. * f64::from(*v) - 1.).powi(2))
                    .sum::<f64>();
                normal_aa_certified =
                    rgba[2] >= 128 && (squared_length.sqrt() - 1.).abs() <= unit_tolerance;
            }
            texels.push(value);
        }
    }
    let mut previous = offset;
    let mut width = size[0];
    let mut height = size[1];
    if mips.len() == 1 && generate {
        while width > 1 || height > 1 {
            let next = [(width / 2).max(1), (height / 2).max(1)];
            let start = texels.len();
            for y in 0..next[1] {
                check()?;
                let y_bounds = box_interval(height, next[1], y);
                for x in 0..next[0] {
                    let x_bounds = box_interval(width, next[0], x);
                    let value = area_box(x_bounds, y_bounds, |sx, sy| {
                        texels[previous + sy as usize * width as usize + sx as usize]
                    });
                    texels.push(value);
                }
            }
            previous = start;
            width = next[0];
            height = next[1];
        }
    }
    Ok(TextureLayout {
        offset: offset as u32,
        width: size[0],
        height: size[1],
        levels,
        normal_aa_certified,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn float_material_mips_are_explicitly_rejected_before_rgba8_interpretation() {
        let texture = super::TraceTexture::Authored {
            mips: vec![cell_3d::asset::DecodedTextureMip {
                width: 1,
                height: 1,
                pixels: cell_3d::asset::TexturePixels::Rgba16Float(vec![0; 8]),
            }],
        };
        let error = super::dimensions(&texture, false).unwrap_err();
        assert!(error.contains("RGBA16F material texture is unsupported"));
        let mut texels = Vec::with_capacity(16);
        assert!(super::append(&texture, 0, false, &mut texels, &|| Ok(())).is_err());
        assert!(texels.is_empty());
    }
    use super::*;
    use cell_3d::asset::DecodedTextureMip;
    fn mip(w: u32, h: u32, values: Vec<u8>) -> DecodedTextureMip {
        DecodedTextureMip {
            width: w,
            height: h,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(values),
        }
    }
    #[test]
    fn area_box_covers_odd_edges_and_linear_color_alpha_vector_data() {
        let source = TraceTexture::Authored {
            mips: vec![mip(
                3,
                1,
                vec![255, 0, 0, 0, 0, 255, 0, 127, 0, 0, 255, 255],
            )],
        };
        assert_eq!(dimensions(&source, true).unwrap(), ([3, 1], 2, 4));
        for purpose in 0..3 {
            let mut output = memory::reserved(4).unwrap();
            assert_eq!(
                append(&source, purpose, true, &mut output, &|| Ok(())).unwrap(),
                TextureLayout {
                    offset: 0,
                    width: 3,
                    height: 1,
                    levels: 2,
                    normal_aa_certified: false,
                }
            );
            for channel in 0..3 {
                assert!((output[3][channel] - 1. / 3.).abs() < 1e-7);
            }
            assert!((output[3][3] - 382. / 765.).abs() < 1e-7);
        }
        let gray = TraceTexture::Authored {
            mips: vec![mip(2, 1, vec![128; 8])],
        };
        let mut color = memory::reserved(3).unwrap();
        let mut data = memory::reserved(3).unwrap();
        append(&gray, 0, true, &mut color, &|| Ok(())).unwrap();
        append(&gray, 2, true, &mut data, &|| Ok(())).unwrap();
        assert!((color[2][0] - 0.2158605).abs() < 1e-6);
        assert_eq!(color[2][3], data[2][3]);
        assert!(data[2][0] > 0.5);
    }
    #[test]
    fn authored_chain_is_preserved_without_completion_and_budgets_are_exact() {
        let source = TraceTexture::Authored {
            mips: vec![mip(4, 1, vec![0; 16]), mip(2, 1, vec![255; 8])],
        };
        assert_eq!(dimensions(&source, true).unwrap(), ([4, 1], 2, 6));
        let mut output = memory::reserved(6).unwrap();
        append(&source, 2, true, &mut output, &|| Ok(())).unwrap();
        assert_eq!(&output[4..], &[[1.; 4]; 2]);
        assert!(append(&source, 2, true, &mut output, &|| Ok(())).is_err());
        let mut invalid = source.clone();
        invalid.authored_mips_mut().unwrap()[1].width = 1;
        assert!(dimensions(&invalid, true).is_err());
        invalid = source.clone();
        invalid.authored_mips_mut().unwrap()[1]
            .rgba8_bytes_mut()
            .unwrap()
            .pop();
        assert!(dimensions(&invalid, true).is_err());
        let long = TraceTexture::Authored {
            mips: vec![mip(1, 8, vec![0; 32])],
        };
        assert_eq!(dimensions(&long, true).unwrap(), ([1, 8], 4, 15));
        assert_eq!(dimensions(&long, false).unwrap(), ([1, 8], 1, 8));
        let mut output = memory::reserved(15).unwrap();
        assert!(append(&long, 2, true, &mut output, &|| Err("cancelled".into())).is_err());
        assert!(output.is_empty());
    }

    fn prepared_normal(texture: &TraceTexture, generate: bool) -> (TextureLayout, Vec<[f32; 4]>) {
        let (_, _, count) = dimensions(texture, generate).unwrap();
        let mut values = memory::reserved(count).unwrap();
        let layout = append(texture, 1, generate, &mut values, &|| Ok(())).unwrap();
        (layout, values)
    }

    #[test]
    fn generated_flat_and_opposing_unit_normals_are_certified_without_renormalization() {
        let flat = TraceTexture::Authored {
            mips: vec![mip(2, 1, [128, 128, 255, 255].repeat(2))],
        };
        let (layout, values) = prepared_normal(&flat, true);
        assert!(layout.normal_aa_certified);
        assert_eq!(layout.levels, 2);
        assert_eq!(values[0], values[2]);

        // Approximately +/-36.9 degrees about +Z. Quantization retains the
        // unit-base certificate but the generated mean must stay shorter than 1.
        let pair = TraceTexture::Authored {
            mips: vec![mip(2, 1, vec![204, 128, 230, 255, 51, 128, 230, 255])],
        };
        let (layout, values) = prepared_normal(&pair, true);
        assert!(layout.normal_aa_certified);
        let mean = values[2].map(|v| 2. * v - 1.);
        let length = mean[..3].iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!(mean[0].abs() < 1e-6 && (0.8..0.81).contains(&length));
        let mut data = memory::reserved(3).unwrap();
        let data_layout = append(&pair, 2, true, &mut data, &|| Ok(())).unwrap();
        assert!(!data_layout.normal_aa_certified);
        assert_eq!(
            values, data,
            "certificate never changes actual pixels or alpha"
        );
    }

    #[test]
    fn ineligible_normal_inputs_remain_valid_without_a_certificate() {
        for rgba in [
            [128, 128, 192, 255], // Short decoded vector.
            [255, 255, 255, 255], // Long decoded vector.
            [255, 128, 127, 255], // Near-unit but negative encoded Z.
        ] {
            let source = TraceTexture::Authored {
                mips: vec![mip(2, 1, rgba.repeat(2))],
            };
            let (layout, values) = prepared_normal(&source, true);
            assert!(!layout.normal_aa_certified);
            assert_eq!(values.len(), 3, "fallback still generates its ordinary mip");
        }
        let source = TraceTexture::Authored {
            mips: vec![mip(2, 1, [128, 128, 255, 255].repeat(2))],
        };
        let (layout, values) = prepared_normal(&source, false);
        assert!(!layout.normal_aa_certified);
        assert_eq!(values.len(), 2);
        let single = TraceTexture::Authored {
            mips: vec![mip(1, 1, vec![128, 128, 255, 255])],
        };
        assert!(!prepared_normal(&single, true).0.normal_aa_certified);
        let explicit = TraceTexture::Authored {
            mips: vec![
                mip(4, 1, [128, 128, 255, 255].repeat(4)),
                mip(2, 1, [128, 128, 255, 255].repeat(2)),
            ],
        };
        let (layout, values) = prepared_normal(&explicit, true);
        assert!(!layout.normal_aa_certified);
        assert_eq!(
            layout.levels, 2,
            "authored partial chain is never completed"
        );
        assert_eq!(values.len(), 6);
    }

    #[test]
    fn certification_scan_is_cancellable_and_ineligibility_is_not_rejection() {
        use std::cell::Cell;
        let mut source = TraceTexture::Authored {
            mips: vec![mip(8192, 1, [128, 128, 255, 255].repeat(8192))],
        };
        let (_, _, count) = dimensions(&source, true).unwrap();
        let mut output = memory::reserved(count).unwrap();
        let checks = Cell::new(0);
        let result = append(&source, 1, true, &mut output, &|| {
            checks.set(checks.get() + 1);
            if checks.get() == 2 {
                Err("cancelled".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.unwrap_err(), "cancelled");
        assert_eq!(
            output.len(),
            4096,
            "cancel occurs inside the base decode/qualification scan"
        );
        // A bad last texel must invalidate the entire cache certificate, not
        // merely the mip or binding that happened to inspect that texel.
        let last = source.authored_mips().unwrap()[0].bytes().len() - 4;
        source.authored_mips_mut().unwrap()[0]
            .rgba8_bytes_mut()
            .unwrap()[last..last + 4]
            .copy_from_slice(&[128, 128, 192, 255]);
        assert!(!prepared_normal(&source, true).0.normal_aa_certified);
    }

    #[test]
    fn material_bindings_reuse_one_normal_certificate_and_do_not_mark_data_maps() {
        use cell_3d::asset::{DecodedPrimitive, FilterMode, Sampler, TextureTransform, WrapMode};
        let binding = TraceTextureBinding {
            texture: 0,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: Some(FilterMode::Linear),
            },
        };
        let mut material = TraceMaterial::default();
        material.maps[2] = Some(binding.clone());
        material.maps[1] = Some(binding);
        let mut second = material.clone();
        second.normal_scale = 2.; // Runtime scale gate does not change texture eligibility.
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "certificate fixture".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: Some(vec![[0., 0., 1.]; 3]),
                    tangents: Some(vec![[1., 0., 0., 1.]; 3]),
                    texcoords: vec![vec![[0., 0.], [1., 0.], [0.5, 1.]]],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![material, second],
            textures: vec![TraceTexture::Authored {
                mips: vec![mip(2, 1, vec![204, 128, 230, 255, 51, 128, 230, 255])],
            }],
            ..Default::default()
        };
        let estimate = estimate_preparation(&scene).unwrap();
        assert_eq!(estimate.texture_variants, 2);
        let prepared = prepare(&scene).unwrap();
        let first = &prepared.materials[0].maps[2];
        let second = &prepared.materials[1].maps[2];
        assert_eq!(
            first.image, second.image,
            "cached decode/qualification is shared across materials"
        );
        assert_eq!(first.rotation[3], 1.);
        assert_eq!(second.rotation[3], 1.);
        assert_eq!(prepared.materials[0].maps[1].rotation[3], 0.);
        assert_eq!(prepared.materials[1].maps[1].rotation[3], 0.);
        let normal_start = first.image[0] as usize;
        let data_start = prepared.materials[0].maps[1].image[0] as usize;
        assert_eq!(
            &prepared.texels[normal_start..normal_start + 3],
            &prepared.texels[data_start..data_start + 3]
        );
        assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    }
}

#[cfg(test)]
mod specular_tests {
    use super::*;
    #[test]
    fn specular_roles_have_independent_color_and_linear_alpha_cache_purposes() {
        use cell_3d::asset::*;
        let binding = TraceTextureBinding {
            texture: 7,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        };
        let source = TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 1,
                height: 1,
                pixels: TexturePixels::Rgba8Unorm(vec![128, 64, 32, 127]),
            }],
        };
        assert_eq!(key(&binding, 4, &source), key(&binding, 1, &source));
        assert_eq!(key(&binding, 5, &source), key(&binding, 0, &source));
        assert_ne!(key(&binding, 4, &source), key(&binding, 5, &source));
        let mut linear = Vec::with_capacity(1);
        let mut color = Vec::with_capacity(1);
        append(&source, 2, false, &mut linear, &|| Ok(())).unwrap();
        append(&source, 0, false, &mut color, &|| Ok(())).unwrap();
        assert_eq!(linear[0][3], 127. / 255.);
        assert_eq!(color[0][3], linear[0][3]);
        assert_eq!(linear[0][0], 128. / 255.);
        assert!(color[0][0] < linear[0][0]);
    }
}
