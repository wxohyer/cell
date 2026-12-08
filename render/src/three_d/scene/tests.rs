//! 3D 静态场景渲染器的采样器与 PBR 扩展单元测试。

#[cfg(test)]
mod sampler_tests {
    use super::super::*;

    fn sampler(wrap_u: WrapMode, wrap_v: WrapMode) -> Sampler {
        Sampler {
            wrap_u,
            wrap_v,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        }
    }

    #[test]
    fn standard_gltf_address_modes_reach_distinct_gpu_sampler_keys() {
        assert_eq!(wrap(WrapMode::Repeat), wgpu::AddressMode::Repeat);
        assert_eq!(wrap(WrapMode::ClampToEdge), wgpu::AddressMode::ClampToEdge);
        assert_eq!(
            wrap(WrapMode::MirroredRepeat),
            wgpu::AddressMode::MirrorRepeat
        );

        let repeat = sampler_signature(Some(sampler(WrapMode::Repeat, WrapMode::Repeat)), 4);
        let clamp = sampler_signature(
            Some(sampler(WrapMode::ClampToEdge, WrapMode::ClampToEdge)),
            4,
        );
        let mirrored = sampler_signature(
            Some(sampler(WrapMode::MirroredRepeat, WrapMode::MirroredRepeat)),
            4,
        );
        assert_ne!(repeat.0, clamp.0);
        assert_ne!(repeat.0, mirrored.0);
        assert_ne!(clamp.0, mirrored.0);
    }
}

#[cfg(test)]
mod pbr_extension_tests {
    use super::super::*;
    struct Empty;
    impl SceneRenderSource for Empty {
        fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
            None
        }
        fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
            None
        }
        fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
            None
        }
        fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
            panic!("extension rejection must precede texture decode")
        }
        fn block(&self, _: &DataBlock) -> Option<&[u8]> {
            panic!("no payload reads")
        }
    }
    #[test]
    fn scalar_pbr_extensions_map_but_textures_require_authorized_sources() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(992131);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        for value in [
            cell_3d::asset::PbrExtensions {
                ior: 0.,
                ..Default::default()
            },
            cell_3d::asset::PbrExtensions {
                specular_weight: 0.,
                ..Default::default()
            },
            cell_3d::asset::PbrExtensions {
                specular_color: [2.; 3],
                ..Default::default()
            },
        ] {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                panic!()
            };
            *extensions = value;
            assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        }
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.transmission.factor = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        extensions.clearcoat.roughness = 0.25;
        extensions.clearcoat.ior = 1.7;
        extensions.clearcoat.tint = [0.8, 0.7, 0.6];
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.clearcoat.weight = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        for (usage, color_space, channels) in [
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
        ] {
            material.textures = vec![TextureBinding {
                id: LocalId::new("specular").unwrap(),
                texture: AssetRef {
                    asset: ids.generate(),
                    revision: None,
                },
                usage,
                color_space,
                channels,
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
            }];
            assert!(matches!(
                CpuMaterial::new(Some(version), Some(&material), &Empty),
                Err(StaticRenderError::Missing(_))
            ));
        }
    }
    #[test]
    fn raster_extension_uniform_offsets_defaults_and_finite_volume_limits() {
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.3,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let mut ids = cell_id::SystemIdGenerator;
        use cell_id::IdGeneratorExt;
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let neutral = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(neutral.uniform.specular_f0, [0.04, 0.04, 0.04, 1.]);
        for (distance, mode) in [(1., 0.), (f64::MIN_POSITIVE, 1.), (f64::MAX, 2.)] {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                panic!()
            };
            extensions.volume = cell_3d::asset::PbrVolume {
                attenuation_color: [0., f64::MIN_POSITIVE, 1.],
                attenuation_distance: distance,
            };
            let before = material.clone();
            let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
            assert_eq!(mapped.uniform.transmission[3], mode);
            assert_eq!(mapped.uniform.volume_log[3], 1.);
            assert!(
                mapped.uniform.volume_log[1].is_finite() && mapped.uniform.volume_log[1] < -700.
            );
            assert_eq!(mapped.uniform.volume_log[2], 0.);
            assert_eq!(material, before);
        }
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.ior = f64::MAX;
        extensions.specular_color = [f64::MAX; 3];
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.extension_factors[2], 1.);
        assert_eq!(mapped.uniform.extension_factors[3], 0.);
        assert_eq!(mapped.uniform.specular_f0[..3], [1.; 3]);
    }
    #[test]
    fn sheen_packing_keeps_raster_stride_and_dormant_values() {
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions {
                    sheen: cell_3d::asset::PbrSheen {
                        weight: 0.5,
                        roughness: 0.25,
                        tint: [0.2, 0.4, 0.8],
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        use cell_id::IdGeneratorExt;
        let mut ids = cell_id::SequenceIdGenerator::new(6738291);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let before = material.clone();
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.specular_map_flags[2], 1);
        assert_eq!(mapped.uniform.volume_log, [0.1, 0.2, 0.4, 0.25]);
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 432);
        assert_eq!(material, before);
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.sheen.weight = 0.;
        extensions.sheen.roughness = 0.123456789012345;
        let dormant = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(dormant.uniform.specular_map_flags[2], 0);
        assert_eq!(dormant.uniform.volume_log, [0.; 4]);
    }

    #[test]
    fn subsurface_raster_tag_and_derived_lanes_are_atomic_and_mutually_exclusive() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(992132);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.8, 0.6, 0.3, 1.],
                metallic: 0.,
                roughness: 0.3,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions {
                    subsurface: cell_3d::asset::PbrSubsurface {
                        weight: 0.5,
                        radius: [1., 2., 4.],
                        scale: 0.25,
                        anisotropy: 0.6,
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let before = material.clone();
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.specular_map_flags[2], 2);
        assert_eq!(mapped.uniform.volume, [0.25, 0.5, 1., 0.5]);
        assert_eq!(mapped.uniform.volume_log[3], 0.6);
        assert!(!mapped.transmission);
        assert_eq!(material, before);
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.clearcoat.weight = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_err());
    }

    #[test]
    fn new_closure_pairs_reject_in_raster_and_anisotropy_keeps_its_packed_lanes() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(998271);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.35,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        if let MaterialModel::Pbr { extensions, .. } = &mut material.model {
            extensions.anisotropy.strength = 0.75;
            extensions.anisotropy.rotation = -0.6;
        }
        let packed = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 432);
        assert_eq!(packed.uniform.coat_tint[3], 0.75);
        assert_eq!(packed.uniform.params[1], -0.6);
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            if let MaterialModel::Pbr { extensions, .. } = &mut material.model {
                *extensions = Default::default();
                for kind in [a, b] {
                    match kind {
                        0 => extensions.anisotropy.strength = 0.5,
                        1 => extensions.sheen.weight = 0.5,
                        _ => extensions.subsurface.weight = 0.5,
                    }
                }
            }
            let before = material.clone();
            let error = match CpuMaterial::new(Some(version), Some(&material), &Empty) {
                Err(StaticRenderError::Unsupported(message)) => message,
                _ => panic!("expected unsupported new closure composition"),
            };
            assert!(error.contains("cannot share one material"), "{error}");
            assert_eq!(material, before);
        }
    }
}
