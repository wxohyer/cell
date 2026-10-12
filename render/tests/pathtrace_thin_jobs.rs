//! Real positive-author Core prepare/RenderJob/publication, no private GPU patches.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::{DecodedPrimitive, PbrExtensions, PbrTransmission};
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
const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/thin-jobs";
const LIMIT: usize = 512 * 1024;
const UPLOAD: u64 = 32 * 1024;
const WIDTH: u32 = 16;
const HEIGHT: u32 = 16;
const SEED: u32 = 137;
fn settings() -> TraceSettings {
    TraceSettings {
        seed: SEED,
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 4,
        ..Default::default()
    }
}
fn input(kind: usize) -> TraceScene {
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
    let (eta, factor, tint) = if kind == 1 {
        (1.5, 0.5, [0.8, 0.6, 0.4])
    } else {
        (1., 1., [1.; 3])
    };
    let material = TraceMaterial {
        base_color: [tint[0], tint[1], tint[2], 1.],
        metallic: 0.,
        roughness: 0.,
        double_sided: true,
        extensions: PbrExtensions {
            ior: eta,
            transmission: PbrTransmission {
                factor,
                ..Default::default()
            },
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
        name: format!("formal thin Job {kind}"),
        meshes: vec![TraceMesh {
            name: "controlled unit triangle".into(),
            geometry,
        }],
        materials: vec![material],
        instances: if kind == 2 {
            vec![instance.clone(), instance]
        } else {
            vec![instance]
        },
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
#[test]
fn actual_author_thin_prepare_and_quality_preflight_preserve_source() {
    for kind in 0..4 {
        let source = input(kind);
        let bytes = forecast(&source);
        let scene = prepare::prepare(&source).unwrap();
        render::pathtrace::tracer::validate_scene_settings(&scene, settings()).unwrap();
        let mut bad = settings();
        bad.roulette_start = 3;
        assert!(render::pathtrace::tracer::validate_scene_settings(&scene, bad).is_err());
        assert!(source.meshes[0].geometry.normals.is_none());
        assert_eq!(
            source.materials[0].extensions.transmission.factor,
            if kind == 1 { 0.5 } else { 1. }
        );
        println!("case{kind} conservative GPU payload={bytes} limit={LIMIT}");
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
    let label = std::env::var("CELL_THIN_JOBS_RUN").expect("fresh explicit gpu-01 label");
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
        // A published thin frame is never current unvalidated accumulation. Its
        // current image was validated by the real ticket; observe both epochs.
        if let Some(view) = job.tracer.presented_view() {
            let image = job
                .image
                .as_ref()
                .ok_or("front without qualified CPU snapshot")?;
            if view.epoch != image.epoch {
                return Err("front/image epoch mismatch".into());
            }
            image.validate_diagnostics()?;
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
    b.extend_from_slice(bytemuck::cast_slice(&image.pixels));
    b.extend_from_slice(bytemuck::cast_slice(&image.samples));
    b
}
#[test]
#[ignore = "actual production ThinJob both ABIs with real snapshot/publication; Root exclusive GPU authorization"]
fn positive_thin_jobs_validate_publish_and_retire_actual_gpu() {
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
        include_bytes!("pathtrace_thin_jobs.rs"),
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
        for kind in 0..4 {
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
            let cam = camera(&prepared);
            write(
                &path,
                &format!("{name}-case.txt"),
                format!(
                    "kind={kind} size=16x16 spp=2 seed={SEED} camera={cam:?} settings={:?} GPUupper={bytes} limit={LIMIT} positive_author_factor={} source_normals_none={}",
                    settings(),
                    source.materials[0].extensions.transmission.factor,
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
                    job.settings = settings();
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
                    if kind == 3 {
                        stage = "settings before upload";
                        job.settings.roulette_start = 3;
                        let mut encoder =
                            domain.device().create_command_encoder(&Default::default());
                        let mut pins = domain
                            .new_frame()
                            .map_err(|e| Message::debug(&e).text().to_owned())?;
                        let mut allowance = budget();
                        let result = job.encode_next(&mut encoder, &mut pins, &mut allowance);
                        let error = match result {
                            Err(e) => e,
                            _ => return Err("illegal RR accepted".into()),
                        };
                        write(&path, &format!("{name}-settings-error.txt"), &error);
                        if !error.contains("D/G/RR")
                            || allowance.stats().dynamic_upload_reserved_bytes != 0
                            || job.tracer.has_presentation()
                            || job.completed_spp() != 0
                        {
                            return Err("settings rejection wrote/uploaded/published".into());
                        }
                        drop(encoder);
                        drop(pins);
                        return Ok(());
                    }
                    if kind == 2 {
                        stage = "coincident typed failure";
                        let mut failure = None;
                        let start = Instant::now();
                        while failure.is_none() {
                            if start.elapsed() > Duration::from_secs(30) {
                                return Err("diagnostic failure not delivered".into());
                            }
                            if let Err(e) = pump.tick(&mut job) {
                                failure = Some(e);
                            }
                        }
                        let error = failure.unwrap();
                        write(&path, &format!("{name}-diagnostic-error.txt"), &error);
                        if !error.contains("coincident surface")
                            || !error.contains("mask=0x4")
                            || job.tracer.has_presentation()
                            || job.image.is_some()
                            || !job.cancelled
                        {
                            return Err("coincident result became drawable/untyped".into());
                        }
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
                    if two.min_spp() != 2
                        || two.invalid_samples != 0
                        || two.diagnostics.bits() != 0
                        || !job.tracer.has_presentation()
                    {
                        return Err("second sweep lacks same-snapshot valid publication".into());
                    }
                    if kind == 0 {
                        if two.pixels.iter().any(|p| *p != [1., 1., 1., 1.]) {
                            return Err("perfect matched-index sheet failed exact constant HDR pass-through".into());
                        }
                    } else if two
                        .pixels
                        .iter()
                        .any(|p| p.iter().any(|v| !v.is_finite() || *v < 0.))
                        || !two.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 0.))
                    {
                        return Err(
                            "nontrivial tint produced invalid or entirely dark output".into()
                        );
                    }
                    stage = "reset retirement";
                    let epoch = two.epoch;
                    job.reset(cam, settings());
                    if job.image.is_some() || job.tracer.has_presentation() {
                        return Err("reset retained old qualified view".into());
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
                    stage = "drop submitted but not retired receipt";
                    job.reset(cam, settings());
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
