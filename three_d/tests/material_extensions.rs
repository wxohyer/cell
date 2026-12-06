#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;

#[test]
fn all_nine_extensions_coexist_roundtrip_and_keep_independent_wire_identity() {
    let authored = PbrExtensions {
        ior: 2.,
        specular_weight: 0.75,
        specular_color: [1.25, 0.5, 0.25],
        transmission: PbrTransmission {
            profile: PbrTransmissionProfile::Solid,
            factor: 0.3,
        },
        clearcoat: PbrClearcoat {
            weight: 0.4,
            ..Default::default()
        },
        volume: PbrVolume {
            attenuation_color: [0.2, 0.4, 0.6],
            attenuation_distance: 2.,
        },
        anisotropy: PbrAnisotropy {
            strength: 0.5,
            rotation: 0.123456789012345,
        },
        sheen: PbrSheen {
            weight: 0.6,
            roughness: 0.2,
            tint: [0.3, 0.5, 0.7],
        },
        subsurface: PbrSubsurface {
            weight: 0.7,
            radius: [0.1, 0.2, 0.3],
            scale: 2.,
            anisotropy: -0.4,
        },
    };
    authored.validate().unwrap();
    let wire = serde_json::to_value(authored).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 9);
    assert_eq!(
        serde_json::from_value::<PbrExtensions>(wire.clone()).unwrap(),
        authored
    );
    for field in ["anisotropy", "sheen", "subsurface"] {
        let bytes = serde_json::to_string(&wire).unwrap();
        let duplicate = format!(
            "{},\"{field}\":{}}}",
            &bytes[..bytes.len() - 1],
            wire[field]
        );
        assert!(
            serde_json::from_str::<PbrExtensions>(&duplicate).is_err(),
            "{field}"
        );
    }
    let dormant = PbrExtensions {
        anisotropy: PbrAnisotropy {
            strength: 0.,
            ..authored.anisotropy
        },
        sheen: PbrSheen {
            weight: 0.,
            ..authored.sheen
        },
        subsurface: PbrSubsurface {
            weight: 0.,
            ..authored.subsurface
        },
        ..Default::default()
    };
    assert!(!dormant.is_neutral());
    assert!(!dormant.requires_rendering_extensions());
    assert_eq!(
        serde_json::from_value::<PbrExtensions>(serde_json::to_value(dormant).unwrap()).unwrap(),
        dormant
    );
}

fn material(textured: bool) -> MaterialAsset {
    let mut ids = SequenceIdGenerator::new(4_701_000);
    let textures = if textured {
        [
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
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (usage, color_space, channels))| TextureBinding {
            id: LocalId::new(format!("stable-slot-{index}")).unwrap(),
            texture: AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
            usage,
            color_space,
            channels,
            uv_set: 1,
            transform: TextureTransform {
                offset: [-0.25, 0.5],
                scale: [2., 3.],
                rotation: 0.125,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Linear,
                mag: FilterMode::Nearest,
                mip: Some(FilterMode::Linear),
            },
        })
        .collect()
    } else {
        vec![]
    };
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.11, 0.2, 0.3, 0.4],
            metallic: 0.25,
            roughness: 0.6,
            emissive: [3., 0., -0.0],
            normal_scale: 2.,
            occlusion_strength: 0.75,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Mask { cutoff: 0.45 },
        double_sided: true,
        textures,
    }
}
fn draft(material: &MaterialAsset) -> ResourceImportDraft {
    ResourceImportDraft::new(ResourceDraftData::Material(MaterialDraft {
        model: material.model.clone(),
        alpha: material.alpha.clone(),
        double_sided: material.double_sided,
        textures: material
            .textures
            .iter()
            .map(|b| TextureBindingDraft {
                id: b.id.clone(),
                usage: b.usage,
                color_space: b.color_space,
                channels: b.channels,
                uv_set: b.uv_set,
                transform: b.transform,
                sampler: b.sampler,
            })
            .collect(),
    }))
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn neutral_canonical_material_and_import_draft_bytes_are_stable() {
    for textured in [false, true] {
        let material = material(textured);
        let draft = draft(&material).encode().unwrap();
        let document = AssetDocument::new(AssetData::Material(material))
            .encode()
            .unwrap();
        let expected = if textured {
            (
                "48f3ead37267e30878e869d4a9a77a0ff91da44ed178a0b3a7f0de8be61a0cc8",
                "9fbb43adc1e56931969d031153442524d87d19b5329ee98b632702fb756eec78",
            )
        } else {
            (
                "8c290047f777b34556021a144dac0ce17da3ecd00043439e6fd914484ac414a3",
                "e324bc6eb1427c87605452573496dce9b4814564fd6a5fccebe04950e4a8adef",
            )
        };
        assert_eq!(BlobId::for_bytes(&document).hex(), expected.0);
        assert_eq!(BlobId::for_bytes(&draft).hex(), expected.1);
    }
}

fn extensions(m: &mut MaterialAsset) -> &mut PbrExtensions {
    let MaterialModel::Pbr { extensions, .. } = &mut m.model else {
        panic!()
    };
    extensions
}

#[test]
fn transmission_strict_wire_neutral_bytes_and_complete_import_roundtrip() {
    let original = material(true);
    let neutral = serde_json::to_value(&original.model).unwrap();
    assert!(serde_json::from_str::<PbrTransmission>(r#"{"factor":0.2,"factor":0.3}"#).is_err());
    assert!(
        serde_json::from_str::<PbrTransmission>(
            r#"{"profile":"thin_sheet","profile":"thin_sheet"}"#
        )
        .is_err()
    );
    assert_eq!(
        serde_json::from_str::<PbrTransmission>(r#"{"profile":"thin\u005fsheet","factor":0.5}"#)
            .unwrap()
            .factor,
        0.5
    );
    for block in [
        serde_json::json!({}),
        serde_json::json!({"profile":"thin_sheet"}),
        serde_json::json!({"factor":0.}),
        serde_json::json!({"profile":"thin_sheet","factor":0.}),
    ] {
        let mut value = neutral.clone();
        value["value"]["extensions"] = serde_json::json!({"transmission":block});
        let parsed: MaterialModel = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, original.model);
        assert_eq!(serde_json::to_value(parsed).unwrap(), neutral);
    }
    for block in [
        serde_json::json!(null),
        serde_json::json!(true),
        serde_json::json!(["thin_sheet", 0.5]),
        serde_json::json!({"factor":null}),
        serde_json::json!({"factor":"0.5"}),
        serde_json::json!({"profile":null}),
        serde_json::json!({"profile":"volume"}),
        serde_json::json!({"profile":1}),
        serde_json::json!({"profile":[]}),
        serde_json::json!({"profile":{"thin_sheet":null}}),
        serde_json::json!({"factor":0.5,"extra":1}),
    ] {
        let mut value = neutral.clone();
        value["value"]["extensions"] = serde_json::json!({"transmission":block});
        assert!(serde_json::from_value::<MaterialModel>(value).is_err());
    }
    for factor in [0., f64::MIN_POSITIVE, 0.123456789012345, 1.] {
        let mut changed = original.clone();
        extensions(&mut changed).transmission.factor = factor;
        changed.validate().unwrap();
        let bytes = AssetDocument::new(AssetData::Material(changed.clone()))
            .encode()
            .unwrap();
        assert_eq!(
            AssetDocument::decode(&bytes).unwrap().data,
            AssetData::Material(changed.clone())
        );
        let imported = draft(&changed);
        assert_eq!(
            ResourceImportDraft::decode(&imported.encode().unwrap()).unwrap(),
            imported
        );
        assert_eq!(changed.textures, original.textures);
    }
    let mut external =
        serde_json::to_value(AssetDocument::new(AssetData::Material(original.clone()))).unwrap();
    external["data"]["value"]["model"]["value"]["extensions"] = serde_json::json!({
        "transmission":{"profile":"thin_sheet","factor":0.5}
    });
    AssetDocument::decode(&serde_json::to_vec(&external).unwrap()).unwrap();
    for factor in [-f64::MIN_POSITIVE, 1f64.next_up(), f64::NAN, f64::INFINITY] {
        let mut invalid = original.clone();
        extensions(&mut invalid).transmission.factor = factor;
        assert!(invalid.validate().is_err());
        assert!(
            AssetDocument::new(AssetData::Material(invalid))
                .encode()
                .is_err()
        );
        // An external JSON producer must also be rejected by the real decoder,
        // independently of our validating author encoder.
        external["data"]["value"]["model"]["value"]["extensions"]["transmission"]["factor"] =
            serde_json::json!(factor);
        assert!(AssetDocument::decode(&serde_json::to_vec(&external).unwrap()).is_err());
    }
}
#[test]
fn strict_extension_wire_defaults_and_ranges() {
    assert!(serde_json::from_str::<PbrExtensions>(r#"{"ior":1.5,"ior":1.5}"#).is_err());
    assert!(
        serde_json::from_str::<PbrExtensions>(r#"{"transmission":{},"transmission":{}}"#).is_err()
    );
    let original = material(false);
    let neutral = serde_json::to_value(&original.model).unwrap();
    assert!(neutral["value"].get("extensions").is_none());
    for partial in [
        serde_json::json!({}),
        serde_json::json!({"ior": 1.5}),
        serde_json::json!({"specular_weight": 1., "specular_color": [1.,1.,1.]}),
    ] {
        let mut value = neutral.clone();
        value["value"]["extensions"] = partial;
        let model: MaterialModel = serde_json::from_value(value).unwrap();
        assert_eq!(model, original.model);
        assert_eq!(serde_json::to_value(model).unwrap(), neutral);
    }
    for invalid in [
        serde_json::json!(null),
        serde_json::json!(3),
        serde_json::json!([]),
        serde_json::json!([1.5, 1., [1., 1., 1.], {}]),
        serde_json::json!({"typo":1}),
        serde_json::json!({"ior":null}),
        serde_json::json!({"specular_color":[1,1]}),
    ] {
        let mut value = neutral.clone();
        value["value"]["extensions"] = invalid;
        assert!(serde_json::from_value::<MaterialModel>(value).is_err());
    }
    let mut missing = neutral;
    missing["value"].as_object_mut().unwrap().remove("metallic");
    assert!(serde_json::from_value::<MaterialModel>(missing).is_err());
    for ior in [0., 1., 1.5, f64::MAX] {
        let mut m = original.clone();
        extensions(&mut m).ior = ior;
        m.validate().unwrap();
    }
    for ior in [-1., 0.5, f64::INFINITY, f64::NAN] {
        let mut m = original.clone();
        extensions(&mut m).ior = ior;
        assert!(m.validate().is_err());
    }
    for weight in [-0.1, 1.1, f64::INFINITY, f64::NAN] {
        let mut m = original.clone();
        extensions(&mut m).specular_weight = weight;
        assert!(m.validate().is_err());
    }
    for color in [[-0.1, 1., 1.], [f64::NAN, 1., 1.], [1., f64::INFINITY, 1.]] {
        let mut m = original.clone();
        extensions(&mut m).specular_color = color;
        assert!(m.validate().is_err());
    }
    let mut m = original;
    extensions(&mut m).specular_color = [2., 0., f64::MAX];
    m.validate().unwrap();
    assert!(m.requires_pbr_extensions());
    let bytes = AssetDocument::new(AssetData::Material(m.clone()))
        .encode()
        .unwrap();
    assert_eq!(
        AssetDocument::decode(&bytes).unwrap().data,
        AssetData::Material(m.clone())
    );
    assert_eq!(
        ResourceImportDraft::decode(&draft(&m).encode().unwrap()).unwrap(),
        draft(&m)
    );
}
fn seven_maps() -> MaterialAsset {
    let mut m = material(true);
    for (n, usage, space, channels) in [
        (
            5,
            TextureUsage::SpecularWeight,
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        (
            6,
            TextureUsage::SpecularColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
    ] {
        let mut binding = m.textures[0].clone();
        binding.id = LocalId::new(format!("stable-slot-{n}")).unwrap();
        binding.texture = AssetRef {
            asset: SequenceIdGenerator::new(4_702_000 + n).generate(),
            revision: None,
        };
        binding.usage = usage;
        binding.color_space = space;
        binding.channels = channels;
        m.textures.push(binding);
    }
    m
}
#[test]
fn seven_maps_preserve_references_copy_and_demand_without_truncation() {
    let m = seven_maps();
    m.validate().unwrap();
    assert!(m.requires_pbr_extensions());
    let mut doc = AssetDocument::new(AssetData::Material(m.clone()));
    assert_eq!(doc.references().len(), 7);
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    for b in &m.textures[5..] {
        assert!(cell_3d::display::ResourceDemand::FULL.needs_texture(&m, b.usage));
        assert!(!cell_3d::display::ResourceDemand::GEOMETRY_ONLY.needs_texture(&m, b.usage));
    }
    let AssetData::Material(copy) = &mut doc.data else {
        panic!()
    };
    for b in &mut copy.textures {
        b.texture.revision = None;
    }
    let mapping = doc
        .references()
        .iter()
        .enumerate()
        .map(|(n, (r, _))| {
            (
                r.asset,
                SequenceIdGenerator::new(4_703_000 + n as u128).generate(),
            )
        })
        .collect();
    doc.remap_assets(&mapping).unwrap();
    assert_eq!(doc.references().len(), 7);
    assert!(
        doc.references()
            .iter()
            .all(|(r, _)| mapping.values().any(|a| *a == r.asset))
    );
    for i in [5, 6] {
        let mut bad = m.clone();
        bad.textures[i].channels = TextureChannels::Red;
        assert!(bad.validate().is_err());
        let mut bad = m.clone();
        bad.textures[i].color_space = if i == 5 {
            ColorSpace::Srgb
        } else {
            ColorSpace::Linear
        };
        assert!(bad.validate().is_err());
    }
    let mut duplicate = m.clone();
    duplicate.textures.push(m.textures[6].clone());
    assert!(duplicate.validate().is_err());
}
#[test]
fn base_edit_preserves_extensions_and_neutrality_uses_exact_equality() {
    let mut m = seven_maps();
    *extensions(&mut m) = PbrExtensions {
        sheen: Default::default(),
        ior: 0.,
        specular_weight: 0.25,
        specular_color: [2., 3., 4.],
        transmission: Default::default(),
        clearcoat: Default::default(),
        volume: Default::default(),
        anisotropy: Default::default(),
        subsurface: Default::default(),
    };
    let before = m.clone();
    let mut base = m.model.base_parameters().unwrap();
    assert!(!m.model.apply_base_parameters(base).unwrap());
    base.roughness = 0.9;
    assert!(m.model.apply_base_parameters(base).unwrap());
    assert_eq!(extensions(&mut m), extensions(&mut before.clone()));
    assert_eq!(m.textures, before.textures);
    assert!(
        !PbrExtensions {
            ior: f64::from_bits(1.5f64.to_bits() + 1),
            ..Default::default()
        }
        .is_neutral()
    );
}

#[test]
fn pinned_seventh_binding_copy_fails_atomically() {
    let mut m = seven_maps();
    for b in &mut m.textures {
        b.texture.revision = None;
    }
    m.textures[6].texture.revision = Some(SequenceIdGenerator::new(4_704_000).generate());
    let mut doc = AssetDocument::new(AssetData::Material(m));
    let before = doc.clone();
    let mapping = doc
        .references()
        .iter()
        .enumerate()
        .map(|(n, (r, _))| {
            (
                r.asset,
                SequenceIdGenerator::new(4_705_000 + n as u128).generate(),
            )
        })
        .collect();
    assert!(doc.remap_assets(&mapping).is_err());
    assert_eq!(doc, before);
}

#[test]
fn specular_maps_remain_incompatible_with_unlit_and_matcap() {
    let m = seven_maps();
    for model in [
        MaterialModel::Unlit { color: [1.; 4] },
        MaterialModel::MatCap { tint: [1.; 4] },
    ] {
        for binding in &m.textures[5..] {
            let incompatible = MaterialAsset {
                model: model.clone(),
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: vec![binding.clone()],
            };
            assert!(
                incompatible
                    .validate()
                    .unwrap_err()
                    .to_string()
                    .contains("texture usage incompatible")
            );
        }
    }
}

#[test]
fn clearcoat_neutral_wire_is_unchanged_and_disabled_values_roundtrip() {
    let mut mat = material(false);
    let old = AssetDocument::new(AssetData::Material(mat.clone()))
        .encode()
        .unwrap();
    assert_eq!(PbrClearcoat::default(), PbrClearcoat::NEUTRAL);
    extensions(&mut mat).clearcoat = PbrClearcoat::default();
    assert_eq!(
        AssetDocument::new(AssetData::Material(mat.clone()))
            .encode()
            .unwrap(),
        old
    );
    let dormant = PbrClearcoat {
        weight: 0.,
        roughness: 0.123456789012345,
        ior: 0.,
        tint: [0.25, 0.5, 0.75],
    };
    extensions(&mut mat).clearcoat = dormant;
    assert!(!dormant.is_neutral());
    assert!(!dormant.is_enabled());
    assert!(!mat.requires_pbr_extensions());
    let encoded = AssetDocument::new(AssetData::Material(mat.clone()))
        .encode()
        .unwrap();
    assert!(String::from_utf8_lossy(&encoded).contains("clearcoat"));
    let decoded = AssetDocument::decode(&encoded).unwrap();
    let AssetData::Material(restored) = decoded.data else {
        panic!()
    };
    assert_eq!(restored, mat);
    assert_eq!(restored.textures, mat.textures);
    let enabled = PbrClearcoat {
        weight: 0.5,
        ..dormant
    };
    extensions(&mut mat).clearcoat = enabled;
    assert!(mat.requires_pbr_extensions());
    assert!(mat.validate().is_ok()); // author capability, never a renderer certificate
}
#[test]
fn clearcoat_strict_object_defaults_fields_and_ranges() {
    assert_eq!(
        serde_json::from_str::<PbrClearcoat>("{}").unwrap(),
        PbrClearcoat::NEUTRAL
    );
    let partial: PbrClearcoat = serde_json::from_str(r#"{"weight":0.5}"#).unwrap();
    assert_eq!(
        partial,
        PbrClearcoat {
            weight: 0.5,
            ..Default::default()
        }
    );
    for raw in [
        "null",
        "[]",
        "[0,0,1.5,[1,1,1]]",
        r#"{"future":1}"#,
        r#"{"weight":null}"#,
        r#"{"roughness":"x"}"#,
        r#"{"tint":[1,1]}"#,
        r#"{"weight":0,"weight":0.5}"#,
        r#"{"ior":1.5,"ior":2}"#,
    ] {
        assert!(serde_json::from_str::<PbrClearcoat>(raw).is_err(), "{raw}");
    }
    for field in ["weight", "roughness", "ior", "tint"] {
        let mut ext = serde_json::json!({"clearcoat":{}});
        ext["clearcoat"][field] = serde_json::Value::Null;
        assert!(serde_json::from_value::<PbrExtensions>(ext).is_err());
    }
    for coat in [
        PbrClearcoat {
            weight: -0.1,
            ..Default::default()
        },
        PbrClearcoat {
            weight: 1.1,
            ..Default::default()
        },
        PbrClearcoat {
            roughness: f64::NAN,
            ..Default::default()
        },
        PbrClearcoat {
            roughness: 1.01,
            ..Default::default()
        },
        PbrClearcoat {
            ior: 0.5,
            ..Default::default()
        },
        PbrClearcoat {
            ior: f64::INFINITY,
            ..Default::default()
        },
        PbrClearcoat {
            tint: [1., -0.1, 1.],
            ..Default::default()
        },
        PbrClearcoat {
            tint: [1., 1.1, 1.],
            ..Default::default()
        },
    ] {
        assert!(coat.validate().is_err());
    }
    for ior in [0., 1., 1.5, f64::MAX] {
        assert!(
            PbrClearcoat {
                ior,
                ..Default::default()
            }
            .validate()
            .is_ok()
        );
    }
    assert!(serde_json::from_str::<PbrExtensions>(r#"{"clearcoat":null}"#).is_err());
    assert!(serde_json::from_str::<PbrExtensions>(r#"{"clearcoat":{},"clearcoat":{}}"#).is_err());
}

#[test]
fn dormant_solid_and_volume_preserve_author_bytes_without_rendering_requirement() {
    for profile in [
        PbrTransmissionProfile::ThinSheet,
        PbrTransmissionProfile::Solid,
    ] {
        for factor in [0., -0.] {
            let mut mat = material(false);
            let extension = extensions(&mut mat);
            extension.transmission = PbrTransmission { profile, factor };
            extension.volume = PbrVolume {
                attenuation_color: [0.125, 0.5, 0.75],
                attenuation_distance: 0.123456789012345,
            };
            extension.clearcoat = PbrClearcoat {
                weight: 0.,
                roughness: 0.4,
                ior: 2.,
                tint: [0.2, 0.4, 0.6],
            };
            mat.validate().unwrap();
            let before = mat.clone();
            let encoded = AssetDocument::new(AssetData::Material(mat.clone()))
                .encode()
                .unwrap();
            assert!(
                !mat.requires_pbr_extensions(),
                "{profile:?} factor {factor}"
            );
            assert_eq!(
                mat, before,
                "render capability query never rewrites dormant author fields"
            );
            assert_eq!(
                AssetDocument::new(AssetData::Material(mat.clone()))
                    .encode()
                    .unwrap(),
                encoded
            );
            let AssetData::Material(restored) = AssetDocument::decode(&encoded).unwrap().data
            else {
                panic!()
            };
            assert_eq!(restored, before);
            if profile == PbrTransmissionProfile::Solid {
                assert_eq!(
                    extensions(&mut restored.clone())
                        .transmission
                        .factor
                        .to_bits(),
                    factor.to_bits()
                );
            }
            let wire = String::from_utf8_lossy(&encoded);
            assert!(wire.contains("volume"));
            if profile == PbrTransmissionProfile::Solid {
                assert!(wire.contains("solid"));
            }
        }
    }
}

#[test]
fn dormant_optics_do_not_hide_active_base_extensions_or_coat() {
    let dormant = PbrExtensions {
        transmission: PbrTransmission {
            profile: PbrTransmissionProfile::Solid,
            factor: 0.,
        },
        volume: PbrVolume {
            attenuation_color: [0.25, 0.5, 0.75],
            attenuation_distance: 3.,
        },
        ..Default::default()
    };
    assert!(!dormant.is_neutral());
    assert!(!dormant.requires_rendering_extensions());
    for active in [
        PbrExtensions { ior: 2., ..dormant },
        PbrExtensions {
            specular_weight: 0.,
            ..dormant
        },
        PbrExtensions {
            specular_color: [0.5; 3],
            ..dormant
        },
        PbrExtensions {
            clearcoat: PbrClearcoat {
                weight: 0.25,
                ..Default::default()
            },
            ..dormant
        },
        PbrExtensions {
            transmission: PbrTransmission {
                profile: PbrTransmissionProfile::Solid,
                factor: 1.,
            },
            ..dormant
        },
        PbrExtensions {
            transmission: PbrTransmission {
                profile: PbrTransmissionProfile::ThinSheet,
                factor: 0.5,
            },
            ..dormant
        },
    ] {
        active.validate().unwrap();
        let before = active;
        assert!(active.requires_rendering_extensions());
        assert_eq!(active, before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn anisotropy_strict_wire_defaults_ranges_and_disabled_rotation_roundtrip() {
    let original = material(true);
    let neutral = serde_json::to_value(&original.model).unwrap();
    for block in [
        serde_json::json!({}),
        serde_json::json!({"strength":0.}),
        serde_json::json!({"rotation":0.}),
        serde_json::json!({"strength":0.,"rotation":0.}),
    ] {
        let mut value = neutral.clone();
        value["value"]["extensions"] = serde_json::json!({"anisotropy":block});
        let parsed: MaterialModel = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, original.model);
        assert_eq!(serde_json::to_value(parsed).unwrap(), neutral);
    }
    for invalid in [
        r#"null"#,
        r#"false"#,
        r#"[0,0]"#,
        r#"{"strength":null}"#,
        r#"{"rotation":"1"}"#,
        r#"{"strength":0,"extra":1}"#,
        r#"{"strength":0,"strength":1}"#,
        r#"{"rotation":0,"rotation":1}"#,
    ] {
        assert!(
            serde_json::from_str::<PbrAnisotropy>(invalid).is_err(),
            "{invalid}"
        );
    }
    assert!(serde_json::from_str::<PbrExtensions>(r#"{"anisotropy":{},"anisotropy":{}}"#).is_err());
    for strength in [0., f64::MIN_POSITIVE, 0.123456789012345, 1.] {
        for rotation in [
            -std::f64::consts::PI,
            0.,
            0.123456789012345,
            std::f64::consts::PI,
        ] {
            let mut changed = original.clone();
            let value = PbrAnisotropy { strength, rotation };
            extensions(&mut changed).anisotropy = value;
            changed.validate().unwrap();
            let bytes = AssetDocument::new(AssetData::Material(changed.clone()))
                .encode()
                .unwrap();
            assert_eq!(
                AssetDocument::decode(&bytes).unwrap().data,
                AssetData::Material(changed.clone())
            );
            let imported = draft(&changed);
            assert_eq!(
                ResourceImportDraft::decode(&imported.encode().unwrap()).unwrap(),
                imported
            );
            assert_eq!(changed.textures, original.textures);
            assert_eq!(
                serde_json::to_value(extensions(&mut changed))
                    .unwrap()
                    .get("anisotropy")
                    .is_none(),
                value.is_neutral()
            );
            assert_eq!(
                extensions(&mut changed).requires_rendering_extensions(),
                strength != 0.
            );
        }
    }
    let mut external =
        serde_json::to_value(AssetDocument::new(AssetData::Material(original))).unwrap();
    for value in [
        PbrAnisotropy {
            strength: -f64::MIN_POSITIVE,
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: 1f64.next_up(),
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: f64::NAN,
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: f64::INFINITY,
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: -std::f64::consts::PI.next_up(),
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: std::f64::consts::PI.next_up(),
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: f64::NEG_INFINITY,
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: f64::NAN,
        },
    ] {
        assert!(value.validate().is_err());
        external["data"]["value"]["model"]["value"]["extensions"] =
            serde_json::json!({"anisotropy":value});
        assert!(AssetDocument::decode(&serde_json::to_vec(&external).unwrap()).is_err());
    }
}

#[test]
fn sheen_wire_defaults_dormant_roundtrip_and_strict_validation() {
    assert!(PbrExtensions::NEUTRAL.is_neutral());
    let neutral: PbrSheen = serde_json::from_str("{}").unwrap();
    assert_eq!(neutral, PbrSheen::NEUTRAL);
    for invalid in [
        "null",
        "[]",
        "[0,0.5,[1,1,1]]",
        r#"{"weight":null}"#,
        r#"{"roughness":null}"#,
        r#"{"tint":null}"#,
        r#"{"weight":0,"weight":1}"#,
        r#"{"unknown":0}"#,
    ] {
        assert!(
            serde_json::from_str::<PbrSheen>(invalid).is_err(),
            "{invalid}"
        );
    }
    let mut model = material(false);
    extensions(&mut model).sheen = PbrSheen {
        weight: 0.,
        roughness: 0.123456789012345,
        tint: [0.2, 0.4, 0.8],
    };
    assert!(!model.requires_pbr_extensions());
    let json = serde_json::to_value(&model).unwrap();
    let roundtrip: MaterialAsset = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(model, roundtrip);
    assert!(json.to_string().contains("sheen"));
    extensions(&mut model).sheen.weight = 0.7;
    assert!(model.requires_pbr_extensions());
    for bad in [
        PbrSheen {
            weight: -0.1,
            ..neutral
        },
        PbrSheen {
            roughness: 1.01,
            ..neutral
        },
        PbrSheen {
            tint: [f64::NAN, 1., 1.],
            ..neutral
        },
        PbrSheen {
            weight: f64::INFINITY,
            ..neutral
        },
    ] {
        assert!(bad.validate().is_err());
    }
}

#[test]
fn subsurface_strict_wire_roundtrip_dormant_and_native_import() {
    for bad in [
        "null",
        "[]",
        "[0,[1,1,1],1,0]",
        r#"{"weight":0,"weight":1}"#,
        r#"{"radius":null}"#,
        r#"{"unknown":1}"#,
    ] {
        assert!(serde_json::from_str::<PbrSubsurface>(bad).is_err(), "{bad}");
    }
    let mut m = material(false);
    let s = PbrSubsurface {
        weight: 0.,
        radius: [0.123456789012345, 0.2, 0.3],
        scale: 0.0123456789012345,
        anisotropy: -0.35,
    };
    extensions(&mut m).subsurface = s;
    assert!(!extensions(&mut m).requires_rendering_extensions());
    let bytes = AssetDocument::new(AssetData::Material(m.clone()))
        .encode()
        .unwrap();
    let AssetData::Material(decoded) = AssetDocument::decode(&bytes).unwrap().data else {
        panic!()
    };
    assert_eq!(decoded, m);
    let encoded = draft(&m).encode().unwrap();
    let decoded = ResourceImportDraft::decode(&encoded).unwrap();
    assert_eq!(decoded.encode().unwrap(), encoded);
    assert!(String::from_utf8(encoded).unwrap().contains("subsurface"));
    for invalid in [
        PbrSubsurface { weight: -0.1, ..s },
        PbrSubsurface {
            radius: [0., 1., 1.],
            ..s
        },
        PbrSubsurface {
            scale: f64::NAN,
            ..s
        },
        PbrSubsurface {
            anisotropy: 0.91,
            ..s
        },
    ] {
        assert!(invalid.validate().is_err());
    }
    extensions(&mut m).subsurface.weight = 0.5;
    assert!(extensions(&mut m).requires_rendering_extensions());
}

#[test]
fn fourteen_pbr_maps_roundtrip_and_reject_channel_or_excess_binding_mismatches() {
    let mut m = seven_maps();
    for (n, usage) in [
        (7, TextureUsage::Transmission),
        (8, TextureUsage::Clearcoat),
        (9, TextureUsage::ClearcoatRoughness),
        (10, TextureUsage::ClearcoatNormal),
        (11, TextureUsage::SheenColor),
        (12, TextureUsage::SheenRoughness),
        (13, TextureUsage::Anisotropy),
    ] {
        let (color_space, channels) = usage.expected_color_and_channels();
        let mut binding = m.textures[0].clone();
        binding.id = LocalId::new(format!("stable-slot-{n}")).unwrap();
        binding.texture = AssetRef {
            asset: SequenceIdGenerator::new(4_704_000 + n).generate(),
            revision: None,
        };
        binding.usage = usage;
        binding.color_space = color_space;
        binding.channels = channels;
        m.textures.push(binding);
    }
    assert_eq!(m.textures.len(), TextureUsage::MAX_PBR_BINDINGS);
    m.validate().unwrap();
    assert!(m.requires_pbr_extensions());
    let doc = AssetDocument::new(AssetData::Material(m.clone()));
    assert_eq!(doc.references().len(), 14);
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);

    let mut wrong_channel = m.clone();
    wrong_channel.textures[9].channels = TextureChannels::Red;
    assert!(wrong_channel.validate().is_err());

    let mut duplicate = m;
    let mut extra = duplicate.textures[0].clone();
    extra.id = LocalId::new("stable-slot-14").unwrap();
    duplicate.textures.push(extra);
    assert!(duplicate.validate().is_err());
}
