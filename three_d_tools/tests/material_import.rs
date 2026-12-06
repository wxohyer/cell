#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use cell_3d_tools::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::{AssetId, BlobId};
use image::ImageEncoder;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
struct Resolver {
    files: BTreeMap<String, Arc<[u8]>>,
}
impl SourceResolver for Resolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            self.files
                .get(&request.path)
                .cloned()
                .ok_or_else(|| ImportError::Resolver(request.path.clone()))
        })
    }
}
#[derive(Default)]
struct Sink {
    blobs: BTreeMap<BlobId, Vec<u8>>,
    max_chunk: usize,
}
impl BlobSink for Sink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let id = BlobId::for_bytes(bytes);
            self.max_chunk = self.max_chunk.max(bytes.len());
            self.blobs.insert(id, bytes.to_vec());
            Ok(id)
        })
    }
}
fn fixture() -> (Value, Resolver) {
    let mut bin = Vec::new();
    for value in [0f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    for value in [0u16, 0, 65535, 0, 0, 65535] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    bin.extend_from_slice(&[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]);
    for value in [0u16, 1, 2] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[128, 64, 32, 127], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let raw = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "buffers":[{"uri":"mesh.bin","byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12},{"buffer":0,"byteOffset":48,"byteLength":12},{"buffer":0,"byteOffset":60,"byteLength":6}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5123,"normalized":true,"count":3,"type":"VEC2"},
            {"bufferView":2,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"},
            {"bufferView":3,"componentType":5123,"count":3,"type":"SCALAR"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1,"TEXCOORD_1":1,"COLOR_0":2},"indices":3,"material":0}]}],
        "images":[{"uri":"pixel.png","name":"Pixel"}],
        "samplers":[{"wrapS":33071,"wrapT":33648,"minFilter":9986,"magFilter":9728},{"wrapS":10497,"wrapT":10497,"minFilter":9729,"magFilter":9729}],
        "textures":[{"source":0,"sampler":0},{"source":0,"sampler":1}],
        "extensionsUsed":["KHR_texture_transform"],
        "materials":[{"name":"Paint","pbrMetallicRoughness":{"baseColorFactor":[0.123456789012345,0.5,1,0.75],"metallicFactor":0.6,"roughnessFactor":0.3,
            "baseColorTexture":{"index":0,"extensions":{"KHR_texture_transform":{"offset":[0.123456789012345,0.2],"scale":[2,3],"rotation":0.3,"texCoord":1}}},
            "metallicRoughnessTexture":{"index":1}},"normalTexture":{"index":1,"scale":0.75,"extensions":{"KHR_texture_transform":{"offset":[0.25,0.5],"texCoord":1}}},
            "occlusionTexture":{"index":1,"strength":0.4},"emissiveTexture":{"index":1},"emissiveFactor":[0.1,0.2,0.3],"alphaMode":"MASK","alphaCutoff":0.25,"doubleSided":true}]});
    (
        raw,
        Resolver {
            files: BTreeMap::from([
                ("mesh.bin".into(), Arc::from(bin)),
                ("pixel.png".into(), Arc::from(png)),
            ]),
        },
    )
}
fn import(
    raw: &Value,
    resolver: &mut Resolver,
    limits: ImportLimits,
) -> (ImportResult<ImportDraft>, Sink) {
    let bytes = serde_json::to_vec(raw).unwrap();
    let mut sink = Sink::default();
    let mut options = ImportOptions::new("material-tests", "model.gltf");
    options.limits = limits;
    let result = pollster::block_on(import_static_gltf(
        &bytes,
        &options,
        resolver,
        &mut sink,
        &mut SequenceIdGenerator::new(3100),
        &ImportControl::default(),
    ));
    (result, sink)
}
fn stream_bytes(stream: &TypedStream, blocks: &[DataBlock], sink: &Sink) -> Vec<u8> {
    stream
        .chunks
        .iter()
        .flat_map(|chunk| {
            let block = blocks
                .iter()
                .find(|block| block.role == chunk.role)
                .unwrap();
            sink.blobs[&block.blob][chunk.offset as usize..(chunk.offset + chunk.len) as usize]
                .to_vec()
        })
        .collect()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pbr_texture_semantics_precision_sampler_uv_and_pixels_survive() {
    let (raw, mut resolver) = fixture();
    let (result, sink) = import(
        &raw,
        &mut resolver,
        ImportLimits {
            block_bytes: 32,
            ..Default::default()
        },
    );
    let draft = result.unwrap();
    assert_eq!(draft.assets.len(), 3);
    assert!(sink.max_chunk <= 32);
    let material_asset = draft
        .assets
        .iter()
        .find(|asset| matches!(asset.document.data, ResourceDraftData::Material(_)))
        .unwrap();
    let ResourceDraftData::Material(material) = &material_asset.document.data else {
        unreachable!()
    };
    let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        normal_scale,
        occlusion_strength,
        ..
    } = material.model
    else {
        unreachable!()
    };
    assert_eq!(base_color[0], 0.123456789012345);
    assert_eq!(
        (metallic, roughness, normal_scale, occlusion_strength),
        (0.6, 0.3, 0.75, 0.4)
    );
    assert!(material.double_sided);
    assert_eq!(material.alpha, AlphaMode::Mask { cutoff: 0.25 });
    assert_eq!(material.textures.len(), 5);
    assert_eq!(
        material_asset
            .bindings
            .values()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1
    );
    let base = &material.textures[0];
    assert_eq!(base.usage, TextureUsage::BaseColor);
    assert_eq!(base.color_space, ColorSpace::Srgb);
    assert_eq!(base.channels, TextureChannels::Rgba);
    assert_eq!(base.uv_set, 1);
    assert_eq!(base.transform.offset, [0.123456789012345, 0.2]);
    assert_eq!(base.transform.scale, [2., 3.]);
    assert_eq!(base.transform.rotation, 0.3);
    assert_eq!(
        base.sampler,
        Sampler {
            wrap_u: WrapMode::ClampToEdge,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: Some(FilterMode::Linear)
        }
    );
    let normal = material
        .textures
        .iter()
        .find(|binding| binding.usage == TextureUsage::Normal)
        .unwrap();
    assert_eq!(normal.uv_set, 1);
    assert_eq!(normal.transform.offset, [0.25, 0.5]);
    assert_eq!(normal.channels, TextureChannels::NormalRgbPositiveY);
    assert_eq!(
        normal.sampler,
        Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        }
    );
    let texture = draft
        .assets
        .iter()
        .find_map(|asset| {
            if let ResourceDraftData::Texture(texture) = &asset.document.data {
                Some(texture)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(texture.origin, PixelOrigin::TopLeft);
    assert_eq!((texture.mips[0].width, texture.mips[0].height), (1, 1));
    assert_eq!(sink.blobs[&texture.blocks[0].blob], [128, 64, 32, 127]);
    let model = draft
        .assets
        .iter()
        .find_map(|asset| {
            if let ResourceDraftData::Model(model) = &asset.document.data {
                Some(model)
            } else {
                None
            }
        })
        .unwrap();
    let primitive = &model.meshes[0].primitives[0];
    let colors = stream_bytes(primitive.colors.as_ref().unwrap(), &model.blocks, &sink);
    let colors: Vec<_> = colors
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| f32::from_le_bytes(*v))
        .collect();
    assert_eq!(colors, vec![1., 0., 0., 1., 0., 1., 0., 1., 0., 0., 1., 1.]);
    let uv = stream_bytes(&primitive.texcoords[0], &model.blocks, &sink);
    let uv: Vec<_> = uv
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| f32::from_le_bytes(*v))
        .collect();
    assert_eq!(uv, vec![0., 0., 1., 0., 0., 1.]);
    let mut ids = SequenceIdGenerator::new(99000);
    let targets: BTreeMap<_, _> = draft
        .assets
        .iter()
        .map(|asset| {
            (
                asset.key.clone(),
                AssetRef {
                    asset: ids.generate::<AssetId>(),
                    revision: None,
                },
            )
        })
        .collect();
    for asset in &draft.assets {
        let bindings = asset
            .bindings
            .iter()
            .map(|(slot, key)| (slot.clone(), targets[key]))
            .collect();
        let document = asset.document.resolve(&bindings).unwrap();
        for block in document.blobs() {
            document
                .validate_blob(&block.role, &sink.blobs[&block.blob])
                .unwrap();
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unlit_uses_base_color_and_ignores_lighting_inputs_per_gltf_semantics() {
    let (mut raw, mut resolver) = fixture();
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_unlit"));
    raw["materials"][0]["extensions"] = json!({"KHR_materials_unlit":{}});
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let material = draft
        .assets
        .iter()
        .find_map(|asset| {
            if let ResourceDraftData::Material(material) = &asset.document.data {
                Some(material)
            } else {
                None
            }
        })
        .unwrap();
    assert!(matches!(material.model, MaterialModel::Unlit { .. }));
    assert_eq!(material.textures.len(), 1);
    assert_eq!(material.textures[0].usage, TextureUsage::BaseColor);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn absent_uv_set_is_rejected_before_any_output() {
    let (mut raw, mut resolver) = fixture();
    raw["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_1");
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Invalid(_))));
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn mismatched_mime_and_high_precision_image_are_rejected() {
    let (mut raw, mut resolver) = fixture();
    raw["images"][0]["mimeType"] = json!("image/jpeg");
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Invalid(_))));
    assert!(sink.blobs.is_empty());
    raw["images"][0]["mimeType"] = json!("image/png");
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[0, 255, 0, 255, 0, 255, 0, 255],
            1,
            1,
            image::ExtendedColorType::Rgba16,
        )
        .unwrap();
    resolver.files.insert("pixel.png".into(), Arc::from(png));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Unsupported(_))));
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pixel_budget_is_checked_before_decode_output() {
    let (raw, mut resolver) = fixture();
    let (result, sink) = import(
        &raw,
        &mut resolver,
        ImportLimits {
            max_image_pixels: 0,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(ImportError::Budget("image pixels"))));
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn optional_extension_loss_is_explicit_and_required_extension_fails() {
    let (mut raw, mut resolver) = fixture();
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_iridescence"));
    raw["materials"][0]["extensions"] =
        json!({"KHR_materials_iridescence":{"iridescenceFactor":1}});
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    assert!(draft.outcomes.iter().any(|outcome| {
        outcome.fidelity == cell_3d::provenance::ImportFidelity::Approximate
            && outcome
                .losses
                .iter()
                .any(|loss| loss.feature == "KHR_materials_iridescence")
    }));
    raw["extensionsRequired"] = json!(["KHR_materials_iridescence"]);
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Unsupported(_))));
    assert!(sink.blobs.is_empty());
}

#[test]
fn gltf_transmission_volume_clearcoat_and_anisotropy_map_to_cell_pbr_extensions() {
    use cell_3d::asset::{PbrAnisotropy, PbrTransmissionProfile, PbrVolume};
    use cell_3d::provenance::ImportFidelity;

    // 1. Thin-walled transmission (no volume thickness) -> ThinSheet, Exact.
    let (mut raw, mut resolver) = fixture();
    raw["extensionsUsed"].as_array_mut().unwrap().extend([
        json!("KHR_materials_transmission"),
        json!("KHR_materials_clearcoat"),
        json!("KHR_materials_anisotropy"),
    ]);
    raw["extensionsRequired"] = json!([
        "KHR_materials_transmission",
        "KHR_materials_clearcoat",
        "KHR_materials_anisotropy"
    ]);
    raw["materials"][0]["extensions"] = json!({
        "KHR_materials_transmission": {
            "transmissionFactor": 0.85,
            "transmissionTexture": { "index": 0 }
        },
        "KHR_materials_clearcoat": {
            "clearcoatFactor": 0.9,
            "clearcoatRoughnessFactor": 0.15,
            "clearcoatTexture": { "index": 0 },
            "clearcoatRoughnessTexture": { "index": 0 },
            "clearcoatNormalTexture": { "index": 0 }
        },
        "KHR_materials_anisotropy": {
            "anisotropyStrength": 0.75,
            "anisotropyRotation": 4.0,
            "anisotropyTexture": { "index": 0 }
        }
    });
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let asset = imported_material(&draft);
    let ResourceDraftData::Material(material) = &asset.document.data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = material.model else {
        panic!()
    };
    assert_eq!(
        extensions.transmission,
        PbrTransmission {
            profile: PbrTransmissionProfile::ThinSheet,
            factor: 0.85,
        }
    );
    assert_eq!(
        extensions.clearcoat,
        PbrClearcoat {
            weight: 0.9,
            roughness: 0.15,
            ior: 1.5,
            tint: [1., 1., 1.],
        }
    );
    assert_eq!(extensions.anisotropy.strength, 0.75);
    assert!(
        (extensions.anisotropy.rotation - (4.0 - std::f64::consts::TAU)).abs() < 1e-12,
        "wrapped rotation: {}",
        extensions.anisotropy.rotation
    );
    assert!(
        PbrAnisotropy {
            strength: extensions.anisotropy.strength,
            rotation: extensions.anisotropy.rotation,
        }
        .validate()
        .is_ok()
    );
    for expected_usage in [
        TextureUsage::Transmission,
        TextureUsage::Clearcoat,
        TextureUsage::ClearcoatRoughness,
        TextureUsage::ClearcoatNormal,
        TextureUsage::Anisotropy,
    ] {
        let b = material
            .textures
            .iter()
            .find(|t| t.usage == expected_usage)
            .unwrap();
        assert_eq!(
            (b.color_space, b.channels),
            expected_usage.expected_color_and_channels()
        );
    }
    assert!(draft.outcomes.iter().any(|o| {
        o.target
            .as_ref()
            .is_some_and(|t| t.key == asset.key && t.local_id.is_none())
            && o.fidelity == ImportFidelity::Exact
    }));

    // 2. Positive volume thickness + transmission -> Solid profile + Beer-Lambert volume;
    //    thicknessTexture reports explicit Approximate loss without rejecting required volume.
    let (mut raw, mut resolver) = fixture();
    raw["extensionsUsed"].as_array_mut().unwrap().extend([
        json!("KHR_materials_transmission"),
        json!("KHR_materials_volume"),
    ]);
    raw["extensionsRequired"] = json!(["KHR_materials_transmission", "KHR_materials_volume"]);
    raw["materials"][0]["extensions"] = json!({
        "KHR_materials_transmission": { "transmissionFactor": 1.0 },
        "KHR_materials_volume": {
            "thicknessFactor": 0.5,
            "thicknessTexture": { "index": 0 },
            "attenuationDistance": 2.5,
            "attenuationColor": [0.25, 0.5, 0.75]
        }
    });
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let ResourceDraftData::Material(material) = &imported_material(&draft).document.data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = material.model else {
        panic!()
    };
    assert_eq!(
        extensions.transmission,
        PbrTransmission {
            profile: PbrTransmissionProfile::Solid,
            factor: 1.0,
        }
    );
    assert_eq!(
        extensions.volume,
        PbrVolume {
            attenuation_color: [0.25, 0.5, 0.75],
            attenuation_distance: 2.5,
        }
    );
    assert!(
        draft
            .outcomes
            .iter()
            .any(|o| o.fidelity == ImportFidelity::Approximate
                && o.losses.iter().any(|l| l.feature == "KHR_materials_volume"))
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn jpeg_remains_rgba8_and_hdr_codec_features_do_not_expand_gltf_texture_policy() {
    let (mut raw, mut resolver) = fixture();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
        .write_image(&[128, 64, 32], 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    let expected = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
        .unwrap()
        .into_rgba8()
        .into_raw();
    raw["images"][0]["uri"] = json!("pixel.jpg");
    raw["images"][0]["mimeType"] = json!("image/jpeg");
    resolver.files.insert("pixel.jpg".into(), Arc::from(jpeg));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    let result = result.unwrap();
    let texture = result
        .assets
        .iter()
        .find_map(|a| {
            if let ResourceDraftData::Texture(t) = &a.document.data {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(texture.format, PixelFormat::Rgba8Unorm);
    let pixels: Vec<_> = texture.mips[0]
        .chunks
        .iter()
        .flat_map(|span| {
            let block = texture.blocks.iter().find(|b| b.role == span.role).unwrap();
            sink.blobs[&block.blob][span.offset as usize..(span.offset + span.len) as usize]
                .to_vec()
        })
        .collect();
    assert_eq!(pixels, expected);
    assert_eq!(pixels[3], 255);

    let mut hdr = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut hdr)
        .encode(&[image::Rgb([2., 4., 8.])], 1, 1)
        .unwrap();
    raw["images"][0]["uri"] = json!("pixel.hdr");
    raw["images"][0].as_object_mut().unwrap().remove("mimeType");
    resolver.files.insert("pixel.hdr".into(), Arc::from(hdr));
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Unsupported(_))));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pbr_extension_neutral_import_identity_and_canonical_baseline() {
    for payload in [
        None,
        Some(json!({"KHR_materials_ior":{},"KHR_materials_specular":{}})),
        Some(
            json!({"KHR_materials_ior":{"ior":1.5},"KHR_materials_specular":{"specularFactor":1.,"specularColorFactor":[1.,1.,1.]}}),
        ),
    ] {
        let (mut raw, mut resolver) = fixture();
        if let Some(payload) = payload {
            declare_pbr(&mut raw);
            raw["materials"][0]["extensions"] = payload;
        }
        let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
        let draft = result.unwrap();
        let material = imported_material(&draft);
        assert_eq!(
            BlobId::for_bytes(&material.document.encode().unwrap()).hex(),
            "a8fbe43519ad219c9c5a11952f536fe4744bf23278d976c7680afabf4091add2"
        );
        assert_eq!(
            BlobId::for_bytes(&serde_json::to_vec(&draft.sidecar.entries).unwrap()).hex(),
            "4e7496563bfccd36ed8bb259f5ff0e56ee1c51047868b5bdc7edfb5c2282d0bc"
        );
        assert!(
            !draft
                .sidecar
                .entries
                .keys()
                .any(|key| key.contains("specular_"))
        );
    }
}
fn declare_pbr(raw: &mut Value) {
    let names = raw["extensionsUsed"].as_array_mut().unwrap();
    names.push(json!("KHR_materials_ior"));
    names.push(json!("KHR_materials_specular"));
    raw["extensionsRequired"] = json!(["KHR_materials_ior", "KHR_materials_specular"]);
}
fn imported_material(draft: &ImportDraft) -> &ImportedAsset {
    draft
        .assets
        .iter()
        .find(|asset| matches!(asset.document.data, ResourceDraftData::Material(_)))
        .unwrap()
}
fn specular_fixture() -> (Value, Resolver) {
    let (mut raw, resolver) = fixture();
    declare_pbr(&mut raw);
    raw["materials"][0]["extensions"] = json!({
    "KHR_materials_ior":{"ior":0.},
    "KHR_materials_specular":{
        "specularFactor":0.123456789012345,
        "specularColorFactor":[2.3,0.4,1e100],
        "specularTexture":{"index":0,"texCoord":0,"extensions":{"KHR_texture_transform":{"offset":[-0.25,0.125],"scale":[2.,3.],"rotation":0.123456789012345,"texCoord":1}}},
        "specularColorTexture":{"index":1,"texCoord":1,"extensions":{"KHR_texture_transform":{"offset":[0.5,-0.25],"scale":[-1.,0.75],"rotation":-0.5}}}
    }});
    (raw, resolver)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn required_pbr_extensions_map_exact_values_roles_uv_sampler_pixels_and_source_ids() {
    use cell_3d::provenance::ImportFidelity;
    let (raw, mut resolver) = specular_fixture();
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let asset = imported_material(&draft);
    let ResourceDraftData::Material(material) = &asset.document.data else {
        panic!()
    };
    assert!(
        matches!(material.model,MaterialModel::Pbr {extensions,..} if extensions==PbrExtensions {
        sheen: Default::default(),ior:0.,specular_weight:0.123456789012345,specular_color:[2.3,0.4,1e100],
                            transmission: Default::default(),
                         clearcoat: Default::default(),              volume: Default::default(),
                subsurface: Default::default(),
        anisotropy: Default::default(),
        })
    );
    assert_eq!(material.textures.len(), 7);
    let weight = &material.textures[5];
    let color = &material.textures[6];
    assert_eq!(
        (
            weight.usage,
            weight.color_space,
            weight.channels,
            weight.uv_set
        ),
        (
            TextureUsage::SpecularWeight,
            ColorSpace::Linear,
            TextureChannels::Alpha,
            1
        )
    );
    assert_eq!(
        (color.usage, color.color_space, color.channels, color.uv_set),
        (
            TextureUsage::SpecularColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
            1
        )
    );
    assert_eq!(
        weight.transform,
        TextureTransform {
            offset: [-0.25, 0.125],
            scale: [2., 3.],
            rotation: 0.123456789012345
        }
    );
    assert_eq!(
        color.transform,
        TextureTransform {
            offset: [0.5, -0.25],
            scale: [-1., 0.75],
            rotation: -0.5
        }
    );
    assert_eq!(weight.sampler, material.textures[0].sampler);
    assert_eq!(color.sampler, material.textures[1].sampler);
    assert_eq!(asset.bindings.len(), 7);
    assert_eq!(
        asset
            .bindings
            .values()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1
    );
    for (binding, role) in [(weight, "specular_weight"), (color, "specular_color")] {
        let identity = &draft.sidecar.entries[&format!("binding/0/{role}")];
        assert!(draft.mappings.iter().any(|m| &m.source.object == identity
            && m.target.key == asset.key
            && m.target.local_id.as_deref() == Some(binding.id.as_str())));
        assert!(draft.outcomes.iter().any(|o| &o.source.object == identity
            && o.fidelity == ImportFidelity::Exact
            && o.losses.is_empty()));
    }
    assert!(draft.outcomes.iter().any(|o| {
        o.target
            .as_ref()
            .is_some_and(|t| t.key == asset.key && t.local_id.is_none())
            && o.fidelity == ImportFidelity::Exact
            && o.losses.is_empty()
    }));
    let texture = draft
        .assets
        .iter()
        .find_map(|a| {
            if let ResourceDraftData::Texture(t) = &a.document.data {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(sink.blobs[&texture.blocks[0].blob], [128, 64, 32, 127]);
    let mut ids = SequenceIdGenerator::new(991000);
    let refs = asset
        .bindings
        .keys()
        .map(|id| {
            (
                id.clone(),
                AssetRef {
                    asset: ids.generate(),
                    revision: Some(ids.generate()),
                },
            )
        })
        .collect();
    let resolved = asset.document.resolve(&refs).unwrap();
    let AssetData::Material(resolved) = resolved.data else {
        panic!()
    };
    assert!(resolved.requires_pbr_extensions());
    assert_eq!(resolved.textures.len(), 7);
    let (_, mut resolver) = fixture();
    let mut options = ImportOptions::new("material-tests", "model.gltf");
    options.sidecar = Some(draft.sidecar.clone());
    let mut sink = Sink::default();
    let replay = pollster::block_on(import_static_gltf(
        &serde_json::to_vec(&raw).unwrap(),
        &options,
        &mut resolver,
        &mut sink,
        &mut SequenceIdGenerator::new(888000),
        &ImportControl::default(),
    ))
    .unwrap();
    assert_eq!(replay.sidecar, draft.sidecar);
    assert_eq!(
        imported_material(&replay).document.encode().unwrap(),
        asset.document.encode().unwrap()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn one_actual_specular_map_allocates_only_that_new_locator() {
    for (field, role) in [
        ("specularTexture", "specular_weight"),
        ("specularColorTexture", "specular_color"),
    ] {
        let (mut raw, mut resolver) = fixture();
        declare_pbr(&mut raw);
        raw["materials"][0]["extensions"] = json!({"KHR_materials_specular":{field:{"index":1}}});
        let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
        let draft = result.unwrap();
        let locators = draft
            .sidecar
            .entries
            .keys()
            .filter(|key| key.starts_with("binding/0/specular_"))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(locators, vec![format!("binding/0/{role}")]);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pbr_extension_null_wrong_ranges_shadow_uv_and_bad_indices_fail_before_output() {
    let cases = [
        ("/materials/0/extensions/KHR_materials_ior", Value::Null),
        ("/materials/0/extensions/KHR_materials_ior/ior", Value::Null),
        ("/materials/0/extensions/KHR_materials_ior/ior", json!(0.5)),
        (
            "/materials/0/extensions/KHR_materials_specular",
            json!(false),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularFactor",
            json!(1.1),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularFactor",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularColorFactor",
            json!([1., -0.1, 1.]),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularColorFactor",
            json!([1., 1.]),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/index",
            json!(99),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/index",
            json!(0.5),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/texCoord",
            json!(-1),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/texCoord",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/extensions/KHR_texture_transform",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/extensions/KHR_texture_transform/offset",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/extensions/KHR_texture_transform/rotation",
            json!("bad"),
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/extensions/KHR_texture_transform/texCoord",
            Value::Null,
        ),
        (
            "/materials/0/extensions/KHR_materials_specular/specularTexture/extensions/KHR_texture_transform/texCoord",
            json!(4),
        ),
    ];
    for (path, value) in cases {
        let (mut raw, mut resolver) = specular_fixture();
        *raw.pointer_mut(path).unwrap() = value;
        let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
        assert!(result.is_err(), "{path}");
        assert!(sink.blobs.is_empty(), "{path}");
    }
    let (mut raw, mut resolver) = specular_fixture();
    raw["materials"][0]["extensions"]["KHR_materials_ior"]["future"] = json!(1);
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Unsupported(_))));
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn delegated_required_extensions_do_not_hide_other_validation_or_unknown_required_errors() {
    for (path, value) in [
        ("/nodes/0/mesh", json!(99)),
        ("/textures/0/source", json!(99)),
        ("/samplers/0/wrapS", json!(12)),
    ] {
        let (mut raw, mut resolver) = specular_fixture();
        *raw.pointer_mut(path).unwrap() = value;
        let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
        assert!(
            matches!(result, Err(ImportError::Invalid(_))),
            "{path}: {result:?}"
        );
        assert!(sink.blobs.is_empty());
    }
    let (mut raw, mut resolver) = specular_fixture();
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_iridescence"));
    raw["extensionsRequired"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_iridescence"));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(
        matches!(result,Err(ImportError::Unsupported(message)) if message.contains("KHR_materials_iridescence"))
    );
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unsupported_optional_material_payloads_mark_material_approximate_and_known_only_stays_exact() {
    use cell_3d::provenance::ImportFidelity;
    for nested in [false, true] {
        let (mut raw, mut resolver) = specular_fixture();
        raw.as_object_mut().unwrap().remove("extensionsRequired");
        raw["extensionsUsed"]
            .as_array_mut()
            .unwrap()
            .push(json!("EXT_unrepresented"));
        if nested {
            raw["materials"][0]["extensions"]["KHR_materials_specular"]["specularTexture"]["extensions"]
                ["EXT_unrepresented"] = json!({"value":2});
        } else {
            raw["materials"][0]["extensions"]["EXT_unrepresented"] = json!({"value":2});
        }
        let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
        let draft = result.unwrap();
        let material = imported_material(&draft);
        assert!(draft.outcomes.iter().any(|o| {
            o.target
                .as_ref()
                .is_some_and(|t| t.key == material.key && t.local_id.is_none())
                && o.fidelity == ImportFidelity::Approximate
                && o.losses.iter().any(|l| l.feature == "EXT_unrepresented")
        }));
        if nested {
            let ResourceDraftData::Material(value) = &material.document.data else {
                panic!()
            };
            let binding = &value.textures[5];
            assert!(
                draft.outcomes.iter().any(|o| o
                    .target
                    .as_ref()
                    .is_some_and(|t| t.key == material.key
                        && t.local_id.as_deref() == Some(binding.id.as_str()))
                    && o.fidelity == ImportFidelity::Approximate
                    && o.losses.iter().any(|l| l.feature == "EXT_unrepresented"))
            );
        }
    }
    let (mut raw, mut resolver) = specular_fixture();
    raw.as_object_mut().unwrap().remove("extensionsRequired");
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let material = imported_material(&draft);
    assert!(draft.outcomes.iter().any(|o| {
        o.target
            .as_ref()
            .is_some_and(|t| t.key == material.key && t.local_id.is_none())
            && o.fidelity == ImportFidelity::Exact
    }));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pbr_payload_location_conflicts_nested_declarations_and_missing_uv_are_rejected() {
    for other in ["KHR_materials_unlit", "KHR_materials_pbrSpecularGlossiness"] {
        let (mut raw, mut resolver) = specular_fixture();
        raw["extensionsUsed"]
            .as_array_mut()
            .unwrap()
            .push(json!(other));
        raw["materials"][0]["extensions"][other] = json!({});
        let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
        assert!(result.is_err());
        assert!(sink.blobs.is_empty());
    }
    let (mut raw, mut resolver) = specular_fixture();
    raw["materials"][0]["extensions"]["KHR_materials_ior"]["extensions"] =
        json!({"KHR_texture_transform":{}});
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = specular_fixture();
    raw["extensions"] = json!({"KHR_materials_ior":{}});
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = specular_fixture();
    raw["materials"][0]["extensions"]["KHR_materials_specular"]["specularTexture"]["extensions"]
        ["EXT_undeclared"] = json!({});
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = specular_fixture();
    raw["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_1");
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn actual_specular_binding_locators_are_charged_to_the_source_identity_budget() {
    let (mut raw, mut resolver) = fixture();
    raw["materials"].as_array_mut().unwrap().push(json!({}));
    let (baseline, _) = import(&raw, &mut resolver, ImportLimits::default());
    let limit = baseline.unwrap().sidecar.entries.len() + 1;
    let (specular, _) = specular_fixture();
    raw["materials"][0]["extensions"] = specular["materials"][0]["extensions"].clone();
    declare_pbr(&mut raw);
    let (result, sink) = import(
        &raw,
        &mut resolver,
        ImportLimits {
            max_objects: limit,
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(ImportError::Budget("source identity objects"))
    ));
    assert!(sink.blobs.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn generic_pbr_extension_scalars_preserve_f64_shadow_values_without_f32_clamping() {
    for expected in [
        PbrExtensions {
            sheen: Default::default(),
            ior: f64::MAX,
            specular_weight: 1e-100,
            specular_color: [f64::MAX, 0., 2.],
            transmission: Default::default(),
            clearcoat: Default::default(),
            volume: Default::default(),
            anisotropy: Default::default(),
            subsurface: Default::default(),
        },
        PbrExtensions {
            sheen: Default::default(),
            ior: f64::from_bits(1.5f64.to_bits() + 1),
            specular_weight: 0.,
            specular_color: [0., 0., 0.],
            transmission: Default::default(),
            clearcoat: Default::default(),
            volume: Default::default(),
            anisotropy: Default::default(),
            subsurface: Default::default(),
        },
    ] {
        let (mut raw, mut resolver) = fixture();
        declare_pbr(&mut raw);
        raw["materials"][0]["extensions"] = json!({"KHR_materials_ior":{"ior":expected.ior},"KHR_materials_specular":{"specularFactor":expected.specular_weight,"specularColorFactor":expected.specular_color}});
        let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
        let draft = result.unwrap();
        let ResourceDraftData::Material(material) = &imported_material(&draft).document.data else {
            panic!()
        };
        assert!(
            matches!(material.model,MaterialModel::Pbr {extensions,..} if extensions==expected)
        );
        assert!(
            !draft
                .sidecar
                .entries
                .keys()
                .any(|key| key.starts_with("binding/0/specular_"))
        );
        assert!(
            String::from_utf8(imported_material(&draft).document.encode().unwrap())
                .unwrap()
                .contains("extensions")
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn required_and_textured_sheen_import_exact_factors_and_texture_bindings() {
    let (mut raw, mut resolver) = fixture();
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_sheen"));
    raw["extensionsRequired"] = json!(["KHR_materials_sheen"]);
    raw["materials"][0]["extensions"] = json!({"KHR_materials_sheen":{
        "sheenColorFactor":[0.2,0.4,0.8],
        "sheenRoughnessFactor":0.123456789012345,
        "sheenColorTexture":{"index":0},
        "sheenRoughnessTexture":{"index":0}
    }});
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let ResourceDraftData::Material(m) = &imported_material(&draft).document.data else {
        panic!()
    };
    assert!(matches!(m.model,MaterialModel::Pbr {extensions,..}
        if extensions.sheen==PbrSheen {weight:1.,roughness:0.123456789012345,tint:[0.2,0.4,0.8]}));
    assert!(
        m.textures
            .iter()
            .any(|t| t.usage == TextureUsage::SheenColor
                && t.color_space == ColorSpace::Srgb
                && t.channels == TextureChannels::Rgb)
    );
    assert!(
        m.textures
            .iter()
            .any(|t| t.usage == TextureUsage::SheenRoughness
                && t.color_space == ColorSpace::Linear
                && t.channels == TextureChannels::Alpha)
    );
}

fn emissive_strength_fixture(strength: Value, required: bool) -> (Value, Resolver) {
    let (mut raw, resolver) = fixture();
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_emissive_strength"));
    if required {
        raw["extensionsRequired"] = json!(["KHR_materials_emissive_strength"]);
    }
    raw["materials"][0]["extensions"] = json!({"KHR_materials_emissive_strength":strength});
    (raw, resolver)
}
fn imported_emission(draft: &ImportDraft) -> [f64; 3] {
    let ResourceDraftData::Material(m) = &imported_material(draft).document.data else {
        panic!()
    };
    let MaterialModel::Pbr { emissive, .. } = m.model else {
        panic!()
    };
    emissive
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn emissive_strength_required_exact_hdr_and_texture_identity_preserve_original_source() {
    for (factor, strength) in [
        ([1., 1., 1.], 523.258),
        ([1., 0.7142842914294251, 0.5142851214289271], 12048.2),
    ] {
        let (mut raw, mut resolver) =
            emissive_strength_fixture(json!({"emissiveStrength":strength}), true);
        raw["materials"][0]["emissiveFactor"] = json!(factor);
        let original = serde_json::to_vec(&raw).unwrap();
        let (result, _sink) = import(&raw, &mut resolver, ImportLimits::default());
        let draft = result.unwrap();
        assert_eq!(imported_emission(&draft), factor.map(|v| v * strength));
        let asset = imported_material(&draft);
        let ResourceDraftData::Material(m) = &asset.document.data else {
            panic!()
        };
        assert_eq!(m.textures.len(), 5);
        let emission = m
            .textures
            .iter()
            .find(|t| t.usage == TextureUsage::Emissive)
            .unwrap();
        assert_eq!(emission.color_space, ColorSpace::Srgb);
        assert_eq!(emission.channels, TextureChannels::Rgb);
        assert_eq!(emission.uv_set, 0);
        assert_eq!(asset.bindings.len(), 5);
        let identity = &draft.sidecar.entries["binding/0/emissive"];
        assert!(draft.mappings.iter().any(|m| &m.source.object == identity
            && m.target.key == asset.key
            && m.target.local_id.as_deref() == Some(emission.id.as_str())));
        assert!(draft.outcomes.iter().any(|o| {
            o.target
                .as_ref()
                .is_some_and(|t| t.key == asset.key && t.local_id.is_none())
                && o.fidelity == cell_3d::provenance::ImportFidelity::Exact
                && o.losses.is_empty()
        }));
        assert!(draft.files.iter().any(|f| {
            f.kind == SourceFileKind::Root
                && f.digest == BlobId::for_bytes(&original)
                && f.len == original.len() as u64
        }));
        assert_eq!(serde_json::to_vec(&raw).unwrap(), original);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn emissive_strength_defaults_zero_precision_and_existing_hdr_factor_path() {
    let (mut base, mut resolver) = fixture();
    base["materials"][0]["emissiveFactor"] = json!([4., -0., 0.123456789012345]);
    let (baseline, _) = import(&base, &mut resolver, ImportLimits::default());
    let baseline = imported_emission(&baseline.unwrap());
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({}), true);
    raw["materials"][0]["emissiveFactor"] = base["materials"][0]["emissiveFactor"].clone();
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let default = imported_emission(&result.unwrap());
    assert_eq!(default.map(f64::to_bits), baseline.map(f64::to_bits));
    assert_eq!(default[1].to_bits(), (-0f64).to_bits());
    for strength in [0., 1.0000000000000002, 1e100] {
        let (mut raw, mut resolver) =
            emissive_strength_fixture(json!({"emissiveStrength":strength}), false);
        raw["materials"][0]["emissiveFactor"] = json!([1e-12, 0.123456789012345, 1.]);
        let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
        assert_eq!(
            imported_emission(&result.unwrap()),
            [1e-12 * strength, 0.123456789012345 * strength, strength]
        );
    }
    let (mut raw, mut resolver) =
        emissive_strength_fixture(json!({"emissiveStrength":f64::MAX}), true);
    raw["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("emissiveFactor");
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    assert_eq!(imported_emission(&result.unwrap()), [0.; 3]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn emissive_strength_bad_payload_factor_product_and_unlit_reject_before_sink() {
    for payload in [
        json!(null),
        json!([]),
        json!({"emissiveStrength":null}),
        json!({"emissiveStrength":"2"}),
        json!({"emissiveStrength":true}),
        json!({"emissiveStrength":-1.}),
        json!({"future":1}),
        json!({"emissiveStrength":2.,"texture":{"index":0}}),
    ] {
        let (raw, mut resolver) = emissive_strength_fixture(payload, true);
        let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
        assert!(result.is_err());
        assert!(sink.blobs.is_empty());
    }
    for factor in [
        json!([-1., 1., 1.]),
        json!([1., 1.]),
        json!("color"),
        json!([f64::MAX, 1., 1.]),
    ] {
        let (mut raw, mut resolver) =
            emissive_strength_fixture(json!({"emissiveStrength":2.}), true);
        raw["materials"][0]["emissiveFactor"] = factor;
        let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
        assert!(result.is_err());
        assert!(sink.blobs.is_empty());
    }
    let (mut raw, mut resolver) =
        emissive_strength_fixture(json!({"emissiveStrength":1e-300}), true);
    raw["materials"][0]["emissiveFactor"] = json!([1e-300, 0., 0.]);
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(matches!(result, Err(ImportError::Invalid(message)) if message.contains("underflow")));
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({"emissiveStrength":1.}), true);
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_unlit"));
    raw["materials"][0]["extensions"]["KHR_materials_unlit"] = json!({});
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(
        matches!(result, Err(ImportError::Invalid(message)) if message.contains("incompatible with unlit"))
    );
    assert!(sink.blobs.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn emissive_strength_required_delegate_does_not_hide_location_or_other_validation() {
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({}), true);
    raw["nodes"][0]["extensions"] = raw["materials"][0]["extensions"].clone();
    raw["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("extensions");
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({}), true);
    raw["accessors"][0]["componentType"] = json!(9999);
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(result.is_err());
    assert!(sink.blobs.is_empty());
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({}), true);
    raw["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("EXT_unknown_required"));
    raw["extensionsRequired"]
        .as_array_mut()
        .unwrap()
        .push(json!("EXT_unknown_required"));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(
        matches!(result, Err(ImportError::Unsupported(message)) if message.contains("EXT_unknown_required"))
    );
    assert!(sink.blobs.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn emissive_strength_never_swallows_unsupported_extension_losses_or_required_failure() {
    let (mut raw, mut resolver) = emissive_strength_fixture(json!({"emissiveStrength":10.}), true);
    raw["extensionsUsed"].as_array_mut().unwrap().extend([
        json!("KHR_materials_iridescence"),
        json!("KHR_materials_dispersion"),
    ]);
    raw["materials"][0]["extensions"]["KHR_materials_iridescence"] =
        json!({"iridescenceFactor":1.});
    raw["materials"][0]["extensions"]["KHR_materials_dispersion"] = json!({"dispersion":0.1});
    let (result, _) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    assert_eq!(imported_emission(&draft), [1., 2., 3.]);
    for extension in ["KHR_materials_iridescence", "KHR_materials_dispersion"] {
        assert!(
            draft
                .outcomes
                .iter()
                .any(|o| o.losses.iter().any(|l| l.feature == extension))
        );
    }
    assert!(!draft.outcomes.iter().any(|o| {
        o.losses
            .iter()
            .any(|l| l.feature == "KHR_materials_emissive_strength")
    }));
    raw["extensionsRequired"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_iridescence"));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    assert!(
        matches!(result, Err(ImportError::Unsupported(message)) if message.contains("KHR_materials_iridescence"))
    );
    assert!(sink.blobs.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn large_png_texture_retains_compact_encoding_and_decodes_exact_rgba8_pixels() {
    let (raw, mut resolver) = fixture();
    let expected: Vec<u8> = (0..(32 * 32))
        .flat_map(|i| [(i & 255) as u8, ((i >> 2) & 255) as u8, 180, 255])
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&expected, 32, 32, image::ExtendedColorType::Rgba8)
        .unwrap();
    assert!(png.len() < expected.len() / 2);
    resolver.files.insert("pixel.png".into(), Arc::from(png));
    let (result, sink) = import(&raw, &mut resolver, ImportLimits::default());
    let draft = result.unwrap();
    let texture = draft
        .assets
        .iter()
        .find_map(|a| match &a.document.data {
            ResourceDraftData::Texture(t) => Some(t),
            _ => None,
        })
        .unwrap();
    assert_eq!(texture.encoding, TextureEncoding::Png);
    assert!(texture.blocks[0].len < expected.len() as u64 / 2);
    let verified = texture
        .decode_verified_mips(expected.len() as u64, |b| {
            sink.blobs.get(&b.blob).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(verified[0].width, 32);
    assert_eq!(verified[0].height, 32);
    assert_eq!(verified[0].rgba8_bytes().unwrap(), expected.as_slice());
}
