//! Dynamic API admission must preserve prepared material and closed-medium facts.
use super::*;
use crate::pathtrace::{
    input::*,
    prepare::{self, PreparedScene},
};
use cell_3d::asset::{DecodedPrimitive, PbrTransmissionProfile};

fn cube(material: TraceMaterial) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "dynamic admission cube".into(),
            geometry: DecodedPrimitive {
                positions: vec![
                    [-1., -1., -1.],
                    [1., -1., -1.],
                    [1., 1., -1.],
                    [-1., 1., -1.],
                    [-1., -1., 1.],
                    [1., -1., 1.],
                    [1., 1., 1.],
                    [-1., 1., 1.],
                ],
                indices: vec![
                    0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1,
                    5, 0, 5, 4, 3, 7, 6, 3, 6, 2,
                ],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![material],
        ..Default::default()
    }
}
fn mixed_anisotropic() -> TraceScene {
    let mut material = TraceMaterial {
        metallic: 1.,
        roughness: 0.5,
        ..Default::default()
    };
    material.extensions.anisotropy.strength = 0.75;
    let mut source = cube(material);
    add_opaque(&mut source);
    source
}
fn closed(subsurface: bool) -> TraceScene {
    let mut material = TraceMaterial {
        double_sided: true,
        ..Default::default()
    };
    if subsurface {
        material.extensions.subsurface.weight = 0.5;
    } else {
        material.base_color = [1.; 4];
        material.extensions.transmission.profile = PbrTransmissionProfile::Solid;
        material.extensions.transmission.factor = 1.;
    }
    let mut source = cube(material);
    add_opaque(&mut source);
    // Two independently qualified closed bodies make a changed pose capable of
    // violating pair containment, alongside an ordinary third instance.
    source.instances[1].world[3][0] = 10.;
    let mut second_closed = source.instances[0].clone();
    second_closed.world[3][0] = 5.;
    source.instances.insert(1, second_closed);
    source
}
fn add_opaque(source: &mut TraceScene) {
    source.materials.push(TraceMaterial::default());
    let mut world = IDENTITY;
    world[3][0] = 5.;
    source.instances.push(TraceInstance {
        mesh: 0,
        material: 1,
        world,
    });
}
fn worlds(source: &TraceScene) -> Vec<Matrix4> {
    source.instances.iter().map(|i| i.world).collect()
}
fn assert_unchanged(before: &PreparedScene, after: &PreparedScene) {
    assert_eq!(before.render_input_digest(), after.render_input_digest());
    assert_eq!(before.bounds(), after.bounds());
    assert_eq!(before.default_camera(), after.default_camera());
    for (abi, count) in [(TraceAbi::Compact4, 3), (TraceAbi::Extended8, 7)] {
        for slot in 0..count {
            assert_eq!(
                before.gpu_scene_bytes(abi, slot),
                after.gpu_scene_bytes(abi, slot)
            );
        }
    }
}

#[test]
fn anisotropic_factor_batch_rejection_keeps_existing_queue_and_canonical_input() {
    let source = mixed_anisotropic();
    let prepared = prepare::prepare(&source).unwrap();
    let canonical = prepared.clone();
    let mut queue = BTreeMap::new();
    queue_material_factor_updates(&prepared, &mut queue, &[(1, 0.25, 0.6)]).unwrap();
    let accepted = queue.clone();
    for (metallic, roughness) in [(1., 0.8), (0.5, 0.5), (1., 0.), (1., 0.5)] {
        // The valid ordinary edit precedes the forbidden one: no partial enqueue.
        let error = queue_material_factor_updates(
            &prepared,
            &mut queue,
            &[(1, 0.75, 0.2), (0, metallic, roughness)],
        )
        .unwrap_err();
        assert!(error.contains("Anisotropic"), "{error}");
        assert_eq!(queue, accepted);
    }
    for updates in [vec![(1, 0.75, 0.2), (99, 0., 0.)], vec![(1, f32::NAN, 0.2)]] {
        assert!(queue_material_factor_updates(&prepared, &mut queue, &updates).is_err());
        assert_eq!(queue, accepted);
    }
    // Ordinary materials in a mixed scene remain patchable and coalesce normally.
    queue_material_factor_updates(&prepared, &mut queue, &[(1, 0.75, 0.2)]).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(&queue[&1][..2], &[0.75, 0.2]);
    assert_eq!(queue[&1][2..], canonical.materials[1].factors[2..]);
    assert_unchanged(&canonical, &prepared);
}

#[test]
fn closed_medium_changed_refits_reject_atomically_but_exact_noops_remain_legal() {
    for subsurface in [false, true] {
        let source = closed(subsurface);
        let base = Arc::new(prepare::prepare(&source).unwrap());
        assert!(base.has_solid());
        let canonical = (*base).clone();
        let original = worlds(&source);
        let estimate = base.estimate_instance_refit_candidate().unwrap();
        let mut exclusive = (*base).clone();
        let exclusive_limit = exclusive
            .estimate_instance_refit()
            .unwrap()
            .managed_peak_bytes;
        for change in 0..4 {
            let mut changed = original.clone();
            match change {
                0 => changed[0][3][2] += 4.,  // Crosses the old camera qualification.
                1 => changed[0][0][0] *= 1.5, // Changes shell/offset geometry.
                2 => changed[0][3][0] += 5.,  // Intersects the other frozen body.
                _ => changed[2][3][0] += 0.5, // Conservatively reject mixed-scene refits too.
            }
            let error = PreparedScene::prepare_instance_refit(
                &base,
                &changed,
                estimate.managed_peak_bytes,
                &|| false,
            )
            .unwrap_err();
            assert!(error.contains("fresh geometry/containment"), "{error}");
            let error = exclusive
                .refit_instances_with_cancel(&changed, exclusive_limit, &|| false)
                .unwrap_err();
            assert!(error.contains("fresh geometry/containment"), "{error}");
            assert_unchanged(&canonical, &base);
            assert_unchanged(&canonical, &exclusive);
        }
        let noop = PreparedScene::prepare_instance_refit(
            &base,
            &original,
            estimate.managed_peak_bytes,
            &|| false,
        )
        .unwrap();
        assert!(Arc::ptr_eq(noop.base_scene(), &base));
        assert_eq!(noop.statistics().changed_instances, 0);
        let stats = exclusive
            .refit_instances_with_cancel(&original, exclusive_limit, &|| false)
            .unwrap();
        assert_eq!(stats.changed_instances, 0);
        assert_eq!(stats.refitted_nodes, 0);
        assert_unchanged(&canonical, &exclusive);
    }
}

#[test]
fn ordinary_opaque_refits_still_update_exclusive_and_shared_candidate() {
    let source = cube(TraceMaterial::default());
    let base = Arc::new(prepare::prepare(&source).unwrap());
    let mut changed = worlds(&source);
    changed[0][3][0] += 0.5;
    let limit = base
        .estimate_instance_refit_candidate()
        .unwrap()
        .managed_peak_bytes;
    let candidate =
        PreparedScene::prepare_instance_refit(&base, &changed, limit, &|| false).unwrap();
    assert_eq!(candidate.statistics().changed_instances, 1);
    let mut exclusive = (*base).clone();
    let limit = exclusive
        .estimate_instance_refit()
        .unwrap()
        .managed_peak_bytes;
    assert_eq!(
        exclusive
            .refit_instances_with_cancel(&changed, limit, &|| false)
            .unwrap()
            .changed_instances,
        1
    );
    assert_ne!(base.render_input_digest(), exclusive.render_input_digest());
    assert_eq!(candidate.bounds(), exclusive.bounds());
}

#[cfg(not(target_arch = "wasm32"))]
fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    use crate::core::device_profile::{self, GpuRequirements};
    let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .expect("dynamic admission regression requires a real GPU");
        eprintln!("dynamic admission {abi:?}: {:?}", adapter.get_info());
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "actual GPU Job render/readback; coordinate with the shared GPU queue"]
fn dynamic_job_rejections_keep_pending_factors_epoch_tag_and_refit_state_two_abis() {
    use crate::pathtrace::job::RenderJob;
    use std::time::{Duration, Instant};
    let mut source = mixed_anisotropic();
    source.environment.pixels.fill([0.5; 3]);
    let base = Arc::new(prepare::prepare(&source).unwrap());
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let mut job = RenderJob::new_with_abi(
            domain.clone(),
            base.clone(),
            base.default_camera(),
            64,
            64,
            4,
            abi,
        )
        .unwrap();
        job.set_material_factors_tagged(&[(1, 0.25, 0.6)], 41)
            .unwrap();
        let queued = job.tracer.pending_material_patches.clone();
        let epoch = job.tracer.epoch;
        let progress = job.tracer.preparation_progress();
        for entry in 0..3 {
            let updates = [(1, 0.5, 0.3), (0, 1., 0.8)];
            let result = match entry {
                0 => job.tracer.queue_material_factors(&updates),
                1 => job.set_material_factors(&updates),
                _ => job.set_material_factors_tagged(&updates, 99),
            };
            assert!(result.unwrap_err().contains("Anisotropic"));
            assert_eq!(job.tracer.pending_material_patches, queued);
            assert_eq!(job.tracer.epoch, epoch);
            assert_eq!(job.tracer.host_view_tag, 41);
            assert_eq!(job.tracer.preparation_progress(), progress);
            assert!(job.tracer.material_patch_receipt.is_none());
            assert!(!job.tracer.instance_refit_pending());
        }
        // Finish the retained legal ordinary patch through actual tracked work.
        // Queue completion is installed only after submit_tracked succeeds.
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut submissions = 0;
        let mut sampling_batches = 0;
        while !job.is_complete() {
            assert!(Instant::now() < deadline, "dynamic material Job watchdog");
            domain.device().poll(wgpu::PollType::Poll).unwrap();
            job.retire_completed().unwrap();
            if job.is_complete() {
                break;
            }
            if job.needs_encode() {
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = FrameResourceBudget::default();
                if let Some(batch) = job
                    .encode_next(&mut encoder, &mut pins, &mut budget)
                    .unwrap()
                {
                    sampling_batches += u32::from(batch.sampling_tile().is_some());
                    domain.submit_tracked(encoder.finish(), pins).unwrap();
                    domain
                        .queue()
                        .on_submitted_work_done(batch.into_completion());
                    submissions += 1;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(submissions > 0 && sampling_batches > 0);
        let completed = job
            .image
            .as_ref()
            .expect("completed Job must retain its real readback")
            .clone();
        assert_eq!((completed.width, completed.height), (64, 64));
        assert_eq!(completed.pixels.len(), 64 * 64);
        assert!(completed.samples.iter().all(|&spp| spp == 4));
        assert!(completed.pixels.iter().flatten().all(|v| v.is_finite()));
        let normals = completed
            .normals
            .as_ref()
            .expect("actual primary hit guides");
        let geometry_pixels = normals
            .iter()
            .filter(|n| n.iter().map(|v| v * v).sum::<f32>() > 0.25)
            .count();
        assert!(geometry_pixels > 64 && geometry_pixels < completed.pixels.len());
        assert!(
            completed
                .pixels
                .iter()
                .zip(normals)
                .any(|(p, n)| n.iter().map(|v| v * v).sum::<f32>() > 0.25
                    && p[..3].iter().any(|&v| v > 0.)),
            "the real render must contain lit geometry, not only environment pixels"
        );
        assert_eq!(completed.invalid_samples, 0);
        assert_eq!(completed.diagnostics.bits(), 0);
        completed.validate_diagnostics().unwrap();
        assert!(job.tracer.pending_material_patches.is_empty());
        assert!(job.tracer.material_patch_receipt.is_none());
        let finished_epoch = job.tracer.epoch;
        let finished_tag = job.tracer.host_view_tag;
        let finished_pixels: Vec<[u32; 4]> = completed
            .pixels
            .iter()
            .map(|p| p.map(f32::to_bits))
            .collect();
        // A rejected write after completion must retain the exact image owner
        // and must not schedule a reset, invalidate the tag or clear the front.
        for entry in 0..3 {
            let updates = [(1, 0.75, 0.2), (0, 0.5, 0.5)];
            let result = match entry {
                0 => job.tracer.queue_material_factors(&updates),
                1 => job.set_material_factors(&updates),
                _ => job.set_material_factors_tagged(&updates, 99),
            };
            assert!(result.unwrap_err().contains("Anisotropic"));
            assert!(Arc::ptr_eq(job.image.as_ref().unwrap(), &completed));
            assert_eq!(
                job.image
                    .as_ref()
                    .unwrap()
                    .pixels
                    .iter()
                    .map(|p| p.map(f32::to_bits))
                    .collect::<Vec<_>>(),
                finished_pixels
            );
            assert_eq!(job.tracer.epoch, finished_epoch);
            assert_eq!(job.tracer.host_view_tag, finished_tag);
            assert_eq!(finished_tag, 41);
            assert!(job.is_complete());
            assert!(!job.needs_encode());
            assert!(job.tracer.pending_material_patches.is_empty());
            assert!(job.tracer.material_patch_receipt.is_none());
            assert!(!job.tracer.instance_refit_pending());
        }
        if let Some(output) = std::env::var_os("CELL_PATHTRACE_DYNAMIC_CAPTURE_DIR") {
            let output = std::path::PathBuf::from(output);
            assert!(output.starts_with("/Volumes/App/codex"));
            std::fs::create_dir_all(&output).unwrap();
            let label = if abi == TraceAbi::Compact4 {
                "compact4"
            } else {
                "extended8"
            };
            image::save_buffer_with_format(
                output.join(format!("dynamic-admission-{label}.png")),
                &completed.tone_mapped_rgba8(0.),
                completed.width,
                completed.height,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            )
            .unwrap();
            let stats = format!(
                "abi={abi:?} width={} height={} spp={} invalid={} diagnostic={} geometry_pixels={} submissions={submissions} sampling_batches={sampling_batches} epoch={finished_epoch} tag={finished_tag} rejected_after_completion=3 image_owner_retained=true\n",
                completed.width,
                completed.height,
                completed.min_spp(),
                completed.invalid_samples,
                completed.diagnostics.bits(),
                geometry_pixels,
            );
            std::fs::write(
                output.join(format!("dynamic-admission-{label}.txt")),
                &stats,
            )
            .unwrap();
            eprintln!("{stats}");
        }
        drop(job);
        // Only exact base-return candidates can be produced for closed media.
        // Exercise the direct Job, tagged Job and delayed-request Job entry points.
        for subsurface in [false, true] {
            let source = closed(subsurface);
            let base = Arc::new(prepare::prepare(&source).unwrap());
            let limit = base
                .estimate_instance_refit_candidate()
                .unwrap()
                .managed_peak_bytes;
            let noop = Arc::new(
                PreparedScene::prepare_instance_refit(&base, &worlds(&source), limit, &|| false)
                    .unwrap(),
            );
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                base.clone(),
                base.default_camera(),
                8,
                8,
                1,
                abi,
            )
            .unwrap();
            let epoch = job.tracer.epoch;
            assert!(!job.set_instance_refit(noop.clone()).unwrap());
            assert!(!job.set_instance_refit_tagged(noop.clone(), 17).unwrap());
            let request = job.begin_instance_refit_request().unwrap();
            assert!(
                !job.apply_instance_refit_request(&request, noop, 19)
                    .unwrap()
            );
            assert!(!job.tracer.instance_refit_pending());
            assert!(job.tracer.applied_instance_refit().is_none());
            assert_eq!(job.tracer.epoch, epoch);
            assert_eq!(job.tracer.host_view_tag, 0);
        }
    }
}
