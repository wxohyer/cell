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
    use cell_3d::render_recipe::{
        RecipeDenoise, RecipeDisplayProfile, RecipeMaskFilter, RecipeNormalFilter,
    };
    use raytrace::{
        job::RenderJob,
        loader::{self, EnvironmentSource, LoadRequest, ModelSource},
        snapshot::{self, CameraSelection, SnapshotCapture, SnapshotEnvironment, SnapshotModel},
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
            "  --shadow-catcher ground_y  Direct-light neutral receiver; no stage; solid/transparent background
  --grounded height,radius,ground_y,center_x,center_z  Camera-visible dome only; relative world coordinates
  --texture-edge 512|1024|2048|0  Derived GLB texture quality; 0 preserves original
  --denoise-prefilter true|false  Optional auxiliary prefilter; requires --denoise true
  --sampling counter-hash-v1|sobol4-shuffled-scrambled-v1  Progressive fixed-address profile
  --display-profile narkowicz-fit-srgb-v1|linear-clamp-srgb-v1  Output-only display curve
  --normal-filter renormalize-v1|unit-mean-vmf-ggx-code-v1  Experimental primary generated normal-mip profile
  --mask-filter mip-threshold-v1|primary-base-material-v1  Experimental primary Mask material base-level supersampling
  --capture-npy DIR  Optional linear beauty/coverage and guide QA buffers, before denoise
  --capture-filtered-npy DIR  Optional filtered HDR QA buffers; requires denoise
  --recipe FILE  Replay a strict content-qualified render job snapshot
  --write-recipe NEW_FILE  Export this resolved request without overwriting a file
With --recipe, only --out, --timeout, --capture-npy, --capture-filtered-npy and --write-recipe may also be supplied."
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
                "--texture-edge",
                "--camera",
                "--hdr",
                "--size",
                "--spp",
                "--tile",
                "--seed",
                "--sampling",
                "--normal-filter",
                "--mask-filter",
                "--display-profile",
                "--bounces",
                "--exposure",
                "--debug",
                "--out",
                "--timeout",
                "--stage",
                "--lighting",
                "--background",
                "--denoise",
                "--denoise-prefilter",
                "--capture-npy",
                "--capture-filtered-npy",
                "--recipe",
                "--write-recipe",
                "--grounded",
                "--shadow-catcher",
            ]
            .contains(&pair[0].as_str())
        {
            bail!("Unknown option or missing value: {}", pair[0]);
        }
        if options.insert(pair[0].as_str(), pair[1].as_str()).is_some() {
            bail!("Duplicate option: {}", pair[0]);
        }
    }
    if options.contains_key("--recipe")
        && options.keys().any(|key| {
            ![
                "--recipe",
                "--write-recipe",
                "--out",
                "--timeout",
                "--capture-npy",
                "--capture-filtered-npy",
            ]
            .contains(key)
        })
    {
        bail!("A snapshot replay cannot mix current rendering flags with frozen parameters");
    }
    let recipe_path = options.get("--recipe").map(PathBuf::from);
    let recipe = recipe_path
        .as_ref()
        .map(|path| {
            snapshot::read_snapshot(path, raytrace::cpu_budget::host_cpu_budget(), &|| false)
        })
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let get = |key, default| *options.get(key).unwrap_or(&default);
    let size: u32 = get("--size", "512").parse()?;
    let spp: u32 = get("--spp", "64").parse()?;
    let tile: u32 = get("--tile", "262144").parse()?;
    let seed: u32 = get("--seed", "1").parse()?;
    let bounces: u32 = get("--bounces", "6").parse()?;
    let exposure: f32 = get("--exposure", "0").parse()?;
    let display_profile =
        RecipeDisplayProfile::from_key(get("--display-profile", "narkowicz-fit-srgb-v1"))
            .context("Unknown display profile")?;
    let mask_filter = RecipeMaskFilter::from_key(get("--mask-filter", "mip-threshold-v1"))
        .context("Unknown mask filter profile")?;
    let normal_filter = RecipeNormalFilter::from_key(get("--normal-filter", "renormalize-v1"))
        .context("Unknown normal filter profile")?;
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
    let loaded = if let (Some(recipe), Some(path)) = (&recipe, &recipe_path) {
        recipe
            .load(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new(".")),
                &|| false,
            )
            .map_err(anyhow::Error::msg)?
    } else {
        loader::load(
            LoadRequest {
                texture_edge: options
                    .get("--texture-edge")
                    .unwrap_or(&"512")
                    .parse()
                    .context("Invalid texture edge")?,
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
        .map_err(anyhow::Error::msg)?
    };
    let prepared = &loaded.prepared;
    for diagnostic in prepared.diagnostics() {
        eprintln!("Scene: {diagnostic}");
    }
    let camera = if let Some(recipe) = &recipe {
        snapshot::camera(&recipe.parameters, prepared.origin()).map_err(anyhow::Error::msg)?
    } else if let Some(key) = options.get("--camera") {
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
    let debug = match get("--debug", "beauty") {
        "beauty" => 0,
        "normal" => 1,
        "depth" => 2,
        mode => bail!("Unknown diagnostic mode: {mode}"),
    };
    let background = match get("--background", "environment") {
        "environment" => 0,
        "white" => 1,
        "gray" => 2,
        "black" => 3,
        "transparent" => 4,
        mode => bail!("Unknown background: {mode}"),
    };
    let denoise = match get("--denoise", "false") {
        "false" => false,
        "true" => true,
        v => bail!("Invalid --denoise value: {v}"),
    };
    let prefilter = match get("--denoise-prefilter", "false") {
        "false" => false,
        "true" => true,
        v => bail!("Invalid --denoise-prefilter value: {v}"),
    };
    if prefilter && !denoise {
        bail!("--denoise-prefilter true requires --denoise true");
    }
    let denoise_mode = if !denoise {
        RecipeDenoise::Off
    } else if prefilter {
        RecipeDenoise::OidnPrefiltered
    } else {
        RecipeDenoise::Oidn
    };
    let settings = recipe
        .as_ref()
        .map(|recipe| snapshot::trace_settings_at(&recipe.parameters, prepared.origin()))
        .transpose()
        .map_err(anyhow::Error::msg)?
        .unwrap_or(raytrace::tracer::TraceSettings {
            mask_filter,
            normal_filter,
            seed,
            sampling: options
                .get("--sampling")
                .map(|v| {
                    cell_3d::render_recipe::RecipeSampling::from_key(v)
                        .ok_or_else(|| anyhow::anyhow!("Unknown sampling profile: {v}"))
                })
                .transpose()?
                .unwrap_or(cell_3d::render_recipe::RecipeSampling::CounterHash),
            max_bounces: bounces,
            diffuse_bounces: bounces,
            glossy_bounces: bounces,
            debug_mode: debug,
            background_mode: background,
            ..Default::default()
        });
    let mut settings = settings;
    if let Some(value) = options.get("--grounded") {
        let mut values = [0f32; 5];
        let mut parts = value.split(',');
        for v in &mut values {
            *v = parts
                .next()
                .context("--grounded requires height,radius,ground_y,center_x,center_z")?
                .parse()?;
        }
        if parts.next().is_some() {
            bail!("--grounded requires exactly five values");
        }
        let dome = cell_3d::render_recipe::GroundedBackground {
            capture_height: values[0],
            radius: values[1],
            ground_height: values[2],
            center: [values[3], values[4]],
        };
        dome.validate().map_err(anyhow::Error::msg)?;
        settings.grounded_background = Some(dome);
    }
    if let Some(value) = options.get("--shadow-catcher") {
        let catcher = cell_3d::render_recipe::ShadowCatcher {
            ground_height: value.parse()?,
        };
        catcher.validate().map_err(anyhow::Error::msg)?;
        if stage != StageKind::None || settings.background_mode == 0 {
            bail!("--shadow-catcher requires --stage none and a solid/transparent background");
        }
        settings.shadow_catcher = Some(catcher);
    }
    let output_size = recipe
        .as_ref()
        .map(|r| (r.parameters.output.size[0], r.parameters.output.size[1]))
        .unwrap_or_else(|| camera.output_extent(size));
    let spp = recipe
        .as_ref()
        .map(|r| r.parameters.output.samples_per_pixel)
        .unwrap_or(spp);
    let tile = recipe
        .as_ref()
        .map(|r| r.parameters.output.batch_pixels)
        .unwrap_or(tile);
    let exposure = recipe
        .as_ref()
        .map(|r| r.parameters.output.exposure_ev)
        .unwrap_or(exposure);
    let display_profile = recipe
        .as_ref()
        .map(|r| r.parameters.output.display_profile)
        .unwrap_or(display_profile);
    let denoise_mode = recipe
        .as_ref()
        .map(|r| r.parameters.output.denoise)
        .unwrap_or(denoise_mode);
    if options.contains_key("--capture-filtered-npy") && denoise_mode == RecipeDenoise::Off {
        bail!("--capture-filtered-npy requires denoise");
    }
    let mut patch_phase = raytrace::cpu_budget::host_cpu_budget()
        .reserve(128 * std::mem::size_of::<(usize, f32, f32)>())
        .map_err(anyhow::Error::msg)?;
    let patches: Vec<(usize, f32, f32)> = recipe
        .as_ref()
        .map(|r| {
            r.parameters
                .material_overrides
                .iter()
                .map(|p| (p.index as usize, p.metallic, p.roughness))
                .collect()
        })
        .unwrap_or_default();
    let patch_bytes = patches.capacity() * std::mem::size_of::<(usize, f32, f32)>();
    let patches = patch_phase
        .own(patches, patch_bytes)
        .map_err(anyhow::Error::msg)?;
    let output_snapshot = if options.contains_key("--write-recipe")
        || options.contains_key("--capture-npy")
        || options.contains_key("--capture-filtered-npy")
    {
        let capture = SnapshotCapture::new(raytrace::cpu_budget::host_cpu_budget(), || {
            let model =
                if let (Some(frozen), Some(views)) = (&loaded.frozen_model, &loaded.source_views) {
                    SnapshotModel::Glb {
                        locator: frozen
                            .path
                            .to_str()
                            .ok_or("GLB snapshot path must be UTF-8")?
                            .into(),
                        receipt: frozen.receipt,
                        selected_scene: views.selected_scene,
                        import_snapshot_sha256: views.import_snapshot_digest.hex(),
                    }
                } else if let Some(recipe) = &recipe {
                    recipe.model.clone()
                } else {
                    match get("--scene", "cornell") {
                        "cornell" => SnapshotModel::Cornell,
                        "materials" => SnapshotModel::Materials,
                        _ => return Err("unknown snapshot builtin".into()),
                    }
                };
            let environment = if let (Some(path), Some(receipt)) =
                (&loaded.environment_path, loaded.environment_receipt)
            {
                SnapshotEnvironment::File {
                    locator: path
                        .to_str()
                        .ok_or("environment snapshot path must be UTF-8")?
                        .into(),
                    receipt,
                }
            } else if let Some(recipe) = &recipe {
                recipe.environment.clone()
            } else {
                SnapshotEnvironment::Original
            };
            let camera_selection = if let Some(recipe) = &recipe {
                recipe.camera_selection.clone()
            } else if let Some(key) = options.get("--camera") {
                let camera = loaded
                    .source_views
                    .as_ref()
                    .and_then(|v| v.cameras.iter().find(|c| c.source_node.to_string() == *key))
                    .ok_or("source camera snapshot missing")?;
                CameraSelection::Source {
                    node: camera.source_node,
                    key: camera.key.clone(),
                }
            } else {
                CameraSelection::Fit
            };
            let parameters = if let Some(recipe) = &recipe {
                let mut parameters = recipe.parameters.clone();
                parameters.camera.origin = prepared.origin();
                parameters.camera.position = camera.position;
                parameters.camera.target = camera.target;
                parameters.camera.up = camera.up;
                parameters.trace.grounded_background = settings.grounded_background;
                parameters.trace.shadow_catcher = settings.shadow_catcher;
                parameters
            } else {
                snapshot::parameters(
                    camera,
                    prepared.origin(),
                    settings,
                    output_size,
                    spp,
                    tile,
                    exposure,
                    display_profile,
                    denoise_mode,
                    &StageOptions {
                        stage,
                        lighting,
                        ..Default::default()
                    },
                    &patches,
                )?
            };
            Ok((
                model,
                environment,
                camera_selection,
                parameters,
                prepared.clone(),
            ))
        })
        .map_err(anyhow::Error::msg)?;
        let fresh = capture
            .freeze(raytrace::cpu_budget::host_cpu_budget())
            .map_err(anyhow::Error::msg)?;
        if let Some(path) = options.get("--write-recipe") {
            let path = PathBuf::from(path);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            snapshot::write_snapshot_new(&path, &fresh, raytrace::cpu_budget::host_cpu_budget())
                .map_err(anyhow::Error::msg)?;
            println!("Snapshot written {}", path.display());
        }
        Some(fresh)
    } else {
        None
    };
    let scene = loaded.scene;
    let prepared = loaded.prepared;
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
    let mut job = RenderJob::new_with_priority(
        domain.clone(),
        prepared,
        camera,
        output_size.0,
        output_size.1,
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
    job.presentation_enabled = false;
    job.settings = settings;
    if !patches.is_empty() {
        job.set_material_factors(&patches)
            .map_err(anyhow::Error::msg)?;
    }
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
        raytrace::capture::capture_snapshot_with_metadata(
            PathBuf::from(directory).as_path(),
            image,
            output_snapshot.as_deref().expect("capture context"),
            raytrace::capture::CaptureKind::Raw,
        )?;
    }
    let denoised = if denoise_mode != RecipeDenoise::Off {
        Some(
            raytrace::denoise::denoise_with_options(
                image,
                &std::sync::atomic::AtomicBool::new(false),
                render::pathtrace::denoise_oidn::OidnOptions {
                    prefilter_auxiliary: denoise_mode == RecipeDenoise::OidnPrefiltered,
                },
            )
            .map_err(anyhow::Error::msg)?,
        )
    } else {
        None
    };
    let image = denoised.as_ref().unwrap_or(image);
    if let Some(directory) = options.get("--capture-filtered-npy") {
        raytrace::capture::capture_snapshot_with_metadata(
            PathBuf::from(directory).as_path(),
            image,
            output_snapshot.as_deref().expect("capture context"),
            raytrace::capture::CaptureKind::Oidn,
        )?;
    }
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
    let rgba = raytrace::cpu_image::tone_mapped_profile(image, exposure, display_profile)
        .map_err(anyhow::Error::msg)?;
    snapshot::write_artifact_new(&out, |file| {
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(file),
            &rgba,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())
    })
    .map_err(anyhow::Error::msg)?;
    println!(
        "Saved {} · min/mean SPP {}/{:.2} · {:.3}s total (CPU + GPU + readback; not GPU timestamp)",
        out.display(),
        image.min_spp(),
        image.mean_spp(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
