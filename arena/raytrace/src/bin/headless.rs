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
    use raytrace::{input::TraceScene, job::RenderJob, prepare};
    use render::core::device_resources::DeviceResources;
    use std::{
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "raytrace headless\n  --scene cornell|materials  --glb FILE  --hdr FILE\n  --size 512  --spp 64  --tile 16384  --seed 1  --bounces 6\n  --debug beauty|normal|depth  --exposure 0  --out captures/raytrace.png  --timeout 900\nAll output is derived preview data; source assets are read only."
        );
        return Ok(());
    }
    let mut options = std::collections::BTreeMap::new();
    for pair in args.chunks(2) {
        if pair.len() != 2
            || ![
                "--scene",
                "--glb",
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
    let tile: u32 = get("--tile", "16384").parse()?;
    let seed: u32 = get("--seed", "1").parse()?;
    let bounces: u32 = get("--bounces", "6").parse()?;
    let exposure: f32 = get("--exposure", "0").parse()?;
    let timeout: u64 = get("--timeout", "900").parse()?;
    if !(16..=2048).contains(&size)
        || !(1..=65536).contains(&spp)
        || tile == 0
        || tile > 65536
        || !(1..=32).contains(&bounces)
        || !exposure.is_finite()
        || !(-20.0..=20.0).contains(&exposure)
        || timeout == 0
    {
        bail!("Invalid bounded render settings");
    }
    let started = Instant::now();
    let mut scene = if let Some(path) = options.get("--glb") {
        let bytes = read_bounded(path, 64 * 1024 * 1024)?;
        raytrace::adapters::import_glb(&bytes)
            .await
            .map_err(anyhow::Error::msg)?
    } else {
        match get("--scene", "cornell") {
            "cornell" => TraceScene::cornell_box(),
            "materials" => TraceScene::material_spheres(),
            name => bail!("Unknown scene: {name}"),
        }
    };
    if let Some(path) = options.get("--hdr") {
        scene.environment = raytrace::adapters::import_hdr(&read_bounded(path, 64 * 1024 * 1024)?)
            .map_err(anyhow::Error::msg)?;
    }
    for diagnostic in &scene.diagnostics {
        eprintln!("Scene: {diagnostic}");
    }
    let prepared = Arc::new(prepare::prepare(&scene).map_err(anyhow::Error::msg)?);
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await?;
    let info = adapter.get_info();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("Raytrace headless"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await?;
    let domain = DeviceResources::new(instance, device, queue, Default::default());
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let camera = prepared.default_camera;
    let mut job = RenderJob::new(domain.clone(), prepared, camera, size, size, spp)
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
    job.settings.seed = seed;
    job.settings.max_bounces = bounces;
    job.settings.diffuse_bounces = bounces;
    job.settings.glossy_bounces = bounces;
    job.tile_pixels = tile;
    eprintln!(
        "{} / {:?} · {} · {}×{} · {} SPP",
        info.name, info.backend, scene.name, size, size, spp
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
        &image.tone_mapped_rgba8(exposure),
        size,
        size,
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
#[cfg(not(target_arch = "wasm32"))]
fn read_bounded(path: &str, max: u64) -> anyhow::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    anyhow::ensure!(file.metadata()?.len() <= max, "File exceeds byte budget");
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= max, "File exceeds byte budget");
    Ok(bytes)
}
