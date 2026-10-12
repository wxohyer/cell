//! Real positive-author Core prepare/RenderJob/publication, no private GPU patches.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::{DecodedPrimitive, PbrClearcoat, PbrExtensions, PbrTransmission};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{
        self, TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::TraceSettings,
    },
};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/coated-jobs";
const LIMIT: usize = 512 * 1024;
const UPLOAD: u64 = 32 * 1024;
const WIDTH: u32 = 16;
const HEIGHT: u32 = 16;
const SEED: u32 = 137;
fn settings() -> TraceSettings {
    TraceSettings {
        seed: SEED,
        max_bounces: 2,
        diffuse_bounces: 2,
        glossy_bounces: 2,
        roulette_start: 2,
        ..Default::default()
    }
}
fn input(kind: usize) -> TraceScene {
    if kind == 6 {
        return TraceScene {
            name: "controlled closed-cube physical underflow".into(),
            meshes: vec![TraceMesh {
                name: "closed cube twelve triangles".into(),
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
                        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0,
                        1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2,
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
            materials: vec![TraceMaterial {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.4,
                double_sided: true,
                extensions: PbrExtensions {
                    specular_weight: 0.,
                    clearcoat: PbrClearcoat {
                        weight: 1.,
                        roughness: 0.,
                        ior: 1.,
                        tint: [1. / 65536.; 3],
                    },
                    ..Default::default()
                },
                ..Default::default()
            }],
            environment: TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![[1.; 3]],
                intensity: 1.,
                rotation: 0.,
            },
            ..Default::default()
        };
    }
    let geometry = DecodedPrimitive {
        positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        indices: vec![0, 1, 2],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    };
    let coat = match kind {
        0 => PbrClearcoat {
            weight: 0.,
            roughness: 1.,
            ior: f64::MAX,
            tint: [0.2, 0.3, 0.4],
        },
        1 => PbrClearcoat {
            weight: 0.5,
            roughness: 0.,
            ior: 1.5,
            tint: [1.; 3],
        },
        2 => PbrClearcoat {
            weight: 1.,
            roughness: 0.,
            ior: 1.,
            tint: [0.5; 3],
        },
        3 => PbrClearcoat {
            weight: 1.,
            roughness: 0.,
            ior: 0.,
            tint: [1.; 3],
        },
        4 => PbrClearcoat {
            weight: 1.,
            roughness: 0.,
            ior: 1.,
            tint: [0.; 3],
        },
        5 => PbrClearcoat {
            weight: 1.,
            roughness: 0.,
            ior: 1.,
            tint: [0.25, 0.5, 0.75],
        },
        7 => PbrClearcoat {
            weight: 1.,
            roughness: 0.,
            ior: 1.,
            tint: [1.; 3],
        },
        8 => PbrClearcoat {
            weight: 1.,
            roughness: 0.5,
            ior: 1.,
            tint: [0.5; 3],
        },
        _ => panic!("fixed coated scenes"),
    };
    let material = TraceMaterial {
        base_color: [0.3, 0.6, 0.9, 1.],
        metallic: 0.,
        roughness: 0.4,
        double_sided: true,
        extensions: PbrExtensions {
            specular_weight: if kind == 1 { 1. } else { 0. },
            clearcoat: coat,
            ..Default::default()
        },
        ..Default::default()
    };
    let instance = TraceInstance {
        mesh: 0,
        material: 0,
        world: IDENTITY,
    };
    TraceScene {
        name: format!("formal coated Job {kind}"),
        meshes: vec![TraceMesh {
            name: "controlled unit triangle".into(),
            geometry,
        }],
        materials: vec![material],
        instances: vec![instance],
        environment: TraceEnvironment {
            width: 1,
            height: 1,
            pixels: vec![[1.; 3]],
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    }
}
fn case_settings(kind: usize) -> TraceSettings {
    let mut value = settings();
    if kind == 6 {
        value.max_bounces = 5;
        value.diffuse_bounces = 5;
        value.glossy_bounces = 5;
        value.roulette_start = 5;
    }
    value
}
fn case_camera(kind: usize, scene: &PreparedScene) -> TraceCamera {
    if kind != 6 {
        return camera(scene);
    }
    let o = scene.origin();
    TraceCamera {
        position: [-o[0] as f32, -o[1] as f32, -o[2] as f32],
        target: [-o[0] as f32, -o[1] as f32, (-1. - o[2]) as f32],
        up: [0., 1., 0.],
        near: 0.01,
        projection: TraceProjection::Orthographic { half_height: 0.125 },
        ..Default::default()
    }
}
fn camera(scene: &PreparedScene) -> TraceCamera {
    let o = scene.origin();
    TraceCamera {
        position: [
            (0.25 - o[0]) as f32,
            (0.25 - o[1]) as f32,
            (2. - o[2]) as f32,
        ],
        target: [(0.25 - o[0]) as f32, (0.25 - o[1]) as f32, (-o[2]) as f32],
        up: [0., 1., 0.],
        near: 0.01,
        projection: TraceProjection::Orthographic { half_height: 0.125 },
        ..Default::default()
    }
}
fn forecast(scene: &TraceScene) -> usize {
    let e = prepare::estimate_preparation(scene).unwrap();
    // Conservative single live prepared scene, three full Pixel arrays, one
    // growing publication target/readback, 32Ki serialized upload staging.
    let bytes = e
        .triangle_bytes
        .checked_add(e.record_bytes)
        .unwrap()
        .checked_add(e.texel_bytes)
        .unwrap()
        .checked_add(
            6 * (WIDTH * HEIGHT) as usize * render::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES
                + UPLOAD as usize
                + 512,
        )
        .unwrap();
    assert!(bytes <= LIMIT);
    bytes
}
fn negatives() -> Vec<TraceScene> {
    let min = 1f64 / 65536.;
    let max = 1. - min;
    let active = PbrClearcoat {
        weight: 0.5,
        roughness: 0.,
        ior: 1.5,
        tint: [1.; 3],
    };
    let coats = [
        PbrClearcoat {
            weight: f64::from_bits(1),
            ..active
        },
        PbrClearcoat {
            weight: f64::from_bits(min.to_bits() - 1),
            ..active
        },
        PbrClearcoat {
            weight: f64::from_bits(max.to_bits() + 1),
            ..active
        },
        PbrClearcoat {
            roughness: f64::from_bits(1),
            ..active
        },
        PbrClearcoat {
            ior: f64::from_bits(1.01f64.to_bits() - 1),
            ..active
        },
        PbrClearcoat {
            tint: [f64::from_bits(1), 1., 1.],
            ..active
        },
        PbrClearcoat {
            tint: [min, f64::from_bits(min.to_bits() - 1), 1.],
            ..active
        },
        PbrClearcoat {
            ior: f64::from_bits(4f64.to_bits() + 1),
            ..active
        },
    ];
    let mut cases: Vec<_> = coats
        .into_iter()
        .map(|coat| {
            let mut s = input(1);
            s.materials[0].extensions.clearcoat = coat;
            s
        })
        .collect();
    let mut mixed = input(1);
    mixed.materials.push(TraceMaterial {
        roughness: 0.,
        metallic: 0.,
        double_sided: true,
        extensions: PbrExtensions {
            transmission: PbrTransmission {
                factor: 0.5,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    });
    cases.push(mixed);
    let mut emission = input(1);
    emission.materials[0].emissive = [f32::MIN_POSITIVE, 0., 0.];
    cases.push(emission);
    cases
}
#[test]
fn actual_clearcoat_cpu_prepare_layout_and_negative_preflight_are_fixed() {
    for kind in 0..9 {
        let source = input(kind);
        let before = format!("{source:?}");
        let bytes = forecast(&source);
        let prepared = prepare::prepare(&source).unwrap();
        render::pathtrace::tracer::validate_scene_settings(&prepared, case_settings(kind)).unwrap();
        let cap = render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(&prepared);
        assert_eq!(cap.is_coated(), kind != 0);
        assert!(!cap.is_thin());
        assert_eq!(prepare::MATERIAL_BYTES, 512);
        assert_eq!(prepare::MATERIAL_RECORDS, 32);
        assert_eq!(format!("{source:?}"), before);
        println!("case{kind} conservative GPU payload={bytes} limit={LIMIT}");
        if kind != 0 {
            let mut bad = settings();
            bad.roulette_start = 1;
            assert!(render::pathtrace::tracer::validate_scene_settings(&prepared, bad).is_err());
        }
    }
    let negatives = negatives();
    assert_eq!(negatives.len(), 10);
    for (i, s) in negatives.iter().enumerate() {
        let before = format!("{s:?}");
        assert!(prepare::prepare(s).is_err(), "negative{i}");
        assert_eq!(format!("{s:?}"), before);
    }
}
#[derive(Clone)]
struct Message {
    data: [u8; 512],
    len: usize,
    truncated: bool,
}
impl Default for Message {
    fn default() -> Self {
        Self {
            data: [0; 512],
            len: 0,
            truncated: false,
        }
    }
}
impl std::fmt::Write for Message {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.truncated {
            return Ok(());
        }
        let mut n = text.len().min(512 - self.len);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.data[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        self.truncated = n < text.len();
        Ok(())
    }
}
impl Message {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.data[..self.len]).unwrap()
    }
    fn debug(v: &impl std::fmt::Debug) -> Self {
        let mut m = Self::default();
        std::fmt::write(&mut m, format_args!("{v:?}")).unwrap();
        m
    }
}
#[derive(Clone, Default)]
struct Errors {
    count: u64,
    first: Message,
}
impl Errors {
    fn record(&mut self, e: &impl std::fmt::Debug) {
        if self.count == 0 {
            self.first = Message::debug(e);
        }
        self.count = self.count.saturating_add(1);
    }
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn write(p: &Path, n: &str, b: impl AsRef<[u8]>) {
    std::fs::write(p.join(n), b).unwrap();
}
struct BinaryAfter {
    path: PathBuf,
    binary: PathBuf,
}
impl Drop for BinaryAfter {
    fn drop(&mut self) {
        if let Ok(b) = std::fs::read(&self.binary) {
            let _ = std::fs::write(self.path.join("binary-after.sha256"), hash(&b));
        }
    }
}
fn directory() -> PathBuf {
    let label = std::env::var("CELL_CLEARCOAT_JOBS_RUN").expect("fresh explicit gpu-01 label");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    std::fs::create_dir_all(ROOT).unwrap();
    let p = Path::new(ROOT).join(label);
    std::fs::create_dir(&p).expect("no evidence overwrite");
    p
}
fn domain(slots: u32, path: &Path) -> Arc<DeviceResources> {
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
        write(
            path,
            &format!("adapter-{slots}.txt"),
            format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
        );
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
fn wait(domain: &DeviceResources) -> Result<(), String> {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .map(|_| ())
        .map_err(|e| Message::debug(&e).text().into())
}
fn budget() -> FrameResourceBudget {
    FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: UPLOAD,
        upload_bytes: UPLOAD,
    })
}
struct Pump {
    log: String,
    submissions: u32,
    sampling: u32,
}
impl Pump {
    fn new() -> Self {
        Self {
            log: String::new(),
            submissions: 0,
            sampling: 0,
        }
    }
    fn tick(&mut self, job: &mut RenderJob) -> Result<(), String> {
        self.tick_until(job, |_| false)
    }
    fn tick_until(
        &mut self,
        job: &mut RenderJob,
        stop: impl Fn(&RenderJob) -> bool,
    ) -> Result<(), String> {
        job.domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| Message::debug(&e).text().to_owned())?;
        job.retire_completed()?;
        // Controlled coat publication uses the immutable prepared-derived
        // transport, not the caller's kind or a self-reported capability bit.
        if let Some(view) = job.tracer.presented_view() {
            if job.tracer.compiled_transport().is_coated() {
                let image = job
                    .image
                    .as_ref()
                    .ok_or("coated front without qualified CPU snapshot")?;
                if view.epoch != image.epoch {
                    return Err("coated front/image epoch mismatch".into());
                }
                image.validate_diagnostics()?;
            }
        }
        if stop(job) || job.is_complete() {
            return Ok(());
        }
        let mut encoder = job
            .domain
            .device()
            .create_command_encoder(&Default::default());
        let mut pins = job
            .domain
            .new_frame()
            .map_err(|e| Message::debug(&e).text().to_owned())?;
        let mut allowance = budget();
        if let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut allowance)? {
            let tile = batch.sampling_tile();
            if tile.is_some() {
                self.sampling += 1;
            }
            if allowance.stats().dynamic_upload_reserved_bytes > UPLOAD {
                return Err("upload frame exceeds declared cap".into());
            }
            job.domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| Message::debug(&e).text().to_owned())?;
            let completed = batch.into_completion();
            job.domain.queue().on_submitted_work_done(completed);
            self.submissions += 1;
            wait(&job.domain)?;
        }
        self.log += &format!(
            "submit={} sampling={} spp={} image_spp={:?} front={} paused={} cancelled={} pending={}\n",
            self.submissions,
            self.sampling,
            job.completed_spp(),
            job.image.as_ref().map(|i| i.min_spp()),
            job.tracer.has_presentation(),
            job.paused,
            job.cancelled,
            job.pending()
        );
        Ok(())
    }
    fn until(
        &mut self,
        job: &mut RenderJob,
        condition: impl Fn(&RenderJob) -> bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        while !condition(job) {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("actual Job pump timeout".into());
            }
            // Stop at the newly retired validated front before another sample
            // dispatch is encoded; pause then cannot race an already-queued SPP2.
            self.tick_until(job, &condition)?;
        }
        Ok(())
    }
}
fn image_bytes(image: &render::pathtrace::tracer::TraceImage) -> Vec<u8> {
    let mut b = Vec::with_capacity(image.pixels.len() * 20);
    for pixel in &image.pixels {
        for channel in pixel {
            b.extend_from_slice(&channel.to_le_bytes());
        }
    }
    for sample in &image.samples {
        b.extend_from_slice(&sample.to_le_bytes());
    }
    b
}
#[test]
#[ignore = "actual production CoatedJob both ABIs with real snapshot/publication; Root exclusive GPU authorization"]
fn positive_clearcoat_jobs_validate_publish_and_retire_actual_gpu() {
    let path = directory();
    let binary = std::env::current_exe().unwrap();
    let before = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    let _after = BinaryAfter {
        path: path.clone(),
        binary: binary.clone(),
    };
    write(
        &path,
        "test-source.rs",
        include_bytes!("pathtrace_clearcoat_jobs.rs"),
    );
    let mut all = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let domain = domain(slots, &path);
        let errors = Arc::new(Mutex::new(Errors::default()));
        let cb = errors.clone();
        domain
            .device()
            .on_uncaptured_error(Arc::new(move |e| cb.lock().unwrap().record(&e)));
        write(
            &path,
            &format!("{abi:?}-production.wgsl"),
            pathtrace::shader_sources_for_abi(abi)[0].1,
        );
        let mut negative_creations = 0u32;
        for (index, invalid) in negatives().iter().enumerate() {
            let before = format!("{invalid:?}");
            match prepare::prepare(invalid) {
                Err(error) => write(
                    &path,
                    &format!("{abi:?}-negative{index}.txt"),
                    format!(
                        "prepare={error} Jobconstructor_calls={negative_creations} GPUsubmissions={}\n",
                        domain.budget().submitted_frame_count()
                    ),
                ),
                Ok(unexpected) => {
                    negative_creations += 1;
                    let _unexpected_job = RenderJob::new_with_abi(
                        domain.clone(),
                        Arc::new(unexpected),
                        camera(&prepare::prepare(&input(1)).unwrap()),
                        WIDTH,
                        HEIGHT,
                        2,
                        abi,
                    );
                    all = false;
                }
            }
            if format!("{invalid:?}") != before {
                all = false;
            }
        }
        all &= negative_creations == 0 && domain.budget().submitted_frame_count() == 0;
        // A real accepted source with an invalid quality request must reject at
        // encode before any upload or submission, with no publication.
        let quality_scene = Arc::new(prepare::prepare(&input(1)).unwrap());
        let mut quality_job = RenderJob::new_with_abi(
            domain.clone(),
            quality_scene.clone(),
            camera(&quality_scene),
            WIDTH,
            HEIGHT,
            2,
            abi,
        )
        .unwrap();
        quality_job.settings = settings();
        quality_job.settings.roulette_start = 1;
        let mut quality_encoder = domain.device().create_command_encoder(&Default::default());
        let mut quality_pins = domain.new_frame().unwrap();
        let mut quality_budget = budget();
        let quality_error = match quality_job.encode_next(
            &mut quality_encoder,
            &mut quality_pins,
            &mut quality_budget,
        ) {
            Err(e) => e,
            _ => panic!("invalid coated quality accepted"),
        };
        write(&path, &format!("{abi:?}-quality-error.txt"), &quality_error);
        all &= quality_error.contains("D/G/RR")
            && quality_budget.stats().dynamic_upload_reserved_bytes == 0
            && !quality_job.tracer.has_presentation()
            && quality_job.completed_spp() == 0
            && domain.budget().submitted_frame_count() == 0;
        drop(quality_encoder);
        drop(quality_pins);
        drop(quality_job);
        let mut baseline = None;
        // The ordinary pure-Lambert job uses a different environment sampling
        // policy. Keep the tint comparison on the same coated integrator by
        // rendering a unit-tint, matched-IOR coat before the tinted cases.
        for kind in [0, 1, 7, 2, 8, 3, 4, 5, 6] {
            let name = format!("{abi:?}-{kind}");
            let v = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let o = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal);
            let source = input(kind);
            let bytes = forecast(&source);
            let prepared = Arc::new(prepare::prepare(&source).unwrap());
            let cam = case_camera(kind, &prepared);
            write(
                &path,
                &format!("{name}-case.txt"),
                format!(
                    "kind={kind} size=16x16 spp=2 seed={SEED} camera={cam:?} settings={:?} GPUupper={bytes} limit={LIMIT} author_coat={:?} source_normals_none={}",
                    case_settings(kind),
                    source.materials[0].extensions.clearcoat,
                    source.meshes[0].geometry.normals.is_none()
                ),
            );
            let mut pump = Pump::new();
            let mut stage = "constructor";
            let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> Result<(), String> {
                    let mut job = RenderJob::new_with_abi(
                        domain.clone(),
                        prepared.clone(),
                        cam,
                        WIDTH,
                        HEIGHT,
                        2,
                        abi,
                    )?;
                    job.settings = case_settings(kind);
                    job.tile_pixels = 256;
                    let resident = (0..job.tracer.scene_buffer_count())
                        .map(|slot| job.tracer.scene_buffer_sizes(slot).unwrap().1 as usize)
                        .sum::<usize>();
                    if resident
                        + 6 * 16 * 16 * render::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES
                        + UPLOAD as usize
                        + 512
                        > LIMIT
                    {
                        return Err(
                            "actual requested GPU scene allocation exceeds fixed payload".into(),
                        );
                    }
                    if job.tracer.has_presentation() {
                        return Err("fresh constructor published before readback".into());
                    }
                    if kind == 6 {
                        stage = "fourth real throughput product underflow";
                        let mut failure = None;
                        let start = Instant::now();
                        while failure.is_none() {
                            if start.elapsed() > Duration::from_secs(30) {
                                return Err("physical underflow diagnostic missing".into());
                            }
                            if let Err(e) = pump.tick(&mut job) {
                                failure = Some(e);
                            }
                        }
                        let error = failure.unwrap();
                        write(&path, &format!("{name}-numeric-error.txt"), &error);
                        if !error.contains("numeric")
                            || !error.contains("mask=0x10")
                            || job.image.is_some()
                            || job.tracer.has_presentation()
                            || !job.cancelled
                        {
                            return Err("physical underflow became drawable or untyped".into());
                        }
                        // completed_spp is GPU progress, not publication. A failed
                        // full sweep may be retired; no CPU/front snapshot exists.
                        write(
                            &path,
                            &format!("{name}-failure-progress.txt"),
                            format!(
                                "gpu_completed_spp={} published_image=false front=false\n",
                                job.completed_spp()
                            ),
                        );
                        drop(job);
                        wait(&domain)?;
                        let retired = domain.budget().cpu_metadata().map_err(|e| e.to_string())?;
                        let submitted = domain.budget().submitted_frame_count();
                        if submitted != 0
                            || retired.retiring.frames != 0
                            || retired.retiring.batches != 0
                        {
                            return Err(
                                "failed numeric Job left original receipts in flight".into()
                            );
                        }
                        write(
                            &path,
                            &format!("{name}-failure-retired.txt"),
                            format!(
                                "submitted={submitted} retiring_frames={} retiring_batches={}\n",
                                retired.retiring.frames, retired.retiring.batches
                            ),
                        );
                        return Ok(());
                    }
                    stage = "first validated sweep";
                    pump.until(&mut job, |j| {
                        j.image.as_ref().is_some_and(|im| im.min_spp() == 1)
                            && j.tracer.has_presentation()
                    })?;
                    let one = job.image.clone().unwrap();
                    one.validate_diagnostics()?;
                    if one.epoch != job.tracer.epoch() {
                        return Err("first snapshot epoch stale".into());
                    }
                    write(&path, &format!("{name}-spp1.bin"), image_bytes(&one));
                    job.paused = true;
                    let submissions = pump.submissions;
                    let samples = pump.sampling;
                    stage = "pause after validated front";
                    for _ in 0..3 {
                        pump.tick(&mut job)?;
                    }
                    if pump.submissions != submissions
                        || pump.sampling != samples
                        || job.completed_spp() != 1
                        || !job.tracer.has_presentation()
                    {
                        return Err("paused validated view sampled or lost front".into());
                    }
                    job.paused = false;
                    stage = "second validated sweep";
                    pump.until(&mut job, RenderJob::is_complete)?;
                    let two = job.image.clone().unwrap();
                    two.validate_diagnostics()?;
                    write(&path, &format!("{name}-spp2.bin"), image_bytes(&two));
                    if job.tracer.presented_view().map(|v| v.epoch) != Some(two.epoch) {
                        return Err("settled front/CPU snapshot epoch mismatch".into());
                    }
                    if two.min_spp() != 2
                        || two.invalid_samples != 0
                        || two.diagnostics.bits() != 0
                        || !job.tracer.has_presentation()
                    {
                        return Err("second sweep lacks same-snapshot valid publication".into());
                    }
                    if two
                        .pixels
                        .iter()
                        .any(|p| p.iter().any(|v| !v.is_finite() || *v < 0.))
                    {
                        return Err("nonfinite or negative production image".into());
                    }
                    match kind {
                        0 => {
                            if !two.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 0.)) {
                                return Err("dark baseline".into());
                            }
                        }
                        7 => baseline = Some(two.clone()),
                        1 => {
                            if !two.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 0.)) {
                                return Err("dark nontrivial coat".into());
                            }
                        }
                        3 => {
                            if two.pixels.iter().any(|p| *p != [1., 1., 1., 1.]) {
                                return Err("infiniteIOR mirror did not return exact HDR1".into());
                            }
                        }
                        4 => {
                            if two.pixels.iter().any(|p| *p != [0., 0., 0., 1.]) {
                                return Err(
                                    "zero tint matchedIOR did not return exact black".into()
                                );
                            }
                        }
                        2 | 5 | 8 => {
                            let original = baseline.as_ref().ok_or("missing qualified baseline")?;
                            let tint = source.materials[0].extensions.clearcoat.tint;
                            for (index, (actual, old)) in
                                two.pixels.iter().zip(&original.pixels).enumerate()
                            {
                                for c in 0..3 {
                                    let expected = f64::from(old[c]) * tint[c] * tint[c];
                                    let allowance = 4. * f64::from(f32::EPSILON) * expected.abs();
                                    if (f64::from(actual[c]) - expected).abs() > allowance {
                                        return Err(format!(
                                            "eta1 tint² relation pixel{index} channel{c}: actual{} expected{expected} allowance{allowance}",
                                            actual[c]
                                        ));
                                    }
                                }
                                if actual[3] != 1. {
                                    return Err("opaque alpha changed".into());
                                }
                            }
                        }
                        _ => unreachable!(),
                    }
                    stage = "reset retirement";
                    let epoch = two.epoch;
                    job.reset(cam, case_settings(kind));
                    if job.image.is_some()
                        || (job.tracer.compiled_transport().is_coated()
                            && job.tracer.has_presentation())
                    {
                        return Err(
                            "reset retained CPU image or controlled-coat qualified view".into()
                        );
                    }
                    pump.until(&mut job, RenderJob::is_complete)?;
                    let fresh = job.image.clone().unwrap();
                    if fresh.epoch == epoch
                        || fresh.min_spp() != 2
                        || !job.tracer.has_presentation()
                    {
                        return Err("reset did not create new validated epoch".into());
                    }
                    write(
                        &path,
                        &format!("{name}-reset-spp2.bin"),
                        image_bytes(&fresh),
                    );
                    if job.tracer.presented_view().map(|v| v.epoch) != Some(fresh.epoch) {
                        return Err("settled reset front/CPU epoch mismatch".into());
                    }
                    if image_bytes(&fresh) != image_bytes(&two) {
                        return Err("reset same scene/seed differs".into());
                    }
                    stage = "drop submitted but not retired receipt";
                    job.reset(cam, case_settings(kind));
                    pump.tick(&mut job)?;
                    drop(job);
                    wait(&domain)?;
                    if domain.budget().submitted_frame_count() != 0 {
                        return Err("dropping actual job left in-flight frame pins".into());
                    }
                    Ok(())
                },
            ));
            let ir = pollster::block_on(i.pop());
            let or = pollster::block_on(o.pop());
            let vr = pollster::block_on(v.pop());
            let er = errors.lock().unwrap().clone();
            write(&path, &format!("{name}-flow.txt"), &pump.log);
            write(
                &path,
                &format!("{name}-errors.txt"),
                format!(
                    "stage={stage} validation={} oom={} internal={} uncaptured={} first={} truncated={}",
                    Message::debug(&vr).text(),
                    Message::debug(&or).text(),
                    Message::debug(&ir).text(),
                    er.count,
                    er.first.text(),
                    er.first.truncated
                ),
            );
            let passed = matches!(&attempt, Ok(Ok(())))
                && ir.is_none()
                && or.is_none()
                && vr.is_none()
                && er.count == 0;
            all &= passed;
            if !passed {
                let reason = match attempt {
                    Ok(Err(e)) => Message::debug(&e),
                    Err(payload) => {
                        if let Some(e) = payload.downcast_ref::<String>() {
                            Message::debug(e)
                        } else {
                            Message::debug(&"test panic")
                        }
                    }
                    _ => Message::debug(&"GPU scopes failed"),
                };
                write(&path, &format!("{name}-failure.txt"), reason.text());
            }
            verdict += &format!(
                "{name} stage={stage} pass={passed} submissions={} samples={}\n",
                pump.submissions, pump.sampling
            );
            write(&path, "partial-verdict.txt", &verdict);
            wait(&domain).unwrap();
        }
    }
    let after = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}pass={all} binary_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(
        all,
        "actual job outputs and all errors saved before assertions"
    );
}

fn rough_lambert_sphere(roughness: f64) -> TraceScene {
    let rows = 12usize;
    let columns = 24usize;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for y in 0..=rows {
        let theta = std::f32::consts::PI * y as f32 / rows as f32;
        for x in 0..=columns {
            let phi = std::f32::consts::TAU * x as f32 / columns as f32;
            let normal = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            positions.push(normal);
            normals.push(normal);
        }
    }
    for y in 0..rows {
        for x in 0..columns {
            let a = (y * (columns + 1) + x) as u32;
            let b = a + (columns + 1) as u32;
            let c = a + 1;
            let d = b + 1;
            if y > 0 {
                indices.extend([a, c, b]);
            }
            if y + 1 < rows {
                indices.extend([b, c, d]);
            }
        }
    }
    TraceScene {
        name: "colored rough Lambert sphere with rectangle and HDR".into(),
        meshes: vec![TraceMesh {
            name: "latitude sphere, outward winding".into(),
            geometry: DecodedPrimitive {
                positions,
                indices,
                normals: Some(normals),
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
        materials: vec![TraceMaterial {
            base_color: [0.2, 0.3, 0.5, 1.],
            metallic: 0.,
            roughness: 0.4,
            extensions: PbrExtensions {
                specular_weight: 0.,
                clearcoat: PbrClearcoat {
                    weight: 0.25,
                    roughness,
                    ior: 1.5,
                    tint: [0.8, 0.6, 0.9],
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        environment: TraceEnvironment {
            width: 2,
            height: 2,
            pixels: vec![
                [0.2, 0.3, 0.5],
                [0.6, 0.4, 0.2],
                [0.05, 0.05, 0.05],
                [0.1, 0.1, 0.1],
            ],
            intensity: 1.,
            rotation: 0.3,
        },
        lights: vec![TraceLight::Rectangle {
            corner: [-2., 2., 2.],
            u: [2., 0., 0.],
            v: [0., -2., 0.],
            radiance: [4., 3., 2.],
        }],
        ..Default::default()
    }
}

#[test]
fn rough_lambert_source_prepares_general_geometry_and_keeps_numeric_quality_limits() {
    for roughness in [0.25, 0.5, 1.] {
        let source = rough_lambert_sphere(roughness);
        let before = format!("{source:?}");
        let scene = prepare::prepare(&source).unwrap();
        assert_eq!(
            scene.input_profile(),
            prepare::ROUGH_LAMBERT_PREPARED_INPUT_PROFILE
        );
        assert!(pathtrace::tracer::TraceTransportSpecialization::for_prepared(&scene).is_coated());
        assert_eq!(format!("{source:?}"), before);
        let config = TraceSettings {
            seed: 123,
            max_bounces: 4,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            roulette_start: 4,
            ..Default::default()
        };
        pathtrace::tracer::validate_scene_settings(&scene, config).unwrap();
        assert!(
            pathtrace::tracer::validate_scene_settings(
                &scene,
                TraceSettings {
                    glossy_bounces: 1,
                    ..config
                }
            )
            .is_err()
        );
    }
}

#[test]
#[ignore = "actual general rough Lambert sphere Job, both ABIs, fresh output"]
fn rough_lambert_sphere_jobs_complete_actual_geometry_light_and_two_abis() {
    let root = PathBuf::from(std::env::var_os("CELL_ROUGH_LAMBERT_SPHERE_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let domain = domain(slots, &path);
        for (index, roughness) in [0.25, 0.5, 1.].into_iter().enumerate() {
            let v = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let o = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal);
            let input = rough_lambert_sphere(roughness);
            let scene = Arc::new(prepare::prepare(&input).unwrap());
            let cam = TraceCamera {
                position: [2.2, 1.2, 4.],
                target: [0., 0., 0.],
                near: 0.01,
                ..Default::default()
            };
            let mut job =
                RenderJob::new_with_abi(domain.clone(), scene, cam, 96, 96, 16, abi).unwrap();
            job.settings = TraceSettings {
                seed: 123,
                max_bounces: 4,
                diffuse_bounces: 4,
                glossy_bounces: 4,
                roulette_start: 4,
                ..Default::default()
            };
            job.tile_pixels = 4096;
            let mut pump = Pump::new();
            let result = pump.until(&mut job, RenderJob::is_complete);
            write(&path, &format!("r{index}-pump.txt"), &pump.log);
            if let Err(error) = result {
                write(&path, &format!("r{index}-failure.txt"), &error);
                panic!("{abi:?} r{roughness}: {error}");
            }
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.min_spp(), 16);
            assert!(image.samples.iter().all(|sample| *sample == 16));
            assert_eq!(image.invalid_samples, 0);
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
            );
            write(&path, &format!("r{index}-raw.bin"), image_bytes(image));
            let rgba = image.tone_mapped_rgba8(0.);
            image::save_buffer(
                path.join(format!("r{index}-display.png")),
                &rgba,
                96,
                96,
                image::ColorType::Rgba8,
            )
            .unwrap();
            job.cancel();
            drop(job);
            wait(&domain).unwrap();
            let scopes = (
                pollster::block_on(i.pop()),
                pollster::block_on(o.pop()),
                pollster::block_on(v.pop()),
            );
            write(
                &path,
                &format!("r{index}-scopes.txt"),
                format!("{scopes:?}"),
            );
            assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
            assert_eq!(domain.budget().submitted_frame_count(), 0);
        }
    }
}

// Two actual coated hits: A has no direct-light support; B receives the delta
// light outside A's shadow. At a third A hit the light still has zero support.
fn rough_lambert_indirect_pair(roughness: f64) -> TraceScene {
    let mut scene = rough_lambert_sphere(roughness);
    scene.name = "rough coated two-panel indirect transport".into();
    scene.meshes = [(0.25f32, 0f32, false), (2f32, 1f32, true)]
        .into_iter()
        .map(|(half, z, reverse)| TraceMesh {
            name: format!("opposing panel z{z}"),
            geometry: DecodedPrimitive {
                positions: vec![
                    [-half, -half, z],
                    [half, -half, z],
                    [half, half, z],
                    [-half, half, z],
                ],
                indices: if reverse {
                    vec![0, 2, 1, 0, 3, 2]
                } else {
                    vec![0, 1, 2, 0, 2, 3]
                },
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        })
        .collect();
    scene.instances = (0..2)
        .map(|mesh| TraceInstance {
            mesh,
            material: 0,
            world: IDENTITY,
        })
        .collect();
    scene.environment = TraceEnvironment {
        width: 1,
        height: 1,
        pixels: vec![[0.; 3]],
        intensity: 1.,
        rotation: 0.,
    };
    scene.lights = vec![TraceLight::Directional {
        direction: [0., 0., 1.],
        radiance: [1.; 3],
    }];
    scene
}
#[test]
fn rough_lambert_indirect_pair_prepares_both_actual_coated_instances() {
    for roughness in [0.25, 0.5, 1.] {
        let scene = prepare::prepare(&rough_lambert_indirect_pair(roughness)).unwrap();
        assert!(pathtrace::tracer::TraceTransportSpecialization::for_prepared(&scene).is_coated());
    }
}
#[test]
#[ignore = "actual two coated surface transport, strict zero and depth invariance, fresh output"]
fn rough_lambert_two_surface_indirect_jobs_have_strict_depth_relations() {
    // Independent CounterHash seed123/group3 UInt witness, frozen before GPU.
    // These cosine samples hit B outside A shadow with a geometric margin.
    const POSITIVE_PIXELS: &[usize] = &[
        9, 17, 18, 37, 65, 66, 68, 73, 77, 81, 85, 89, 135, 139, 142, 145, 150, 168, 171, 174, 179,
        208, 209, 213, 224, 227, 228, 231, 265, 270, 300, 314, 315, 364, 366, 378, 384, 394, 395,
        410, 411, 420, 440, 445, 453, 469, 478, 491, 503, 540, 577, 607, 612, 615, 628, 647, 657,
        688, 706, 729, 737, 749, 764, 787, 791, 820, 849, 853, 873, 875, 878, 880, 886, 892, 893,
        917, 935, 944, 967, 975, 991, 999, 1023,
    ];
    let root = PathBuf::from(std::env::var_os("CELL_ROUGH_LAMBERT_INDIRECT_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let domain = domain(slots, &path);
        for (index, roughness) in [0.25, 0.5, 1.].into_iter().enumerate() {
            let scene =
                Arc::new(prepare::prepare(&rough_lambert_indirect_pair(roughness)).unwrap());
            let mut depth_two = None;
            for depth in 1..=3 {
                let v = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::Validation);
                let o = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                let i = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::Internal);
                let cam = TraceCamera {
                    position: [0., 0., 0.25],
                    target: [0.; 3],
                    up: [0., 1., 0.],
                    projection: TraceProjection::Orthographic {
                        half_height: 0.0625,
                    },
                    near: 0.01,
                    ..Default::default()
                };
                let mut job =
                    RenderJob::new_with_abi(domain.clone(), scene.clone(), cam, 32, 32, 16, abi)
                        .unwrap();
                job.settings = TraceSettings {
                    seed: 123,
                    max_bounces: depth,
                    diffuse_bounces: 3,
                    glossy_bounces: 3,
                    roulette_start: 3,
                    ..Default::default()
                };
                job.tile_pixels = 4096;
                let mut pump = Pump::new();
                let result = pump.until(&mut job, RenderJob::is_complete);
                write(&path, &format!("r{index}-depth{depth}-pump.txt"), &pump.log);
                result.unwrap();
                let image = job.image.as_ref().unwrap();
                image.validate_diagnostics().unwrap();
                assert_eq!(image.invalid_samples, 0);
                assert!(image.samples.iter().all(|v| *v == 16));
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
                );
                let raw = image_bytes(image);
                write(&path, &format!("r{index}-depth{depth}-raw.bin"), &raw);
                if depth == 1 {
                    assert!(
                        image.pixels.iter().all(|p| p[..3] == [0.; 3]),
                        "A must have exactly zero direct-light support"
                    );
                } else if depth == 2 {
                    assert!(
                        POSITIVE_PIXELS
                            .iter()
                            .all(|index| image.pixels[*index][..3].iter().all(|v| *v > 0.)),
                        "pre-GPU witnesses require a real lit B coated hit"
                    );
                    depth_two = Some(raw);
                } else {
                    assert_eq!(
                        depth_two.as_ref().unwrap(),
                        &raw,
                        "third A hit has no light support; first two contributions unchanged"
                    );
                }
                job.cancel();
                drop(job);
                wait(&domain).unwrap();
                let scopes = (
                    pollster::block_on(i.pop()),
                    pollster::block_on(o.pop()),
                    pollster::block_on(v.pop()),
                );
                write(
                    &path,
                    &format!("r{index}-depth{depth}-scopes.txt"),
                    format!("{scopes:?}"),
                );
                assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
                assert_eq!(domain.budget().submitted_frame_count(), 0);
            }
        }
    }
}

#[test]
#[ignore = "actual bright coat fixed-spp sampling comparison; fresh artifacts"]
fn bright_lambert_sampling_corpus_keeps_same_source_and_actual_spp() {
    let root = PathBuf::from(std::env::var_os("CELL_BRIGHT_LAMBERT_NOISE_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let domain = domain(slots, &path);
        let mut input = rough_lambert_sphere(0.5);
        input.materials[0].base_color = [0.8, 0.6, 1., 1.];
        input.materials[0].extensions.clearcoat.tint = [1.; 3];
        let scene = Arc::new(prepare::prepare(&input).unwrap());
        assert_eq!(
            scene.input_profile(),
            prepare::ROUGH_LAMBERT_PREPARED_INPUT_PROFILE
        );
        // Same geometry/HDR/rectangle/camera. The sole changing author setting
        // is the declared sampling mode; SPP/seed remain explicit in each file.
        for index in 0..9 {
            let (mode, seed, spp) = if index == 0 {
                (cell_3d::render_recipe::RecipeSampling::Sobol4, 991, 512)
            } else if index <= 4 {
                (
                    cell_3d::render_recipe::RecipeSampling::CounterHash,
                    index as u32 - 1,
                    64,
                )
            } else {
                (
                    cell_3d::render_recipe::RecipeSampling::Sobol4,
                    index as u32 - 5,
                    64,
                )
            };
            let v = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let o = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal);
            let cam = TraceCamera {
                position: [2.2, 1.2, 4.],
                target: [0.; 3],
                near: 0.01,
                ..Default::default()
            };
            let mut job =
                RenderJob::new_with_abi(domain.clone(), scene.clone(), cam, 96, 96, spp, abi)
                    .unwrap();
            job.settings = TraceSettings {
                seed,
                sampling: mode,
                max_bounces: 4,
                diffuse_bounces: 4,
                glossy_bounces: 4,
                roulette_start: 4,
                ..Default::default()
            };
            job.tile_pixels = 4096;
            let mut pump = Pump::new();
            let result = pump.until(&mut job, RenderJob::is_complete);
            write(&path, &format!("case{index}-pump.txt"), &pump.log);
            result.unwrap();
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0);
            assert!(image.samples.iter().all(|n| *n == spp));
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
            );
            write(&path, &format!("case{index}-raw.bin"), image_bytes(image));
            write(
                &path,
                &format!("case{index}-settings.txt"),
                format!("mode={mode:?} seed={seed} spp={spp}"),
            );
            job.cancel();
            drop(job);
            wait(&domain).unwrap();
            let scopes = (
                pollster::block_on(i.pop()),
                pollster::block_on(o.pop()),
                pollster::block_on(v.pop()),
            );
            write(
                &path,
                &format!("case{index}-scopes.txt"),
                format!("{scopes:?}"),
            );
            assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
            assert_eq!(domain.budget().submitted_frame_count(), 0);
        }
    }
}

#[test]
fn rough_pbr_source_keeps_all_base_lobes_and_distinct_input_profile() {
    for metallic in [0., 0.5, 1.] {
        for roughness in [0., 0.032, 0.1, 0.5, 1.] {
            let mut source = rough_lambert_sphere(0.5);
            source.materials[0].base_color = [0.8, 0.6, 1., 1.];
            source.materials[0].metallic = metallic;
            source.materials[0].roughness = roughness;
            source.materials[0].extensions.specular_weight = 1.;
            let before = format!("{source:?}");
            let prepared = prepare::prepare(&source).unwrap();
            assert_eq!(
                prepared.input_profile(),
                prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE
            );
            assert_eq!(before, format!("{source:?}"));
        }
    }
}

struct RoughPbrFurnacePanel {
    index: u32,
    id: String,
    metal: f64,
    base_r: f64,
    coat_r: f64,
    mu: f64,
    weight: f64,
}
fn rough_pbr_furnace(panel: &RoughPbrFurnacePanel) -> (TraceScene, TraceCamera) {
    let mut material = TraceMaterial::default();
    material.base_color = [1.; 4];
    material.metallic = panel.metal as f32;
    material.roughness = panel.base_r as f32;
    material.extensions.clearcoat = PbrClearcoat {
        weight: panel.weight,
        roughness: panel.coat_r,
        ior: 1.5,
        tint: [1.; 3],
    };
    let scene = TraceScene {
        name: panel.id.clone(),
        meshes: vec![TraceMesh {
            name: "large flat white furnace".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: Some(vec![[0., 0., 1.]; 4]),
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
        environment: TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        },
        ..Default::default()
    };
    let mu = panel.mu;
    let camera = TraceCamera {
        position: [(2. * (1. - mu * mu).sqrt()) as f32, 0., (2. * mu) as f32],
        target: [0.; 3],
        up: [0., 1., 0.],
        projection: TraceProjection::Orthographic { half_height: 0.125 },
        near: 0.01,
        ..Default::default()
    };
    (scene, camera)
}

#[test]
#[ignore = "actual PBR white furnace, frozen independent panel references and fresh evidence"]
fn rough_pbr_furnace_jobs_complete_all_base_lobes_and_two_abis() {
    let output = PathBuf::from(std::env::var_os("CELL_ROUGH_PBR_FURNACE_OUTPUT").unwrap());
    assert!(output.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&output).unwrap();
    let input = PathBuf::from(std::env::var_os("CELL_ROUGH_PBR_FURNACE_PANELS").unwrap());
    let bytes = std::fs::read(input).unwrap();
    assert!(bytes.len() <= 65536);
    let text = std::str::from_utf8(&bytes).unwrap();
    let panels: Vec<RoughPbrFurnacePanel> = text
        .lines()
        .map(|line| {
            let v: Vec<_> = line.split('\t').collect();
            assert_eq!(v.len(), 7);
            RoughPbrFurnacePanel {
                index: v[0].parse().unwrap(),
                id: v[1].into(),
                metal: v[2].parse().unwrap(),
                base_r: v[3].parse().unwrap(),
                coat_r: v[4].parse().unwrap(),
                mu: v[5].parse().unwrap(),
                weight: v[6].parse().unwrap(),
            }
        })
        .collect();
    assert_eq!(panels.len(), 12);
    write(&output, "panels.tsv", &bytes);
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = output.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let domain = domain(slots, &path);
        for panel in &panels {
            let index = panel.index;
            let (source, camera) = rough_pbr_furnace(panel);
            let before = format!("{source:?}");
            let prepared = Arc::new(prepare::prepare(&source).unwrap());
            assert_eq!(
                prepared.input_profile(),
                prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE
            );
            assert_eq!(before, format!("{source:?}"));
            for seed in 0..4 {
                let v = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::Validation);
                let o = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                let i = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::Internal);
                let mut job = RenderJob::new_with_abi(
                    domain.clone(),
                    prepared.clone(),
                    camera,
                    32,
                    32,
                    64,
                    abi,
                )
                .unwrap();
                job.settings = TraceSettings {
                    seed,
                    max_bounces: 2,
                    diffuse_bounces: 2,
                    glossy_bounces: 2,
                    roulette_start: 3,
                    sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                    ..Default::default()
                };
                job.tile_pixels = 4096;
                let mut pump = Pump::new();
                let result = pump.until(&mut job, RenderJob::is_complete);
                let label = format!("panel{index}-seed{seed}");
                write(&path, &format!("{label}-pump.txt"), &pump.log);
                result.unwrap();
                let image = job.image.as_ref().unwrap();
                image.validate_diagnostics().unwrap();
                assert_eq!(image.invalid_samples, 0);
                assert!(image.samples.iter().all(|n| *n == 64));
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
                );
                write(&path, &format!("{label}-raw.bin"), image_bytes(image));
                job.cancel();
                drop(job);
                wait(&domain).unwrap();
                let scopes = (
                    pollster::block_on(i.pop()),
                    pollster::block_on(o.pop()),
                    pollster::block_on(v.pop()),
                );
                write(&path, &format!("{label}-scopes.txt"), format!("{scopes:?}"));
                assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
            }
        }
    }
}

#[test]
#[ignore = "actual bright coat fixed-spp sampling comparison; fresh artifacts"]
fn rough_pbr_sampling_corpus_keeps_same_source_and_actual_spp() {
    let root = PathBuf::from(std::env::var_os("CELL_ROUGH_PBR_NOISE_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let domain = domain(slots, &path);
        let mut input = rough_lambert_sphere(0.5);
        input.materials[0].base_color = [0.8, 0.6, 1., 1.];
        input.materials[0].metallic = 0.5;
        input.materials[0].extensions.specular_weight = 1.;
        input.materials[0].extensions.clearcoat.tint = [1.; 3];
        let scene = Arc::new(prepare::prepare(&input).unwrap());
        assert_eq!(
            scene.input_profile(),
            prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE
        );
        // Same geometry/HDR/rectangle/camera. The sole changing author setting
        // is the declared sampling mode; SPP/seed remain explicit in each file.
        for index in 0..9 {
            let (mode, seed, spp) = if index == 0 {
                (cell_3d::render_recipe::RecipeSampling::Sobol4, 991, 512)
            } else if index <= 4 {
                (
                    cell_3d::render_recipe::RecipeSampling::CounterHash,
                    index as u32 - 1,
                    64,
                )
            } else {
                (
                    cell_3d::render_recipe::RecipeSampling::Sobol4,
                    index as u32 - 5,
                    64,
                )
            };
            let v = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let o = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal);
            let cam = TraceCamera {
                position: [2.2, 1.2, 4.],
                target: [0.; 3],
                near: 0.01,
                ..Default::default()
            };
            let mut job =
                RenderJob::new_with_abi(domain.clone(), scene.clone(), cam, 96, 96, spp, abi)
                    .unwrap();
            job.settings = TraceSettings {
                seed,
                sampling: mode,
                max_bounces: 4,
                diffuse_bounces: 4,
                glossy_bounces: 4,
                roulette_start: 4,
                ..Default::default()
            };
            job.tile_pixels = 4096;
            let mut pump = Pump::new();
            let result = pump.until(&mut job, RenderJob::is_complete);
            write(&path, &format!("case{index}-pump.txt"), &pump.log);
            result.unwrap();
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0);
            assert!(image.samples.iter().all(|n| *n == spp));
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
            );
            write(&path, &format!("case{index}-raw.bin"), image_bytes(image));
            write(
                &path,
                &format!("case{index}-settings.txt"),
                format!("mode={mode:?} seed={seed} spp={spp}"),
            );
            job.cancel();
            drop(job);
            wait(&domain).unwrap();
            let scopes = (
                pollster::block_on(i.pop()),
                pollster::block_on(o.pop()),
                pollster::block_on(v.pop()),
            );
            write(
                &path,
                &format!("case{index}-scopes.txt"),
                format!("{scopes:?}"),
            );
            assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
            assert_eq!(domain.budget().submitted_frame_count(), 0);
        }
    }
}
