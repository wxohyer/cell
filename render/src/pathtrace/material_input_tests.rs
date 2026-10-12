use super::*;
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn unsupported_rough_clearcoat_rejects_before_reads_and_preserves_disabled_values() {
    let mut source = material();
    extensions(&mut source).clearcoat = PbrClearcoat {
        weight: 0.5,
        roughness: 0.25,
        ior: 1.7,
        tint: [0.8, 0.7, 0.6],
    };
    let before = source.clone();
    let error =
        map_material(&source, |_| panic!("clearcoat capability precedes reads")).unwrap_err();
    assert!(error.contains("clearcoat"));
    assert_eq!(source, before);
    extensions(&mut source).clearcoat.weight = 0.;
    let before = source.clone();
    let mapped = map_material(&source, |_| unreachable!()).unwrap();
    assert_eq!(
        mapped.extensions.clearcoat,
        extensions(&mut source).clearcoat
    );
    assert_eq!(source, before);
    let mut neutral = mapped.extensions;
    neutral.clearcoat = PbrClearcoat::NEUTRAL;
    assert_eq!(
        extension_records(&mapped.extensions).unwrap(),
        extension_records(&neutral).unwrap()
    );
}

fn material() -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.8, 0.3, 0.05, 1.],
            metallic: 0.5,
            roughness: 0.4,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }
}
fn extensions(material: &mut MaterialAsset) -> &mut PbrExtensions {
    let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
        unreachable!()
    };
    extensions
}
fn rough_lambert_material() -> MaterialAsset {
    let mut source = material();
    let MaterialModel::Pbr {
        base_color,
        metallic,
        extensions,
        ..
    } = &mut source.model
    else {
        unreachable!()
    };
    *base_color = [0.2, 0.3, 0.5, 1.];
    *metallic = 0.;
    extensions.specular_weight = 0.;
    extensions.clearcoat = PbrClearcoat {
        weight: 0.25,
        roughness: 0.5,
        ior: 1.5,
        tint: [0.8, 0.6, 0.9],
    };
    source
}
#[test]
fn rough_lambert_author_mapping_preserves_factors_and_avoids_private_r1_route() {
    for roughness in [0.25, 0.5, 1.] {
        let mut source = rough_lambert_material();
        extensions(&mut source).clearcoat.roughness = roughness;
        let before = source.clone();
        let ordinary = map_material(&source, |_| panic!("scalar has no texture reads")).unwrap();
        let recipe =
            map_recipe_material(&source, |_| panic!("scalar has no texture reads")).unwrap();
        assert_eq!(source, before);
        assert_eq!(recipe.extensions, ordinary.extensions);
        assert_eq!(
            ordinary.extensions.clearcoat,
            extensions(&mut source).clearcoat
        );
        assert!(super::super::rough_lambert::material_candidate(&recipe));
        let records = coat_records(&recipe.extensions).unwrap();
        assert_eq!(records.0, [0.25, roughness as f32, 1.5, 0.]);
        assert_eq!(records.1, [0.8, 0.6, 0.9, 0.]);
    }
}
#[test]
fn bright_lambert_keeps_authored_rgb_and_classifies_pbr_base_separately() {
    for rgb in [[0.8, 0.6, 1.], [1.; 3]] {
        let mut source = rough_lambert_material();
        let MaterialModel::Pbr { base_color, .. } = &mut source.model else {
            unreachable!()
        };
        base_color[..3].copy_from_slice(&rgb);
        let before = source.clone();
        let mapped = map_recipe_material(&source, |_| unreachable!()).unwrap();
        assert_eq!(
            mapped.base_color,
            [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32, 1.]
        );
        assert_eq!(source, before);
        extensions(&mut source).specular_weight = 1.;
        assert!(!super::super::rough_lambert::author_candidate(&source));
        assert!(super::super::rough_pbr::author_candidate(&source));
        let before = source.clone();
        let pbr = map_material(&source, |_| unreachable!()).unwrap();
        assert_eq!(pbr.base_color, mapped.base_color);
        assert!(super::super::rough_pbr::material_candidate(&pbr));
        assert_eq!(source, before);
    }
}
#[test]
fn rough_lambert_author_rejects_f64_boundary_before_narrowing_without_mutation() {
    // These author values round back into the accepted f32 endpoint. Admission
    // must still use the authored f64 value and must not repair the material.
    for mode in 0..5 {
        let mut source = rough_lambert_material();
        let MaterialModel::Pbr {
            base_color,
            metallic,
            extensions,
            ..
        } = &mut source.model
        else {
            unreachable!()
        };
        match mode {
            0 => base_color[2] = f64::from_bits(1f64.to_bits() + 1),
            1 => extensions.clearcoat.roughness = f64::from_bits(0.25f64.to_bits() - 1),
            2 => extensions.clearcoat.ior = f64::from_bits(1.5f64.to_bits() + 1),
            3 => *metallic = f64::from(f32::from_bits(1)),
            4 => extensions.specular_weight = f64::from(f32::from_bits(1)),
            _ => unreachable!(),
        }
        let before = source.clone();
        assert!(
            map_material(&source, |_| panic!("capability must precede reads")).is_err(),
            "mode {mode}"
        );
        assert!(
            map_recipe_material(&source, |_| panic!("recipe capability must precede reads"))
                .is_err(),
            "mode {mode}"
        );
        assert_eq!(source, before);
    }
}
#[test]
fn unqualified_authored_thin_is_rejected_before_reads_and_zero_keeps_legacy_records() {
    let mut ids = SequenceIdGenerator::new(7_002_000);
    let binding = TextureBinding {
        id: LocalId::new("thin-base-color").unwrap(),
        texture: AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        },
        usage: TextureUsage::BaseColor,
        color_space: ColorSpace::Srgb,
        channels: TextureChannels::Rgba,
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
    for factor in [1e-30, 0.5, 1.] {
        let mut source = material();
        source.textures.push(binding.clone());
        extensions(&mut source).transmission.factor = factor;
        source.validate().unwrap();
        let before = source.clone();
        let error =
            map_material(&source, |_| panic!("capability precedes resource reads")).unwrap_err();
        assert!(error.contains("thin transmission"));
        assert_eq!(source, before);
        if factor < 1. / 65536. {
            assert!(extension_records(extensions(&mut source)).is_err());
        } else {
            let records = extension_records(extensions(&mut source)).unwrap();
            assert_eq!(records.0[0], factor as f32);
        }
    }
    let mut source = material();
    source.textures.push(binding);
    extensions(&mut source).transmission.factor = -0.;
    let mut reads = 0;
    let mapped = map_material(&source, |_| {
        reads += 1;
        Ok(0)
    })
    .unwrap();
    assert_eq!(
        reads, 1,
        "zero control must exercise the sampled binding resolver"
    );
    let records = extension_records(&mapped.extensions).unwrap();
    assert_eq!(records, extension_records(&PbrExtensions::NEUTRAL).unwrap());
    assert_eq!(
        mapped.extensions.transmission.factor.to_bits(),
        (-0f64).to_bits()
    );
}
#[test]
fn default_f0_bits_ior_modes_and_color_factor_range_are_preserved() {
    let (factor, color) = extension_records(&PbrExtensions::NEUTRAL).unwrap();
    assert_eq!(factor[1].to_bits(), 0.04f32.to_bits());
    assert_eq!(factor, [0., 0.04, 1., 0.]);
    assert_eq!(color, [1., 1., 1., 0.]);
    for (ior, f0, mode) in [(0., 1., 1.), (1., 0., 0.), (f64::MAX, 1., 0.)] {
        let (factor, color) = extension_records(&PbrExtensions {
            ior,
            specular_weight: 0.25,
            specular_color: [100., 2., 0.],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(factor, [0., f0, 0.25, mode]);
        assert_eq!(color, [100., 2., 0., 0.]);
    }
}
#[test]
fn nonrepresentable_author_values_are_unsupported_without_mutation_or_callback_reads() {
    for value in [
        PbrExtensions {
            specular_weight: 1e-100,
            ..Default::default()
        },
        PbrExtensions {
            specular_color: [f64::MAX, 1., 1.],
            ..Default::default()
        },
    ] {
        let mut source = material();
        *extensions(&mut source) = value;
        source.validate().unwrap();
        let before = source.clone();
        assert!(
            map_material(&source, |_| panic!("range rejection precedes resources"))
                .unwrap_err()
                .contains("Unsupported")
        );
        assert_eq!(source, before);
    }
    let mut source = material();
    *extensions(&mut source) = PbrExtensions {
        ior: f64::MAX,
        ..Default::default()
    };
    let trace = map_material(&source, |_| unreachable!()).unwrap();
    assert_eq!(trace.extensions.ior, f64::MAX);
    assert!(
        map_material(
            &MaterialAsset {
                model: MaterialModel::Unlit { color: [1.; 4] },
                ..material()
            },
            |_| unreachable!()
        )
        .unwrap_err()
        .contains("Unsupported")
    );
}
#[test]
fn seven_author_roles_map_six_exact_bindings_without_ao_or_resource_fallback() {
    let mut source = material();
    let mut ids = SequenceIdGenerator::new(7_001_000);
    let reference = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let roles = [
        (
            TextureUsage::BaseColor,
            ColorSpace::Srgb,
            TextureChannels::Rgba,
        ),
        (
            TextureUsage::MetallicRoughness,
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        (
            TextureUsage::Normal,
            ColorSpace::Linear,
            TextureChannels::NormalRgbPositiveY,
        ),
        (
            TextureUsage::Occlusion,
            ColorSpace::Linear,
            TextureChannels::Red,
        ),
        (
            TextureUsage::Emissive,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
        (
            TextureUsage::SpecularWeight,
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        (
            TextureUsage::SpecularColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
    ];
    source.textures = roles
        .into_iter()
        .enumerate()
        .map(|(i, (usage, color_space, channels))| TextureBinding {
            id: LocalId::new(format!("binding-{i}")).unwrap(),
            texture: reference,
            usage,
            color_space,
            channels,
            uv_set: (i % 4) as u8,
            transform: TextureTransform {
                offset: [i as f64 * 0.125, -0.25],
                scale: [2., 0.5],
                rotation: 0.3,
            },
            sampler: Sampler {
                wrap_u: WrapMode::MirroredRepeat,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Linear,
                mag: FilterMode::Nearest,
                mip: Some(FilterMode::Linear),
            },
        })
        .collect();
    let mut seen = Vec::new();
    let mapped = map_material(&source, |binding| {
        assert_eq!(binding.texture, reference);
        seen.push(binding.usage);
        Ok(42)
    })
    .unwrap();
    assert_eq!(
        seen,
        [
            TextureUsage::BaseColor,
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor
        ]
    );
    assert_eq!(mapped.texture_bindings().count(), 6);
    for ((_, binding), usage) in mapped.texture_bindings().zip(seen) {
        let author = source.textures.iter().find(|b| b.usage == usage).unwrap();
        assert_eq!(binding.texture, 42);
        assert_eq!(binding.uv_set, author.uv_set);
        assert_eq!(binding.transform, author.transform);
        assert_eq!(binding.sampler, author.sampler);
    }
    assert_eq!(
        map_material(&source, |_| Err("denied frozen texture".into())).unwrap_err(),
        "denied frozen texture"
    );
}

#[test]
fn cpu_conversion_admits_zero_normal_minimum_and_subnormal_without_gpu_precision_claim() {
    // This is a CPU narrowing contract. WGSL implementations may flush subnormal
    // arithmetic, and even normal input factors can produce subnormal products.
    for value in [
        0.,
        f64::from(f32::MIN_POSITIVE),
        1e-40,
        f64::from(f32::from_bits(1)),
    ] {
        let mut source = material();
        *extensions(&mut source) = PbrExtensions {
            specular_weight: value,
            specular_color: [value, 1., 1.],
            ..Default::default()
        };
        let before = source.clone();
        let mapped = map_material(&source, |_| unreachable!()).unwrap();
        assert_eq!(mapped.extensions.specular_weight, value);
        let (factor, color) = extension_records(&mapped.extensions).unwrap();
        assert_eq!(factor[2].to_bits(), (value as f32).to_bits());
        assert_eq!(color[0].to_bits(), (value as f32).to_bits());
        assert_eq!(source, before);
    }
}

#[test]
fn controlled_author_thin_is_mapped_without_mutating_factors_or_using_resource_reads() {
    let mut source = material();
    let MaterialModel::Pbr {
        metallic,
        roughness,
        ..
    } = &mut source.model
    else {
        unreachable!()
    };
    *metallic = 0.;
    *roughness = 0.;
    source.double_sided = true;
    extensions(&mut source).transmission.factor = 0.5;
    let before = source.clone();
    let mapped = map_material(&source, |_| panic!("no textures to resolve")).unwrap();
    assert_eq!(source, before);
    let (factors, color) = extension_records(&mapped.extensions).unwrap();
    assert_eq!(factors[0], 0.5);
    assert_eq!(color[3], 1.5);
    assert_eq!(factors[1], 0.04);
    assert_eq!(factors[2..], [1., 0.]);
    assert_eq!(color[..3], [1.; 3]);
    assert!(
        crate::pathtrace::prepare::controlled_thin_material_inputs(&mapped)
            .unwrap()
            .is_some()
    );
}

#[test]
fn controlled_smooth_coat_f64_endpoints_pack_raw_ior_and_preserve_author() {
    for weight in [1. / 65536., 0.5, 1. - 1. / 65536., 1.] {
        for ior in [0., 1., 1.01, 1.5, 4.] {
            let coat = PbrClearcoat {
                weight,
                roughness: 0.,
                ior,
                tint: [0., 1. / 65536., 1.],
            };
            assert!(coat_cap(&coat).unwrap());
            let value = PbrExtensions {
                clearcoat: coat,
                ..Default::default()
            };
            let before = value;
            let (factor, tint) = coat_records(&value).unwrap();
            assert_eq!(factor, [weight as f32, 0., ior as f32, 0.]);
            assert_eq!(tint, [0., 1. / 65536., 1., 0.]);
            assert_eq!(value, before);
        }
    }
    let mut source = material();
    extensions(&mut source).clearcoat = PbrClearcoat {
        weight: 0.5,
        roughness: 0.,
        ior: 1.5,
        tint: [0.2, 0.4, 0.8],
    };
    let before = source.clone();
    let mapped = map_material(&source, |_| unreachable!()).unwrap();
    assert!(controlled_coat_material(&mapped).unwrap());
    assert_eq!(
        mapped.extensions.clearcoat,
        extensions(&mut source).clearcoat
    );
    assert_eq!(source, before);
}

#[test]
fn matched_ior_coat_roughness_keeps_author_and_actual_packed_value() {
    for roughness in [0., f64::from(f32::MIN_POSITIVE), 0.125, 0.5, 1.] {
        for weight in [1. / 65536., 0.5, 1.] {
            let mut source = material();
            let coat = PbrClearcoat {
                weight,
                roughness,
                ior: 1.,
                tint: [0.25, 0.5, 1.],
            };
            extensions(&mut source).clearcoat = coat;
            let before = source.clone();
            let mapped = map_material(&source, |_| unreachable!()).unwrap();
            assert_eq!(mapped.extensions.clearcoat, coat);
            let (factors, _) = coat_records(&mapped.extensions).unwrap();
            assert_eq!(factors, [weight as f32, roughness as f32, 1., 0.]);
            assert_eq!(
                map_recipe_material(&source, |_| unreachable!())
                    .unwrap()
                    .extensions
                    .clearcoat,
                coat
            );
            assert_eq!(source, before);
        }
    }
    for ior in [
        f64::from_bits(1f64.to_bits() - 1),
        f64::from_bits(1f64.to_bits() + 1),
        1.01,
    ] {
        assert!(
            coat_cap(&PbrClearcoat {
                weight: 1.,
                roughness: 0.5,
                ior,
                tint: [1.; 3],
            })
            .is_err()
        );
    }
    assert!(
        coat_cap(&PbrClearcoat {
            weight: 1.,
            roughness: f64::from_bits(1),
            ior: 1.,
            tint: [1.; 3],
        })
        .is_err()
    );
}

#[test]
fn dormant_coat_never_narrows_other_parameters_and_has_two_zero_records() {
    for weight in [0., -0.] {
        let coat = PbrClearcoat {
            weight,
            roughness: 1.,
            ior: f64::MAX,
            tint: [0.2, 0.3, 0.4],
        };
        let value = PbrExtensions {
            clearcoat: coat,
            ..Default::default()
        };
        assert!(!coat_cap(&coat).unwrap());
        assert_eq!(coat_records(&value).unwrap(), ([0.; 4], [0.; 4]));
        let mut source = material();
        *extensions(&mut source) = value;
        source.alpha = AlphaMode::Blend;
        if let MaterialModel::Pbr {
            ref mut emissive, ..
        } = source.model
        {
            *emissive = [1., 2., 3.];
        }
        let before = source.clone();
        let mapped = map_material(&source, |_| unreachable!()).unwrap();
        assert!(!controlled_coat_material(&mapped).unwrap());
        assert_eq!(mapped.extensions.clearcoat, value.clearcoat);
        assert_eq!(source, before);
        assert_eq!(
            extension_records(&value).unwrap(),
            extension_records(&PbrExtensions::NEUTRAL).unwrap()
        );
    }
}

#[test]
fn authored_coat_f64_neighbors_reject_before_cast_without_mutation() {
    const MIN: f64 = 1. / 65536.;
    const MAX: f64 = 1. - MIN;
    let active = PbrClearcoat {
        weight: 0.5,
        roughness: 0.,
        ior: 1.5,
        tint: [1.; 3],
    };
    // All are valid author values: renderer rejects before a narrowing could
    // round them into an accepted boundary or silently into dormant zero.
    let cases = [
        PbrClearcoat {
            weight: f64::from_bits(1),
            ..active
        },
        PbrClearcoat {
            weight: f64::from_bits(MIN.to_bits() - 1),
            ..active
        },
        PbrClearcoat {
            weight: f64::from_bits(MAX.to_bits() + 1),
            ..active
        },
        PbrClearcoat {
            roughness: f64::from_bits(1),
            ..active
        },
        PbrClearcoat {
            ior: f64::from_bits(1.01f64.to_bits() - 1),
            ..active
        },
        PbrClearcoat {
            tint: [f64::from_bits(1), 1., 1.],
            ..active
        },
        PbrClearcoat {
            tint: [MIN, f64::from_bits(MIN.to_bits() - 1), 1.],
            ..active
        },
        PbrClearcoat {
            ior: f64::from_bits(4f64.to_bits() + 1),
            ..active
        },
    ];
    for value in cases {
        value.validate().unwrap();
        let before = value;
        assert!(coat_cap(&value).unwrap_err().contains("clearcoat"));
        assert_eq!(value, before);
        let mut source = material();
        extensions(&mut source).clearcoat = value;
        let before = source.clone();
        assert!(map_material(&source, |_| panic!("f64 cap precedes resolver")).is_err());
        assert_eq!(source, before);
    }
    assert_eq!(cases[0].weight as f32, 0.);
    assert_eq!(cases[1].weight as f32, MIN as f32);
    assert_eq!(cases[2].weight as f32, MAX as f32);
    assert_eq!(cases[3].roughness as f32, 0.);
    assert_eq!(cases[4].ior as f32, 1.01f32);
}

#[test]
fn controlled_coat_factor_combinations_reject_and_base_mask_double_sided_remain_legal() {
    let active = PbrClearcoat {
        weight: 0.5,
        roughness: 0.,
        ior: 1.5,
        tint: [1.; 3],
    };
    let frozen = TraceMaterial {
        extensions: PbrExtensions {
            clearcoat: active,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(controlled_coat_material(&frozen).unwrap());
    for invalid in [
        TraceMaterial {
            emissive: [f32::MIN_POSITIVE, 0., 0.],
            ..frozen.clone()
        },
        TraceMaterial {
            alpha_blend: true,
            ..frozen.clone()
        },
        TraceMaterial {
            extensions: PbrExtensions {
                transmission: PbrTransmission {
                    factor: 0.5,
                    ..Default::default()
                },
                ..frozen.extensions
            },
            ..frozen.clone()
        },
    ] {
        let before = invalid.clone();
        assert!(controlled_coat_material(&invalid).is_err());
        assert_eq!(invalid.extensions, before.extensions);
        assert_eq!(invalid.emissive, before.emissive);
        assert_eq!(invalid.alpha_blend, before.alpha_blend);
    }
    assert!(
        controlled_coat_material(&TraceMaterial {
            alpha_cutoff: Some(0.5),
            double_sided: true,
            ..frozen.clone()
        })
        .unwrap()
    );
    for alpha in [AlphaMode::Opaque, AlphaMode::Mask { cutoff: 0.5 }] {
        let mut source = material();
        source.alpha = alpha;
        source.double_sided = true;
        extensions(&mut source).clearcoat = active;
        assert!(map_material(&source, |_| unreachable!()).is_ok());
    }
    let mut source = material();
    extensions(&mut source).clearcoat = active;
    if let MaterialModel::Pbr {
        ref mut emissive, ..
    } = source.model
    {
        *emissive = [f64::from_bits(1), 0., 0.];
    }
    source.validate().unwrap();
    let before = source.clone();
    assert!(
        map_material(&source, |_| panic!("positive f64 emission precedes reads"))
            .unwrap_err()
            .contains("clearcoat")
    );
    assert_eq!(source, before);
}

#[test]
fn solid_white_rough_absorption_maps_without_source_reads_and_rejects_f64_loss() {
    let mut source = material();
    source.double_sided = true;
    source.model = MaterialModel::Pbr {
        base_color: [1.; 4],
        metallic: 0.,
        roughness: 0.3,
        emissive: [0.; 3],
        normal_scale: 1.,
        occlusion_strength: 1.,
        extensions: PbrExtensions {
            transmission: PbrTransmission {
                profile: PbrTransmissionProfile::Solid,
                factor: 1.,
            },
            volume: PbrVolume {
                attenuation_color: [0.8, 0.6, 0.4],
                attenuation_distance: 1.,
            },
            ..Default::default()
        },
    };
    let before = source.clone();
    let mapped = map_material(&source, |_| panic!("scalar source has no reads")).unwrap();
    assert_eq!(mapped.extensions, *extensions(&mut source));
    assert_eq!(source, before);
    for variant in 0..4 {
        let mut changed = source.clone();
        if let MaterialModel::Pbr {
            base_color,
            metallic,
            emissive,
            normal_scale,
            ..
        } = &mut changed.model
        {
            match variant {
                0 => base_color[0] = 1. - 1e-12,
                1 => *metallic = f64::from_bits(1),
                2 => emissive[0] = f64::from_bits(1),
                _ => *normal_scale = 1. + 1e-12,
            }
        }
        let original = changed.clone();
        assert!(
            map_material(&changed, |_| panic!("rejection precedes source reads"))
                .unwrap_err()
                .contains("authored white")
        );
        assert_eq!(changed, original);
    }
}

#[test]
fn anisotropy_scalar_contract_checks_capability_before_texture_reads() {
    let mut source = material();
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        extensions,
        ..
    } = &mut source.model
    {
        *metallic = 1.;
        *roughness = 0.35;
        extensions.anisotropy = PbrAnisotropy {
            strength: 0.8,
            rotation: -1.2,
        };
    }
    let before = source.clone();
    let mapped = map_material(&source, |_| panic!("scalar material has no reads")).unwrap();
    assert_eq!(mapped.extensions.anisotropy.strength, 0.8);
    assert_eq!(source, before);
    if let MaterialModel::Pbr { metallic, .. } = &mut source.model {
        *metallic = 0.5;
    }
    assert!(
        map_material(&source, |_| panic!("cap precedes reads"))
            .unwrap_err()
            .contains("anisotropy")
    );
    extensions(&mut source).anisotropy.strength = 0.;
    let disabled = map_material(&source, |_| unreachable!()).unwrap();
    assert_eq!(disabled.extensions.anisotropy.rotation, -1.2);
}

#[test]
fn sheen_is_mapped_without_texture_side_effects_and_rejects_unimplemented_layers() {
    let mut extensions = PbrExtensions::NEUTRAL;
    extensions.sheen = cell_3d::asset::PbrSheen {
        weight: 0.5,
        roughness: 0.7,
        tint: [0.2, 0.4, 0.8],
    };
    assert!(extension_range(&extensions).is_ok());
    extensions.transmission.factor = 0.2;
    assert!(extension_range(&extensions).unwrap_err().contains("sheen"));
    extensions.transmission.factor = 0.;
    extensions.clearcoat.weight = 0.2;
    assert!(extension_range(&extensions).unwrap_err().contains("sheen"));
    extensions.sheen.weight = 0.;
    assert!(extension_range(&extensions).is_ok());
}

#[test]
fn new_closure_pair_conflicts_are_rejected_before_mapping_reads() {
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        let mut source = material();
        for kind in [a, b] {
            let e = extensions(&mut source);
            match kind {
                0 => e.anisotropy.strength = 0.5,
                1 => e.sheen.weight = 0.5,
                _ => e.subsurface.weight = 0.5,
            }
        }
        let before = source.clone();
        for error in [
            map_material(&source, |_| panic!("capability precedes reads")).unwrap_err(),
            map_recipe_material(&source, |_| panic!("capability precedes reads")).unwrap_err(),
        ] {
            assert!(error.contains("cannot share one material"), "{error}");
        }
        assert_eq!(source, before);
    }
}
