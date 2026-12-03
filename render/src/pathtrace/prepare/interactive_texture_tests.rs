//! CPU regressions for the transient, bounded Model texture derivation.
use super::*;
use cell_3d::asset::{FilterMode, Sampler, TexturePixels, TextureTransform, WrapMode};
use std::cell::Cell;

fn mip(width: u32, height: u32, bytes: Vec<u8>) -> DecodedTextureMip {
    DecodedTextureMip {
        width,
        height,
        pixels: TexturePixels::Rgba8Unorm(bytes),
    }
}

fn patterned(width: u32, height: u32) -> TraceTexture {
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&[
                ((x * 17 + y * 29) % 256) as u8,
                ((x * 53 + y * 7) % 256) as u8,
                ((x + y) % 2 * 255) as u8,
                ((x * 31 + y * 47) % 256) as u8,
            ]);
        }
    }
    TraceTexture::Authored {
        mips: vec![mip(width, height, bytes)],
    }
}

fn binding(texture: usize) -> TraceTextureBinding {
    TraceTextureBinding {
        texture,
        uv_set: 1,
        transform: TextureTransform {
            offset: [0.2, -0.1],
            scale: [2., 3.],
            rotation: 0.3,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Linear,
            mag: FilterMode::Nearest,
            mip: Some(FilterMode::Linear),
        },
    }
}

fn scene(texture: TraceTexture) -> TraceScene {
    let mut material = TraceMaterial::default();
    material.maps[1] = Some(binding(0));
    TraceScene {
        textures: vec![texture],
        materials: vec![material],
        ..Default::default()
    }
}

// Independent full-chain reference. The streamed derivation must match its
// selected linear levels bit-for-bit without allocating the discarded parents.
fn full_chain_reference(texture: &TraceTexture, purpose: u8, max_edge: u32) -> TraceTexture {
    let (mut size, levels, count) = textures::dimensions(texture, true).unwrap();
    let source = texture.authored_mips().unwrap();
    if source.len() > 1 || levels == 1 {
        return TraceTexture::Authored {
            mips: source
                .iter()
                .filter(|m| m.width <= max_edge && m.height <= max_edge)
                .cloned()
                .collect(),
        };
    }
    let mut decoded = memory::reserved(count).unwrap();
    textures::append(texture, purpose, true, &mut decoded, &|| Ok(())).unwrap();
    let mut offset = 0;
    for level in 0..levels {
        if size[0] <= max_edge && size[1] <= max_edge {
            return TraceTexture::Interactive(LinearTraceTexture {
                size,
                levels: levels - level,
                purpose,
                texels: decoded[offset..].to_vec(),
            });
        }
        offset += size[0] as usize * size[1] as usize;
        size = size.map(|n| (n / 2).max(1));
    }
    unreachable!()
}

fn assert_texture_eq(actual: &TraceTexture, expected: &TraceTexture) {
    match (actual, expected) {
        (TraceTexture::Authored { mips: actual }, TraceTexture::Authored { mips: expected }) => {
            assert_eq!(actual, expected);
        }
        (TraceTexture::Interactive(actual), TraceTexture::Interactive(expected)) => {
            assert_eq!(
                (actual.size, actual.levels, actual.purpose),
                (expected.size, expected.levels, expected.purpose)
            );
            assert_eq!(actual.texels, expected.texels);
        }
        _ => panic!("texture domains differ"),
    }
}

fn linear(texture: &TraceTexture) -> &LinearTraceTexture {
    let TraceTexture::Interactive(linear) = texture else {
        panic!("expected a linear mip chain")
    };
    linear
}

fn output_bytes(texture: &TraceTexture) -> usize {
    match texture {
        TraceTexture::Authored { mips } => {
            mips.capacity() * size_of::<DecodedTextureMip>()
                + mips
                    .iter()
                    .map(|mip| mip.capacity_bytes() as usize)
                    .sum::<usize>()
        }
        TraceTexture::Interactive(texture) => texture.texels.capacity() * size_of::<[f32; 4]>(),
    }
}

#[test]
fn streamed_levels_match_full_float_chain_for_all_purposes_and_odd_shapes() {
    for [width, height] in [
        [1, 1],
        [1, 19],
        [19, 1],
        [2, 2],
        [3, 5],
        [9, 31],
        [37, 19],
        [64, 8],
        [513, 257],
    ] {
        let texture = patterned(width, height);
        for purpose in 0..3 {
            for max_edge in [1, 7, 64, 1024] {
                let plan = TexturePlan::new(&texture, max_edge).unwrap();
                let actual = derive_texture(&texture, purpose, &plan, &|| Ok(())).unwrap();
                let expected = full_chain_reference(&texture, purpose, max_edge);
                assert_texture_eq(&actual, &expected);
                assert_eq!(output_bytes(&actual), plan.output_bytes);
            }
        }
    }
}

#[test]
fn color_is_filtered_in_linear_space_and_normal_length_is_retained() {
    let texture = TraceTexture::Authored {
        mips: vec![mip(2, 1, vec![0, 128, 128, 0, 255, 128, 128, 255])],
    };
    let plan = TexturePlan::new(&texture, 1).unwrap();
    let color = derive_texture(&texture, 0, &plan, &|| Ok(())).unwrap();
    let data = derive_texture(&texture, 2, &plan, &|| Ok(())).unwrap();
    let gray = textures::decode(&[128; 4], 0)[0];
    assert_eq!(linear(&color).texels, [[0.5, gray, gray, 0.5]]);
    assert_eq!(linear(&data).texels, [[0.5, 128. / 255., 128. / 255., 0.5]]);
    let mut packed = memory::reserved(1).unwrap();
    textures::append(&color, 0, true, &mut packed, &|| Ok(())).unwrap();
    assert_eq!(packed, linear(&color).texels);
    packed.clear();
    assert_eq!(
        textures::append(&color, 2, true, &mut packed, &|| Ok(())).unwrap_err(),
        "interactive texture role differs from its prepared texels"
    );

    let normals = TraceTexture::Authored {
        mips: vec![mip(2, 1, vec![204, 128, 230, 255, 51, 128, 230, 255])],
    };
    let normal = derive_texture(&normals, 1, &plan, &|| Ok(())).unwrap();
    assert_eq!(
        linear(&normal).texels,
        [[0.5, 128. / 255., 230. / 255., 1.]]
    );
    let mut packed = memory::reserved(1).unwrap();
    let layout = textures::append(&normal, 1, true, &mut packed, &|| Ok(())).unwrap();
    assert!(!layout.normal_aa_certified);
    assert_eq!(packed, linear(&normal).texels);
}

#[test]
fn authored_partial_chain_is_copied_exactly_without_float_scratch_or_completion() {
    let texture = TraceTexture::Authored {
        mips: vec![
            patterned(512, 2).authored_mips_mut().unwrap().remove(0),
            mip(256, 1, (0..=255).flat_map(|v| [v; 4]).collect()),
        ],
    };
    let plan = TexturePlan::new(&texture, 256).unwrap();
    assert_eq!(plan.scratch_bytes, 0);
    for purpose in 0..3 {
        let actual = derive_texture(&texture, purpose, &plan, &|| Ok(())).unwrap();
        assert_eq!(
            actual.authored_mips().unwrap().len(),
            1,
            "never completes an authored partial chain"
        );
        assert_eq!(
            actual.authored_mips().unwrap()[0].bytes(),
            texture.authored_mips().unwrap()[1].bytes()
        );
        assert_texture_eq(&actual, &full_chain_reference(&texture, purpose, 256));
    }
    assert!(TexturePlan::new(&texture, 128).is_err());
    let mut malformed = texture.clone();
    malformed.authored_mips_mut().unwrap()[0]
        .rgba8_bytes_mut()
        .unwrap()
        .pop();
    assert!(
        TexturePlan::new(&malformed, 256).is_err(),
        "skipped levels are still validated"
    );
}

#[test]
fn four_k_base_derives_512_and_1024_with_bounded_working_rows() {
    let pixels = (0..4096 * 4096)
        .flat_map(|i| {
            if i % 2 == 0 {
                [0, 64, 255, 0]
            } else {
                [255, 192, 0, 255]
            }
        })
        .collect();
    let input = scene(TraceTexture::Authored {
        mips: vec![mip(4096, 4096, pixels)],
    });
    let texture = &input.textures[0];
    assert!(textures::dimensions(texture, true).unwrap().2 > MAX_TEXELS);
    assert!(textures::append(texture, 2, true, &mut Vec::new(), &|| Ok(())).is_err());
    for max_edge in [512, 1024] {
        let forecast = estimate(&input, max_edge).unwrap();
        let plan = TexturePlan::new(texture, max_edge).unwrap();
        assert!(forecast.scratch_bytes < 1024 * 1024);
        assert!(forecast.additional_peak_bytes < 24 * 1024 * 1024);
        assert_eq!(
            forecast.additional_peak_bytes,
            forecast.output_bytes + forecast.scratch_bytes
        );

        // Measure the actual row-buffer capacities, not a full-source pixel count.
        let mut caches = memory::reserved(plan.levels).unwrap();
        for &size in &plan.sizes[..plan.levels] {
            caches.push(RowCache::new(size).unwrap());
        }
        let allocated = caches.capacity() * size_of::<RowCache>()
            + caches
                .iter()
                .map(|cache| cache.rows.capacity() * size_of::<[f32; 4]>())
                .sum::<usize>();
        assert_eq!(allocated, plan.scratch_bytes);
        drop(caches);

        let actual = derive_texture(texture, 2, &plan, &|| Ok(())).unwrap();
        let decoded = linear(&actual);
        assert_eq!(decoded.size, [max_edge; 2]);
        assert_eq!(decoded.levels, max_edge.ilog2() + 1);
        let value = [0.5, 128. / 255., 0.5, 0.5];
        assert!(decoded.texels.iter().all(|pixel| *pixel == value));
        assert_eq!(output_bytes(&actual), forecast.output_bytes);
    }
    // A full-size output still has to obey the unchanged renderer texel limit.
    assert!(estimate(&input, 4096).is_err());
}

#[test]
fn shared_bindings_reuse_purpose_variants_and_keep_author_parameters() {
    let mut input = scene(patterned(33, 17));
    let material = &mut input.materials[0];
    material.maps = std::array::from_fn(|_| Some(binding(0)));
    material.specular_maps = std::array::from_fn(|_| Some(binding(0)));
    let mut second = material.clone();
    second.normal_scale = 2.;
    second.maps[0].as_mut().unwrap().sampler.mip = None;
    input.materials.push(second);
    let before = input.clone();
    let forecast = estimate(&input, 8).unwrap();
    let sources = derive(&mut input, 8, forecast.additional_peak_bytes, &|| false).unwrap();
    assert_eq!(sources, [0, 0, 0]);
    assert_eq!(input.textures.len(), 3);
    for (material, original) in input.materials.iter().zip(&before.materials) {
        assert_eq!(material.normal_scale, original.normal_scale);
        for ((role, actual), (_, old)) in
            material.texture_bindings().zip(original.texture_bindings())
        {
            assert_eq!(actual.texture, [0, 2, 1, 0, 2, 0][role]);
            assert_eq!(actual.uv_set, old.uv_set);
            assert_eq!(actual.transform, old.transform);
            assert_eq!(actual.sampler, old.sampler);
            assert_texture_eq(
                &input.textures[actual.texture],
                &full_chain_reference(&before.textures[0], purpose(role), 8),
            );
        }
    }
    assert!(input.textures.iter().map(output_bytes).sum::<usize>() <= forecast.output_bytes);
    assert_eq!(
        [
            before.textures[0].authored_mips().unwrap()[0].width,
            before.textures[0].authored_mips().unwrap()[0].height,
        ],
        [33, 17]
    );
}

fn assert_unchanged(actual: &TraceScene, expected: &TraceScene) {
    assert_eq!(actual.textures.len(), expected.textures.len());
    for (actual, expected) in actual.textures.iter().zip(&expected.textures) {
        assert_texture_eq(actual, expected);
    }
    assert_eq!(
        format!("{:?}", actual.materials),
        format!("{:?}", expected.materials)
    );
}

#[test]
fn budget_and_cancellation_at_planning_filtering_and_publish_are_atomic() {
    let original = scene(patterned(129, 65));
    let forecast = estimate(&original, 16).unwrap();
    let mut denied = original.clone();
    assert!(
        derive(&mut denied, 16, forecast.additional_peak_bytes - 1, &|| {
            false
        })
        .is_err()
    );
    assert_unchanged(&denied, &original);
    let mut completed = original.clone();
    let polls = Cell::new(0);
    derive(&mut completed, 16, forecast.additional_peak_bytes, &|| {
        polls.set(polls.get() + 1);
        false
    })
    .unwrap();
    assert!(polls.get() > 80);
    for cancel_at in [1, 3, 20, 80, polls.get()] {
        let mut input = original.clone();
        let seen = Cell::new(0);
        let result = derive(&mut input, 16, forecast.additional_peak_bytes, &|| {
            seen.set(seen.get() + 1);
            seen.get() == cancel_at
        });
        assert_eq!(result.unwrap_err(), "cancelled");
        assert_eq!(seen.get(), cancel_at);
        assert_unchanged(&input, &original);
    }
}

#[test]
fn variant_metadata_is_included_in_the_scratch_limit_before_allocation() {
    let mut input = scene(patterned(1, 1));
    let material = input.materials[0].clone();
    let bindings = MAX_SCRATCH_BYTES / 2048;
    input.materials.resize(bindings, material);
    assert_eq!(
        estimate(&input, 1).unwrap_err(),
        "interactive texture scratch exceeds limit"
    );
    assert_eq!(
        derive(&mut input, 1, usize::MAX, &|| false).unwrap_err(),
        "interactive texture scratch exceeds limit"
    );
    assert_eq!(input.materials.len(), bindings);
    assert_eq!(
        input.textures[0].authored_mips().unwrap()[0].bytes(),
        &[0; 4]
    );
    input.materials.pop();
    let forecast = estimate(&input, 1).unwrap();
    assert_eq!(forecast.scratch_bytes, (bindings - 1) * 2048 + 1024);
    assert!(forecast.scratch_bytes <= MAX_SCRATCH_BYTES);
}

#[test]
fn authored_level_copy_is_cancellable_before_publication() {
    let original = scene(TraceTexture::Authored {
        mips: vec![
            patterned(512, 256).authored_mips_mut().unwrap().remove(0),
            patterned(256, 128).authored_mips_mut().unwrap().remove(0),
        ],
    });
    let forecast = estimate(&original, 256).unwrap();
    let mut completed = original.clone();
    let polls = Cell::new(0);
    derive(&mut completed, 256, forecast.additional_peak_bytes, &|| {
        polls.set(polls.get() + 1);
        false
    })
    .unwrap();
    let mut input = original.clone();
    let seen = Cell::new(0);
    let result = derive(&mut input, 256, forecast.additional_peak_bytes, &|| {
        seen.set(seen.get() + 1);
        // The final poll precedes publication; two earlier polls are copy chunks.
        seen.get() == polls.get() - 2
    });
    assert_eq!(result.unwrap_err(), "cancelled");
    assert_unchanged(&input, &original);
}
