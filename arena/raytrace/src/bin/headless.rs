//! Windowless host for the same tracer and bounded job pump used by EUI.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    pollster::block_on(run())
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
async fn run() -> anyhow::Result<()> {
    use anyhow::{Context, bail};
    use raytrace::{
        job::RenderJob,
        loader::{self, EnvironmentSource, LoadRequest, ModelSource},
        stage::{LightingPreset, StageKind, StageOptions},
    };
    use render::core::device_resources::DeviceResources;
    use std::{
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "raytrace headless\n  --scene cornell|materials  --glb FILE  --source-scene INDEX  --camera NODE_INDEX  --hdr HDR_OR_EXR\n  --size 512  --spp 64  --tile 262144  --seed 1  --bounces 6\n  --stage none|floor|pedestal --lighting original|none|studio|light-box\n  --background environment|white|gray|black|transparent --denoise true|false\n  --debug beauty|normal|depth  --exposure 0  --out captures/raytrace.png  --timeout 900\nAll output is derived preview data; source assets are read only."
        );
        println!(
            "  --capture-npy DIR  Optional linear beauty/coverage and guide QA buffers, before denoise"
        );
        return Ok(());
    }
    let mut options = std::collections::BTreeMap::new();
    for pair in args.chunks(2) {
        if pair.len() != 2
            || ![
                "--scene",
                "--glb",
                "--source-scene",
                "--camera",
                "--hdr",
                "--size",
                "--spp",
                "--tile",
                "--seed",
                "--bounces",
                "--exposure",
                "--debug",
                "--out",
                "--timeout",
                "--stage",
                "--lighting",
                "--background",
                "--denoise",
                "--capture-npy",
            ]
            .contains(&pair[0].as_str())
        {
            bail!("Unknown option or missing value: {}", pair[0]);
        }
        if options.insert(pair[0].as_str(), pair[1].as_str()).is_some() {
            bail!("Duplicate option: {}", pair[0]);
        }
    }
    let get = |key, default| *options.get(key).unwrap_or(&default);
    let size: u32 = get("--size", "512").parse()?;
    let spp: u32 = get("--spp", "64").parse()?;
    let tile: u32 = get("--tile", "262144").parse()?;
    let seed: u32 = get("--seed", "1").parse()?;
    let bounces: u32 = get("--bounces", "6").parse()?;
    let exposure: f32 = get("--exposure", "0").parse()?;
    let timeout: u64 = get("--timeout", "900").parse()?;
    if !(16..=2048).contains(&size)
        || !(1..=65536).contains(&spp)
        || tile == 0
        || tile > 1_048_576
        || !(1..=32).contains(&bounces)
        || !exposure.is_finite()
        || !(-20.0..=20.0).contains(&exposure)
        || timeout == 0
    {
        bail!("Invalid bounded render settings");
    }
    let started = Instant::now();
    let model = if let Some(path) = options.get("--glb") {
        ModelSource::File(PathBuf::from(path))
    } else {
        match get("--scene", "cornell") {
            "cornell" => ModelSource::Cornell,
            "materials" => ModelSource::Materials,
            name => bail!("Unknown scene: {name}"),
        }
    };
    let environment = options
        .get("--hdr")
        .map(|p| EnvironmentSource::File(PathBuf::from(p)))
        .unwrap_or(EnvironmentSource::Original);
    let stage = StageKind::from_key(get("--stage", "none")).context("Invalid stage")?;
    let light_key = get("--lighting", "original");
    let lighting = LightingPreset::from_key(if light_key == "original" {
        "model"
    } else {
        light_key
    })
    .context("Invalid lighting")?;
    let loaded = loader::load(
        LoadRequest {
            selected_scene: options
                .get("--source-scene")
                .map(|v| v.parse::<u32>())
                .transpose()
                .context("Invalid source scene index")?,
            source_views: None,
            frozen_model: None,
            canonical: None,
            model,
            environment,
            stage: StageOptions {
                stage,
                lighting,
                ..Default::default()
            },
        },
        &|| false,
    )
    .map_err(anyhow::Error::msg)?;
    let scene = loaded.scene;
    let prepared = loaded.prepared;
    for diagnostic in prepared.diagnostics() {
        eprintln!("Scene: {diagnostic}");
    }
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await?;
    let info = adapter.get_info();
    let profile = render::core::device_profile::for_adapter(
        &adapter,
        render::pathtrace::gpu_requirements(true),
    )
    .map_err(anyhow::Error::msg)?;
    if let Some(reason) = &profile.fallback_reason {
        eprintln!("GPU: {reason}");
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("Raytrace headless"),
            required_limits: profile.limits,
            ..Default::default()
        })
        .await?;
    let domain = DeviceResources::new(instance, device, queue, Default::default());
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let camera = if let Some(key) = options.get("--camera") {
        let views = loaded
            .source_views
            .as_ref()
            .context("No source cameras in this sample")?;
        let source = views
            .cameras
            .iter()
            .find(|c| c.source_node.to_string() == *key)
            .context("Unknown source camera node")?;
        raytrace::loader::source_trace_camera(source, prepared.origin())
            .map_err(anyhow::Error::msg)?
    } else {
        prepared.default_camera()
    };
    let mut job = RenderJob::new_with_priority(
        domain.clone(),
        prepared,
        camera,
        camera.output_extent(size).0,
        camera.output_extent(size).1,
        spp,
        render::core::gpu_work::GpuWorkPriority::Background,
    )
    .map_err(anyhow::Error::msg)?;
    if let Some(error) = scope.pop().await {
        bail!("GPU pipeline validation: {error}");
    }
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    job.settings.debug_mode = match get("--debug", "beauty") {
        "beauty" => 0,
        "normal" => 1,
        "depth" => 2,
        mode => bail!("Unknown diagnostic mode: {mode}"),
    };
    job.presentation_enabled = false;
    job.settings.background_mode = match get("--background", "environment") {
        "environment" => 0,
        "white" => 1,
        "gray" => 2,
        "black" => 3,
        "transparent" => 4,
        mode => bail!("Unknown background: {mode}"),
    };
    job.settings.seed = seed;
    job.settings.max_bounces = bounces;
    job.settings.diffuse_bounces = bounces;
    job.settings.glossy_bounces = bounces;
    job.tile_pixels = tile;
    eprintln!(
        "{} / {:?} · {} · {}×{} · {} SPP",
        info.name, info.backend, scene.name, job.width, job.height, spp
    );
    let mut last_spp = 0;
    while !job.is_complete() {
        if started.elapsed() > Duration::from_secs(timeout) {
            job.cancel();
            bail!("Render timed out after {timeout} seconds");
        }
        job.advance().map_err(anyhow::Error::msg)?;
        if let Some(image) = &job.image {
            if image.min_spp() != last_spp {
                last_spp = image.min_spp();
                eprintln!(
                    "{last_spp}/{spp} SPP · {:.2}s",
                    started.elapsed().as_secs_f32()
                );
            }
        }
        if job.pending() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    if let Some(error) = scope.pop().await {
        bail!("GPU validation: {error}");
    }
    let image = job.image.as_ref().context("missing completed output")?;
    if let Some(directory) = options.get("--capture-npy") {
        raytrace::capture::capture_snapshot(PathBuf::from(directory).as_path(), image)?;
    }
    let denoised = match get("--denoise", "false") {
        "false" => None,
        "true" => Some(
            raytrace::denoise::denoise(image, &std::sync::atomic::AtomicBool::new(false))
                .map_err(anyhow::Error::msg)?,
        ),
        v => bail!("Invalid --denoise value: {v}"),
    };
    let image = denoised.as_ref().unwrap_or(image);
    anyhow::ensure!(
        image.invalid_samples == 0,
        "{} invalid shader samples",
        image.invalid_samples
    );
    if image
        .pixels
        .iter()
        .any(|p| p.iter().any(|v| !v.is_finite()))
    {
        bail!("Non-finite HDR output");
    }
    let out = PathBuf::from(get("--out", "captures/raytrace.png"));
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    image::save_buffer(
        &out,
        &raytrace::cpu_image::tone_mapped(image, exposure).map_err(anyhow::Error::msg)?,
        image.width,
        image.height,
        image::ColorType::Rgba8,
    )?;
    println!(
        "Saved {} · min/mean SPP {}/{:.2} · {:.3}s total (CPU + GPU + readback; not GPU timestamp)",
        out.display(),
        image.min_spp(),
        image.mean_spp(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
