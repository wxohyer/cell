#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use db::BlobId;
use std::{cell::RefCell, collections::BTreeMap};

fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn append(bytes: &mut Vec<u8>, role: &str, values: impl IntoIterator<Item = u8>) -> BlobSpan {
    let offset = bytes.len() as u64;
    bytes.extend(values);
    BlobSpan {
        role: role.into(),
        offset,
        len: bytes.len() as u64 - offset,
    }
}
fn stream(format: ElementFormat, chunks: Vec<BlobSpan>) -> TypedStream {
    TypedStream {
        format,
        count: 3,
        stride: format.size() as u32,
        chunks,
    }
}
fn descriptors(blocks: &BTreeMap<String, Vec<u8>>) -> Vec<DataBlock> {
    blocks
        .iter()
        .map(|(role, bytes)| DataBlock {
            role: role.clone(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        })
        .collect()
}
fn model() -> (ModelAsset, BTreeMap<String, Vec<u8>>) {
    let mut a = vec![0xaa; 8];
    let mut b = vec![0xbb; 4];
    let positions = stream(
        ElementFormat::F32x3,
        vec![
            append(
                &mut a,
                "a",
                [1.25_f32, -2.5, 3.75]
                    .into_iter()
                    .flat_map(f32::to_le_bytes),
            ),
            append(
                &mut b,
                "b",
                [4_f32, 0., 1., -1., 2., 0.]
                    .into_iter()
                    .flat_map(f32::to_le_bytes),
            ),
        ],
    );
    let normals = stream(
        ElementFormat::F32x3,
        vec![append(
            &mut a,
            "a",
            [0_f32, 0., 1., 0., 1., 0., 1., 0., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        )],
    );
    let tangents = stream(
        ElementFormat::F32x4,
        vec![append(
            &mut b,
            "b",
            [1_f32, 0., 0., -1., 1., 0., 0., 1., 0., 1., 0., -1.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        )],
    );
    let uv0 = stream(
        ElementFormat::F32x2,
        vec![append(
            &mut a,
            "a",
            [0_f32, 0., 1., 0., 0., 1.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        )],
    );
    let uv1 = stream(
        ElementFormat::F32x2,
        vec![append(
            &mut b,
            "b",
            [0.25_f32, 0.5, 0.75, 1.25, -1., 2.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        )],
    );
    let colors = stream(
        ElementFormat::F32x4,
        vec![append(
            &mut a,
            "a",
            [0.25_f32, 0.5, 0.75, 1., 1., 0., 0., 0.5, 0., 1., 0., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        )],
    );
    let indices = stream(
        ElementFormat::U32,
        vec![
            append(&mut b, "b", 2_u32.to_le_bytes()),
            append(
                &mut b,
                "b",
                [0_u32, 1].into_iter().flat_map(u32::to_le_bytes),
            ),
        ],
    );
    let blocks = BTreeMap::from([("a".into(), a), ("b".into(), b)]);
    let model = ModelAsset {
        lighting: None,
        skinning: None,
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: descriptors(&blocks),
        nodes: vec![ModelNode {
            id: id("node"),
            name: "Split primitive".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("primitive"),
                positions,
                normals: Some(normals),
                tangents: Some(tangents),
                texcoords: vec![uv0, uv1],
                colors: Some(colors),
                indices,
                material_slot: None,
                joints: None,
                weights: None,
                bounds: Bounds {
                    min: [-2., -4., 0.],
                    max: [8., 8., 8.],
                },
            }],
        }],
        material_slots: vec![],
        thumbnail_view: Default::default(),
    };
    model.validate().unwrap();
    (model, blocks)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn primitive_decode_preserves_split_order_offsets_little_endian_and_all_attributes() {
    let (mut model, blocks) = model();
    // Descriptor order has no authority over stream order.
    model.blocks.reverse();
    let calls = RefCell::new(BTreeMap::<String, usize>::new());
    let decoded = model
        .decode_primitive(&id("primitive"), 228, |block| {
            *calls.borrow_mut().entry(block.role.clone()).or_default() += 1;
            blocks.get(&block.role).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(
        calls.into_inner(),
        BTreeMap::from([("a".into(), 1), ("b".into(), 1)])
    );
    assert_eq!(
        decoded.positions,
        [[1.25, -2.5, 3.75], [4., 0., 1.], [-1., 2., 0.]]
    );
    assert_eq!(
        decoded.normals.unwrap(),
        [[0., 0., 1.], [0., 1., 0.], [1., 0., 0.]]
    );
    assert_eq!(
        decoded.tangents.unwrap(),
        [[1., 0., 0., -1.], [1., 0., 0., 1.], [0., 1., 0., -1.]]
    );
    assert_eq!(
        decoded.texcoords,
        vec![
            vec![[0., 0.], [1., 0.], [0., 1.]],
            vec![[0.25, 0.5], [0.75, 1.25], [-1., 2.]]
        ]
    );
    assert_eq!(
        decoded.colors.unwrap(),
        [[0.25, 0.5, 0.75, 1.], [1., 0., 0., 0.5], [0., 1., 0., 0.]]
    );
    assert_eq!(decoded.indices, [2, 0, 1]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn primitive_budget_and_unknown_identity_reject_before_any_block_is_requested() {
    let (model, _) = model();
    assert!(matches!(
        model.decode_primitive(&id("primitive"), 227, |_| panic!(
            "budget must precede block access"
        )),
        Err(AssetError::Budget)
    ));
    assert!(matches!(
        model.decode_primitive(&id("absent"), 228, |_| panic!(
            "identity must precede block access"
        )),
        Err(AssetError::Invalid("primitive identity"))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn validated_batch_preserves_output_budget_identity_and_digest_checks() {
    let (model, blocks) = model();
    let checked = model.validated().unwrap();
    let read = |block: &DataBlock| blocks.get(&block.role).map(Vec::as_slice);
    assert_eq!(
        model.decode_primitive(&id("primitive"), 228, read).unwrap(),
        checked
            .decode_primitive(&id("primitive"), 228, read)
            .unwrap(),
    );
    assert!(matches!(
        checked.decode_primitive(&id("primitive"), 227, |_| panic!("over budget")),
        Err(AssetError::Budget)
    ));
    assert!(matches!(
        checked.decode_primitive(&id("absent"), 228, |_| panic!("unknown identity")),
        Err(AssetError::Invalid("primitive identity"))
    ));
    let mut changed = blocks.clone();
    changed.get_mut("a").unwrap()[0] ^= 1;
    assert!(matches!(
        checked.decode_primitive(&id("primitive"), 228, |b| changed
            .get(&b.role)
            .map(Vec::as_slice)),
        Err(AssetError::Invalid("blob length or digest"))
    ));
    let mut invalid = model.clone();
    invalid.meshes[0].primitives[0].positions.stride = 16;
    assert!(invalid.validated().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn missing_truncated_oversized_and_digest_mismatched_blocks_cannot_decode() {
    let (model, blocks) = model();
    assert!(matches!(
        model.decode_primitive(&id("primitive"), 228, |_| None),
        Err(AssetError::Invalid("missing decode block"))
    ));
    for case in 0..3 {
        let mut broken = blocks.clone();
        let a = broken.get_mut("a").unwrap();
        match case {
            0 => {
                a.pop();
            }
            1 => a.push(0),
            _ => a[0] ^= 1,
        }
        let result = model.decode_primitive(&id("primitive"), 228, |block| {
            broken.get(&block.role).map(Vec::as_slice)
        });
        assert!(
            matches!(result, Err(AssetError::Invalid("blob length or digest"))),
            "case {case}: {result:?}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn valid_digests_do_not_bypass_index_finite_bounds_or_attribute_validation() {
    for case in 0..7 {
        let (mut model, mut blocks) = model();
        let p = &model.meshes[0].primitives[0];
        let (chunk, component, replacement, reason) = match case {
            0 => (
                &p.positions.chunks[0],
                0,
                f32::NAN.to_le_bytes(),
                "non-finite vertex value",
            ),
            1 => (
                &p.positions.chunks[0],
                0,
                100_f32.to_le_bytes(),
                "position outside bounds",
            ),
            2 => (
                &p.indices.chunks[0],
                0,
                3_u32.to_le_bytes(),
                "index out of range",
            ),
            3 => (
                &p.normals.as_ref().unwrap().chunks[0],
                2,
                0_f32.to_le_bytes(),
                "non-unit direction",
            ),
            4 => (
                &p.tangents.as_ref().unwrap().chunks[0],
                3,
                0_f32.to_le_bytes(),
                "tangent handedness",
            ),
            5 => (
                &p.texcoords[1].chunks[0],
                0,
                f32::INFINITY.to_le_bytes(),
                "non-finite vertex value",
            ),
            _ => (
                &p.colors.as_ref().unwrap().chunks[0],
                0,
                1.5_f32.to_le_bytes(),
                "vertex color range",
            ),
        };
        let role = chunk.role.clone();
        let offset = chunk.offset as usize + component * 4;
        blocks.get_mut(&role).unwrap()[offset..offset + 4].copy_from_slice(&replacement);
        model
            .blocks
            .iter_mut()
            .find(|block| block.role == role)
            .unwrap()
            .blob = BlobId::for_bytes(&blocks[&role]);
        let result = model.decode_primitive(&id("primitive"), 228, |block| {
            blocks.get(&block.role).map(Vec::as_slice)
        });
        assert!(
            matches!(result, Err(AssetError::Invalid(actual)) if actual == reason),
            "case {case}: {result:?}"
        );
        let checked = model.validated().unwrap();
        let result = checked.decode_primitive(&id("primitive"), 228, |block| {
            blocks.get(&block.role).map(Vec::as_slice)
        });
        assert!(
            matches!(result, Err(AssetError::Invalid(actual)) if actual == reason),
            "validated case {case}: {result:?}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn canonical_minimal_fixture_decodes_without_inventing_optional_attributes() {
    let AssetData::Model(model) = AssetDocument::decode(include_bytes!("fixtures/model-v1.json"))
        .unwrap()
        .data
    else {
        panic!()
    };
    let decoded = model
        .decode_primitive(&id("primitive:surface"), 48, |_| {
            Some(include_bytes!("fixtures/triangle-v1.bin"))
        })
        .unwrap();
    assert_eq!(
        decoded.positions,
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
    );
    assert_eq!(decoded.indices, [0, 1, 2]);
    assert!(decoded.normals.is_none() && decoded.tangents.is_none() && decoded.colors.is_none());
    assert!(decoded.texcoords.is_empty());
}

fn texture() -> (TextureAsset, BTreeMap<String, Vec<u8>>) {
    let mut a = vec![0xaa; 4];
    let mut b = vec![0xbb; 8];
    let base = TextureMip {
        width: 4,
        height: 2,
        chunks: vec![append(&mut a, "a", 0..16), append(&mut b, "b", 16..32)],
    };
    let middle = TextureMip {
        width: 2,
        height: 1,
        chunks: vec![append(&mut a, "a", 40..44), append(&mut b, "b", 44..48)],
    };
    let last = TextureMip {
        width: 1,
        height: 1,
        chunks: vec![append(&mut a, "a", [10, 20, 30, 40])],
    };
    let blocks = BTreeMap::from([("a".into(), a), ("b".into(), b)]);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: descriptors(&blocks),
        mips: vec![base, middle, last],
    };
    texture.validate().unwrap();
    (texture, blocks)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_mips_decode_every_chunk_once_with_exact_rgba_order_and_cumulative_budget() {
    let (texture, blocks) = texture();
    assert!(matches!(
        texture.decode_mips(43, |_| panic!(
            "all mip bytes must be budgeted before reads"
        )),
        Err(AssetError::Budget)
    ));
    let calls = RefCell::new(BTreeMap::<String, usize>::new());
    let decoded = texture
        .decode_mips(44, |block| {
            *calls.borrow_mut().entry(block.role.clone()).or_default() += 1;
            blocks.get(&block.role).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(
        calls.into_inner(),
        BTreeMap::from([("a".into(), 1), ("b".into(), 1)])
    );
    assert_eq!(
        decoded,
        vec![
            DecodedTextureMip {
                width: 4,
                height: 2,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm((0..32).collect())
            },
            DecodedTextureMip {
                width: 2,
                height: 1,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm((40..48).collect())
            },
            DecodedTextureMip {
                width: 1,
                height: 1,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![10, 20, 30, 40])
            },
        ]
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_bad_bytes_and_invalid_mip_or_chunk_layout_reject_without_partial_results() {
    let (texture, blocks) = texture();
    assert!(matches!(
        texture.decode_mips(44, |_| None),
        Err(AssetError::Invalid("missing decode block"))
    ));
    let mut broken = blocks.clone();
    broken.get_mut("b").unwrap()[8] ^= 1;
    assert!(matches!(
        texture.decode_mips(44, |block| broken.get(&block.role).map(Vec::as_slice)),
        Err(AssetError::Invalid("blob length or digest"))
    ));
    for case in 0..3 {
        let mut invalid = texture.clone();
        match case {
            0 => invalid.mips[1].width = 3,
            1 => invalid.mips[0].chunks[0].offset = 1,
            _ => invalid.mips[0].chunks[0].len = 12,
        }
        assert!(matches!(
            invalid.decode_mips(44, |_| panic!("metadata validation must precede reads")),
            Err(AssetError::Invalid(_))
        ));
    }
}

fn texture_with_separate_mip_blocks() -> (TextureAsset, BTreeMap<String, Vec<u8>>) {
    let (mut texture, mut blocks) = texture();
    let mut middle = vec![0xcc; 4];
    texture.mips[1].chunks = vec![
        append(&mut middle, "middle", 40..44),
        append(&mut middle, "middle", 44..48),
    ];
    let mut last = Vec::new();
    texture.mips[2].chunks = vec![append(&mut last, "last", [10, 20, 30, 40])];
    blocks.insert("middle".into(), middle);
    blocks.insert("last".into(), last);
    texture.blocks = descriptors(&blocks);
    texture.blocks.reverse();
    texture.validate().unwrap();
    (texture, blocks)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_single_mip_reads_only_its_roles_once_and_matches_all_mip_decode() {
    let (texture, blocks) = texture_with_separate_mip_blocks();
    let all = texture
        .decode_mips(44, |block| blocks.get(&block.role).map(Vec::as_slice))
        .unwrap();
    for (level, budget, roles) in [
        (0, 32, vec!["a", "b"]),
        (1, 8, vec!["middle"]),
        (2, 4, vec!["last"]),
    ] {
        let calls = RefCell::new(BTreeMap::<String, usize>::new());
        let decoded = texture
            .decode_mip(level, budget, |block| {
                assert!(
                    roles.contains(&block.role.as_str()),
                    "another mip's block was read"
                );
                *calls.borrow_mut().entry(block.role.clone()).or_default() += 1;
                blocks.get(&block.role).map(Vec::as_slice)
            })
            .unwrap();
        assert_eq!(decoded, all[level]);
        assert_eq!(
            calls.into_inner(),
            roles.into_iter().map(|role| (role.into(), 1)).collect()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_single_mip_budget_level_and_metadata_are_checked_before_reads() {
    let (texture, _) = texture_with_separate_mip_blocks();
    for (level, budget) in [(0, 31), (1, 7), (2, 3)] {
        assert!(matches!(
            texture.decode_mip(level, budget, |_| panic!(
                "budget must precede block access"
            )),
            Err(AssetError::Budget)
        ));
    }
    for level in [texture.mips.len(), usize::MAX] {
        assert!(matches!(
            texture.decode_mip(level, u64::MAX, |_| panic!(
                "level must precede block access"
            )),
            Err(AssetError::Invalid("mip level"))
        ));
    }
    let mut invalid = texture;
    invalid.mips[1].chunks[0].offset = 1;
    assert!(matches!(
        invalid.decode_mip(0, 32, |_| panic!(
            "complete metadata validation must precede reads"
        )),
        Err(AssetError::Invalid(_))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn texture_single_mip_rejects_missing_wrong_length_and_digest_without_other_mip_reads() {
    let (texture, blocks) = texture_with_separate_mip_blocks();
    let calls = RefCell::new(Vec::new());
    assert!(matches!(
        texture.decode_mip(1, 8, |block| {
            calls.borrow_mut().push(block.role.clone());
            None
        }),
        Err(AssetError::Invalid("missing decode block"))
    ));
    assert_eq!(*calls.borrow(), ["middle"]);
    for case in 0..3 {
        let mut broken = blocks["middle"].clone();
        match case {
            0 => {
                broken.pop();
            }
            1 => broken.push(0),
            _ => broken[0] ^= 1,
        }
        calls.borrow_mut().clear();
        let decoded = texture.decode_mip(1, 8, |block| {
            calls.borrow_mut().push(block.role.clone());
            assert_eq!(block.role, "middle", "another mip's block was read");
            Some(broken.as_slice())
        });
        assert!(matches!(
            decoded,
            Err(AssetError::Invalid("blob length or digest"))
        ));
        assert_eq!(*calls.borrow(), ["middle"]);
    }
}
