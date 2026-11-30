//! CPU format and decoder invariants; these do not prove GPU sampling or project publication.

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use db::BlobId;
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

fn span(role: &str, offset: u64, len: u64) -> BlobSpan {
    BlobSpan {
        role: role.into(),
        offset,
        len,
    }
}

fn descriptor(role: &str, bytes: &[u8]) -> DataBlock {
    DataBlock {
        role: role.into(),
        blob: BlobId::for_bytes(bytes),
        len: bytes.len() as u64,
    }
}

fn half_bytes(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn hdr(width: u32, height: u32, bytes: &[u8]) -> TextureAsset {
    TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![descriptor("pixels", bytes)],
        mips: vec![TextureMip {
            width,
            height,
            chunks: vec![span("pixels", 0, bytes.len() as u64)],
        }],
    }
}

fn document(texture: TextureAsset) -> AssetDocument {
    AssetDocument::new(AssetData::Texture(texture))
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn finite_half_pixels_preserve_little_endian_bits_and_complete_pixel_chunks() {
    // Negative zero, minimum subnormal, largest finite +/-65504, normal boundary,
    // negative subnormal, and values outside normalized RGBA8/alpha ranges remain exact.
    let words = [
        0x8000, 0x0001, 0x7bff, 0xfbff, 0x03ff, 0x0400, 0x8001, 0x4000, 0xbc00, 0x3c00, 0x0000,
        0x3555,
    ];
    let bytes = half_bytes(&words);
    assert_eq!(
        &bytes[..8],
        &[0x00, 0x80, 0x01, 0x00, 0xff, 0x7b, 0xff, 0xfb]
    );
    let mut texture = hdr(3, 1, &bytes);
    texture.mips[0].chunks = vec![span("pixels", 0, 8), span("pixels", 8, 16)];
    assert_eq!(PixelFormat::Rgba16Float.bytes_per_pixel(), 8);
    assert_eq!(texture.mip_output_bytes().unwrap(), 24);
    let calls = RefCell::new(0);
    let proof = texture
        .decode_verified_mips(24, |_| {
            *calls.borrow_mut() += 1;
            Some(&bytes)
        })
        .unwrap();
    assert_eq!(*calls.borrow(), 1, "shared chunk role is read once");
    assert_eq!(proof[0].format(), PixelFormat::Rgba16Float);
    assert_eq!(proof[0].bytes(), bytes);
    assert_eq!(proof[0].rgba8_bytes(), None);
    assert!(matches!(&proof[0].pixels, TexturePixels::Rgba16Float(_)));
    assert!(proof[0].capacity_bytes() >= 24);
    assert_eq!(
        proof.retained_bytes(),
        proof.direct_layout_bytes()
            + std::mem::size_of::<DecodedTextureMip>() as u64
            + proof[0].capacity_bytes()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn every_half_infinity_and_nan_encoding_is_rejected_in_every_channel() {
    // Both signs, zero mantissa (infinity), and all signaling/quiet NaN payloads.
    for sign in [0, 0x8000] {
        for mantissa in 0..=0x03ff {
            let invalid = sign | 0x7c00 | mantissa;
            for channel in 0..4 {
                let mut words = [0x3c00; 4];
                words[channel] = invalid;
                let bytes = half_bytes(&words);
                let texture = hdr(1, 1, &bytes);
                texture.validate().unwrap(); // Metadata alone cannot inspect bytes.
                assert!(
                    texture.decode_verified_mips(8, |_| Some(&bytes)).is_err(),
                    "nonfinite half 0x{invalid:04x} in channel {channel} escaped the proof"
                );
            }
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn shared_role_checks_every_mip_use_in_direct_borrowed_and_proven_blob_paths() {
    let mut bytes = half_bytes(&[0x3c00; 16]); // 32 bytes: base 16, padding 8, last 8.
    bytes[16..18].copy_from_slice(&0x7c00u16.to_le_bytes()); // Unused padding may be arbitrary.
    let mut texture = hdr(2, 1, &bytes);
    texture.mips = vec![
        TextureMip {
            width: 2,
            height: 1,
            chunks: vec![span("pixels", 0, 16)],
        },
        TextureMip {
            width: 1,
            height: 1,
            chunks: vec![span("pixels", 24, 8)],
        },
    ];
    let good = document(texture.clone());
    good.validate_blob("pixels", &bytes).unwrap();
    good.validated()
        .unwrap()
        .validate_blob("pixels", &bytes)
        .unwrap();
    texture.decode_mip(0, 16, |_| Some(&bytes)).unwrap();
    // Now corrupt the other mip's alpha, with a matching digest. Identity alone is insufficient.
    bytes[30..32].copy_from_slice(&0xfe01u16.to_le_bytes());
    texture.blocks[0] = descriptor("pixels", &bytes);
    let bad = document(texture.clone());
    bad.validate().unwrap();
    assert!(texture.validate_blob("pixels", &bytes).is_err());
    assert!(bad.validate_blob("pixels", &bytes).is_err());
    let borrowed = bad.validated().unwrap();
    assert!(borrowed.validate_blob("pixels", &bytes).is_err());
    let allocation: Arc<[u8]> = bytes.clone().into();
    let proof = VerifiedBlob::verify(&allocation, BlobId::for_bytes(&bytes)).unwrap();
    assert!(borrowed.validate_proven_blob("pixels", &proof).is_err());
    assert!(
        texture.decode_mip(0, 16, |_| Some(&bytes)).is_err(),
        "single mip decode must validate all uses of the fetched shared role"
    );
    assert!(borrowed.validate_blob("unknown", &bytes).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn half_chunks_require_eight_byte_pixel_alignment_before_any_read() {
    let bytes = vec![0; 32];
    let mut valid = hdr(1, 1, &bytes);
    valid.mips[0].chunks = vec![span("pixels", 8, 8)];
    valid.validate().unwrap();
    for chunks in [
        vec![span("pixels", 4, 8)], // 4-byte alignment is insufficient for RGBA16F.
        vec![span("pixels", 0, 4), span("pixels", 4, 4)],
        vec![span("pixels", 0, 0), span("pixels", 0, 8)],
        vec![span("pixels", 32, 8)],
        vec![span("pixels", u64::MAX - 7, 16)],
        vec![span("pixels", 8, 16)],
    ] {
        let mut bad = valid.clone();
        bad.mips[0].chunks = chunks;
        assert!(
            bad.decode_mips(u64::MAX, |_| panic!("invalid span metadata reached IO"))
                .is_err()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_mip_dimensions_chain_count_and_role_metadata_precede_reads() {
    let bytes = vec![0; 32];
    let valid = hdr(2, 2, &bytes);
    for case in 0..10 {
        let mut bad = valid.clone();
        match case {
            0 => bad.mips.clear(),
            1 => bad.mips[0].width = 0,
            2 => bad.mips[0].height = 16_385,
            3 => bad.mips.push(TextureMip {
                width: 2,
                height: 1,
                chunks: vec![span("pixels", 0, 16)],
            }),
            4 => {
                bad.mips[0] = TextureMip {
                    width: 1,
                    height: 1,
                    chunks: vec![span("pixels", 0, 8)],
                };
                bad.mips.push(bad.mips[0].clone());
            }
            5 => bad.mips = vec![bad.mips[0].clone(); 16],
            6 => bad.blocks.push(descriptor("unused", &[0; 8])),
            7 => bad.mips[0].chunks[0].role = "missing".into(),
            8 => bad.blocks.push(bad.blocks[0].clone()),
            _ => bad.mips[0].chunks = vec![span("pixels", 0, 8); MAX_ITEMS + 1],
        }
        assert!(
            bad.decode_mips(u64::MAX, |_| panic!(
                "invalid metadata reached IO: case {case}"
            ))
            .is_err()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn logical_pixel_total_counts_reused_spans_and_rejects_over_one_gib_before_reads() {
    // A small descriptor references one bounded block repeatedly; no GiB allocation is needed.
    let gib = 1024 * 1024 * 1024u64;
    let mut texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(b"not-read"),
            len: MAX_BLOB_BYTES,
        }],
        mips: vec![TextureMip {
            width: 16_384,
            height: 8192,
            chunks: vec![span("pixels", 0, MAX_BLOB_BYTES); (gib / MAX_BLOB_BYTES) as usize],
        }],
    };
    texture.validate().unwrap();
    assert_eq!(texture.mip_output_bytes().unwrap(), gib);
    assert!(matches!(
        texture.decode_mips(gib - 1, |_| panic!("budget must precede IO")),
        Err(AssetError::Budget)
    ));
    texture.mips.push(TextureMip {
        width: 8192,
        height: 4096,
        chunks: vec![span("pixels", 0, MAX_BLOB_BYTES); (gib / 4 / MAX_BLOB_BYTES) as usize],
    });
    assert!(matches!(
        texture.decode_mips(u64::MAX, |_| panic!("logical total must precede IO")),
        Err(AssetError::Budget)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn per_mip_and_cumulative_output_budgets_precede_reads_and_only_needed_roles_are_read() {
    let blocks = BTreeMap::from([("base", vec![0; 32]), ("last", vec![0; 8])]);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: blocks
            .iter()
            .map(|(role, bytes)| descriptor(role, bytes))
            .collect(),
        mips: vec![
            TextureMip {
                width: 2,
                height: 2,
                chunks: vec![span("base", 0, 16), span("base", 16, 16)],
            },
            TextureMip {
                width: 1,
                height: 1,
                chunks: vec![span("last", 0, 8)],
            },
        ],
    };
    assert_eq!(texture.mip_output_bytes().unwrap(), 40);
    for (level, budget) in [(0, 31), (1, 7)] {
        assert!(matches!(
            texture.decode_mip(level, budget, |_| panic!("mip budget reached IO")),
            Err(AssetError::Budget)
        ));
    }
    for level in [2, usize::MAX] {
        assert!(
            texture
                .decode_mip(level, u64::MAX, |_| panic!("invalid level reached IO"))
                .is_err()
        );
    }
    assert!(matches!(
        texture.decode_verified_mips(39, |_| panic!("total budget reached IO")),
        Err(AssetError::Budget)
    ));
    let calls = RefCell::new(Vec::new());
    let single = texture
        .decode_mip(0, 32, |block| {
            calls.borrow_mut().push(block.role.clone());
            blocks.get(block.role.as_str()).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(*calls.borrow(), ["base"]);
    calls.borrow_mut().clear();
    let all = texture
        .decode_verified_mips(40, |block| {
            calls.borrow_mut().push(block.role.clone());
            blocks.get(block.role.as_str()).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(*calls.borrow(), ["base", "last"]);
    assert_eq!(single, *all[0]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn missing_wrong_length_and_wrong_sha_never_produce_a_decoded_proof() {
    let bytes = half_bytes(&[0x3c00, 0x4000, 0x4200, 0x4400]);
    let texture = hdr(1, 1, &bytes);
    assert!(texture.decode_verified_mips(8, |_| None).is_err());
    let doc = document(texture.clone());
    for case in 0..3 {
        let mut wrong = bytes.clone();
        match case {
            0 => {
                wrong.pop();
            }
            1 => wrong.push(0),
            _ => wrong[0] ^= 1,
        }
        assert!(texture.decode_verified_mips(8, |_| Some(&wrong)).is_err());
        assert!(doc.validate_blob("pixels", &wrong).is_err());
        assert!(
            doc.validated()
                .unwrap()
                .validate_blob("pixels", &wrong)
                .is_err()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn rgba8_fixture_bytes_and_baseline_fingerprint_domain_remain_unchanged() {
    // Frozen from 8ee27443: SHA256(JSON(["cell-decoded-mips-v1", texture-v1 value])).
    const LEGACY_FINGERPRINT: &str =
        "blob:063fc4a503dad37e03d3aa6b13757a5ff2b352a9e73ec2fd8b45692ef2542858";
    let doc = AssetDocument::decode(include_bytes!("fixtures/texture-v1.json")).unwrap();
    let AssetData::Texture(texture) = &doc.data else {
        panic!("texture fixture");
    };
    let bytes = include_bytes!("fixtures/pixels-v1.bin");
    assert_eq!(PixelFormat::Rgba8Unorm.bytes_per_pixel(), 4);
    assert_eq!(
        texture.mip_fingerprint().unwrap().to_string(),
        LEGACY_FINGERPRINT
    );
    let proof = texture.decode_verified_mips(16, |_| Some(bytes)).unwrap();
    assert_eq!(proof.fingerprint().to_string(), LEGACY_FINGERPRINT);
    assert_eq!(proof[0].format(), PixelFormat::Rgba8Unorm);
    assert_eq!(proof[0].bytes(), bytes);
    assert_eq!(proof[0].rgba8_bytes(), Some(bytes.as_slice()));
    assert!(matches!(&proof[0].pixels, TexturePixels::Rgba8Unorm(_)));
    assert_eq!(
        *proof[0],
        DecodedTextureMip::new_rgba8(2, 2, bytes.to_vec())
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn hdr_descriptor_roundtrips_explicit_format_without_changing_payload_or_legacy_identity() {
    let bytes = half_bytes(&[0x8000, 0x0001, 0x7bff, 0xbc00]);
    let doc = document(hdr(1, 1, &bytes));
    let encoded = doc.encode().unwrap();
    assert!(
        std::str::from_utf8(&encoded)
            .unwrap()
            .contains("\"rgba16_float\"")
    );
    let reopened = AssetDocument::decode(&encoded).unwrap();
    assert_eq!(reopened, doc);
    reopened.validate_blob("pixels", &bytes).unwrap();
    let AssetData::Texture(texture) = &reopened.data else {
        unreachable!()
    };
    let decoded = texture.decode_mip(0, 8, |_| Some(&bytes)).unwrap();
    assert_eq!(decoded.bytes(), bytes);
    let mut bad: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    bad["data"]["value"]["format"] = "rgba16_unorm".into();
    assert!(AssetDocument::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    bad["data"]["value"]["format"] = "rgba16_float".into();
    bad["data"]["value"]["row_padding"] = 0.into();
    assert!(AssetDocument::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    let mut legacy = texture.clone();
    legacy.format = PixelFormat::Rgba8Unorm;
    legacy.mips[0].width = 2; // Same bytes and Blob identity, different typed layout.
    legacy.validate().unwrap();
    assert_ne!(
        texture.mip_fingerprint().unwrap(),
        legacy.mip_fingerprint().unwrap()
    );
}
