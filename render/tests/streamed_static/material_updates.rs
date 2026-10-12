//! Actual-device resource preparation remains narrow; ordinary view draw/sort work is unchanged.
use super::*;
use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
async fn settle_materials(ctx: &RenderContext<'_>, renderer: &mut StaticSceneRenderer) {
    let scheduler = UploadScheduler::shared(ctx.device_resources()).unwrap();
    for _ in 0..4000 {
        renderer.prepare_streamed_uploads(4096).unwrap();
        scheduler.pump(4096).unwrap();
        complete(ctx).await;
        let mut budget = FrameResourceBudget::default();
        if renderer
            .finish_streamed_uploads_with_budget(&mut budget)
            .unwrap()
        {
            return;
        }
    }
    panic!("material-only settle timed out");
}
async fn acceptance() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (mut source, mut projection, _, texture_bytes) = fixture(128);
    let original = source.materials.keys().next().copied().unwrap();
    let original_body = source.materials[&original].clone();
    let mut slot_ids = SequenceIdGenerator::new(800_000_000);
    let second = version(&mut slot_ids);
    source.materials.insert(second, original_body.clone());
    let mut hidden = projection.draws[0].clone();
    hidden.id.component = ProjectedComponentId::Author(slot_ids.generate());
    hidden.material = Some(reference(second));
    hidden.world = world([0.; 3], [0., 0., 0.5]);
    projection.draws.push(hidden);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    assert!(renderer.prepared_material_owner().is_none());
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    settle_materials(&ctx, &mut renderer).await;
    let owner = renderer.prepared_material_owner().unwrap();
    let mut other = StaticSceneRenderer::new(&ctx, Default::default());
    other.begin_streamed_update(&projection, &source).unwrap();
    settle_materials(&ctx, &mut other).await;
    assert!(other.prepared_material_slot(&owner, original).is_err());
    drop(other);
    let before = renderer.preparation_stats();
    let geometry_stats = renderer.shared_pool_stats().0;
    let mut ids = SequenceIdGenerator::new(901_000_000);
    let target = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let baseline = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    let logical = renderer.consumer().stats();
    let first_owner = renderer.prepared_material_owner().unwrap();
    let first_slot = renderer
        .prepared_material_slot(&first_owner, original)
        .unwrap();
    // Retain requires only the new material and resolver; no Model/geometry/texture/payload source.
    source.models.clear();
    source.verified_primitives.clear();
    source.blocks.clear();
    let texture_descriptors = std::mem::take(&mut source.textures);
    let texture_mips = std::mem::take(&mut source.verified_mips);
    let mut current = original;
    for n in 0..100 {
        let owner = renderer.prepared_material_owner().unwrap();
        let slot = renderer.prepared_material_slot(&owner, current).unwrap();
        let next = ResourceVersion {
            asset: original.asset,
            revision: ids.generate(),
        };
        let mut body = original_body.clone();
        body.model = MaterialModel::Unlit {
            color: [0.25 + n as f64 * 0.005, 1., 1., 1.],
        };
        source.materials.insert(next, body);
        renderer
            .begin_streamed_materials(
                &owner,
                &[MaterialReplacement {
                    slot,
                    source: next,
                    bindings: MaterialBindingUpdate::Retain,
                }],
                &source,
            )
            .unwrap();
        settle_materials(&ctx, &mut renderer).await;
        assert!(renderer.material_slot_source(&first_slot).is_err());
        assert_eq!(renderer.stats().geometry_upload_bytes, 0);
        assert_eq!(renderer.stats().texture_upload_bytes, 0);
        assert_eq!(renderer.stats().skin_palette_upload_bytes, 0);
        current = next;
    }
    let after = renderer.preparation_stats();
    assert_eq!(after.preparation_calls, before.preparation_calls);
    assert_eq!(after.full_draws_examined, before.full_draws_examined);
    assert_eq!(
        after.model_metadata_validations,
        before.model_metadata_validations
    );
    assert_eq!(after.model_owner_hits, before.model_owner_hits);
    assert_eq!(after.geometry_fingerprints, before.geometry_fingerprints);
    assert_eq!(after.geometry_identity_hits, before.geometry_identity_hits);
    assert_eq!(after.decoded_source_queries, before.decoded_source_queries);
    assert_eq!(after.pending_decoded_reuses, before.pending_decoded_reuses);
    assert_eq!(
        after.texture_descriptors_validated,
        before.texture_descriptors_validated
    );
    assert_eq!(after.texture_fingerprints, before.texture_fingerprints);
    assert_eq!(
        after.material_slots_prepared - before.material_slots_prepared,
        100
    );
    assert!((after.material_signature_bytes - before.material_signature_bytes) <= 100 * 1024);
    assert_eq!(
        renderer.shared_pool_stats().0.allocations,
        geometry_stats.allocations
    );
    assert_eq!(
        renderer.consumer().stats().working_set_bytes,
        logical.working_set_bytes + renderer.stats().material_upload_bytes
    );
    assert_eq!(source.reads.get(), 0);
    let scalar = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    assert_ne!(scalar, baseline);
    let owner = renderer.prepared_material_owner().unwrap();
    let slot = renderer.prepared_material_slot(&owner, current).unwrap();
    let generation = renderer.stats().update_generation;
    assert!(
        !renderer
            .begin_streamed_materials(
                &owner,
                &[MaterialReplacement {
                    slot: slot.clone(),
                    source: current,
                    bindings: MaterialBindingUpdate::Retain
                }],
                &source
            )
            .unwrap()
            .pending
    );
    assert_eq!(renderer.stats().update_generation, generation);
    // New source identity with equal GPU bytes still commits metadata, with no uniform upload.
    let metadata_only = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    source
        .materials
        .insert(metadata_only, source.materials[&current].clone());
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot: slot.clone(),
                source: metadata_only,
                bindings: MaterialBindingUpdate::Retain,
            }],
            &source,
        )
        .unwrap();
    let mut zero = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 0,
    });
    assert!(
        renderer
            .finish_streamed_uploads_with_budget(&mut zero)
            .unwrap()
    );
    assert_eq!(zero.stats().dynamic_upload_reserved_bytes, 0);
    assert!(renderer.material_slot_source(&slot).is_err());
    current = metadata_only;
    let owner = renderer.prepared_material_owner().unwrap();
    let slot = renderer.prepared_material_slot(&owner, current).unwrap();
    let second_slot = renderer.prepared_material_slot(&owner, second).unwrap();
    let bad_second = ResourceVersion {
        asset: second.asset,
        revision: ids.generate(),
    };
    let mut body = original_body.clone();
    body.textures[0].uv_set = 3;
    source.materials.insert(bad_second, body);
    let first_legal = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    let mut body = original_body.clone();
    body.model = MaterialModel::Unlit {
        color: [0.2, 1., 1., 1.],
    };
    source.materials.insert(first_legal, body);
    let batch_generation = renderer.stats().update_generation;
    assert!(
        renderer
            .begin_streamed_materials(
                &owner,
                &[
                    MaterialReplacement {
                        slot: slot.clone(),
                        source: first_legal,
                        bindings: MaterialBindingUpdate::Retain
                    },
                    MaterialReplacement {
                        slot: second_slot,
                        source: bad_second,
                        bindings: MaterialBindingUpdate::Resolve
                    }
                ],
                &source
            )
            .is_err()
    );
    assert_eq!(renderer.stats().update_generation, batch_generation);
    assert!(!renderer.streamed_status().pending);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &target, camera()).await,
        scalar
    );
    let duplicated = MaterialReplacement {
        slot: slot.clone(),
        source: current,
        bindings: MaterialBindingUpdate::Retain,
    };
    assert!(
        renderer
            .begin_streamed_materials(&owner, &[duplicated.clone(), duplicated], &source)
            .is_err()
    );
    let small_candidate = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    let mut small_body = original_body.clone();
    small_body.model = MaterialModel::Unlit {
        color: [0.1, 1., 1., 1.],
    };
    source.materials.insert(small_candidate, small_body);
    let gen_before_refusal = renderer.stats().update_generation;
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot: slot.clone(),
                source: small_candidate,
                bindings: MaterialBindingUpdate::Retain,
            }],
            &source,
        )
        .unwrap();
    let mut tiny = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 1,
    });
    assert!(matches!(
        renderer.finish_streamed_uploads_with_budget(&mut tiny),
        Err(StreamedResourceError::CommitBudgetExceeded { .. })
    ));
    assert!(!renderer.streamed_status().pending);
    assert_eq!(renderer.stats().update_generation, gen_before_refusal);
    // An unsubmitted newer candidate cancelled by returning to the current material must not install later.
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot: slot.clone(),
                source: small_candidate,
                bindings: MaterialBindingUpdate::Retain,
            }],
            &source,
        )
        .unwrap();
    assert!(
        !renderer
            .begin_streamed_materials(
                &owner,
                &[MaterialReplacement {
                    slot: slot.clone(),
                    source: current,
                    bindings: MaterialBindingUpdate::Retain
                }],
                &source
            )
            .unwrap()
            .pending
    );
    assert_eq!(renderer.stats().update_generation, gen_before_refusal);
    // Failure in all-fields validation keeps the complete accepted frame and generation.
    let owner = renderer.prepared_material_owner().unwrap();
    let slot = renderer.prepared_material_slot(&owner, current).unwrap();
    let bad = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    let mut body = original_body.clone();
    body.textures[0].uv_set = 3;
    source.materials.insert(bad, body);
    assert!(
        renderer
            .begin_streamed_materials(
                &owner,
                &[MaterialReplacement {
                    slot: slot.clone(),
                    source: bad,
                    bindings: MaterialBindingUpdate::Resolve
                }],
                &source
            )
            .is_err()
    );
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &target, camera()).await,
        scalar
    );
    let replacement = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    let texture = version(&mut ids);
    let pixels_b = [10u8, 220, 20, 255].repeat(64 * 64);
    let mut descriptor = texture_descriptors.values().next().unwrap().clone();
    descriptor.blocks[0].blob = BlobId::for_bytes(&pixels_b);
    let verified = Arc::new(
        descriptor
            .decode_verified_mips(1024 * 1024, |_| Some(pixels_b.as_slice()))
            .unwrap(),
    );
    source.textures.insert(texture, descriptor);
    source.verified_mips.insert(texture, verified);
    source.heads.insert(texture.asset, texture);
    let mut body = original_body.clone();
    body.textures[0].texture = reference(texture);
    source.materials.insert(replacement, body);
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot: slot.clone(),
                source: replacement,
                bindings: MaterialBindingUpdate::Resolve,
            }],
            &source,
        )
        .unwrap();
    let pending = renderer.streamed_status();
    assert!(pending.pending);
    // Empty intent does not cancel a pending texture replacement.
    assert_eq!(
        renderer
            .begin_streamed_materials(&owner, &[], &source)
            .unwrap(),
        pending
    );
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &target, camera()).await,
        scalar
    );
    settle_materials(&ctx, &mut renderer).await;
    let texture_result = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    assert_ne!(texture_result, scalar);
    assert!(
        texture_result
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[1] > p[0] + 20 && p[3] > 0)
    );
    assert_eq!(renderer.stats().textures, 2);
    assert_eq!(
        renderer.consumer().stats().working_set_bytes,
        logical.working_set_bytes + texture_bytes + renderer.stats().material_upload_bytes
    );
    assert_eq!(
        renderer.preparation_stats().full_draws_examined,
        before.full_draws_examined
    );
    assert_eq!(
        renderer.preparation_stats().geometry_fingerprints,
        before.geometry_fingerprints
    );
    source.textures.extend(texture_descriptors);
    source.verified_mips.extend(texture_mips);
    let owner = renderer.prepared_material_owner().unwrap();
    let slot = renderer
        .prepared_material_slot(&owner, replacement)
        .unwrap();
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot,
                source: original,
                bindings: MaterialBindingUpdate::Resolve,
            }],
            &source,
        )
        .unwrap();
    settle_materials(&ctx, &mut renderer).await;
    let restored = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    assert_eq!(restored, baseline);
    assert_eq!(renderer.stats().textures, 1);
    assert_eq!(
        renderer.consumer().stats().working_set_bytes,
        logical.working_set_bytes
    );
    // Alpha/DS changes use the existing view pipeline and sorting without a resource draw scan.
    let owner = renderer.prepared_material_owner().unwrap();
    let slot = renderer.prepared_material_slot(&owner, original).unwrap();
    let alpha = ResourceVersion {
        asset: original.asset,
        revision: ids.generate(),
    };
    let mut body = original_body.clone();
    body.alpha = AlphaMode::Blend;
    body.double_sided = true;
    body.model = MaterialModel::Unlit {
        color: [1., 1., 1., 0.01],
    };
    source.materials.insert(alpha, body);
    let draw_work = renderer.preparation_stats().full_draws_examined;
    renderer
        .begin_streamed_materials(
            &owner,
            &[MaterialReplacement {
                slot,
                source: alpha,
                bindings: MaterialBindingUpdate::Retain,
            }],
            &source,
        )
        .unwrap();
    settle_materials(&ctx, &mut renderer).await;
    let alpha_pixels = pixels(&ctx, &renderer, &mut view, &target, camera()).await;
    assert_ne!(alpha_pixels, baseline);
    assert!(
        alpha_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[3] < 250)
    );
    assert_eq!(renderer.preparation_stats().full_draws_examined, draw_work);
    if let Ok(directory) = std::env::var("CELL_MATERIAL_ONLY_CAPTURE") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, data) in [
            ("baseline", &baseline),
            ("scalar", &scalar),
            ("texture", &texture_result),
            ("restored", &restored),
            ("alpha-double-sided", &alpha_pixels),
        ] {
            image::save_buffer(
                directory.join(format!("{name}.png")),
                data,
                WIDTH,
                HEIGHT,
                image::ColorType::Rgba8,
            )
            .unwrap();
            std::fs::write(directory.join(format!("{name}.rgba")), data).unwrap();
        }
    }
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; coordinate with Root and run exactly"]
fn material_only_scalar_100_texture_atomicity_and_owner_native() {
    pollster::block_on(acceptance());
}
