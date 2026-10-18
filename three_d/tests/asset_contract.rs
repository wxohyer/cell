#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use db::{AssetKind, BlobId, BlobReference};

const MODEL: &[u8] = include_bytes!("fixtures/model-v1.json");
const MATERIAL: &[u8] = include_bytes!("fixtures/material-v1.json");
const TEXTURE: &[u8] = include_bytes!("fixtures/texture-v1.json");
const GEOMETRY: &[u8] = include_bytes!("fixtures/triangle-v1.bin");
const PIXELS: &[u8] = include_bytes!("fixtures/pixels-v1.bin");
fn model() -> AssetDocument {
    AssetDocument::decode(MODEL).unwrap()
}
fn mesh(doc: &mut AssetDocument) -> &mut ModelAsset {
    let AssetData::Model(model) = &mut doc.data else {
        panic!()
    };
    model
}
fn texture(doc: &mut AssetDocument) -> &mut TextureAsset {
    let AssetData::Texture(texture) = &mut doc.data else {
        panic!()
    };
    texture
}
fn material(doc: &mut AssetDocument) -> &mut MaterialAsset {
    let AssetData::Material(material) = &mut doc.data else {
        panic!()
    };
    material
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn canonical_v1_fixtures_roundtrip_and_validate_real_blocks() {
    for (fixture, expected) in [
        (MODEL, AssetKind::Model),
        (MATERIAL, AssetKind::Material),
        (TEXTURE, AssetKind::Texture),
    ] {
        let doc = AssetDocument::decode(fixture).unwrap();
        assert_eq!(doc.kind(), expected);
        // Keep the historical compact fixture readable without changing its schema or identities.
        assert_eq!(
            serde_json::to_vec(&doc).unwrap(),
            fixture[..fixture.len() - 1]
        );
        let bytes = doc.encode().unwrap();
        assert!(bytes.starts_with(b"{\n  \"schema_id\": "));
        assert_eq!(bytes.last(), Some(&b'}'));
        assert_eq!(bytes, serde_json::to_vec_pretty(&doc).unwrap());
        let reopened = AssetDocument::decode(&bytes).unwrap();
        assert_eq!(reopened, doc);
        assert_eq!(reopened.encode().unwrap(), bytes);
    }
    model().validate_blob("geometry", GEOMETRY).unwrap();
    AssetDocument::decode(TEXTURE)
        .unwrap()
        .validate_blob("pixels", PIXELS)
        .unwrap();
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn resource_import_drafts_read_compact_and_emit_stable_pretty_json() {
    let AssetData::Model(model) = model().data else {
        unreachable!()
    };
    let AssetData::Texture(texture) = AssetDocument::decode(TEXTURE).unwrap().data else {
        unreachable!()
    };
    let drafts = [
        ResourceDraftData::Model(model),
        ResourceDraftData::Texture(texture),
        ResourceDraftData::Material(MaterialDraft {
            model: MaterialModel::Unlit { color: [1.; 4] },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: Vec::new(),
        }),
    ];
    for data in drafts {
        let draft = ResourceImportDraft::new(data);
        let compact = serde_json::to_vec(&draft).unwrap();
        let decoded = ResourceImportDraft::decode(&compact).unwrap();
        assert_eq!(decoded, draft);
        let bytes = decoded.encode().unwrap();
        assert!(bytes.starts_with(b"{\n  \"schema_id\": "));
        assert_eq!(bytes.last(), Some(&b'}'));
        assert_eq!(bytes, serde_json::to_vec_pretty(&draft).unwrap());
        let reopened = ResourceImportDraft::decode(&bytes).unwrap();
        assert_eq!(reopened, draft);
        assert_eq!(reopened.encode().unwrap(), bytes);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn validated_document_retains_manifest_digest_and_typed_content_checks() {
    let mut document = model();
    let checked = document.validated().unwrap();
    checked.validate_blob("geometry", GEOMETRY).unwrap();
    assert!(checked.validate_blob_manifest(&[]).is_err());
    assert!(checked.validate_blob("unknown", GEOMETRY).is_err());
    let mut changed = GEOMETRY.to_vec();
    changed[44..48].copy_from_slice(&3_u32.to_le_bytes());
    assert!(checked.validate_blob("geometry", &changed).is_err());
    mesh(&mut document).blocks[0].blob = BlobId::for_bytes(&changed);
    // A new immutable metadata proof cannot hide corrupt contents with a matching digest.
    assert!(matches!(
        document
            .validated()
            .unwrap()
            .validate_blob("geometry", &changed),
        Err(AssetError::Invalid("index out of range"))
    ));
    document.schema_version = 999;
    assert!(document.validated().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn indexed_blob_validation_checks_other_primitives_sharing_the_role() {
    let mut document = model();
    let mut second = mesh(&mut document).meshes[0].primitives[0].clone();
    second.id = LocalId::new("primitive:second").unwrap();
    // Bytes are valid for the requested first primitive, but violate the second use's bounds.
    second.bounds.max = [0.5, 0.5, 0.0];
    mesh(&mut document).meshes[0].primitives.push(second);
    document.validate().unwrap();
    assert!(matches!(
        document
            .validated()
            .unwrap()
            .validate_blob("geometry", GEOMETRY),
        Err(AssetError::Invalid("position outside bounds"))
    ));
    let AssetData::Model(model) = &document.data else {
        panic!()
    };
    let checked = model.validated().unwrap();
    assert!(matches!(
        checked.decode_primitive(&LocalId::new("primitive:surface").unwrap(), 48, |_| Some(
            GEOMETRY
        )),
        Err(AssetError::Invalid("position outside bounds"))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn model_nodes_can_be_hidden_by_zero_scale_without_relaxing_scene_author_transforms() {
    let mut document = model();
    mesh(&mut document).nodes[0].transform.scale = [0.; 3];
    document.validate().unwrap();
    assert!(
        cell_3d::document::SceneTransform {
            scale: [0.; 3],
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animation_descriptors_can_exceed_one_mib_but_other_assets_keep_their_limit() {
    use cell_3d::animation::{
        AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
    };
    let document = AssetDocument::new(AssetData::Animation(AnimationAsset {
        clip: AnimationClip {
            name: "Long TRS clip".into(),
            duration: 19_999.,
            tracks: vec![NodeAnimationTrack {
                node: LocalId::new("node/0").unwrap(),
                translation: Some(AnimationChannel {
                    interpolation: Interpolation::Linear,
                    components: 3,
                    times: (0..20_000).map(f64::from).collect(),
                    values: vec![0.; 60_000],
                    in_tangents: None,
                    out_tangents: None,
                }),
                rotation: None,
                scale: None,
            }],
        },
    }));
    let bytes = document.encode().unwrap();
    assert!(bytes.len() > MAX_DESCRIPTOR_BYTES);
    assert!(bytes.len() <= MAX_ANIMATION_DESCRIPTOR_BYTES);
    assert_eq!(AssetDocument::decode(&bytes).unwrap(), document);
    let AssetData::Animation(animation) = &document.data else {
        unreachable!()
    };
    let draft = ResourceImportDraft::new(ResourceDraftData::Animation(animation.clone()));
    let compact_draft = serde_json::to_vec(&draft).unwrap();
    let reopened_draft = ResourceImportDraft::decode(&compact_draft).unwrap();
    let draft_bytes = reopened_draft.encode().unwrap();
    assert_eq!(draft_bytes, serde_json::to_vec_pretty(&draft).unwrap());
    assert_eq!(ResourceImportDraft::decode(&draft_bytes).unwrap(), draft);
    assert_eq!(draft.encode().unwrap(), draft_bytes);

    // The encoded-byte ceiling also counts indentation. Current-baseline compact inputs remain readable,
    // while a larger pretty document must fail before publication rather than exceed its budget.
    let mut larger = document.clone();
    let AssetData::Animation(animation) = &mut larger.data else {
        unreachable!()
    };
    animation.clip.duration = 59_999.;
    let translation = animation.clip.tracks[0].translation.as_mut().unwrap();
    translation.times = (0..60_000).map(f64::from).collect();
    translation.values = vec![0.; 180_000];
    let larger_draft = ResourceImportDraft::new(ResourceDraftData::Animation(animation.clone()));
    let compact = serde_json::to_vec(&larger).unwrap();
    assert!(compact.len() <= MAX_ANIMATION_DESCRIPTOR_BYTES);
    assert!(serde_json::to_vec_pretty(&larger).unwrap().len() > MAX_ANIMATION_DESCRIPTOR_BYTES);
    assert_eq!(AssetDocument::decode(&compact).unwrap(), larger);
    assert!(matches!(larger.encode(), Err(AssetError::Budget)));
    let compact = serde_json::to_vec(&larger_draft).unwrap();
    assert_eq!(ResourceImportDraft::decode(&compact).unwrap(), larger_draft);
    assert!(matches!(larger_draft.encode(), Err(AssetError::Budget)));
    let mut oversized_model = MODEL.to_vec();
    oversized_model.extend(vec![b' '; MAX_DESCRIPTOR_BYTES]);
    assert!(matches!(
        AssetDocument::decode(&oversized_model),
        Err(AssetError::Budget)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unknown_semantics_are_rejected_at_every_nested_boundary() {
    let original: serde_json::Value = serde_json::from_slice(MODEL).unwrap();
    for pointer in [
        "",
        "/data",
        "/data/value",
        "/data/value/blocks/0",
        "/data/value/nodes/0/transform",
        "/data/value/meshes/0/primitives/0/positions/chunks/0",
    ] {
        let mut value = original.clone();
        value
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("future_required".into(), true.into());
        assert!(
            AssetDocument::decode(&serde_json::to_vec(&value).unwrap()).is_err(),
            "{pointer}"
        );
    }
    let mut value = original;
    value["schema_version"] = 2.into();
    assert!(matches!(
        AssetDocument::decode(&serde_json::to_vec(&value).unwrap()),
        Err(AssetError::Unsupported)
    ));
    assert!(AssetDocument::decode(&vec![b' '; MAX_DESCRIPTOR_BYTES + 1]).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stable_identity_survives_reordering_and_rejects_missing_or_reused_ids() {
    let mut doc = model();
    let m = mesh(&mut doc);
    let mut child = m.nodes[0].clone();
    child.id = LocalId::new("node:instance").unwrap();
    child.parent = Some(m.nodes[0].id.clone());
    m.nodes.push(child);
    m.nodes.reverse();
    doc.validate().unwrap();
    let mut broken = doc.clone();
    mesh(&mut broken).nodes[1].parent = Some(LocalId::new("node:instance").unwrap());
    assert!(broken.validate().is_err());
    let mut broken = doc.clone();
    mesh(&mut broken).meshes.clear();
    assert!(broken.validate().is_err());
    let mut broken = doc;
    mesh(&mut broken).nodes[0].id = LocalId::new("slot:surface").unwrap();
    assert!(broken.validate().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_layout_rejects_overflow_alignment_and_bad_indices() {
    for alteration in 0..5 {
        let mut doc = model();
        let p = &mut mesh(&mut doc).meshes[0].primitives[0];
        match alteration {
            0 => p.positions.chunks[0].offset = u64::MAX,
            1 => p.positions.count = u64::MAX,
            2 => p.positions.stride = 16,
            3 => p.indices.count = 2,
            _ => p.positions.chunks[0].offset = 1,
        }
        assert!(doc.validate().is_err());
    }
    let mut data = GEOMETRY.to_vec();
    data[44..48].copy_from_slice(&3u32.to_le_bytes());
    let mut doc = model();
    mesh(&mut doc).blocks[0].blob = BlobId::for_bytes(&data);
    // The block digest is valid: semantic index checking must still fail.
    assert!(doc.validate_blob("geometry", &data).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn all_spans_on_shared_role_are_validated_without_loading_a_whole_mesh() {
    let mut doc = model();
    let p = &mut mesh(&mut doc).meshes[0].primitives[0];
    p.positions.chunks = vec![
        BlobSpan {
            role: "geometry".into(),
            offset: 0,
            len: 12,
        },
        BlobSpan {
            role: "geometry".into(),
            offset: 12,
            len: 24,
        },
    ];
    doc.validate_blob("geometry", GEOMETRY).unwrap();
    let mut data = GEOMETRY.to_vec();
    data[24..28].copy_from_slice(&f32::NAN.to_le_bytes());
    mesh(&mut doc).blocks[0].blob = BlobId::for_bytes(&data);
    assert!(doc.validate_blob("geometry", &data).is_err());
    assert!(
        doc.validated()
            .unwrap()
            .validate_blob("geometry", &data)
            .is_err()
    );
    data[24..28].copy_from_slice(&2f32.to_le_bytes());
    mesh(&mut doc).blocks[0].blob = BlobId::for_bytes(&data);
    assert!(doc.validate_blob("geometry", &data).is_err());
    assert!(
        doc.validated()
            .unwrap()
            .validate_blob("geometry", &data)
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn manifest_requires_exact_roles_lengths_and_digests() {
    let doc = model();
    let block = &doc.blobs()[0];
    let good = BlobReference {
        role: block.role.clone(),
        blob: block.blob,
        len: block.len,
    };
    doc.validate_blob_manifest(std::slice::from_ref(&good))
        .unwrap();
    assert!(doc.validate_blob_manifest(&[]).is_err());
    assert!(
        doc.validate_blob_manifest(&[good.clone(), good.clone()])
            .is_err()
    );
    let mut bad = good;
    bad.len += 4;
    assert!(doc.validate_blob_manifest(&[bad]).is_err());
    assert!(doc.validate_blob("unknown", GEOMETRY).is_err());
    let mut changed = GEOMETRY.to_vec();
    changed[0] ^= 1;
    assert!(doc.validate_blob("geometry", &changed).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_mip_coverage_dimensions_and_budget_are_checked() {
    for change in 0..4 {
        let mut doc = AssetDocument::decode(TEXTURE).unwrap();
        let t = texture(&mut doc);
        match change {
            0 => t.mips[0].width = 0,
            1 => t.mips[0].chunks[0].len = 12,
            2 => t.mips.push(t.mips[0].clone()),
            _ => t.blocks[0].len = MAX_BLOB_BYTES + 1,
        }
        assert!(doc.validate().is_err());
    }
}

fn binding() -> TextureBinding {
    TextureBinding {
        id: LocalId::new("texture:normal").unwrap(),
        texture: AssetRef {
            asset: "asset:00000000-0000-0000-0000-000000000002"
                .parse()
                .unwrap(),
            revision: None,
        },
        usage: TextureUsage::Normal,
        color_space: ColorSpace::Linear,
        channels: TextureChannels::NormalRgbPositiveY,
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
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn material_usage_and_model_ranges_are_explicit() {
    let mut doc = AssetDocument::decode(MATERIAL).unwrap();
    material(&mut doc).textures.push(binding());
    doc.validate().unwrap();
    material(&mut doc).textures[0].color_space = ColorSpace::Srgb;
    assert!(doc.validate().is_err());
    material(&mut doc).textures[0].color_space = ColorSpace::Linear;
    material(&mut doc).alpha = AlphaMode::Mask { cutoff: f64::NAN };
    assert!(doc.validate().is_err());
    material(&mut doc).alpha = AlphaMode::Opaque;
    material(&mut doc).model = MaterialModel::MatCap { tint: [1.; 4] };
    assert!(doc.validate().is_err());
    material(&mut doc).textures[0].usage = TextureUsage::MatCap;
    material(&mut doc).textures[0].channels = TextureChannels::Rgb;
    material(&mut doc).textures[0].color_space = ColorSpace::Srgb;
    doc.validate().unwrap();
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_bindings_remap_only_known_assets_and_preserve_external_pins() {
    let mut doc = model();
    let reference = binding().texture;
    doc.bind("slot:surface", reference).unwrap();
    assert_eq!(doc.references(), vec![(reference, AssetKind::Material)]);
    assert!(doc.bind("0", reference).is_err());
    let destination = "asset:00000000-0000-0000-0000-000000000003"
        .parse()
        .unwrap();
    let map = std::collections::BTreeMap::from([(reference.asset, destination)]);
    doc.remap_assets(&map).unwrap();
    assert_eq!(doc.references()[0].0.asset, destination);
    let pinned = AssetRef {
        revision: Some(
            "revision:00000000-0000-0000-0000-000000000004"
                .parse()
                .unwrap(),
        ),
        ..reference
    };
    doc.bind("slot:surface", pinned).unwrap();
    assert!(doc.remap_assets(&map).is_err());
    doc.remap_assets(&Default::default()).unwrap();
    assert_eq!(doc.references()[0].0, pinned);
}

#[test]
fn all_current_asset_envelopes_and_import_drafts_require_explicit_schema_identity() {
    for bytes in [MODEL, MATERIAL, TEXTURE] {
        let original: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        {
            let field = "schema_id";
            let mut missing = original.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(AssetDocument::decode(&serde_json::to_vec(&missing).unwrap()).is_err());
            let mut wrong = original.clone();
            wrong[field] = "old".into();
            assert!(AssetDocument::decode(&serde_json::to_vec(&wrong).unwrap()).is_err());
        }
        assert_eq!(AssetDocument::decode(bytes).unwrap().schema_version, 1);
    }
    let AssetData::Model(model) = model().data else {
        unreachable!()
    };
    let draft = ResourceImportDraft::new(ResourceDraftData::Model(model));
    let original = serde_json::to_value(&draft).unwrap();
    for version in [0, 2, 3, 4, 99] {
        let mut invalid = original.clone();
        invalid["schema_version"] = version.into();
        assert!(ResourceImportDraft::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    let mut old = original;
    old.as_object_mut().unwrap().remove("schema_id");
    assert!(ResourceImportDraft::decode(&serde_json::to_vec(&old).unwrap()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn runtime_reference_freezing_preserves_author_bytes_and_historical_pins() {
    use cell_3d::projection::ResourceVersion;
    let mut author = model();
    let floating = AssetRef {
        revision: None,
        ..binding().texture
    };
    author.bind("slot:surface", floating).unwrap();
    let before = author.clone();
    let selected = ResourceVersion {
        asset: floating.asset,
        revision: "revision:00000000-0000-0000-0000-000000000007"
            .parse()
            .unwrap(),
    };
    let versions = std::collections::BTreeMap::from([(floating.asset, selected)]);
    let frozen = author.freeze_runtime_references(&versions).unwrap();
    assert_eq!(author, before);
    assert_eq!(
        frozen.references()[0].0,
        AssetRef {
            asset: floating.asset,
            revision: Some(selected.revision)
        }
    );
    assert!(
        author
            .freeze_runtime_references(&Default::default())
            .is_err()
    );
    assert_eq!(author, before);
    let historical = AssetRef {
        asset: floating.asset,
        revision: Some(
            "revision:00000000-0000-0000-0000-000000000006"
                .parse()
                .unwrap(),
        ),
    };
    author.bind("slot:surface", historical).unwrap();
    let frozen = author.freeze_runtime_references(&versions).unwrap();
    assert_eq!(frozen.references()[0].0, historical);
    assert_eq!(author.references()[0].0, historical);
}
