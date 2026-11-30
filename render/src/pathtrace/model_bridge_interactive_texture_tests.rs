//! Model-only temporary texture derivation over a real sealed source proof.
use super::*;
use sha2::{Digest, Sha256};

fn large_texture_source() -> Source {
    let mut source = fixture(0.);
    let pixels = (0..512 * 512)
        .flat_map(|i| {
            let red = if i % 2 == 0 { 0 } else { 255 };
            [red, 128, 128, red]
        })
        .collect::<Vec<u8>>();
    source.texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: db::BlobId::for_bytes(&pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 512,
            height: 512,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    };
    source.mips = Some(Arc::new(
        source
            .texture
            .decode_verified_mips(2 * 1024 * 1024, |_| Some(pixels.as_slice()))
            .unwrap(),
    ));
    source
}
fn built(source: &Source) -> ModelTraceInput {
    let plan = plan_model_trace_input(
        source.version,
        source,
        ModelTraceBridgeOptions::default(),
        &|| false,
    )
    .unwrap();
    let allowance = plan.forecast().managed_copy_peak_bytes;
    plan.build(allowance, &|| false).unwrap()
}
fn proof_hash(source: &Source) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(
        source
            .texture
            .mip_fingerprint()
            .unwrap()
            .to_string()
            .as_bytes(),
    );
    for mip in source.mips.as_ref().unwrap().iter() {
        h.update(mip.bytes());
    }
    h.finalize().into()
}
#[test]
fn interactive_256_uses_color_vector_data_variants_without_changing_full_source() {
    let source = large_texture_source();
    let before = proof_hash(&source);
    let full = built(&source);
    assert_eq!(full.unconfigured_scene().textures.len(), 1);
    assert_eq!(full.unconfigured_scene().textures[0].mips[0].width, 512);
    assert_eq!(
        full.unconfigured_scene().textures[0].mips[0].bytes(),
        source.mips.as_ref().unwrap()[0].bytes()
    );
    let original = full.unconfigured_scene().materials[1].clone();
    let refs = full.checked_references().to_vec();
    let estimate = full.estimate_interactive_textures(256).unwrap();
    assert!(estimate.additional_peak_bytes > 0);
    let interactive = full
        .derive_interactive_textures(256, estimate.additional_peak_bytes, &|| false)
        .unwrap();
    let scene = interactive.unconfigured_scene();
    assert_eq!(
        scene.textures.len(),
        3,
        "color, vector and data need separate derived owners"
    );
    assert_eq!(interactive.texture_sources(), &[source.texture_version; 3]);
    assert_eq!(interactive.checked_references(), refs);
    let material = &scene.materials[1];
    assert_eq!(material.base_color, original.base_color);
    assert_eq!(material.metallic, original.metallic);
    assert_eq!(material.roughness, original.roughness);
    assert_eq!(material.emissive, original.emissive);
    assert_eq!(material.extensions, original.extensions);
    let original_bindings = original.texture_bindings().collect::<Vec<_>>();
    let bindings = material.texture_bindings().collect::<Vec<_>>();
    assert_eq!(bindings.len(), original_bindings.len());
    for ((usage, binding), (old_usage, old)) in bindings.iter().zip(&original_bindings) {
        assert_eq!(usage, old_usage);
        assert_eq!(binding.uv_set, old.uv_set);
        assert_eq!(binding.transform, old.transform);
        assert_eq!(binding.sampler, old.sampler);
        let texture = &scene.textures[binding.texture];
        assert_eq!(
            texture.mips.first().map(|m| [m.width, m.height]),
            Some([256, 256])
        );
        assert_eq!(
            texture.mips.last().map(|m| [m.width, m.height]),
            Some([1, 1])
        );
        assert_eq!(texture.mips.len(), 9);
        let first = &texture.mips[0].bytes()[..4];
        let expected_red = if matches!(*usage, 0 | 3 | 5) {
            188i16
        } else {
            128
        };
        assert!(
            (i16::from(first[0]) - expected_red).abs() <= 1,
            "usage={usage}, rgba={first:?}"
        );
        assert!((i16::from(first[1]) - 128).abs() <= 1);
        assert!((i16::from(first[2]) - 128).abs() <= 1);
        assert!((i16::from(first[3]) - 128).abs() <= 1);
    }
    let color = bindings
        .iter()
        .find(|(role, _)| *role == 0)
        .unwrap()
        .1
        .texture;
    let normal = bindings
        .iter()
        .find(|(role, _)| *role == 2)
        .unwrap()
        .1
        .texture;
    let data = bindings
        .iter()
        .find(|(role, _)| *role == 1)
        .unwrap()
        .1
        .texture;
    assert_ne!(color, normal);
    assert_ne!(normal, data);
    assert_ne!(color, data);
    assert_eq!(proof_hash(&source), before);
    assert_eq!(source.texture.mips.len(), 1);
    assert_eq!(source.mips.as_ref().unwrap()[0].width, 512);
    // Default builder/configuration still preserves the original full author resolution.
    let default = built(&source);
    assert_eq!(default.unconfigured_scene().textures.len(), 1);
    assert_eq!(default.unconfigured_scene().textures[0].mips[0].width, 512);
}
#[test]
fn interactive_texture_scratch_admission_cancel_and_full_proof_remain_enforced() {
    let mut source = large_texture_source();
    let before = proof_hash(&source);
    let input = built(&source);
    let estimate = input.estimate_interactive_textures(256).unwrap();
    assert!(estimate.additional_peak_bytes > 0);
    assert!(
        input
            .derive_interactive_textures(256, estimate.additional_peak_bytes - 1, &|| false)
            .is_err()
    );
    assert_eq!(proof_hash(&source), before);
    let input = built(&source);
    let polls = Cell::new(0usize);
    assert!(
        input
            .derive_interactive_textures(256, estimate.additional_peak_bytes, &|| {
                let next = polls.get() + 1;
                polls.set(next);
                next > 8
            })
            .is_err()
    );
    assert!(polls.get() > 8);
    assert_eq!(proof_hash(&source), before);
    let input = built(&source);
    assert!(input.estimate_interactive_textures(0).is_err());
    // Even though only a temporary 256 view is wanted, the complete source proof
    // must match the original descriptor before deriving anything.
    source.texture.mips[0].width = 256;
    assert!(
        plan_model_trace_input(
            source.version,
            &source,
            ModelTraceBridgeOptions::default(),
            &|| false
        )
        .is_err()
    );
}

#[test]
fn interactive_existing_authored_mip_is_selected_without_replacing_its_content() {
    let mut source = large_texture_source();
    let mut pixels = source.mips.as_ref().unwrap()[0].bytes().to_vec();
    let base_len = pixels.len();
    pixels.extend([77, 99, 123, 145].repeat(256 * 256));
    source.texture.blocks[0].blob = db::BlobId::for_bytes(&pixels);
    source.texture.blocks[0].len = pixels.len() as u64;
    source.texture.mips.push(TextureMip {
        width: 256,
        height: 256,
        chunks: vec![BlobSpan {
            role: "pixels".into(),
            offset: base_len as u64,
            len: (pixels.len() - base_len) as u64,
        }],
    });
    source.mips = Some(Arc::new(
        source
            .texture
            .decode_verified_mips(2 * 1024 * 1024, |_| Some(pixels.as_slice()))
            .unwrap(),
    ));
    let before = proof_hash(&source);
    let input = built(&source);
    let estimate = input.estimate_interactive_textures(256).unwrap();
    let interactive = input
        .derive_interactive_textures(256, estimate.additional_peak_bytes, &|| false)
        .unwrap();
    for texture in &interactive.unconfigured_scene().textures {
        let mip = &texture.mips[0];
        assert_eq!([mip.width, mip.height], [256, 256]);
        for (actual, expected) in mip.bytes()[..4].iter().zip([77i16, 99, 123, 145]) {
            assert!(
                (i16::from(*actual) - expected).abs() <= 1,
                "existing authored256 content must take precedence over deriving from512"
            );
        }
    }
    assert_eq!(proof_hash(&source), before);
    assert_eq!(source.texture.mips.len(), 2);
}

#[test]
fn derived_normal_chain_keeps_supported_preparation_without_forging_aa_certificate() {
    let mut source = large_texture_source();
    let pixels = [128, 128, 255, 255].repeat(512 * 512);
    source.texture.blocks[0].blob = db::BlobId::for_bytes(&pixels);
    source.mips = Some(Arc::new(
        source
            .texture
            .decode_verified_mips(2 * 1024 * 1024, |_| Some(pixels.as_slice()))
            .unwrap(),
    ));
    let mut input = built(&source);
    let binding = input.scene.materials[1].maps[2].clone().unwrap();
    input.scene.materials[1] = TraceMaterial::default();
    input.scene.materials[1].maps[2] = Some(binding);
    // Give the disposable copied geometry an explicit valid tangent frame.
    let geometry = &mut input.scene.meshes[0].geometry;
    geometry.normals = Some(vec![[0., 0., 1.]; geometry.positions.len()]);
    geometry.tangents = Some(vec![[1., 0., 0., 1.]; geometry.positions.len()]);
    let full = crate::pathtrace::prepare::prepare(input.unconfigured_scene()).unwrap();
    assert_eq!(full.materials[1].maps[2].image[1..3], [512, 512]);
    assert_eq!(
        full.materials[1].maps[2].rotation[3], 1.,
        "the actual unit normal base qualifies the existing generated-chain certificate"
    );
    let forecast = input.estimate_interactive_textures(256).unwrap();
    let derived = input
        .derive_interactive_textures(256, forecast.additional_peak_bytes, &|| false)
        .unwrap();
    let estimate =
        crate::pathtrace::prepare::estimate_preparation(derived.unconfigured_scene()).unwrap();
    let prepared = crate::pathtrace::prepare::prepare(derived.unconfigured_scene()).unwrap();
    assert_eq!(prepared.materials[1].maps[2].image[1..3], [256, 256]);
    assert_eq!(
        prepared.materials[1].maps[2].rotation[3], 0.,
        "a derived explicit chain does not claim base-generated normal AA certification"
    );
    assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
}
