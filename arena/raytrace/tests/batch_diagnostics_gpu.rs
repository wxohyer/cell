//! Core tile metadata and the real Arena advance() diagnostic path. Durations
//! are checked for validity only; watchdogs detect hangs, not performance.
#![cfg(not(target_arch = "wasm32"))]

use cell_3d::asset::DecodedPrimitive;
use raytrace::{input::*, job::RenderJob as HostJob, prepare};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
        gpu_work::GpuWorkPriority,
        resource_budget::FramePins,
    },
    pathtrace::{
        TraceAbi,
        job::{EncodedJobBatch, RenderJob as CoreJob},
        tracer::{TraceImage, TraceSettings, TraceTile},
    },
};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

static SERIAL: Mutex<()> = Mutex::new(());

fn domain() -> Arc<DeviceResources> {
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
            .unwrap();
        eprintln!("batch diagnostics GPU adapter: {:?}", adapter.get_info());
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 8,
                preferred_compute_storage_buffers: 8,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = 8;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, 8);
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

fn scene() -> Arc<prepare::PreparedScene> {
    Arc::new(
        prepare::prepare(&TraceScene {
            meshes: vec![TraceMesh {
                name: "batch metadata plane".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                base_color: [0., 0., 0., 1.],
                metallic: 1.,
                emissive: [0.25, 0.5, 1.],
                ..Default::default()
            }],
            environment: TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![[0.; 3]],
                intensity: 0.,
                rotation: 0.,
            },
            default_camera: TraceCamera {
                position: [0., 0., 2.],
                target: [0.; 3],
                up: [0., 1., 0.],
                projection: TraceProjection::Orthographic { half_height: 1. },
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
    )
}

fn settings() -> TraceSettings {
    TraceSettings {
        seed: 81,
        max_bounces: 1,
        diffuse_bounces: 1,
        glossy_bounces: 1,
        roulette_start: 32,
        background_mode: 4,
        ..Default::default()
    }
}

fn initialized_core(
    domain: &Arc<DeviceResources>,
    scene: &Arc<prepare::PreparedScene>,
    spp: u32,
) -> CoreJob {
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let result = CoreJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        17,
        17,
        spp,
        TraceAbi::Extended8,
    );
    domain.device().poll(wgpu::PollType::Poll).unwrap();
    assert!(
        pollster::block_on(scope.pop()).is_none(),
        "Core pipeline initialization failed"
    );
    let mut job = result.unwrap();
    job.settings = settings();
    job.tile_pixels = 64;
    job
}

/// A narrow direct-Core metadata step, not a replacement for the Arena pump.
fn encode_core(
    job: &mut CoreJob,
    limits: FrameResourceLimits,
) -> (wgpu::CommandEncoder, FramePins, Option<EncodedJobBatch>) {
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::new(limits);
    let batch = job
        .encode_next(&mut encoder, &mut pins, &mut budget)
        .unwrap();
    (encoder, pins, batch)
}

fn submit_core(
    job: &mut CoreJob,
    encoder: wgpu::CommandEncoder,
    pins: FramePins,
    batch: EncodedJobBatch,
) {
    let before = job.completed_spp();
    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
    let complete = batch.into_completion();
    job.domain.queue().on_submitted_work_done(complete);
    assert_eq!(
        job.completed_spp(),
        before,
        "metadata/submission is not completed-sweep authority"
    );
    job.domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
    job.retire_completed().unwrap();
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn core_sampling_metadata_is_actual_tail_work_and_only_completion_advances_spp() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let domain = domain();
    let source = scene();
    let mut job = initialized_core(&domain, &source, 2);
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut tiles = vec![];
    let mut non_sampling = 0;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "Core metadata job stalled");
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if job.is_complete() {
            break;
        }
        let before = job.completed_spp();
        let (encoder, pins, batch) = encode_core(&mut job, Default::default());
        let Some(batch) = batch else {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        let tile = batch.sampling_tile();
        if let Some(tile) = tile {
            tiles.push(tile);
        } else {
            non_sampling += 1;
        }
        assert_eq!(
            job.completed_spp(),
            before,
            "frozen tile metadata cannot claim completion"
        );
        submit_core(&mut job, encoder, pins, batch);
        let expected =
            before + u32::from(tile.is_some_and(|tile| tile.start + tile.count == 17 * 17));
        assert_eq!(job.completed_spp(), expected);
    }
    let sweep = [
        TraceTile {
            start: 0,
            count: 64,
        },
        TraceTile {
            start: 64,
            count: 64,
        },
        TraceTile {
            start: 128,
            count: 64,
        },
        TraceTile {
            start: 192,
            count: 64,
        },
        TraceTile {
            start: 256,
            count: 33,
        },
    ];
    assert_eq!(tiles, sweep.repeat(2));
    assert_eq!(
        tiles.iter().map(|tile| u64::from(tile.count)).sum::<u64>(),
        17 * 17 * 2
    );
    assert!(
        non_sampling >= 2,
        "upload and readback must not masquerade as sample tiles"
    );
    assert!(job.image.as_ref().unwrap().samples.iter().all(|n| *n == 2));
    assert_eq!(job.image.as_ref().unwrap().invalid_samples, 0);
    assert!(pollster::block_on(scope.pop()).is_none());
    eprintln!("CORE_BATCH_METADATA tiles={tiles:?}, non_sampling={non_sampling}");
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn zero_budget_has_no_sample_metadata_and_unsubmitted_sample_guard_remains_abandoned() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let domain = domain();
    let source = scene();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut blocked = initialized_core(&domain, &source, 1);
    let (encoder, pins, batch) = encode_core(
        &mut blocked,
        FrameResourceLimits {
            cpu_prepare_bytes: 0,
            upload_bytes: 0,
        },
    );
    assert!(
        batch
            .as_ref()
            .is_none_or(|batch| batch.sampling_tile().is_none())
    );
    assert_eq!(blocked.completed_spp(), 0);
    assert_eq!(blocked.tracer.preparation_progress().0, 0);
    let had_guard = batch.is_some();
    drop(batch);
    drop(encoder);
    drop(pins);
    if had_guard {
        assert!(
            blocked
                .retire_completed()
                .unwrap_err()
                .contains("abandoned")
        );
    }
    drop(blocked);

    let mut job = initialized_core(&domain, &source, 1);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < deadline, "sampling guard fixture stalled");
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        let (encoder, pins, batch) = encode_core(&mut job, Default::default());
        let Some(batch) = batch else {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        if let Some(tile) = batch.sampling_tile() {
            assert_eq!(
                tile,
                TraceTile {
                    start: 0,
                    count: 64
                }
            );
            let before = job.completed_spp();
            drop(batch);
            drop(encoder);
            drop(pins);
            assert!(job.retire_completed().unwrap_err().contains("abandoned"));
            assert_eq!(job.completed_spp(), before);
            assert_eq!(before, 0);
            assert!(job.cancelled && !job.pending());
            break;
        }
        submit_core(&mut job, encoder, pins, batch);
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

fn initialized_host(
    domain: &Arc<DeviceResources>,
    scene: &Arc<prepare::PreparedScene>,
    diagnostics: bool,
) -> HostJob {
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let result = HostJob::new_with_priority(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        512,
        512,
        2,
        GpuWorkPriority::Background,
    );
    domain.device().poll(wgpu::PollType::Poll).unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
    let mut job = result.unwrap();
    job.settings = settings();
    job.tile_pixels = 1_048_576;
    if diagnostics {
        job.enable_batch_diagnostics().unwrap();
    } else {
        assert!(job.batch_diagnostics().is_none());
    }
    job
}

fn finish_host(job: &mut HostJob) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "Host batch diagnostics job stalled"
        );
        // Use the existing production Host pump, including priority quantum,
        // image admission and diagnostic completion callback; do not duplicate it.
        job.advance().unwrap();
        assert_eq!(
            job.tile_pixels, 1_048_576,
            "Host must restore the requested tile after encoding"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (512, 512));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|count| *count == 2));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    image
}

fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len());
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "{label}: pixel {index}, channel {channel}"
            );
        }
    }
}
fn count(value: &Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(Value::as_u64)
        .unwrap_or_else(|| panic!("missing unsigned {key}: {value}"))
}
fn finite_nonnegative_numbers(value: &Value) {
    match value {
        Value::Number(number) => {
            let number = number.as_f64().unwrap();
            assert!(number.is_finite() && number >= 0.);
        }
        Value::Array(values) => values.iter().for_each(finite_nonnegative_numbers),
        Value::Object(values) => values.values().for_each(finite_nonnegative_numbers),
        _ => {}
    }
}

fn duration_counts(class: &Value, expected: u64) {
    for name in [
        "encode_and_finish",
        "submit_call",
        "submit_to_callback",
        "callback_to_observed",
        "submit_to_observed",
    ] {
        let summary = &class[name];
        assert_eq!(count(summary, "count"), expected, "{name}: {summary}");
        assert_eq!(count(summary, "overflow_samples"), 0);
        let value = |key: &str| {
            summary[key]
                .as_f64()
                .unwrap_or_else(|| panic!("missing duration {name}.{key}: {summary}"))
        };
        let min = value("min_seconds");
        let mean = value("mean_seconds");
        let max = value("max_seconds");
        assert!(min <= mean && mean <= max, "{name}: {summary}");
        let p50 = value("p50_upper_seconds");
        let p95 = value("p95_upper_seconds");
        let p99 = value("p99_upper_seconds");
        assert!(min <= p50 && p50 <= p95 && p95 <= p99);
    }
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn background_diagnostics_freeze_actual_quantum_and_do_not_change_output_bits() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let domain = domain();
    let source = scene();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut off = initialized_host(&domain, &source, false);
    let reference = finish_host(&mut off);
    assert!(off.batch_diagnostics().is_none());
    let mut on = initialized_host(&domain, &source, true);
    let actual = finish_host(&mut on);
    bits(&reference.pixels, &actual.pixels, "beauty/coverage");
    bits(
        reference.albedo.as_ref().unwrap(),
        actual.albedo.as_ref().unwrap(),
        "albedo guide",
    );
    bits(
        reference.normals.as_ref().unwrap(),
        actual.normals.as_ref().unwrap(),
        "normal guide",
    );
    assert_eq!(reference.samples, actual.samples);
    // Getter observes the completion mailbox; no speed threshold is asserted.
    let snapshot =
        serde_json::to_value(on.batch_diagnostics().expect("enabled diagnostics")).unwrap();
    assert_eq!(snapshot["valid"], true);
    assert_eq!(count(&snapshot, "inconsistent_events"), 0);
    assert_eq!(count(&snapshot, "fallback_observations"), 0);
    assert_eq!(count(&snapshot, "pending_count"), 0);
    finite_nonnegative_numbers(&snapshot);
    let sampling = &snapshot["sampling"];
    let non_sampling = &snapshot["non_sampling"];
    let quantum = u64::from(GpuWorkPriority::Background.pixel_quantum());
    assert_eq!(quantum, 131_072);
    assert_eq!(count(sampling, "max_tile"), quantum);
    assert_eq!(count(sampling, "sample_pixels"), 512 * 512 * 2);
    assert_eq!(count(sampling, "submitted"), 4);
    assert_eq!(count(sampling, "completed"), 4);
    assert_eq!(count(sampling, "observed"), 4);
    let other = count(non_sampling, "submitted");
    assert!(other >= 2, "upload/readback must be counted separately");
    assert_eq!(count(non_sampling, "completed"), other);
    assert_eq!(count(non_sampling, "observed"), other);
    assert_eq!(count(non_sampling, "sample_pixels"), 0);
    assert_eq!(count(non_sampling, "max_tile"), 0);
    duration_counts(sampling, 4);
    duration_counts(non_sampling, other);
    eprintln!("BATCH_DIAGNOSTICS_JSON {snapshot}");
    assert!(pollster::block_on(scope.pop()).is_none());
}
