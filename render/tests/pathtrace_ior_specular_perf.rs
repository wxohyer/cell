//! Fixed workload RT6 GPU performance protocol; intentionally separate from ABI tests.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
#[path = "pathtrace_abi.rs"]
mod abi;
use abi::{GPU_SERIAL, SEED, domain, fixture_with_metallic, initialize_job, settings};
use cell_3d::render_recipe::RecipeSampling;
use render::{
    core::{
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{self, TraceAbi, job::RenderJob, prepare},
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Fixed RT6 comparison protocol. Run two frozen executables through the
/// external ABBA controller; only one process receives a `sample` at a time.
/// Callback timings include host polling and are not hardware GPU timestamps.
#[test]
#[ignore = "30 warm 256x256/64SPP Jobs, then stdin-driven RT6 steady measurement"]
fn measure_ior_specular_steady_protocol() {
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, Write};
    let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let output = std::path::PathBuf::from(
        std::env::var_os("CELL_RT6_PERF_OUTPUT")
            .expect("explicit performance output directory required"),
    );
    let abi = match std::env::var("CELL_RT6_PERF_ABI").unwrap().as_str() {
        "compact4" => TraceAbi::Compact4,
        "extended8" => TraceAbi::Extended8,
        _ => panic!("ABI must be exact"),
    };
    let sampling = match std::env::var("CELL_RT6_PERF_SAMPLING").unwrap().as_str() {
        "counter-hash" => RecipeSampling::CounterHash,
        "sobol4" => RecipeSampling::Sobol4,
        _ => panic!("sampler must be exact"),
    };
    let metallic: f32 = std::env::var("CELL_RT6_PERF_METALLIC")
        .unwrap()
        .parse()
        .unwrap();
    assert!(metallic == 0. || metallic == 1.);
    assert_eq!(std::env::var("CELL_RT6_PERF_STDIN").as_deref(), Ok("1"));
    std::fs::create_dir_all(&output).unwrap();
    let mode = std::env::var("CELL_RT6_PERF_MODE").unwrap_or_else(|_| "steady".into());
    assert!(mode == "steady" || mode == "cold");
    let domain_start = Instant::now();
    let domain = domain(if abi == TraceAbi::Compact4 { 4 } else { 8 });
    let domain_ns = domain_start.elapsed().as_nanos();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let prepare_start = Instant::now();
    let scene = fixture_with_metallic(Some(metallic));
    let prepare_ns = prepare_start.elapsed().as_nanos();
    let mut frozen_settings = settings(&scene, sampling);
    frozen_settings.max_bounces = 6;
    frozen_settings.diffuse_bounces = 6;
    frozen_settings.glossy_bounces = 6;
    let input_material_bytes = std::mem::size_of::<pathtrace::input::TraceMaterial>();
    let input_binding_bytes = std::mem::size_of::<pathtrace::input::TraceTextureBinding>();
    let prepared_retained_bytes = scene.retained_cpu_bytes().unwrap();
    let profile = format!(
        "abi={abi:?}\nsampling={sampling:?}\nmetallic={metallic}\nsize=256x256\nspp=64\nmax_bounces=6\ndiffuse_bounces=6\nglossy_bounces=6\nroulette_start=3\nseed={SEED}\ntile_pixels=65536\nnormal_filter={:?}\nmask_filter={:?}\nsettings_debug={:?}\ncamera_debug={:?}\nmode={mode}\nprepared_profile={}\nshader_sha256={:x}\ninput_sha256={:?}\ndevice_setup_ns={domain_ns}\nprepare_ns={prepare_ns}\ninput_material_bytes={input_material_bytes}\ninput_binding_bytes={input_binding_bytes}\nprepared_retained_bytes={prepared_retained_bytes}\npresentation_enabled=false\ndenoise_enabled=false\nhardware_gpu_time=unavailable\n",
        frozen_settings.normal_filter,
        frozen_settings.mask_filter,
        frozen_settings,
        scene.default_camera(),
        prepare::PREPARED_INPUT_PROFILE,
        Sha256::digest(pathtrace::shader_sources_for_abi(abi)[0].1.as_bytes()),
        scene.render_input_digest()
    );
    std::fs::write(output.join("protocol.txt"), profile).unwrap();
    let mut table = std::fs::File::create(output.join("epochs.csv")).unwrap();
    writeln!(table,"phase,ordinal,job_new_ns,pump_to_readback_ns,first_sample_submit_to_readback_ns,sample_pixels,sampling_batches,non_sampling_batches,sampling_submit_callback_sum_ns,non_sampling_submit_callback_sum_ns,cumulative_source_upload_bytes,raw_sha256").unwrap();
    #[derive(Default)]
    struct Completion {
        sampling: u64,
        other: u64,
    }
    struct Epoch {
        total: u128,
        sampling: u128,
        pixels: u64,
        sample_batches: u32,
        other_batches: u32,
        completion: Completion,
        upload: u64,
        raw: String,
    }
    let pump = |job: &mut RenderJob| {
        let start = Instant::now();
        let mut first_sample = None;
        let mut pixels = 0u64;
        let mut sample_batches = 0u32;
        let mut other_batches = 0u32;
        let completion = Arc::new(Mutex::new(Completion::default()));
        while !job.is_complete() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "fixed epoch exceeded 60 seconds"
            );
            job.domain.device().poll(wgpu::PollType::Poll).unwrap();
            job.retire_completed().unwrap();
            if job.is_complete() {
                admission.withdraw();
                break;
            }
            if job.needs_encode() && job.domain.has_submission_capacity() {
                if let Some(permit) = admission.try_acquire() {
                    let mut encoder = job
                        .domain
                        .device()
                        .create_command_encoder(&Default::default());
                    let mut pins = job.domain.new_frame().unwrap();
                    let mut budget = FrameResourceBudget::default();
                    if let Some(batch) = job
                        .encode_next(&mut encoder, &mut pins, &mut budget)
                        .unwrap()
                    {
                        let tile = batch.sampling_tile();
                        if let Some(tile) = tile {
                            pixels += u64::from(tile.count);
                            sample_batches += 1;
                        } else {
                            other_batches += 1;
                        }
                        let submitted = Instant::now();
                        if tile.is_some() && first_sample.is_none() {
                            first_sample = Some(submitted);
                        }
                        job.domain.submit_tracked(encoder.finish(), pins).unwrap();
                        let done = batch.into_completion();
                        let timings = completion.clone();
                        job.domain.queue().on_submitted_work_done(move || {
                            let ns = submitted.elapsed().as_nanos() as u64;
                            let mut stats = timings.lock().unwrap();
                            if tile.is_some() {
                                stats.sampling += ns;
                            } else {
                                stats.other += ns;
                            }
                            drop(stats);
                            done();
                            drop(permit);
                        });
                    }
                }
            } else {
                admission.withdraw();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let end = Instant::now();
        let image = job.image.as_ref().unwrap();
        assert_eq!((image.width, image.height), (256, 256));
        assert_eq!(image.invalid_samples, 0);
        assert!(image.samples.iter().all(|n| *n == 64));
        assert_eq!(pixels, 256 * 256 * 64);
        assert!(image.pixels.iter().flatten().all(|x| x.is_finite()));
        let raw = format!("{:x}", Sha256::digest(bytemuck::cast_slice(&image.pixels)));
        let progress = job.tracer.preparation_progress();
        assert_eq!(progress.0, progress.1);
        let c = completion.lock().unwrap();
        Epoch {
            total: end.duration_since(start).as_nanos(),
            sampling: end.duration_since(first_sample.unwrap()).as_nanos(),
            pixels,
            sample_batches,
            other_batches,
            completion: Completion {
                sampling: c.sampling,
                other: c.other,
            },
            upload: progress.0,
            raw,
        }
    };
    let write_epoch =
        |file: &mut std::fs::File, phase: &str, ordinal: u32, new_ns: u128, e: &Epoch| {
            writeln!(
                file,
                "{phase},{ordinal},{new_ns},{},{},{},{},{},{},{},{},{}",
                e.total,
                e.sampling,
                e.pixels,
                e.sample_batches,
                e.other_batches,
                e.completion.sampling,
                e.completion.other,
                e.upload,
                e.raw
            )
            .unwrap();
            file.flush().unwrap();
        };
    let mut retained = None;
    let mut expected_raw = None;
    for ordinal in 0..if mode == "cold" { 1 } else { 31 } {
        let start = Instant::now();
        let mut job = initialize_job(&domain, abi, || {
            RenderJob::new_with_abi(
                domain.clone(),
                scene.clone(),
                scene.default_camera(),
                256,
                256,
                64,
                abi,
            )
        });
        let new_ns = start.elapsed().as_nanos();
        job.settings = frozen_settings;
        job.tile_pixels = 65536;
        job.presentation_enabled = false;
        let e = pump(&mut job);
        if let Some(expected) = &expected_raw {
            assert_eq!(&e.raw, expected);
        } else {
            expected_raw = Some(e.raw.clone());
            std::fs::write(
                output.join("first.rgba32le"),
                bytemuck::cast_slice(&job.image.as_ref().unwrap().pixels),
            )
            .unwrap();
            std::fs::write(
                output.join("first.samples32le"),
                bytemuck::cast_slice(&job.image.as_ref().unwrap().samples),
            )
            .unwrap();
        }
        write_epoch(
            &mut table,
            if ordinal == 0 { "cold" } else { "warm" },
            ordinal,
            new_ns,
            &e,
        );
        retained = Some(job);
        println!("RT6_WARM {ordinal} {}", e.sampling);
        std::io::stdout().flush().unwrap();
    }
    if mode == "cold" {
        assert!(pollster::block_on(errors.pop()).is_none());
        println!("RT6_COLD_COMPLETE");
        return;
    }
    let mut job = retained.unwrap();
    let resident = job.tracer.preparation_progress();
    println!("RT6_READY");
    std::io::stdout().flush().unwrap();
    let mut ordinal = 0u32;
    for line in std::io::stdin().lock().lines() {
        match line.unwrap().as_str() {
            "quit" => break,
            "sample" => {
                assert!(ordinal < 1000, "bounded external protocol");
                job.reset(job.camera, job.settings);
                let e = pump(&mut job);
                assert_eq!(
                    job.tracer.preparation_progress(),
                    resident,
                    "steady cannot upload source again"
                );
                assert_eq!(
                    Some(&e.raw),
                    expected_raw.as_ref(),
                    "fixed inputs must remain reproducible"
                );
                write_epoch(&mut table, "steady", ordinal, 0, &e);
                println!("RT6_SAMPLE {ordinal} {} {}", e.sampling, e.total);
                std::io::stdout().flush().unwrap();
                ordinal += 1;
            }
            _ => panic!("unknown performance controller command"),
        }
    }
    assert_eq!(
        ordinal, 100,
        "fixed protocol requires 100 steady samples per implementation"
    );
    assert!(pollster::block_on(errors.pop()).is_none());
}
