//! Native pose artifact integration. GPU comparisons are same-device exact bits;
//! they do not prove general radiometry, screen presentation or Project authoring.
#![cfg(not(target_arch = "wasm32"))]

use cell_3d::render_recipe::{RecipeDenoise, RecipeDisplayProfile, RecipeSampling};
use raytrace::{
    cpu_budget::{CpuBudget, CpuOwned, host_cpu_budget},
    loader::{self, EnvironmentSource, LoadRequest, LoadedScene, ModelSource},
    snapshot::{
        self, CameraSelection, RenderJobSnapshot, SnapshotCapture, SnapshotEnvironment,
        SnapshotModel,
        instance_pose::{
            PoseDescription, PoseOverride, PreparedInstancePose, SharedPreparedInstancePose,
        },
    },
    stage::StageOptions,
};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
    },
    pathtrace::{
        TraceAbi,
        job::RenderJob,
        tracer::{TraceImage, TraceSettings},
    },
};
use serde_json::{Value, json};
use std::{
    mem::size_of,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

static SERIAL: Mutex<()> = Mutex::new(());
const SIZE: u32 = 64;
const SPP: u32 = 4;

fn load(materials: bool) -> LoadedScene {
    loader::load(
        LoadRequest {
            texture_edge: 512,
            model: if materials {
                ModelSource::Materials
            } else {
                ModelSource::Cornell
            },
            environment: EnvironmentSource::Original,
            stage: StageOptions::default(),
            selected_scene: None,
            source_views: None,
            frozen_model: None,
            canonical: None,
        },
        &|| false,
    )
    .unwrap()
}

fn description(loaded: &LoadedScene) -> PoseDescription {
    let last = loaded.scene.instances.len() - 1;
    let overrides = [last - 1, last]
        .into_iter()
        .enumerate()
        .map(|(i, ordinal)| {
            let mut world = loaded.scene.instances[ordinal].world;
            for axis in 0..3 {
                world[0][axis] *= if i == 0 { -0.85 } else { 1.1 };
                world[1][axis] *= 1.15;
                world[2][axis] *= 0.7;
            }
            world[3][0] += if i == 0 { -0.13 } else { 0.17 };
            world[3][2] += 0.11;
            PoseOverride::new(ordinal as u32, world).unwrap()
        })
        .collect();
    PoseDescription { overrides }
}

fn settings() -> TraceSettings {
    TraceSettings {
        seed: 137,
        sampling: RecipeSampling::CounterHash,
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 3,
        background_mode: 4,
        ..Default::default()
    }
}

fn capture(
    loaded: &LoadedScene,
    materials: bool,
    pose: Option<SharedPreparedInstancePose>,
) -> CpuOwned<SnapshotCapture> {
    let target = loaded.scene.instances.last().unwrap().material;
    let parameters = snapshot::parameters(
        loaded.prepared.default_camera(),
        loaded.prepared.origin(),
        settings(),
        (SIZE, SIZE),
        SPP,
        257,
        0.25,
        RecipeDisplayProfile::NarkowiczFit,
        RecipeDenoise::Off,
        &StageOptions::default(),
        &[(target, 0.35, 0.55)],
    )
    .unwrap();
    let make = || {
        Ok((
            if materials {
                SnapshotModel::Materials
            } else {
                SnapshotModel::Cornell
            },
            SnapshotEnvironment::Original,
            CameraSelection::Custom,
            parameters,
            loaded.prepared.clone(),
        ))
    };
    match pose {
        Some(pose) => {
            SnapshotCapture::new_with_instance_pose(host_cpu_budget(), pose, make).unwrap()
        }
        None => SnapshotCapture::new(host_cpu_budget(), make).unwrap(),
    }
}

fn value(snapshot: &RenderJobSnapshot) -> Value {
    let bytes = snapshot.encode(host_cpu_budget()).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn decode(value: &Value) -> Result<CpuOwned<RenderJobSnapshot>, String> {
    RenderJobSnapshot::decode(
        &serde_json::to_vec(value).unwrap(),
        host_cpu_budget(),
        &|| false,
    )
}
fn hex(bytes: [u8; 32]) -> String {
    bytes.iter().map(|v| format!("{v:02x}")).collect()
}

fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    let slots = match abi {
        TraceAbi::Compact4 => 4,
        TraceAbi::Extended8 => 8,
    };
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
            .expect("pose artifact GPU adapter");
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        eprintln!("pose snapshot EXACT{slots}: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

fn new_job(
    domain: &Arc<DeviceResources>,
    loaded: &LoadedScene,
    pose: &PreparedInstancePose,
    snapshot: &RenderJobSnapshot,
    abi: TraceAbi,
) -> RenderJob {
    let camera = snapshot::camera(&snapshot.parameters, loaded.prepared.origin()).unwrap();
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        loaded.prepared.clone(),
        camera,
        SIZE,
        SIZE,
        SPP,
        abi,
    )
    .unwrap();
    assert!(job.tracer.applied_prepared_input_digest().is_err());
    job.settings =
        snapshot::trace_settings_at(&snapshot.parameters, loaded.prepared.origin()).unwrap();
    let patches: Vec<_> = snapshot
        .parameters
        .material_overrides
        .iter()
        .map(|p| (p.index as usize, p.metallic, p.roughness))
        .collect();
    job.set_material_factors(&patches).unwrap();
    assert!(
        job.set_instance_refit_tagged(pose.candidate().clone(), 17)
            .unwrap()
    );
    job.tile_pixels = snapshot.parameters.output.batch_pixels;
    job.presentation_enabled = false;
    job
}

fn finish(job: &mut RenderJob) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "pose replay watchdog");
        job.domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if job.needs_encode() {
            let mut encoder = job
                .domain
                .device()
                .create_command_encoder(&Default::default());
            let mut pins = job.domain.new_frame().unwrap();
            if let Some(batch) = job
                .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
                .unwrap()
            {
                job.domain.submit_tracked(encoder.finish(), pins).unwrap();
                job.domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (SIZE, SIZE));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == SPP));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert!(image.albedo.is_some() && image.normals.is_some());
    image
}

fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len());
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "{label} {index}");
    }
}

/// An actual PNG encoder is used only after the completed job's applied digest
/// matches the frozen artifact. This is output qualification, not screen time.
fn qualified_png(job: &RenderJob, snapshot: &RenderJobSnapshot) -> Result<Vec<u8>, String> {
    if !job.is_complete() {
        return Err("job is incomplete".into());
    }
    if hex(job.tracer.applied_prepared_input_digest()?)
        != snapshot.effective_prepared_input_sha256()
    {
        return Err("applied pose digest differs from frozen output".into());
    }
    let image = job.image.as_ref().ok_or("missing image")?;
    if image.epoch != job.tracer.epoch() {
        return Err("image epoch differs".into());
    }
    let rgba = image
        .tone_mapped_rgba8_profile_admitted(
            snapshot.parameters.output.exposure_ev,
            snapshot.parameters.output.display_profile,
            |_| Ok(()),
        )
        .map_err(|e| e.to_string())?
        .0;
    let mut png = vec![];
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &rgba,
        image.width,
        image.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| e.to_string())?;
    Ok(png)
}

#[test]
#[ignore = "requires an actual GPU; run explicitly and serially"]
fn actual_pose_snapshot_replay_four_and_eight_match_raw_guides_samples_and_png() {
    let _serial = SERIAL.lock().unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scope = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        for materials in [false, true] {
            let loaded = load(materials);
            let base_digest = loaded.prepared.render_input_digest();
            let source_worlds: Vec<_> = loaded
                .scene
                .instances
                .iter()
                .map(|v| v.world.map(|v| v.map(f64::to_bits)))
                .collect();
            let desired = description(&loaded);
            let pair = SharedPreparedInstancePose::new(
                desired
                    .prepare_bound(&loaded, host_cpu_budget(), &|| false)
                    .unwrap(),
                host_cpu_budget(),
            )
            .unwrap();
            let snapshot = capture(&loaded, materials, Some(pair.clone()))
                .freeze_with_abi(host_cpu_budget(), abi)
                .unwrap();
            assert!(snapshot.has_instance_pose()); // Desired artifact precedes any encoded work.
            let bytes = snapshot.encode(host_cpu_budget()).unwrap();
            let decoded = RenderJobSnapshot::decode(&bytes, host_cpu_budget(), &|| false).unwrap();
            let replay = decoded
                .load(
                    Path::new("/Volumes/App/codex/Cell-raytrace-qa/rt4p"),
                    &|| false,
                )
                .unwrap();
            assert_eq!(replay.prepared.render_input_digest(), base_digest);
            assert_eq!(loaded.prepared.render_input_digest(), base_digest);
            assert_eq!(
                loaded
                    .scene
                    .instances
                    .iter()
                    .map(|v| v.world.map(|v| v.map(f64::to_bits)))
                    .collect::<Vec<_>>(),
                source_worlds
            );
            let replay_pose = SharedPreparedInstancePose::new(
                decoded
                    .prepare_pose(&replay, host_cpu_budget(), &|| false)
                    .unwrap()
                    .unwrap(),
                host_cpu_budget(),
            )
            .unwrap();
            assert_eq!(replay_pose.description(), pair.description());
            assert_eq!(
                hex(replay_pose.candidate().render_input_digest()),
                decoded.effective_prepared_input_sha256()
            );
            assert_eq!(snapshot.parameters, decoded.parameters);
            assert!(!snapshot.parameters.material_overrides.is_empty());
            let mut original_job = new_job(&domain, &loaded, &pair, &snapshot, abi);
            let mut replay_job = new_job(&domain, &replay, &replay_pose, &decoded, abi);
            assert!(qualified_png(&original_job, &snapshot).is_err());
            let original = finish(&mut original_job);
            let replay_image = finish(&mut replay_job);
            assert_eq!(original.samples, replay_image.samples);
            bits(&original.pixels, &replay_image.pixels, "Raw");
            bits(
                original.albedo.as_ref().unwrap(),
                replay_image.albedo.as_ref().unwrap(),
                "albedo",
            );
            bits(
                original.normals.as_ref().unwrap(),
                replay_image.normals.as_ref().unwrap(),
                "normal",
            );
            assert_eq!(
                qualified_png(&original_job, &snapshot).unwrap(),
                qualified_png(&replay_job, &decoded).unwrap()
            );
            if let Some(output) = std::env::var_os("CELL_RT6_REPLAY_OUTPUT") {
                let path = std::path::PathBuf::from(output).join(format!(
                    "{abi:?}-{}",
                    if materials { "materials" } else { "cornell" }
                ));
                std::fs::create_dir_all(&path).unwrap();
                std::fs::write(path.join("snapshot.json"), &*bytes).unwrap();
                for (name, source) in render::pathtrace::shader_sources_for_abi(abi) {
                    std::fs::write(path.join(format!("{name}.wgsl")), source).unwrap();
                }
                for (name, image) in [("original", &original), ("replay", &replay_image)] {
                    std::fs::write(
                        path.join(format!("{name}.rgba32le")),
                        bytemuck::cast_slice(&image.pixels),
                    )
                    .unwrap();
                    std::fs::write(
                        path.join(format!("{name}.samples32le")),
                        bytemuck::cast_slice(&image.samples),
                    )
                    .unwrap();
                    std::fs::write(
                        path.join(format!("{name}.albedo32le")),
                        bytemuck::cast_slice(image.albedo.as_ref().unwrap()),
                    )
                    .unwrap();
                    std::fs::write(
                        path.join(format!("{name}.normals32le")),
                        bytemuck::cast_slice(image.normals.as_ref().unwrap()),
                    )
                    .unwrap();
                }
                std::fs::write(
                    path.join("original.png"),
                    qualified_png(&original_job, &snapshot).unwrap(),
                )
                .unwrap();
                std::fs::write(
                    path.join("replay.png"),
                    qualified_png(&replay_job, &decoded).unwrap(),
                )
                .unwrap();
            }
            let mut forged = value(&snapshot);
            forged["instance_pose"]["effective_prepared_input_sha256"] = json!("0".repeat(64));
            let forged = decode(&forged).unwrap();
            assert!(
                qualified_png(&original_job, &forged).is_err(),
                "complete image cannot authorize a different effective pose hash"
            );
        }
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}

#[test]
fn pose_bits_schema_tampering_and_source_qualification_are_strict() {
    let _serial = SERIAL.lock().unwrap();
    let budget = host_cpu_budget();
    let loaded = load(true);
    let mut wanted = description(&loaded);
    let mut world = wanted.overrides[0].world();
    world[0][1] = -0.0;
    world[3][0] = 10_000_000.125;
    wanted.overrides[0] = PoseOverride::new(wanted.overrides[0].source_ordinal, world).unwrap();
    let pair = SharedPreparedInstancePose::new(
        wanted.prepare_bound(&loaded, budget, &|| false).unwrap(),
        budget,
    )
    .unwrap();
    let snapshot = capture(&loaded, true, Some(pair.clone()))
        .freeze(budget)
        .unwrap();
    let raw = value(&snapshot);
    assert_eq!(
        raw["instance_pose"]["description"]["overrides"][0]["world_f64_bits"][0][1],
        json!("8000000000000000")
    );
    assert_eq!(
        raw["instance_pose"]["description"]["overrides"][0]["world_f64_bits"][3][0],
        json!(format!("{:016x}", world[3][0].to_bits()))
    );
    let decoded = decode(&raw).unwrap();
    let replay = decoded
        .load(
            Path::new("/Volumes/App/codex/Cell-raytrace-qa/rt4p"),
            &|| false,
        )
        .unwrap();
    let replay_pair = decoded
        .prepare_pose(&replay, budget, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(replay_pair.description(), &wanted);
    assert_eq!(
        replay_pair.description().overrides[0]
            .world()
            .map(|v| v.map(f64::to_bits)),
        world.map(|v| v.map(f64::to_bits))
    );

    for change in 0..7 {
        let before = budget.stats().unwrap().used;
        let mut bad = raw.clone();
        match change {
            0 => bad["instance_pose"]["description"]["overrides"]
                .as_array_mut()
                .unwrap()
                .swap(0, 1),
            1 => {
                let first = bad["instance_pose"]["description"]["overrides"][0].clone();
                bad["instance_pose"]["description"]["overrides"][1] = first;
            }
            2 => bad["instance_pose"]["description"]["overrides"][0]["unknown"] = json!(true),
            3 => bad["instance_pose"]["description"]["profile"] = json!("unknown"),
            4 => bad["schema_id"] = json!(snapshot::SNAPSHOT_SCHEMA_ID),
            5 => {
                bad.as_object_mut().unwrap().remove("instance_pose");
            }
            6 => {
                bad["instance_pose"]["description"]["overrides"][0]["world_f64_bits"][0][0] =
                    json!("7ff8000000000000")
            }
            _ => unreachable!(),
        }
        assert!(decode(&bad).is_err(), "strict pose decode case {change}");
        assert_eq!(
            budget.stats().unwrap().used,
            before,
            "decode error refunds case {change}"
        );
    }
    let static_snapshot = capture(&loaded, true, None).freeze(budget).unwrap();
    let mut static_as_pose = value(&static_snapshot);
    static_as_pose["schema_id"] = json!(snapshot::POSE_SNAPSHOT_SCHEMA_ID);
    assert!(
        decode(&static_as_pose).is_err(),
        "static cannot use pose schema without pose keys"
    );
    let mut pose_as_static = raw.clone();
    pose_as_static["schema_id"] = json!(snapshot::SNAPSHOT_SCHEMA_ID);
    assert!(
        decode(&pose_as_static).is_err(),
        "pose keys cannot be ignored under static schema"
    );

    for change in 0..3 {
        let mut bad = raw.clone();
        match change {
            0 => bad["instance_pose"]["effective_prepared_input_sha256"] = json!("0".repeat(64)),
            1 => bad["base_prepared_input_sha256"] = json!("0".repeat(64)),
            2 => {
                bad["instance_pose"]["description"]["overrides"][1]["source_ordinal"] =
                    json!(loaded.scene.instances.len() as u32);
            }
            _ => unreachable!(),
        }
        let bad = decode(&bad).unwrap();
        let before = budget.stats().unwrap().used;
        assert!(
            bad.prepare_pose(&loaded, budget, &|| false).is_err(),
            "qualified pose preparation case {change}"
        );
        assert_eq!(
            budget.stats().unwrap().used,
            before,
            "prepare error refunds case {change}"
        );
    }
    let foreign = load(true); // Equal canonical base bytes but another exact owner.
    assert_eq!(
        foreign.prepared.render_input_digest(),
        loaded.prepared.render_input_digest()
    );
    let before = budget.stats().unwrap().used;
    let parameters = static_snapshot.parameters.clone();
    assert!(
        SnapshotCapture::new_with_instance_pose(budget, pair.clone(), || Ok((
            SnapshotModel::Materials,
            SnapshotEnvironment::Original,
            CameraSelection::Custom,
            parameters,
            foreign.prepared.clone()
        )))
        .is_err()
    );
    assert_eq!(
        budget.stats().unwrap().used,
        before,
        "wrong-owner capture failure refunds metadata"
    );
}

#[test]
fn pose_snapshot_limits_cancellation_and_owner_refunds_remain_bounded() {
    let _serial = SERIAL.lock().unwrap();
    let budget = host_cpu_budget();
    let loaded = load(false);
    let desired = description(&loaded);
    let before = budget.stats().unwrap().used;
    assert!(desired.prepare_bound(&loaded, budget, &|| true).is_err());
    assert_eq!(budget.stats().unwrap().used, before);
    let pair = SharedPreparedInstancePose::new(
        desired.prepare_bound(&loaded, budget, &|| false).unwrap(),
        budget,
    )
    .unwrap();
    let snapshot = capture(&loaded, false, Some(pair)).freeze(budget).unwrap();
    let bytes = snapshot.encode(budget).unwrap();
    assert_eq!(snapshot::MAX_SNAPSHOT_BYTES, 256 * 1024);
    assert!(bytes.len() <= snapshot::MAX_SNAPSHOT_BYTES);
    let before = budget.stats().unwrap().used;
    assert!(RenderJobSnapshot::decode(&bytes, budget, &|| true).is_err());
    assert!(snapshot.prepare_pose(&loaded, budget, &|| true).is_err());
    assert!(
        RenderJobSnapshot::decode(
            &vec![b' '; snapshot::MAX_SNAPSHOT_BYTES + 1],
            budget,
            &|| false
        )
        .is_err()
    );
    assert_eq!(budget.stats().unwrap().used, before);
    let small = CpuBudget::new(2 * 1024 * 1024 - 1); // Existing typed metadata phase is not raised.
    assert!(snapshot.encode(&small).is_err());
    assert_eq!(small.stats().unwrap().used, 0);
    assert!(RenderJobSnapshot::decode(&bytes, &small, &|| false).is_err());
    assert_eq!(small.stats().unwrap().used, 0);
    // Leave no incremental allowance in the registered base's own ledger.
    let before = budget.stats().unwrap().used;
    let held = budget
        .reserve(budget.stats().unwrap().limit - before)
        .unwrap();
    assert!(desired.prepare_bound(&loaded, budget, &|| false).is_err());
    assert_eq!(budget.stats().unwrap().used, budget.stats().unwrap().limit);
    drop(held);
    assert_eq!(budget.stats().unwrap().used, before);

    // Sharing admits the outer Arc/container separately from the sealed pair.
    // Aliases retain both charges, and neither final drop can detach the header.
    let header = 2 * size_of::<usize>() + size_of::<CpuOwned<PreparedInstancePose>>()
        - size_of::<PreparedInstancePose>();
    #[cfg(target_pointer_width = "64")]
    assert_eq!(header, 24);
    let baseline = budget.stats().unwrap().used;
    let value = desired.prepare_bound(&loaded, budget, &|| false).unwrap();
    let before_shared = budget.stats().unwrap().used;
    let shared = SharedPreparedInstancePose::new(value, budget).unwrap();
    assert_eq!(budget.stats().unwrap().used, before_shared + header);
    let alias = shared.clone();
    assert_eq!(budget.stats().unwrap().used, before_shared + header);
    drop(shared);
    assert_eq!(budget.stats().unwrap().used, before_shared + header);
    drop(alias);
    assert_eq!(
        budget.stats().unwrap().used,
        baseline,
        "final alias refunds pair/candidate/header"
    );

    // A foreign ledger gets no admission. Keep the independent candidate alias
    // alive so only the rejected moved pair's own payload is allowed to refund.
    let foreign = CpuBudget::new(2 * 1024 * 1024);
    let value = desired.prepare_bound(&loaded, budget, &|| false).unwrap();
    let payload = size_of::<PreparedInstancePose>()
        + value.description().overrides.capacity() * size_of::<PoseOverride>();
    let keep = value.candidate().clone();
    let charged = budget.stats().unwrap().used;
    assert!(SharedPreparedInstancePose::new(value, &foreign).is_err());
    assert_eq!(foreign.stats().unwrap().used, 0);
    assert_eq!(
        budget.stats().unwrap().used,
        charged - payload,
        "foreign refusal preserves old base and retained candidate charges"
    );
    drop(keep);
    assert_eq!(budget.stats().unwrap().used, baseline);

    // Header-1 free bytes are insufficient even though the pair is already
    // owned. The rejected moved pair drops normally; no header is charged.
    let value = desired.prepare_bound(&loaded, budget, &|| false).unwrap();
    let payload = size_of::<PreparedInstancePose>()
        + value.description().overrides.capacity() * size_of::<PoseOverride>();
    let keep = value.candidate().clone();
    let charged = budget.stats().unwrap().used;
    let limit = budget.stats().unwrap().limit;
    let held = budget.reserve(limit - charged - (header - 1)).unwrap();
    assert!(SharedPreparedInstancePose::new(value, budget).is_err());
    assert_eq!(budget.stats().unwrap().used, limit - (header - 1) - payload);
    drop(held);
    assert_eq!(budget.stats().unwrap().used, charged - payload);
    drop(keep);
    assert_eq!(budget.stats().unwrap().used, baseline);
}
