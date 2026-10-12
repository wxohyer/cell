//! Windowless host for the same tracer and bounded job pump used by EUI.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    pollster::block_on(run())
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
const MAX_REPORT_ARGS: usize = 128;
#[cfg(not(target_arch = "wasm32"))]
const MAX_REPORT_ARG_BYTES: usize = 64 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const MAX_REPORT_PATH_BYTES: usize = 8192;
#[cfg(not(target_arch = "wasm32"))]
const MAX_REPORT_BYTES: usize = raytrace::snapshot::MAX_SNAPSHOT_BYTES + 64 * 1024 + 64 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const REPORT_CPU_PHASE_BYTES: usize = 16 * 1024 * 1024;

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
    let performance_started = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .iter()
        .any(|argument| argument == "--performance-report")
    {
        validate_performance_argv(&args)?;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "raytrace headless\n  --scene cornell|materials  --glb FILE  --source-scene INDEX  --camera NODE_INDEX  --hdr HDR_OR_EXR\n  --size 512  --spp 64  --tile 262144  --seed 1  --bounces 6\n  --stage none|floor|pedestal --lighting original|none|studio|light-box\n  --background environment|white|gray|black|transparent --denoise true|false\n  --debug beauty|normal|depth  --exposure 0  --out captures/raytrace.png  --timeout 900\nAll output is derived preview data; source assets are read only."
        );
        println!(
            "  --shadow-catcher ground_y  Direct-light neutral receiver; no stage; solid/transparent background
  --grounded height,radius,ground_y,center_x,center_z  Camera-visible dome only; relative world coordinates
  --texture-edge 512|1024|2048|0  Derived GLB texture quality; 0 preserves original
  --denoise-prefilter true|false  Optional auxiliary prefilter; requires --denoise true
  --buffer-abi compact4|extended8  Explicit storage layout; unavailable requests are rejected
  --sampling counter-hash-v1|sobol4-shuffled-scrambled-v1  Progressive fixed-address profile
  --display-profile narkowicz-fit-srgb-v1|linear-clamp-srgb-v1  Output-only display curve
  --normal-filter renormalize-v1|unit-mean-vmf-ggx-code-v1  Experimental primary generated normal-mip profile
  --mask-filter mip-threshold-v1|primary-base-material-v1  Experimental primary Mask material base-level supersampling
  --capture-npy DIR  Optional linear beauty/coverage and guide QA buffers, before denoise
  --capture-filtered-npy DIR  Optional filtered HDR QA buffers; requires denoise
  --instance-pose FILE  Sparse source-order absolute f64-bit instance pose; no source writes
  --recipe FILE  Replay a strict content-qualified render job snapshot
  --write-recipe NEW_FILE  Export this resolved request without overwriting a file
  --comparison-seconds N  Raw diagnostic sampling window; pauses at a whole sweep, drains, keeps original target SPP; requires capture/report and denoise off
  --performance-report NEW_JSON  Optional wall-clock stage report; refuses overwrite; not GPU timestamps
With --recipe, only --out, --timeout, --capture-npy, --capture-filtered-npy, --write-recipe, --performance-report and --comparison-seconds may also be supplied."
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
                "--buffer-abi",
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
                "--instance-pose",
                "--write-recipe",
                "--performance-report",
                "--comparison-seconds",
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
    if options.contains_key("--recipe") && options.keys().any(|key| !recipe_cli_option_allowed(key))
    {
        bail!(
            "A snapshot replay cannot mix current rendering flags with frozen parameters (including --buffer-abi)"
        );
    }
    let performance_path = options.get("--performance-report").map(PathBuf::from);
    if let Some(path) = &performance_path {
        ensure_new_performance_report(path)?;
    }
    let comparison_limit = options
        .get("--comparison-seconds")
        .map(|text| raytrace::comparison::parse_comparison_seconds(text))
        .transpose()
        .map_err(anyhow::Error::msg)?;
    validate_comparison_request(
        comparison_limit.is_some(),
        performance_path.is_some(),
        options.contains_key("--capture-npy"),
    )?;
    let recipe_path = options.get("--recipe").map(PathBuf::from);
    let recipe = recipe_path
        .as_ref()
        .map(|path| {
            snapshot::read_snapshot(path, raytrace::cpu_budget::host_cpu_budget(), &|| false)
        })
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let requested_abi = if let Some(recipe) = &recipe {
        recipe.buffer_abi().map_err(anyhow::Error::msg)?
    } else {
        snapshot::buffer_abi_from_key(options.get("--buffer-abi").copied().unwrap_or("compact4"))
            .map_err(anyhow::Error::msg)?
    };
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
    let preparation_diagnostics = performance_path
        .as_ref()
        .map(|_| {
            raytrace::preparation_diagnostics::PreparationDiagnostics::new(
                raytrace::cpu_budget::host_cpu_budget(),
            )
        })
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let observe_preparation = |event| {
        if let Some(diagnostics) = &preparation_diagnostics {
            diagnostics.observe(event);
        }
    };
    let preparation_observer = preparation_diagnostics
        .as_ref()
        .map(|_| &observe_preparation as &dyn Fn(raytrace::prepare::PreparationEvent));
    let source_diagnostics = performance_path
        .as_ref()
        .map(|_| {
            raytrace::source_diagnostics::SourceDiagnostics::new(
                raytrace::cpu_budget::host_cpu_budget(),
            )
        })
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let observe_source = |event| {
        if let Some(diagnostics) = &source_diagnostics {
            diagnostics.observe(event);
        }
    };
    let source_observer = source_diagnostics
        .as_ref()
        .map(|_| &observe_source as &dyn Fn(raytrace::source_observation::SourceEvent));
    let load_started = Instant::now();
    let loaded = if let (Some(recipe), Some(path)) = (&recipe, &recipe_path) {
        recipe
            .load_with_observers(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new(".")),
                &|| false,
                preparation_observer,
                source_observer,
            )
            .map_err(anyhow::Error::msg)?
    } else {
        loader::load_with_scene_choices_and_observers(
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
            &|_, _| {},
            preparation_observer,
            source_observer,
        )
        .map_err(anyhow::Error::msg)?
    };
    let load_wall_seconds = load_started.elapsed().as_secs_f64();
    let pose_started = Instant::now();
    let prepared_pose = if let Some(recipe) = &recipe {
        recipe
            .prepare_pose(&loaded, raytrace::cpu_budget::host_cpu_budget(), &|| false)
            .map_err(anyhow::Error::msg)?
    } else if let Some(path) = options.get("--instance-pose") {
        let description = raytrace::snapshot::instance_pose::read_description(
            PathBuf::from(path).as_path(),
            raytrace::cpu_budget::host_cpu_budget(),
            &|| false,
        )
        .map_err(anyhow::Error::msg)?;
        Some(
            description
                .prepare_bound(&loaded, raytrace::cpu_budget::host_cpu_budget(), &|| false)
                .map_err(anyhow::Error::msg)?,
        )
    } else {
        None
    };
    let pose_prepare_wall_seconds = pose_started.elapsed().as_secs_f64();
    let prepared_pose = prepared_pose
        .map(|pose| {
            raytrace::snapshot::instance_pose::SharedPreparedInstancePose::new(
                pose,
                raytrace::cpu_budget::host_cpu_budget(),
            )
        })
        .transpose()
        .map_err(anyhow::Error::msg)?;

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
    if comparison_limit.is_some() && denoise_mode != RecipeDenoise::Off {
        bail!(
            "Timed comparison preserves a raw sampling signal and requires the frozen denoise mode Off"
        );
    }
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
    let snapshot_started = Instant::now();
    let output_snapshot = if options.contains_key("--write-recipe")
        || options.contains_key("--capture-npy")
        || options.contains_key("--capture-filtered-npy")
        || performance_path.is_some()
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
        let capture = if let Some(pose) = &prepared_pose {
            SnapshotCapture::with_instance_pose(capture, pose.clone())
                .map_err(anyhow::Error::msg)?
        } else {
            capture
        };
        let fresh = capture
            .freeze_with_abi(raytrace::cpu_budget::host_cpu_budget(), requested_abi)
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
    let snapshot_wall_seconds = output_snapshot
        .as_ref()
        .map(|_| snapshot_started.elapsed().as_secs_f64());
    // An Arc alias does not duplicate geometry. Defer report-only statistics and
    // their temporary allocation until the separately admitted reporting phase.
    let performance_prepared = performance_path.as_ref().map(|_| Arc::clone(prepared));
    let scene = loaded.scene;
    let prepared = loaded.prepared;
    let device_setup_started = Instant::now();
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
    let mut requirements = render::pathtrace::gpu_requirements(true);
    if requested_abi == render::pathtrace::TraceAbi::Extended8 {
        requirements.required_compute_storage_buffers = 8;
    }
    let required_storage_buffers = requirements.required_compute_storage_buffers;
    let profile = render::core::device_profile::for_adapter(&adapter, requirements)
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
    let actual_device_max_storage_buffers = device.limits().max_storage_buffers_per_shader_stage;
    anyhow::ensure!(
        actual_device_max_storage_buffers >= required_storage_buffers,
        "Requested {} layout needs {} storage buffers, but the created device provides {}",
        snapshot::buffer_abi_key(requested_abi),
        required_storage_buffers,
        actual_device_max_storage_buffers
    );
    let domain = DeviceResources::new(instance, device, queue, Default::default());
    let device_setup_wall_seconds = device_setup_started.elapsed().as_secs_f64();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let job_new_started = Instant::now();
    let mut job = RenderJob::new_with_priority_and_abi(
        domain.clone(),
        prepared,
        camera,
        output_size.0,
        output_size.1,
        spp,
        render::core::gpu_work::GpuWorkPriority::Background,
        requested_abi,
    )
    .map_err(anyhow::Error::msg)?;
    let job_new_wall_seconds = job_new_started.elapsed().as_secs_f64();
    let resolved_abi = job.tracer.actual_abi();
    anyhow::ensure!(
        resolved_abi == requested_abi,
        "Requested buffer ABI was not preserved"
    );
    let pipeline_validation_started = Instant::now();
    if let Some(error) = scope.pop().await {
        bail!("GPU pipeline validation: {error}");
    }
    let pipeline_validation_wall_seconds = pipeline_validation_started.elapsed().as_secs_f64();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    job.presentation_enabled = false;
    job.settings = settings;
    if let Some(pose) = &prepared_pose {
        job.set_instance_refit_tagged(pose.candidate().clone(), 1)
            .map_err(anyhow::Error::msg)?;
    }

    if !patches.is_empty() {
        job.set_material_factors(&patches)
            .map_err(anyhow::Error::msg)?;
    }
    job.tile_pixels = tile;
    if performance_path.is_some() {
        job.enable_batch_diagnostics().map_err(anyhow::Error::msg)?;
    }
    eprintln!(
        "{} / {:?} · {} · {}×{} · {} SPP",
        info.name, info.backend, scene.name, job.width, job.height, spp
    );
    let mut last_spp = 0;
    let sampling_started = Instant::now();
    let mut comparison = comparison_limit
        .map(|limit| raytrace::comparison::ComparisonBudget::new(limit, sampling_started))
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let mut comparison_snapshot = None;
    let mut comparison_stop_wall_seconds = None;
    while !job.is_complete() {
        if started.elapsed() > Duration::from_secs(timeout) {
            job.cancel();
            bail!("Render timed out after {timeout} seconds");
        }
        if let Some(window) = comparison.as_mut() {
            let stop = window
                .stop_requested(Instant::now())
                .map_err(anyhow::Error::msg)?;
            let (_, serial) = job
                .advance_for_comparison(stop)
                .map_err(anyhow::Error::msg)?;
            if let Some(serial) = serial {
                window
                    .record_stop_snapshot(serial)
                    .map_err(anyhow::Error::msg)?;
                comparison_snapshot = Some(serial);
                comparison_stop_wall_seconds = Some(sampling_started.elapsed().as_secs_f64());
            }
        } else {
            job.advance().map_err(anyhow::Error::msg)?;
        }
        if comparison_snapshot.is_some_and(|serial| job.snapshot_serial >= serial && !job.pending())
        {
            break;
        }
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
    // is_complete requires a completed image at target SPP. advance() interleaves
    // sampling, submission retirement and readback; these cannot be timed apart
    // here without changing the existing pump or adding lower-level timestamps.
    let sampling_and_final_readback_wall_seconds = sampling_started.elapsed().as_secs_f64();
    let host_batch_diagnostics = if performance_path.is_some() {
        let diagnostics = job
            .batch_diagnostics()
            .context("missing enabled batch diagnostics")?;
        anyhow::ensure!(
            diagnostics.valid,
            "Incomplete/invalid Host batch observations: pending={}, inconsistent={}, submitted/completed/observed={}/{}/{}",
            diagnostics.pending_count,
            diagnostics.inconsistent_events,
            diagnostics.submitted,
            diagnostics.completed,
            diagnostics.observed,
        );
        anyhow::ensure!(
            diagnostics.work.enabled
                && diagnostics.work.valid
                && diagnostics
                    .work
                    .upload_first_submit_to_ready_observed_seconds
                    .is_some()
                && diagnostics.work.expected_scene_upload_bytes
                    == Some(diagnostics.work.upload_bytes.observed_units)
                && diagnostics.work.accepted_readbacks > 0
                && diagnostics
                    .work
                    .last_cpu_image
                    .is_some_and(|v| v.snapshot_serial == job.snapshot_serial),
            "Incomplete actual upload/readback/image work observations",
        );
        let expected_pixels = if comparison_snapshot.is_some() {
            job.image
                .as_ref()
                .context("timed comparison has no drained image")?
                .samples
                .iter()
                .map(|count| u64::from(*count))
                .sum()
        } else {
            job.width as u64 * job.height as u64 * spp as u64
        };
        anyhow::ensure!(
            diagnostics.sample_pixels == expected_pixels,
            "Host sampling tile work {} differs from expected {} pixels",
            diagnostics.sample_pixels,
            expected_pixels
        );
        Some(diagnostics)
    } else {
        None
    };
    let completion_validation_started = Instant::now();
    if let Some(error) = scope.pop().await {
        bail!("GPU validation: {error}");
    }
    let completion_validation_wall_seconds = completion_validation_started.elapsed().as_secs_f64();
    if let Some(pose) = &prepared_pose {
        let actual = job
            .tracer
            .applied_prepared_input_digest()
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            actual == pose.candidate().render_input_digest(),
            "Completed image does not belong to the frozen instance pose"
        );
    }
    let target_complete = job.is_complete();
    anyhow::ensure!(
        target_complete || comparison_snapshot.is_some(),
        "Normal output requires the completed frozen target"
    );
    let image = job.image.as_ref().context("missing drained output")?;
    if comparison_snapshot.is_some() {
        anyhow::ensure!(
            job.paused
                && !job.cancelled
                && !job.pending()
                && image.min_spp() > 0
                && image.samples.iter().all(|count| *count == image.min_spp()),
            "Timed comparison must be a valid paused whole-sweep image, not a cancelled/partial tile output"
        );
    }
    let mut raw_capture_wall_seconds = None;
    if let Some(directory) = options.get("--capture-npy") {
        let capture_started = Instant::now();
        raytrace::capture::capture_snapshot_with_metadata(
            PathBuf::from(directory).as_path(),
            image,
            output_snapshot.as_deref().expect("capture context"),
            raytrace::capture::CaptureKind::Raw,
        )?;
        raw_capture_wall_seconds = Some(capture_started.elapsed().as_secs_f64());
    }
    let mut oidn_wall_seconds = None;
    let denoised = if denoise_mode != RecipeDenoise::Off {
        let oidn_started = Instant::now();
        let filtered = raytrace::denoise::denoise_with_options(
            image,
            &std::sync::atomic::AtomicBool::new(false),
            render::pathtrace::denoise_oidn::OidnOptions {
                prefilter_auxiliary: denoise_mode == RecipeDenoise::OidnPrefiltered,
            },
        )
        .map_err(anyhow::Error::msg)?;
        oidn_wall_seconds = Some(oidn_started.elapsed().as_secs_f64());
        Some(filtered)
    } else {
        None
    };
    let image = denoised.as_ref().unwrap_or(image);
    let mut filtered_capture_wall_seconds = None;
    if let Some(directory) = options.get("--capture-filtered-npy") {
        let capture_started = Instant::now();
        raytrace::capture::capture_snapshot_with_metadata(
            PathBuf::from(directory).as_path(),
            image,
            output_snapshot.as_deref().expect("capture context"),
            raytrace::capture::CaptureKind::Oidn,
        )?;
        filtered_capture_wall_seconds = Some(capture_started.elapsed().as_secs_f64());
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
    let display_transform_started = Instant::now();
    let rgba = raytrace::cpu_image::tone_mapped_profile(image, exposure, display_profile)
        .map_err(anyhow::Error::msg)?;
    let display_transform_wall_seconds = display_transform_started.elapsed().as_secs_f64();
    let png_started = Instant::now();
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
    let png_wall_seconds = png_started.elapsed().as_secs_f64();
    let run_to_png_wall_seconds = performance_started.elapsed().as_secs_f64();
    println!(
        "Saved {} · min/mean SPP {}/{:.2} · {:.3}s total (CPU + GPU + readback; not GPU timestamp)",
        out.display(),
        image.min_spp(),
        image.mean_spp(),
        started.elapsed().as_secs_f64()
    );
    if let Some(path) = &performance_path {
        // Frozen parameters already obey the strict snapshot metadata bounds,
        // and argv is limited to 128 strings / 64 KiB. This conservative fixed
        // allowance covers report statistics, JSON tree/string copies and stream
        // serialization. RenderJobSnapshot::encode has its own separate budget
        // and owned byte buffer; neither it nor the host's total limit is raised.
        // Admission begins after run_to_png_wall_seconds was captured above.
        let _report_phase = raytrace::cpu_budget::host_cpu_budget()
            .reserve(REPORT_CPU_PHASE_BYTES)
            .map_err(anyhow::Error::msg)?;
        let frozen = output_snapshot
            .as_deref()
            .expect("performance capture context");
        let encoded = frozen
            .encode(raytrace::cpu_budget::host_cpu_budget())
            .map_err(anyhow::Error::msg)?;
        let frozen_recipe_sha256 = db::BlobId::for_bytes(&encoded).hex();
        let shaders = render::pathtrace::shader_sources_for_abi(resolved_abi);
        let prepared = performance_prepared
            .as_ref()
            .expect("performance geometry context");
        let bvh = prepared.bvh_statistics();
        let performance_geometry = serde_json::json!({
            "bvh": { "nodes": bvh.nodes, "leaves": bvh.leaves, "maximum_depth": bvh.maximum_depth,
                "sah_splits": bvh.sah_splits, "median_fallbacks": bvh.median_fallbacks,
                "median_fallback_items": bvh.median_fallback_items, "median_sorted_items": bvh.median_sorted_items },
            "triangles": prepared.triangle_count(),
            "instances": prepared.instance_count(),
            "referenced_blas": prepared.blas_count(),
            "retained_cpu_layout_bytes": prepared.retained_cpu_bytes().map_err(anyhow::Error::msg)?,
        });
        let accounted_wall_seconds = load_wall_seconds
            + pose_prepare_wall_seconds
            + snapshot_wall_seconds.unwrap_or(0.)
            + device_setup_wall_seconds
            + job_new_wall_seconds
            + pipeline_validation_wall_seconds
            + sampling_and_final_readback_wall_seconds
            + completion_validation_wall_seconds
            + raw_capture_wall_seconds.unwrap_or(0.)
            + oidn_wall_seconds.unwrap_or(0.)
            + filtered_capture_wall_seconds.unwrap_or(0.)
            + display_transform_wall_seconds
            + png_wall_seconds;
        if let Some(diagnostics) = &preparation_diagnostics {
            anyhow::ensure!(
                diagnostics
                    .snapshot()
                    .matches_single_preparation(scene.meshes.len()),
                "CPU preparation observations incomplete or inconsistent"
            );
        }
        let source_stages = source_diagnostics.as_ref().map(|v| v.snapshot());
        anyhow::ensure!(
            source_stages
                .as_ref()
                .is_some_and(|v| v.matches_successful_load(loaded.raster.is_ok())),
            "Incomplete or inconsistent source stage observations"
        );
        let managed_gpu_peaks = job.domain.budget().peaks();
        let managed_gpu_current = job.domain.budget().usage_summary();
        anyhow::ensure!(
            managed_gpu_peaks.physical_bytes >= managed_gpu_current.physical_bytes,
            "Managed device high water is lower than current charge"
        );
        let source_stage_scope = serde_json::json!({
            "clock": "Synchronous borrowed Host Begin/successful or explicitly handled End clocks on actual source pipeline; importer await and Node child include existing CPU/IO/poll work",
            "nesting": "Loader and model preparation contain child stages; parent and child durations must not be summed as disjoint costs",
            "not_run": "ran=false and completed_wall_seconds=null: a warm cache does not run Node conversion; builtin/reuse paths do not fabricate file reads or decodes",
            "raster_available": loaded.raster.is_ok(),
            "raster_unavailable": "Existing independent raster preparation error ends HandledUnavailable; successful trace source load does not grant raster capability",
            "storage": "Fixed phase slots and stack, actual inline owner size admitted; no growing event log, retained callback or extra reads",
            "memory": "No per-stage peak inferred from boundary samples; global managed CPU/GPU high water has independent authority and incomplete physical coverage",
        });
        let managed_gpu_budget = serde_json::json!({
            "current_physical_bytes": managed_gpu_current.physical_bytes,
            "peak_physical_bytes": managed_gpu_peaks.physical_bytes,
            "peak_reserved_bytes": managed_gpu_peaks.reserved_bytes,
            "peak_resident_bytes": managed_gpu_peaks.resident_bytes,
            "peak_physical_resources": managed_gpu_peaks.physical_resources,
            "peak_submitted_frames": managed_gpu_peaks.submitted_frames,
            "limit_physical_bytes": job.domain.budget().limits().max_physical_bytes,
            "scope": "Exact lifetime high water of this generation ledger's unique admitted charges at authority mutations, including reserved/resident/pool/frame/overlap; not Host sampled maxima, driver physical VRAM, allocator overhead or full budget coverage",
            "independent_maxima": "Reserved/resident/resource/frame maxima may occur at different times; do not add independent peaks",
            "opaque_backend_pipeline_bytes": null,
        });
        let mut report = serde_json::json!({
            "schema_id": "cell.raytrace_headless_performance",
            "schema_version": 1,
            "profile": "wall-clock-stages-v1",
            "complete": true,
            "complete_scope": "Performance report and diagnostic artifacts successfully published; frozen target completion is actual_output.target_complete",
            "report_limits": {
                "argv_count": MAX_REPORT_ARGS, "argv_utf8_bytes": MAX_REPORT_ARG_BYTES,
                "output_bytes": MAX_REPORT_BYTES, "cpu_phase_bytes": REPORT_CPU_PHASE_BYTES,
                "host_batch_collector_managed_bytes": raytrace::batch_diagnostics::BatchDiagnostics::managed_bytes(),
            },
            "argv": args,
            "identity": {
                "executable_path": std::env::current_exe().ok().map(|value| value.to_string_lossy().into_owned()),
                "renderer_profile": snapshot::renderer_profile(resolved_abi, job.tracer.compiled_transport()),
                "prepared_input_profile": prepared.input_profile(),
                "trace_shader_sha256": db::BlobId::for_bytes(shaders[0].1.as_bytes()).hex(),
                "resolve_shader_sha256": db::BlobId::for_bytes(shaders[1].1.as_bytes()).hex(),
                "frozen_recipe_sha256": frozen_recipe_sha256,
                "frozen_recipe_hash_scope": "Exact RenderJobSnapshot::encode pretty-JSON bytes, not the original input-file formatting",
                "base_prepared_input_sha256": frozen.base_prepared_input_sha256,
                "input_recipe_path": recipe_path,
            },
            "frozen_parameters": frozen.parameters,
            "adapter": {
                "name": info.name, "vendor": info.vendor, "device": info.device,
                "backend": format!("{:?}", info.backend),
                "device_type": format!("{:?}", info.device_type),
                "driver": info.driver, "driver_info": info.driver_info,
            },
            "buffer_layout": {
                "requested": snapshot::buffer_abi_key(requested_abi),
                "resolved": snapshot::buffer_abi_key(resolved_abi),
                "request_source": if recipe.is_some() { "strict-recipe" } else if options.contains_key("--buffer-abi") { "cli" } else { "default" },
                "device_max_storage_buffers_per_shader_stage": actual_device_max_storage_buffers,
                "scene_buffer_count": job.tracer.scene_buffer_count(),
                "scene_buffers": (0..job.tracer.scene_buffer_count()).map(|index| {
                    let (payload, allocated) = job.tracer.scene_buffer_sizes(index).expect("actual scene binding");
                    serde_json::json!({"binding":index+1,"payload_bytes":payload,"buffer_descriptor_bytes":allocated})
                }).collect::<Vec<_>>(),
                "storage_buffer_count": job.tracer.storage_buffer_count(),
            },
            "batch_policy": {
                "priority": "background",
                "requested_tile_pixels": tile,
                "priority_pixel_quantum": render::core::gpu_work::GpuWorkPriority::Background.pixel_quantum(),
                "effective_tile_pixel_limit": tile.clamp(1, 1_048_576).min(render::core::gpu_work::GpuWorkPriority::Background.pixel_quantum()),
                "tail_tiles": "Also limited to the remaining pixels of the current complete-image sweep",
            },
            "cpu_preparation": preparation_diagnostics.as_ref().map(|v| v.snapshot()),
            "cpu_preparation_scope": {
                "clock": "Host Instant at synchronous Core preparation Begin/End; successful builder CPU wall durations, not GPU timestamps",
                "nesting": "Preparation includes every phase; GeometryPacking includes BLAS/TLAS. Do not add parent and child durations as disjoint costs",
                "blas": "Aggregate of exact builder calls, retaining count and first/last source mesh ordinal in fixed storage",
                "exclusions": "Excludes loader IO/converter/import/compose/raster, Host estimate/admission outside Core and later pose refit; no fabricated split of those scopes",
                "incomplete": "Begun scopes without successful End remain incomplete; incomplete or inconsistent observations refuse a successful report",
                "storage": "Eight fixed phase slots plus eight-slot nesting stack; actual sizeof includes CpuOwned lease token, excludes ledger/allocator bookkeeping under existing budget convention; no growing event list or retained callback",
                "managed_bytes": raytrace::preparation_diagnostics::PreparationDiagnostics::managed_bytes(),
                "expected_source_meshes": scene.meshes.len(),
            },
            "host_batches": host_batch_diagnostics,
            "host_batch_scope": {
                "encode_and_finish": "Host Instant before encoder/pins/budget setup through encode_next and encoder.finish; recorded only for successfully submitted Some guards",
                "submit_call": "Host Instant around DeviceResources::submit_tracked; CPU call wall time, not GPU execution",
                "submit_to_callback": "submit-call start to entry of the existing Queue completion callback; includes submit CPU work, queue work and software callback dispatch/poll delay; queue watermark can include other producer work",
                "callback_to_observed": "callback entry to Host collector observation, normally immediately after poll; getter/fallback can also drain completion; not image decode/presentation completion or GUI input latency",
                "submit_to_observed": "submit-call start to Host observation of that callback stamp; includes existing pending sleeps/poll cadence",
                "sampling": "Core sampling_tile Some proves a real sample dispatch and freezes its actual pixel interval; a sampling batch can also publish a frame",
                "non_sampling": "Some guards with no sample dispatch: may contain scene uploads, patch/readback/publication/denoise or no sampling work; not classified as upload-only",
                "percentiles": "Inclusive upper ceilings from fixed 256-bin log2 nanoseconds / four subdivisions per exponent; final bucket capped by Duration::MAX; not exact sorted percentiles",
                "storage": "Two fixed classes, five histograms per class and one pending scalar mailbox; CPU owner remains alive with callback clones; no per-batch growing Vec",
            },
            "encoded_work_scope": {
                "source": "Copy scalar facts from actual Core encoder copy/dispatch/ticket branches; work can overlap in a batch; None sampling is not inferred as upload",
                "units": "upload/readback/publication counters are actual encoded copy bytes; sampling counters are dispatched pixel-samples; submitted/completed/observed follow the original callback mailbox",
                "upload": "First actual scene-copy submit to last copy Queue callback, callback observed, and original upload receipt retired ready; queue spans include CPU/poll/other producer work",
                "readback": "Actual ticket generation/epoch/dimensions copied at encoding; submit to original Core accepted CPU image and snapshot_serial; Queue callback is not map-ready",
                "first_cpu_image": "First accepted current ticket at original readback schedule; not first screen presentation or target completion; no extra snapshot",
                "final_readback": "Last accepted ticket at normal target or comparison drain; its submit-to-CPU-image span, not total minus sampling",
                "mapping_ready_separate_seconds": null,
                "unclassified_work_path": "Counts entered refit/material patch/denoise branches without claiming their actual dispatch/copy; upload/readback/sample/publication facts remain separately recorded",
                "overlap": "Parent spans and mixed work must not be summed as disjoint costs; fixed collector owner shares existing callback and admits actual sizeof",
            },
            "geometry": performance_geometry,
            "actual_output": {
                "width": image.width, "height": image.height,
                "target_spp": spp, "target_complete": target_complete, "min_spp": image.min_spp(), "mean_spp": image.mean_spp(),
                "max_spp": image.samples.iter().copied().max().unwrap_or(0),
                "invalid_samples": image.invalid_samples, "png": out,
            },
            "comparison": comparison_limit.map(|limit| serde_json::json!({
                "profile":"sampling-wall-window-whole-sweep-v1", "requested_sampling_seconds":limit.as_secs_f64(),
                "stopped_snapshot_serial":comparison_snapshot,"stop_at_sweep_seconds":comparison_stop_wall_seconds,
                "sampling_and_drain_seconds":sampling_and_final_readback_wall_seconds,"target_complete":target_complete,
                "budget_clock":"Host Instant begins after source/adapter/pipeline setup; includes sampling pump/upload/poll until next complete sweep, not GPU timestamps",
                "overshoot":"Already submitted batches are not preempted; complete sweep and readback drain can exceed the requested window",
                "frozen_target_unchanged":true,"not_a_completed_target_when_paused":true
            })),
            "managed_cpu_budget": { "used_bytes": raytrace::cpu_budget::host_cpu_budget().stats().map_err(anyhow::Error::msg)?.used,
                "peak_bytes":raytrace::cpu_budget::host_cpu_budget().stats().map_err(anyhow::Error::msg)?.peak,
                "limit_bytes":raytrace::cpu_budget::host_cpu_budget().stats().map_err(anyhow::Error::msg)?.limit,
                "scope":"Host admitted owned layouts and reservations only; includes reporting phase; not process RSS or a complete loader/backend lifetime proof" },
            "wall_seconds": {
                "source_load_and_prepare": load_wall_seconds,
                "instance_pose_cpu_prepare": pose_prepare_wall_seconds,
                "snapshot_freeze_and_optional_recipe_write": snapshot_wall_seconds,
                "adapter_device_setup": device_setup_wall_seconds,
                "render_job_new_host_call": job_new_wall_seconds,
                "pipeline_validation_wait": pipeline_validation_wall_seconds,
                "sampling_to_target_and_final_readback": if comparison_snapshot.is_none() { Some(sampling_and_final_readback_wall_seconds) } else { None },
                "sampling_to_comparison_and_final_readback": if comparison_snapshot.is_some() { Some(sampling_and_final_readback_wall_seconds) } else { None },
                "completion_validation_wait": completion_validation_wall_seconds,
                "raw_npy_capture": raw_capture_wall_seconds,
                "oidn": oidn_wall_seconds,
                "filtered_npy_capture": filtered_capture_wall_seconds,
                "display_transform_and_rgba8": display_transform_wall_seconds,
                "png_encode_and_publish": png_wall_seconds,
                "run_entry_to_png_publication": run_to_png_wall_seconds,
                "other_setup_and_bookkeeping": (run_to_png_wall_seconds - accounted_wall_seconds).max(0.),
                "first_complete_cpu_image_from_run_entry": host_batch_diagnostics.as_ref().and_then(|v| v.work.first_cpu_image_accepted_at).and_then(|at| at.checked_duration_since(performance_started)).map(|v| v.as_secs_f64()),
                "first_complete_cpu_image_from_sampling_entry": host_batch_diagnostics.as_ref().and_then(|v| v.work.first_cpu_image_accepted_at).and_then(|at| at.checked_duration_since(sampling_started)).map(|v| v.as_secs_f64()),
                "final_readback_separate": host_batch_diagnostics.as_ref().and_then(|v| v.work.last_cpu_image).map(|v| v.submit_to_accepted_cpu_image_seconds),
            },
            "stage_scope": {
                "source_load_and_prepare": "Whole loader::load or strict recipe.load: source IO/import/conversion, composition, CPU BVH/texture/light preparation and replay validation; not pure BVH build time",
                "render_job_new_host_call": "Whole RenderJob::new_with_priority_and_abi call: GPU allocation and device pipeline cache acquire/creation; initial scene copy encoding/submission occurs later in advance, not here",
                "sampling_to_target_and_final_readback": "Normal advance/is_complete pump only: CPU encode/poll/admission, queued uploads, GPU execution, progressive and required final readback, progress logging and 1ms pending sleeps; null for a paused comparison",
                "oidn": "Whole denoise_with_options call including library/backend setup, auxiliary preparation/filtering and returned image work; diagnostics may bypass filtering; null when disabled",
                "png_encode_and_publish": "PNG encoder plus write_artifact_new staging, file sync and no-overwrite publication; excludes separately timed display/RGBA conversion",
            },
            "limitations": [
                "All values are host Instant wall durations, not CPU utilization, GPU timestamps, pure traversal time or pure BVH time",
                "Run total begins at async run entry and ends after PNG publication; excludes process startup and performance report serialization/publication",
                "Reporting freezes a strict snapshot when one was not otherwise requested; that overhead is recorded separately",
                "Normal report-only runs preserve algorithm, seed, batch policy, readback schedule and NPY payload; explicit timed comparisons pause and request one additional whole-sweep snapshot, preserving the frozen target",
                "Optional batch diagnostics add fixed CPU collectors and Host clock/lock observations; submit-to-callback includes CPU submission, prior queue work and callback dispatch/poll delay, not pure GPU execution or GUI input p95",
                "Driver/pipeline/cache warmness and other system work are not controlled; compare repeated qualified runs",
                "This report identifies compiled shader/profile content, not a cryptographic attestation of the executable file",
            ],
        });
        let object = report
            .as_object_mut()
            .expect("fixed performance report object");
        object.insert(
            "source_stages".into(),
            serde_json::to_value(&source_stages)?,
        );
        object.insert("source_stage_scope".into(), source_stage_scope);
        object.insert("managed_gpu_budget".into(), managed_gpu_budget);
        write_performance_report_new(path, &report)?;
        println!("Performance report written {}", path.display());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_comparison_request(enabled: bool, report: bool, capture: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        !enabled || (report && capture),
        "--comparison-seconds requires --performance-report and --capture-npy; it is a diagnostic capture, not completed-target output"
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn recipe_cli_option_allowed(key: &str) -> bool {
    matches!(
        key,
        "--recipe"
            | "--write-recipe"
            | "--out"
            | "--timeout"
            | "--capture-npy"
            | "--capture-filtered-npy"
            | "--performance-report"
            | "--comparison-seconds"
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_performance_argv(args: &[String]) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    ensure!(
        args.len() <= MAX_REPORT_ARGS,
        "Performance report argv exceeds {MAX_REPORT_ARGS} arguments"
    );
    let bytes = args
        .iter()
        .try_fold(0usize, |total, argument| total.checked_add(argument.len()))
        .context("Performance report argv byte count overflow")?;
    ensure!(
        bytes <= MAX_REPORT_ARG_BYTES,
        "Performance report argv exceeds {MAX_REPORT_ARG_BYTES} UTF-8 bytes"
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn ensure_new_performance_report(path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::{Context, bail};
    // Snapshot's locator helper is private; mirror the existing
    // write_artifact_new MAX_LOCATOR bound without adding a public API.
    if path.as_os_str().as_encoded_bytes().len() > MAX_REPORT_PATH_BYTES {
        bail!("Performance report path exceeds {MAX_REPORT_PATH_BYTES} bytes");
    }
    if path.file_name().is_none() {
        bail!("--performance-report requires a new file path");
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => bail!(
            "Performance report destination already exists: {}",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| {
            format!(
                "Cannot inspect performance report destination {}",
                path.display()
            )
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct BoundedReportWriter<W> {
    inner: W,
    written: usize,
    limit: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl<W: std::io::Write> std::io::Write for BoundedReportWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.written) {
            return Err(std::io::Error::other(
                "Performance report exceeds output byte budget",
            ));
        }
        let count = self.inner.write(bytes)?;
        self.written += count;
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_performance_report_new(
    path: &std::path::Path,
    report: &serde_json::Value,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::io::Write;
    ensure_new_performance_report(path)?;
    if let Some(parent) = path.parent().filter(|value| !value.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| {
            format!(
                "Cannot create performance report directory {}",
                parent.display()
            )
        })?;
    }
    raytrace::snapshot::write_artifact_new(path, |file| {
        let mut writer = BoundedReportWriter {
            inner: file,
            written: 0,
            limit: MAX_REPORT_BYTES,
        };
        serde_json::to_writer_pretty(&mut writer, report).map_err(|error| error.to_string())?;
        writer.write_all(b"\n").map_err(|error| error.to_string())
    })
    .map_err(anyhow::Error::msg)
    .with_context(|| format!("Cannot publish performance report {}", path.display()))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod performance_report_tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct TemporaryDirectory(PathBuf);
    impl TemporaryDirectory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "cell-headless-performance-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TemporaryDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn timed_comparison_requires_explicit_report_and_raw_capture() {
        assert!(validate_comparison_request(false, false, false).is_ok());
        assert!(validate_comparison_request(true, true, true).is_ok());
        for (report, capture) in [(false, false), (false, true), (true, false)] {
            assert!(validate_comparison_request(true, report, capture).is_err());
        }
    }

    #[test]
    fn strict_recipe_cli_allowlist_rejects_buffer_abi_overrides() {
        for key in [
            "--recipe",
            "--write-recipe",
            "--out",
            "--timeout",
            "--capture-npy",
            "--capture-filtered-npy",
            "--performance-report",
            "--comparison-seconds",
        ] {
            assert!(recipe_cli_option_allowed(key), "{key}");
        }
        // The option is rejected before its value is considered, including an
        // attempted override with the same layout as the frozen recipe.
        for key in ["--buffer-abi", "--sampling", "--spp", "--unknown"] {
            assert!(!recipe_cli_option_allowed(key), "{key}");
        }
    }

    #[test]
    fn performance_report_is_valid_json_and_existing_output_is_never_overwritten() {
        let directory = TemporaryDirectory::new();
        let path = directory.0.join("report.json");
        ensure_new_performance_report(&path).unwrap();
        let report = serde_json::json!({
            "profile": "wall-clock-stages-v1",
            "wall_seconds": { "oidn": null, "source_load_and_prepare": 0.25 },
        });
        write_performance_report_new(&path, &report).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            report
        );
        assert!(ensure_new_performance_report(&path).is_err());
        assert!(
            write_performance_report_new(&path, &serde_json::json!({"different": true})).is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(&directory.0).unwrap().count(), 1);
    }

    #[test]
    fn invalid_report_destinations_return_errors_without_a_success_artifact() {
        let directory = TemporaryDirectory::new();
        assert!(ensure_new_performance_report(&directory.0).is_err());
        assert!(ensure_new_performance_report(std::path::Path::new("")).is_err());
        let parent_file = directory.0.join("not-a-directory");
        std::fs::write(&parent_file, b"preserve").unwrap();
        let report_path = parent_file.join("report.json");
        assert!(write_performance_report_new(&report_path, &serde_json::json!({})).is_err());
        assert_eq!(std::fs::read(&parent_file).unwrap(), b"preserve");
        assert!(!report_path.exists());
    }

    #[test]
    fn performance_argv_limits_count_and_total_utf8_bytes_before_rendering() {
        assert!(validate_performance_argv(&vec![String::new(); MAX_REPORT_ARGS]).is_ok());
        assert!(validate_performance_argv(&vec![String::new(); MAX_REPORT_ARGS + 1]).is_err());
        assert!(validate_performance_argv(&["x".repeat(MAX_REPORT_ARG_BYTES)]).is_ok());
        assert!(
            validate_performance_argv(&["x".repeat(MAX_REPORT_ARG_BYTES), "y".into()]).is_err()
        );
        assert!(validate_performance_argv(&["界".repeat(MAX_REPORT_ARG_BYTES / 3 + 1)]).is_err());
        assert!(
            ensure_new_performance_report(std::path::Path::new(
                &"x".repeat(MAX_REPORT_PATH_BYTES + 1)
            ))
            .is_err()
        );
    }

    #[test]
    fn bounded_report_writer_rejects_surplus_and_does_not_publish_partial_json() {
        use std::io::Write;
        let mut writer = BoundedReportWriter {
            inner: Vec::new(),
            written: 0,
            limit: 3,
        };
        writer.write_all(b"abc").unwrap();
        assert!(writer.write_all(b"d").is_err());
        assert_eq!(writer.written, 3);
        assert_eq!(writer.inner, b"abc");

        let directory = TemporaryDirectory::new();
        let path = directory.0.join("too-large.json");
        let report = serde_json::json!({"oversize": "x".repeat(MAX_REPORT_BYTES)});
        let error = write_performance_report_new(&path, &report).unwrap_err();
        assert!(format!("{error:#}").contains("output byte budget"));
        assert!(
            !path.exists(),
            "failed encoding must not publish the destination"
        );
        assert_eq!(
            std::fs::read_dir(&directory.0).unwrap().count(),
            0,
            "atomic publication must clean its rejected staging file"
        );
    }
}
