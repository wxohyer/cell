#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{self, input::*, job::RenderJob, prepare},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("real GPU adapter");
        let profile =
            render::core::device_profile::for_adapter(&adapter, pathtrace::gpu_requirements(true))
                .unwrap();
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
fn scene_input() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..TraceScene::default()
    }
}
fn job(domain: Arc<DeviceResources>, spp: u32) -> RenderJob {
    let scene = scene_input();
    let scene = Arc::new(prepare::prepare(&scene).unwrap());
    let camera = scene.default_camera();
    let mut job = RenderJob::new(domain, scene, camera, 32, 32, spp).unwrap();
    job.tile_pixels = 128;
    job
}
/// Test host: no Window/Surface. Every command and budget is owned by this test host.
fn tick(job: &mut RenderJob, admission: &GpuWorkClient) {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
    if !job.needs_encode() {
        admission.withdraw();
        return;
    }
    let Some(permit) = admission.try_acquire() else {
        return;
    };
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
        job.domain.submit_tracked(encoder.finish(), pins).unwrap();
        let done = batch.into_completion();
        job.domain.queue().on_submitted_work_done(move || {
            done();
            drop(permit);
        });
    }
}
fn until(job: &mut RenderJob, admission: &GpuWorkClient, done: impl Fn(&RenderJob) -> bool) {
    let timeout = Instant::now() + Duration::from_secs(30);
    while !done(job) {
        assert!(Instant::now() < timeout, "job timed out");
        tick(job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn completed_readback_keeps_polling_idle_and_checks_replaced_images() {
    let domain = domain();
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let admission = scheduler.register(GpuWorkPriority::Interactive);
    let mut job = job(domain, 2);
    until(&mut job, &admission, RenderJob::is_complete);

    let completed = job.image.as_ref().unwrap();
    assert_eq!(completed.min_spp(), 2);
    assert!(
        Arc::weak_count(completed) > 0,
        "published sample coverage retains its identity"
    );
    for _ in 0..10 {
        assert!(job.is_complete());
        assert!(!job.retire_completed().unwrap());
        assert!(!job.pending() && !job.needs_encode());
    }

    // Replacing the compatibility field or using copy-on-write to change its
    // samples must invalidate the prior publication's minimum sample count.
    Arc::make_mut(job.image.as_mut().unwrap()).samples[0] = 1;
    assert!(!job.is_complete());
    let mut replacement = job.image.as_ref().unwrap().as_ref().clone();
    replacement.samples.fill(2);
    job.image = Some(Arc::new(replacement));
    assert!(job.is_complete());
    job.reset(job.camera, job.settings);
    assert!(job.image.is_none());
    assert!(!job.is_complete());
}

#[test]
fn environment_combination_overflow_is_rejected_before_uniform_upload() {
    let domain = domain();
    for rotation in [false, true] {
        let mut input = scene_input();
        if rotation {
            input.environment.rotation = f32::MAX;
        } else {
            input.environment.intensity = 1e6;
            input.environment.pixels = vec![[1e12; 3]];
        }
        let prepared = Arc::new(prepare::prepare(&input).unwrap());
        let camera = prepared.default_camera();
        let mut job = RenderJob::new(domain.clone(), prepared, camera, 16, 16, 1).unwrap();
        if rotation {
            job.settings.environment_rotation = f32::MAX;
        } else {
            job.settings.environment_intensity = f32::MAX;
        }
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().unwrap();
        let mut budget = FrameResourceBudget::default();
        let error = match job.encode_next(&mut encoder, &mut pins, &mut budget) {
            Err(error) => error,
            Ok(_) => panic!("overflow was accepted"),
        };
        assert!(
            error.contains(if rotation {
                "rotation sum is non-finite"
            } else {
                "overflows effective HDR radiance"
            }),
            "{error}"
        );
        assert_eq!(job.completed_spp(), 0);
        assert!(!job.pending());
        assert!(job.tracer.presented_view().is_none());
    }
}

#[test]
fn rough_white_furnace_uploads_real_nonzero_energy_table_offsets() {
    use cell_3d::asset::{DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode};
    let domain = domain();
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let admission = scheduler.register(GpuWorkPriority::Interactive);
    let mut previous: Option<Arc<render::pathtrace::tracer::TraceImage>> = None;
    for textured in [false, true] {
        let mut input = TraceScene {
            meshes: vec![TraceMesh {
                name: "white furnace".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    normals: None,
                    tangents: None,
                    colors: None,
                    joints: None,
                    weights: None,
                    texcoords: vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]],
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 1.,
                ..Default::default()
            }],
            environment: TraceEnvironment {
                width: 3,
                height: 2,
                pixels: vec![[1.; 3]; 6],
                ..Default::default()
            },
            ..Default::default()
        };
        if textured {
            input.textures.push(TraceTexture::Authored {
                mips: vec![DecodedTextureMip {
                    width: 2,
                    height: 2,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![255; 16]),
                }],
            });
            input.materials[0].maps[0] = Some(TraceTextureBinding {
                texture: 0,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Nearest,
                    mag: FilterMode::Nearest,
                    mip: None,
                },
            });
        }
        // LUT follows six HDR pixels, plus the admitted texture chain if present.
        let forecast = prepare::estimate_preparation(&input).unwrap();
        assert!(forecast.texels >= prepare::BSDF_ENERGY_TEXELS + 6 + if textured { 4 } else { 0 });
        let prepared = Arc::new(prepare::prepare(&input).unwrap());
        let camera = TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            up: [0., 1., 0.],
            ..Default::default()
        };
        let mut job = RenderJob::new(domain.clone(), prepared, camera, 16, 16, 512).unwrap();
        job.settings.max_bounces = 2;
        job.settings.roulette_start = 3;
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(image.invalid_samples, 0);
        let mean =
            image.pixels.iter().map(|p| p[0] as f64).sum::<f64>() / image.pixels.len() as f64;
        assert!(
            (mean - 1.).abs() < 0.01,
            "real uploaded white furnace {textured}: {mean}"
        );
        if let Some(previous) = &previous {
            for (a, b) in previous.pixels.iter().zip(&image.pixels) {
                assert!(
                    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5),
                    "texture changes only the layout offset: {a:?} {b:?}"
                );
            }
        }
        previous = Some(image.clone());
    }
}

#[test]
fn exact_mirror_keeps_delta_mis_for_environment_rectangle_and_emitter() {
    let domain = domain();
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let admission = scheduler.register(GpuWorkPriority::Interactive);
    for source in 0..3 {
        let geometry = DecodedPrimitive {
            positions: vec![[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]],
            indices: vec![0, 1, 2, 0, 2, 3],
            normals: None,
            tangents: None,
            texcoords: vec![],
            colors: None,
            joints: None,
            weights: None,
        };
        let mut input = TraceScene {
            meshes: vec![TraceMesh {
                name: "mirror".into(),
                geometry: geometry.clone(),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.,
                ..Default::default()
            }],
            environment: TraceEnvironment {
                pixels: vec![if source == 0 { [1.; 3] } else { [0.; 3] }],
                ..Default::default()
            },
            ..Default::default()
        };
        let expected = if source == 0 { [1.; 3] } else { [2., 1., 0.5] };
        if source == 1 {
            input.lights.push(TraceLight::Rectangle {
                corner: [-4., 4., 3.],
                u: [8., 0., 0.],
                v: [0., -8., 0.],
                radiance: expected,
            });
        }
        if source == 2 {
            let mut emitter = geometry;
            emitter.indices = vec![0, 2, 1, 0, 3, 2];
            input.meshes.push(TraceMesh {
                name: "emitter".into(),
                geometry: emitter,
            });
            let mut world = IDENTITY;
            world[3][2] = 3.;
            input.instances.push(TraceInstance {
                mesh: 1,
                material: 1,
                world,
            });
            input.materials.push(TraceMaterial {
                base_color: [0., 0., 0., 1.],
                emissive: expected,
                ..Default::default()
            });
        }
        let prepared = Arc::new(prepare::prepare(&input).unwrap());
        let camera = TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            up: [0., 1., 0.],
            ..Default::default()
        };
        let mut job = RenderJob::new(domain.clone(), prepared, camera, 16, 16, 4).unwrap();
        job.settings.max_bounces = 2;
        job.settings.roulette_start = 3;
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(image.invalid_samples, 0);
        for pixel in &image.pixels {
            for channel in 0..3 {
                assert!(
                    (pixel[channel] - expected[channel]).abs() < 1e-5,
                    "mirror source {source}: {pixel:?}"
                );
            }
            assert_eq!(pixel[3], 1.);
        }
    }
}

#[test]
fn primary_mips_sampler_and_coverage_use_real_metal_pixels() {
    use cell_3d::asset::{DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode};
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut source = scene_input();
    source.default_camera = TraceCamera {
        position: [0., 0., 3.],
        target: [0.; 3],
        projection: TraceProjection::Orthographic { half_height: 1. },
        up: [0., 1., 0.],
        ..Default::default()
    };
    source.environment.intensity = 0.;
    source.materials[0].emissive = [1.; 3];
    source.materials[0].base_color = [1.; 4];
    source.meshes[0].geometry.texcoords = vec![vec![[0., 0.], [64., 0.], [32., 64.]]];
    let checker: Vec<u8> = (0..16)
        .flat_map(|i| {
            let v = if (i % 4 + i / 4) % 2 == 0 { 0 } else { 255 };
            [v, v, v, v]
        })
        .collect();
    source.textures = vec![TraceTexture::Authored {
        mips: vec![DecodedTextureMip {
            width: 4,
            height: 4,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(checker),
        }],
    }];
    let mut binding = TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: Some(FilterMode::Linear),
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
        },
    };
    let render = |source: &TraceScene| {
        let prepared = Arc::new(prepare::prepare(source).unwrap());
        let camera = prepared.default_camera();
        let mut job = RenderJob::new(domain.clone(), prepared, camera, 32, 32, 1).unwrap();
        job.tile_pixels = 1024;
        job.set_view(
            camera,
            pathtrace::tracer::TraceSettings {
                background_mode: 4,
                environment_intensity: 0.,
                max_bounces: 1,
                ..Default::default()
            },
            (32, 32),
        );
        until(&mut job, &admission, RenderJob::is_complete);
        job.image.take().unwrap()
    };
    source.materials[0].maps[3] = Some(binding.clone());
    for mip in [FilterMode::Nearest, FilterMode::Linear] {
        source.materials[0].maps[3].as_mut().unwrap().sampler.mip = Some(mip);
        let image = render(&source);
        let mut count = 0;
        for pixel in &image.pixels {
            if pixel[3] > 0. {
                count += 1;
                assert!((pixel[0] - 0.5).abs() < 1e-6, "{mip:?}: {pixel:?}");
            }
        }
        assert!(count > 400);
    }
    source.default_camera.projection = TraceProjection::Perspective;
    source.default_camera.near = 0.5;
    let perspective = render(&source);
    assert!(perspective.pixels.iter().filter(|p| p[3] > 0.).count() > 250);
    assert!(
        perspective
            .pixels
            .iter()
            .filter(|p| p[3] > 0.)
            .all(|p| (p[0] - 0.5).abs() < 1e-6)
    );
    source.default_camera.projection = TraceProjection::Orthographic { half_height: 1. };
    source.default_camera.near = 0.;
    source.materials[0].maps[3].as_mut().unwrap().sampler.mip = None;
    let image = render(&source);
    assert!(image.pixels.iter().any(|p| p[3] > 0. && p[0] == 0.));
    assert!(image.pixels.iter().any(|p| p[3] > 0. && p[0] == 1.));
    // Coverage samples the same coarse alpha=0.5 as the shaded primary hit.
    source.materials[0].maps[0] = Some(binding.clone());
    source.materials[0].maps[3] = Some(binding.clone());
    source.materials[0].alpha_cutoff = Some(0.6);
    assert!(render(&source).pixels.iter().all(|p| p[3] == 0.));
    source.materials[0].alpha_cutoff = Some(0.4);
    let opaque = render(&source);
    assert!(opaque.pixels.iter().filter(|p| p[3] > 0.).count() > 400);
    for (pixel, guide) in opaque.pixels.iter().zip(opaque.albedo.as_ref().unwrap()) {
        if pixel[3] > 0. {
            assert!((guide[0] - 0.5).abs() < 1e-6);
        }
    }
    source.materials[0].alpha_cutoff = None;
    source.materials[0].alpha_blend = true;
    let blend = render(&source);
    let ratio = blend.pixels.iter().filter(|p| p[3] > 0.).count() as f32
        / opaque.pixels.iter().filter(|p| p[3] > 0.).count() as f32;
    assert!(
        (0.35..0.65).contains(&ratio),
        "filtered stochastic coverage {ratio}"
    );
    for (pixel, guide) in blend.pixels.iter().zip(blend.albedo.as_ref().unwrap()) {
        assert_eq!(pixel[3] > 0., guide[0] > 0.);
        if pixel[3] > 0. {
            assert!((guide[0] - 0.5).abs() < 1e-6);
        }
    }
    source.materials[0].alpha_blend = false;
    // Explicit 4x4→2x2 source chain ends at authored red; never append generated 1x1.
    source.materials[0].alpha_cutoff = None;
    source.materials[0].maps[0] = None;
    source.textures[0]
        .authored_mips_mut()
        .unwrap()
        .push(DecodedTextureMip {
            width: 2,
            height: 2,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm([255, 0, 0, 255].repeat(4)),
        });
    let authored = render(&source);
    assert!(
        authored
            .pixels
            .iter()
            .filter(|p| p[3] > 0.)
            .all(|p| p[..3] == [1., 0., 0.])
    );
    // Trilinear interpolation at lambda=0.25, between constant authored red and blue.
    *source.textures[0].authored_mips_mut().unwrap() = vec![
        DecodedTextureMip {
            width: 4,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm([255, 0, 0, 255].repeat(4)),
        },
        DecodedTextureMip {
            width: 2,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm([0, 0, 255, 255].repeat(2)),
        },
    ];
    let span = 8. * 2f32.powf(0.25);
    source.meshes[0].geometry.texcoords = vec![vec![[0., 0.], [span, 0.], [span * 0.5, 0.]]];
    let blended = render(&source);
    assert!(
        blended
            .pixels
            .iter()
            .filter(|p| p[3] > 0.)
            .all(|p| (p[0] - 0.75).abs() < 1e-5 && (p[2] - 0.25).abs() < 1e-5)
    );
    // Legal skinny local geometry becomes screen-sized under a nonuniform instance.
    *source.textures[0].authored_mips_mut().unwrap() = vec![DecodedTextureMip {
        width: 4,
        height: 4,
        pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(
            (0..16)
                .flat_map(|i| {
                    let v = if (i % 4 + i / 4) % 2 == 0 { 0 } else { 255 };
                    [v, v, v, 255]
                })
                .collect(),
        ),
    }];
    source.meshes[0].geometry.positions = vec![[-1., -1e-4, 0.], [1., -1e-4, 0.], [1., 1e-4, 0.]];
    source.instances[0].world[1][1] = 10000.;
    source.meshes[0].geometry.texcoords = vec![vec![[0., 0.], [64., 0.], [-64., 0.]]];
    let skinny = render(&source);
    assert!(skinny.pixels.iter().filter(|p| p[3] > 0.).count() > 400);
    assert!(
        skinny
            .pixels
            .iter()
            .filter(|p| p[3] > 0.)
            .all(|p| (p[0] - 0.5).abs() < 1e-6)
    );
    // Magnification chooses mag independently, and mip=None does not force nearest min.
    *source.textures[0].authored_mips_mut().unwrap() = vec![DecodedTextureMip {
        width: 2,
        height: 1,
        pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![255, 0, 0, 255, 0, 0, 255, 255]),
    }];
    source.meshes[0].geometry.texcoords = vec![vec![[0.5, 0.5]; 3]];
    binding.sampler.mag = FilterMode::Linear;
    binding.sampler.mip = None;
    source.materials[0].maps[3] = Some(binding.clone());
    let linear = render(&source);
    assert!(linear.pixels.iter().any(|p| p[3] > 0.));
    for pixel in linear.pixels.iter().filter(|p| p[3] > 0.) {
        assert_eq!(
            pixel[..3],
            [0.5, 0., 0.5],
            "constant UV bilinear: {pixel:?}"
        );
    }
    binding.sampler.mag = FilterMode::Nearest;
    source.materials[0].maps[3] = Some(binding);
    let nearest = render(&source);
    assert!(nearest.pixels.iter().any(|p| p[3] > 0.));
    for pixel in nearest.pixels.iter().filter(|p| p[3] > 0.) {
        assert_eq!(pixel[..3], [0., 0., 1.], "constant UV nearest: {pixel:?}");
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
#[test]
fn primary_orthographic_and_clip_planes_use_the_real_gpu_projection() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    let camera = TraceCamera {
        position: [0., 0., 3.],
        target: [0., 0., 0.],
        projection: TraceProjection::Orthographic { half_height: 2. },
        ..Default::default()
    };
    let settings = pathtrace::tracer::TraceSettings {
        background_mode: 4,
        ..Default::default()
    };
    job.set_view(camera, settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    let coverage = job
        .image
        .as_ref()
        .unwrap()
        .pixels
        .iter()
        .map(|p| p[3])
        .sum::<f32>();
    // Triangle area=2, orthographic field area=16: 1/8 of 1024 pixels.
    assert!(
        (coverage - 128.).abs() < 16.,
        "orthographic coverage {coverage}"
    );
    for camera in [
        TraceCamera {
            far: Some(2.),
            ..camera
        },
        TraceCamera {
            near: 3.5,
            ..camera
        },
    ] {
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        assert!(
            job.image
                .as_ref()
                .unwrap()
                .pixels
                .iter()
                .all(|p| p[3] == 0.)
        );
        assert!(
            job.image
                .as_ref()
                .unwrap()
                .normals
                .as_ref()
                .unwrap()
                .iter()
                .all(|n| *n == [0.; 3])
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
#[test]
fn no_surface_cancel_pause_resize_and_late_readback() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain.clone(), 2);
    job.tracer.set_host_view_tag(17);
    job.paused = true;
    for _ in 0..3 {
        tick(&mut job, &admission);
    }
    assert_eq!(job.completed_spp(), 0);
    job.paused = false;
    until(&mut job, &admission, RenderJob::is_complete);
    let old_epoch = job.image.as_ref().unwrap().epoch;
    let previous_view = job.tracer.presented_view().unwrap();
    assert_eq!(previous_view.camera.position, job.camera.position);
    assert_eq!(previous_view.settings, job.settings);
    assert_eq!(previous_view.host_view_tag, 17);
    let serial = job.snapshot_serial;
    job.snapshot();
    tick(&mut job, &admission);
    assert!(job.pending());
    let mut camera = job.camera;
    camera.position[0] += 0.25;
    job.set_view(camera, job.settings, (48, 24));
    job.tracer.set_host_view_tag(18);
    assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
    assert_eq!(
        job.tracer.presented_view().unwrap().camera.position,
        previous_view.camera.position
    );
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    assert_eq!((image.width, image.height), (48, 24));
    assert_ne!(image.epoch, old_epoch);
    assert_eq!(image.min_spp(), 2);
    let presented = job.tracer.presented_view().unwrap();
    assert_eq!(presented.camera.position, camera.position);
    assert_eq!(presented.size, (48, 24));
    assert_eq!(presented.host_view_tag, 18);
    assert_ne!(presented.epoch, previous_view.epoch);
    // Old-view readback retired without publication; only the new first/final snapshots count.
    assert_eq!(job.snapshot_serial, serial + 2);
    job.reset(job.camera, job.settings);
    tick(&mut job, &admission);
    job.cancel();
    until(&mut job, &admission, |job| {
        job.cancelled && !job.pending() && job.image.is_some()
    });
    let count = job.completed_spp();
    for _ in 0..4 {
        tick(&mut job, &admission);
    }
    assert_eq!(job.completed_spp(), count);
    assert!(pollster::block_on(scope.pop()).is_none());
}
#[test]
fn two_jobs_share_one_device_and_both_finish_with_fair_admission() {
    let domain = domain();
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let a = scheduler.register(GpuWorkPriority::Interactive);
    let b = scheduler.register(GpuWorkPriority::Thumbnail);
    let mut first = job(domain.clone(), 3);
    let mut second = job(domain.clone(), 2);
    second.tile_pixels = 256;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !first.is_complete() || !second.is_complete() {
        assert!(Instant::now() < deadline);
        tick(&mut first, &a);
        tick(&mut second, &b);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(Arc::ptr_eq(&first.domain, &second.domain));
    assert_eq!(first.image.as_ref().unwrap().min_spp(), 3);
    assert_eq!(second.image.as_ref().unwrap().min_spp(), 2);
    assert_eq!(first.image.as_ref().unwrap().invalid_samples, 0);
    assert_eq!(second.image.as_ref().unwrap().invalid_samples, 0);
    drop((first, second));
    domain
        .device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    assert!(!domain.has_pending_frames());
}

#[test]
fn readback_admission_and_registration_failure_preserve_previous_image() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    until(&mut job, &admission, RenderJob::is_complete);
    let old = job.image.as_ref().unwrap().clone();
    let serial = job.snapshot_serial;
    for reject_allocation in [true, false] {
        job.snapshot();
        tick(&mut job, &admission);
        assert!(job.pending());
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut invoked = false;
        loop {
            assert!(Instant::now() < deadline);
            job.domain.device().poll(wgpu::PollType::Poll).unwrap();
            let result = job.retire_completed_with_image_admission(
                |bytes| {
                    invoked = true;
                    assert_eq!(
                        bytes,
                        render::pathtrace::tracer::TraceImage::readback_layout_bytes(32, 32, 0)
                            .unwrap()
                    );
                    if reject_allocation {
                        Err("allocation rejected".into())
                    } else {
                        Ok(())
                    }
                },
                |_, ()| Err("registration rejected".into()),
            );
            if let Err(error) = result {
                assert_eq!(
                    error,
                    if reject_allocation {
                        "allocation rejected"
                    } else {
                        "registration rejected"
                    }
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(invoked);
        assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
        assert_eq!(job.snapshot_serial, serial);
        assert!(!job.pending());
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn denoised_chunk_rejection_keeps_pending_owner_and_can_retry() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    until(&mut job, &admission, RenderJob::is_complete);
    let old = job.image.as_ref().unwrap().clone();
    // A fresh filtered result can arrive while raw restoration is still queued.
    // It must supersede that request, including when upload admission rejects it.
    job.restore_raw_presentation();
    job.present_denoised(old.clone()).unwrap();
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    let result =
        job.encode_next_with_image_admission(&mut encoder, &mut pins, &mut budget, |bytes| {
            assert_eq!(
                bytes,
                render::pathtrace::tracer::PRESENTATION_PIXEL_BYTES * 1024
                    + std::mem::size_of::<Vec<u8>>()
            );
            Err::<(), _>("upload rejected".into())
        });
    assert!(matches!(result, Err(ref error) if error == "upload rejected"));
    drop((encoder, pins));
    assert!(job.tracer.has_pending_denoise());
    assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
    until(&mut job, &admission, |job| {
        !job.tracer.has_pending_denoise()
    });
    assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn invalidated_device_retires_job_without_retrying_or_claiming_completion() {
    let domain = domain();
    let mut job = job(domain.clone(), 1);
    domain.budget().invalidate();
    assert!(
        job.retire_completed()
            .unwrap_err()
            .contains("device was lost")
    );
    assert!(job.cancelled);
    assert!(!job.is_complete());
    assert!(!job.needs_encode());
    assert!(job.image.is_none());
}

#[test]
fn dropping_an_encoded_batch_without_submission_cannot_leave_job_pending() {
    let domain = domain();
    let mut job = job(domain.clone(), 1);
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let batch = job
        .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
        .unwrap()
        .unwrap();
    assert!(job.pending());
    drop(encoder);
    drop(pins);
    drop(batch);
    assert!(!job.pending());
    assert!(job.retire_completed().unwrap_err().contains("abandoned"));
    assert!(job.cancelled);
    assert_eq!(job.completed_spp(), 0);
}

#[test]
fn grounded_background_changes_only_primary_misses_and_retains_published_settings() {
    use cell_3d::render_recipe::GroundedBackground;
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene_input();
    input.environment = TraceEnvironment {
        width: 16,
        height: 8,
        pixels: (0..128)
            .map(|i| [i as f32 / 128., 1. - i as f32 / 256., 0.1])
            .collect(),
        intensity: 1.,
        rotation: 0.,
    };
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let camera = TraceCamera {
        position: [3., 2., 5.],
        target: [0.; 3],
        ..Default::default()
    };
    for camera in [
        camera,
        TraceCamera {
            projection: TraceProjection::Orthographic { half_height: 2. },
            ..camera
        },
    ] {
        let mut job = RenderJob::new(domain.clone(), scene.clone(), camera, 32, 32, 4).unwrap();
        let settings = pathtrace::tracer::TraceSettings {
            seed: 41,
            background_mode: 4,
            ..Default::default()
        };
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let ordinary = job.image.as_ref().unwrap().clone();
        let dome = GroundedBackground {
            capture_height: 2.,
            radius: 20.,
            ground_height: -1.,
            center: [0.; 2],
        };
        let grounded = pathtrace::tracer::TraceSettings {
            grounded_background: Some(dome),
            ..settings
        };
        job.set_view(camera, grounded, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(
            image.pixels, ordinary.pixels,
            "hidden background cannot modify any beauty or coverage sample"
        );
        assert_eq!(image.albedo, ordinary.albedo);
        assert_eq!(image.normals, ordinary.normals);
        assert_eq!(image.invalid_samples, 0);
        let visible = pathtrace::tracer::TraceSettings {
            background_mode: 0,
            ..settings
        };
        job.set_view(camera, visible, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let ordinary = job.image.as_ref().unwrap().clone();
        let visible_grounded = pathtrace::tracer::TraceSettings {
            grounded_background: Some(dome),
            ..visible
        };
        job.set_view(camera, visible_grounded, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert!(
            image
                .pixels
                .iter()
                .zip(&ordinary.pixels)
                .any(|(a, b)| a != b),
            "visible gradient environment must change"
        );
        assert_eq!(image.albedo, ordinary.albedo);
        assert_eq!(image.normals, ordinary.normals);
        assert_eq!(image.samples, ordinary.samples);
        assert_eq!(image.invalid_samples, 0);
        assert_eq!(
            job.tracer.presented_view().unwrap().settings,
            visible_grounded
        );
        // A working change must not relabel the already published full frame.
        job.set_view(camera, visible, (32, 32));
        assert_eq!(
            job.tracer.presented_view().unwrap().settings,
            visible_grounded
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn independent_receiver_preserves_beauty_and_guides_with_blend_and_both_projections() {
    use cell_3d::render_recipe::ShadowCatcher;
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    for (alpha, mask) in [(1., false), (0.5, false), (0.5, true)] {
        let mut input = scene_input();
        input.environment.intensity = 0.;
        input.materials[0].base_color[3] = alpha;
        input.materials[0].alpha_blend = alpha != 1. && !mask;
        input.materials[0].alpha_cutoff = mask.then_some(0.6);
        input.lights = vec![TraceLight::Directional {
            direction: [0., -1., 1.],
            radiance: [2.; 3],
        }];
        let scene = Arc::new(prepare::prepare(&input).unwrap());
        for projection in [
            TraceProjection::Perspective,
            TraceProjection::Orthographic { half_height: 2. },
        ] {
            let camera = TraceCamera {
                position: [0., 2., 5.],
                target: [0.; 3],
                projection,
                ..Default::default()
            };
            let mut job =
                RenderJob::new(domain.clone(), scene.clone(), camera, 32, 32, 16).unwrap();
            let ordinary_settings = pathtrace::tracer::TraceSettings {
                seed: 47,
                background_mode: 4,
                ..Default::default()
            };
            job.set_view(camera, ordinary_settings, (32, 32));
            until(&mut job, &admission, RenderJob::is_complete);
            let ordinary = job.image.as_ref().unwrap().clone();
            let settings = pathtrace::tracer::TraceSettings {
                shadow_catcher: Some(ShadowCatcher {
                    ground_height: -1.5,
                }),
                ..ordinary_settings
            };
            job.set_view(camera, settings, (32, 32));
            until(&mut job, &admission, RenderJob::is_complete);
            let image = job.image.as_ref().unwrap().clone();
            assert_eq!(image.invalid_samples, 0);
            assert_eq!(
                image.pixels, ordinary.pixels,
                "receiver cannot change beauty RNG"
            );
            assert_eq!(image.albedo, ordinary.albedo);
            assert_eq!(image.normals, ordinary.normals);
            assert_eq!(image.samples, ordinary.samples);
            let mut blocked = 0.;
            let mut open = 0.;
            for (c, p) in image
                .shadow_catcher
                .as_ref()
                .unwrap()
                .iter()
                .zip(&image.pixels)
            {
                pathtrace::tracer::validate_catcher_mean(*c, p[3]).unwrap();
                blocked += c[1];
                open += c[0] - c[1];
            }
            if mask {
                assert_eq!(blocked, 0., "fully rejected Mask cannot cast a shadow");
                assert!(open > 1.);
                assert_eq!(image.tone_mapped_rgba8(0.), ordinary.tone_mapped_rgba8(0.));
            } else {
                assert!(
                    blocked > 1. && open > 1.,
                    "receiver must see blocked and open direct light: {blocked}/{open}"
                );
                assert_ne!(image.tone_mapped_rgba8(0.), ordinary.tone_mapped_rgba8(0.));
            }
            // Denoised presentation retains sufficient statistics through bounded chunks.
            let mut derived = (*image).clone();
            for p in &mut derived.pixels {
                p[0] *= 0.8;
            }
            let derived = Arc::new(derived);
            job.tracer.queue_denoised_image(derived.clone()).unwrap();
            until(&mut job, &admission, |job| {
                !job.tracer.has_pending_denoise()
            });
            assert_eq!(
                job.tracer.presented_view().unwrap().settings.shadow_catcher,
                settings.shadow_catcher
            );
            assert_eq!(derived.shadow_catcher, image.shadow_catcher);
        }
    }
    // Black illumination still has receiver coverage, without fictitious alpha.
    let mut input = scene_input();
    input.environment.intensity = 0.;
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let camera = TraceCamera {
        position: [0., 2., 5.],
        target: [0.; 3],
        ..Default::default()
    };
    let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 4).unwrap();
    let settings = pathtrace::tracer::TraceSettings {
        background_mode: 4,
        shadow_catcher: Some(ShadowCatcher {
            ground_height: -1.5,
        }),
        ..Default::default()
    };
    job.set_view(camera, settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    let stats = image.shadow_catcher.as_ref().unwrap();
    assert!(stats.iter().any(|c| c[2] > 0.));
    assert!(stats.iter().all(|c| c[0] == 0. && c[1] == 0.));
    let mut ordinary = (**image).clone();
    ordinary.shadow_catcher = None;
    assert_eq!(image.tone_mapped_rgba8(0.), ordinary.tone_mapped_rgba8(0.));
    // The original triangle faces away from this light, so beauty is valid black.
    // Receiver radiance luma exceeds the sample bound and must be reported.
    let mut input = scene_input();
    input.environment.intensity = 0.;
    input.lights = vec![TraceLight::Directional {
        direction: [0., -1., 1.],
        radiance: [1e30; 3],
    }];
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 1).unwrap();
    let ordinary_settings = pathtrace::tracer::TraceSettings {
        background_mode: 4,
        ..Default::default()
    };
    job.set_view(camera, ordinary_settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    assert_eq!(job.image.as_ref().unwrap().invalid_samples, 0);
    job.set_view(
        camera,
        pathtrace::tracer::TraceSettings {
            shadow_catcher: Some(ShadowCatcher {
                ground_height: -1.5,
            }),
            ..ordinary_settings
        },
        (32, 32),
    );
    until(&mut job, &admission, RenderJob::is_complete);
    assert!(
        job.image.as_ref().unwrap().invalid_samples > 0,
        "invalid receiver cannot be silently treated as dark light"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

fn resolve_pixels(job: &mut RenderJob, edge: u32) -> Vec<[u8; 4]> {
    resolve_profile_pixels(job, edge, 0., Default::default())
}
fn resolve_profile_pixels(
    job: &mut RenderJob,
    edge: u32,
    ev: f32,
    profile: cell_3d::render_recipe::RecipeDisplayProfile,
) -> Vec<[u8; 4]> {
    let domain = job.domain.clone();
    let texture = domain.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("receiver resolve acceptance"),
        size: wgpu::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = (edge * 4).div_ceil(256) * 256;
    let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("receiver resolve readback"),
        size: row as u64 * edge as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    job.tracer
        .encode_resolve_profile(
            &mut encoder,
            &mut pins,
            &mut budget,
            pathtrace::tracer::TraceResolveTarget {
                view: &texture.create_view(&Default::default()),
                format: wgpu::TextureFormat::Rgba8Unorm,
                size: (edge, edge),
            },
            ev,
            profile,
        )
        .unwrap();
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(edge),
            },
        },
        wgpu::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: 1,
        },
    );
    domain.submit_tracked(encoder.finish(), pins).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap();
        });
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let view = buffer.slice(..).get_mapped_range().unwrap();
    let mut output = Vec::new();
    for bytes in view.chunks_exact(row as usize) {
        for pixel in bytes[..(edge * 4) as usize].as_chunks::<4>().0 {
            output.push(*pixel);
        }
    }
    drop(view);
    buffer.unmap();
    output
}

#[test]
fn receiver_resolve_matches_cpu_and_filters_statistics_before_ratio() {
    use cell_3d::render_recipe::ShadowCatcher;
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    let camera = job.camera;
    for background_mode in [1, 4] {
        let settings = pathtrace::tracer::TraceSettings {
            background_mode,
            shadow_catcher: Some(ShadowCatcher {
                ground_height: -1.5,
            }),
            ..Default::default()
        };
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let mut image = (**job.image.as_ref().unwrap()).clone();
        image.pixels.fill([0.2, 0.1, 0.05, 0.25]);
        image.albedo = None;
        image.normals = None;
        image.shadow_catcher = Some(vec![[2., 1., 0.75]; 1024]);
        let cpu = image.tone_mapped_rgba8(0.);
        job.tracer
            .queue_denoised_image(Arc::new(image.clone()))
            .unwrap();
        until(&mut job, &admission, |job| {
            !job.tracer.has_pending_denoise()
        });
        let gpu = resolve_pixels(&mut job, 32);
        let decode = |v: u8| {
            let v = v as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        for pixel in gpu {
            for channel in 0..3 {
                let expected = decode(cpu[channel]) * if background_mode == 4 { 0.625 } else { 1. };
                assert!(
                    (pixel[channel] as f32 / 255. - expected).abs() < 0.008,
                    "CPU/GPU composition mismatch {pixel:?}/{expected}"
                );
            }
            assert_eq!(pixel[3], cpu[3]);
        }
        if background_mode == 4 {
            image.pixels.fill([0.; 4]);
            for (index, c) in image
                .shadow_catcher
                .as_mut()
                .unwrap()
                .iter_mut()
                .enumerate()
            {
                *c = if index % 32 < 16 {
                    [1., 1., 1.]
                } else {
                    [9., 0., 1.]
                };
            }
            job.tracer.queue_denoised_image(Arc::new(image)).unwrap();
            until(&mut job, &admission, |job| {
                !job.tracer.has_pending_denoise()
            });
            let gpu = resolve_pixels(&mut job, 64);
            assert_eq!(
                gpu[32 * 64 + 31][3],
                64,
                ".25 interpolation: U=3,D=.75 -> alpha=.25"
            );
            assert_eq!(
                gpu[32 * 64 + 32][3],
                9,
                ".75 interpolation: U=7,D=.25 -> alpha=1/28"
            );
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

fn guide_quad(name: &str, left: f32, right: f32, z: f32, normal: [f32; 3]) -> TraceMesh {
    TraceMesh {
        name: name.into(),
        geometry: DecodedPrimitive {
            positions: vec![
                [left, -4., z],
                [right, -4., z],
                [right, 4., z],
                [left, 4., z],
            ],
            normals: Some(vec![normal; 4]),
            tangents: None,
            texcoords: vec![],
            colors: None,
            joints: None,
            weights: None,
            indices: vec![0, 1, 2, 0, 2, 3],
        },
    }
}

#[test]
fn actual_primary_float_guides_match_aa_blend_and_preserve_mixed_normal_length() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let camera = TraceCamera {
        position: [0., 0., 3.],
        target: [0.; 3],
        projection: TraceProjection::Orthographic { half_height: 2. },
        ..Default::default()
    };
    let settings = pathtrace::tracer::TraceSettings {
        background_mode: 4,
        max_bounces: 1,
        ..Default::default()
    };
    // The foreground edge includes box-filtered partial pixels and stochastic Blend.
    for alpha in [1., 0.5] {
        let mut input = scene_input();
        input.environment.intensity = 0.;
        let base = [0.312345, 0.271828, 0.456789];
        input.materials[0].base_color = [base[0], base[1], base[2], alpha];
        input.materials[0].alpha_blend = alpha != 1.;
        let scene = Arc::new(prepare::prepare(&input).unwrap());
        let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 64).unwrap();
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(image.invalid_samples, 0);
        assert!(image.pixels.iter().any(|p| p[3] > 0. && p[3] < 1.));
        for (index, p) in image.pixels.iter().enumerate() {
            let a = image.albedo.as_ref().unwrap()[index];
            let n = image.normals.as_ref().unwrap()[index];
            for channel in 0..3 {
                assert!(
                    (a[channel] - base[channel] * p[3]).abs() < 2e-6,
                    "guide must use actual accepted beauty samples"
                );
            }
            assert_eq!(n[0], 0.);
            assert_eq!(n[1], 0.);
            assert!((n[2] - p[3]).abs() < 1e-6);
        }
    }
    // Two overlapping Blend layers: first accepted visible surface owns the guide.
    let mut input = TraceScene::default();
    input.environment.intensity = 0.;
    input.meshes = vec![
        guide_quad("front", -4., 4., 0., [0., 0., 1.]),
        guide_quad("back", -4., 4., -0.25, [0., 0., 1.]),
    ];
    input.instances = vec![
        TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        },
        TraceInstance {
            mesh: 1,
            material: 1,
            world: IDENTITY,
        },
    ];
    input.materials = vec![
        TraceMaterial {
            base_color: [1., 0., 0., 0.5],
            alpha_blend: true,
            ..Default::default()
        },
        TraceMaterial {
            base_color: [0., 1., 0., 0.5],
            alpha_blend: true,
            ..Default::default()
        },
    ];
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let mut red = 0.;
    let mut green = 0.;
    for seed in 81..89 {
        let mut job = RenderJob::new(domain.clone(), scene.clone(), camera, 32, 32, 32).unwrap();
        job.set_view(
            camera,
            pathtrace::tracer::TraceSettings { seed, ..settings },
            (32, 32),
        );
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(image.invalid_samples, 0);
        for (index, p) in image.pixels.iter().enumerate() {
            let a = image.albedo.as_ref().unwrap()[index];
            let n = image.normals.as_ref().unwrap()[index];
            assert_eq!(a[2], 0.);
            assert_eq!(a[0] + a[1], p[3]);
            assert_eq!(n[2], p[3]);
            red += a[0] as f64;
            green += a[1] as f64;
        }
    }
    assert!((red / (8. * 1024.) - 0.5).abs() < 0.006);
    assert!((green / (8. * 1024.) - 0.25).abs() < 0.006);
    // The split lies at the middle of a pixel. Opposing tangential normals average
    // to a short vector, preserving reconstruction information instead of renormalizing.
    input.meshes = vec![
        guide_quad("left", -4., 0.0625, 0., [0.8, 0., 0.6]),
        guide_quad("right", 0.0625, 4., 0., [-0.8, 0., 0.6]),
    ];
    input.materials = vec![TraceMaterial::default(), TraceMaterial::default()];
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 64).unwrap();
    job.set_view(camera, settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    let n = job.image.as_ref().unwrap().normals.as_ref().unwrap()[16 * 32 + 16];
    assert!((n[2] - 0.6).abs() < 1e-5);
    assert!(
        n.iter().map(|v| v * v).sum::<f32>().sqrt() < 0.85,
        "mean normal must remain short: {n:?}"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn float_guides_zero_background_and_invalid_beauty_then_reset_without_residue() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let camera = TraceCamera {
        position: [0., 0., 3.],
        target: [0.; 3],
        projection: TraceProjection::Orthographic { half_height: 2. },
        ..Default::default()
    };
    let scene = Arc::new(prepare::prepare(&scene_input()).unwrap());
    let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 4).unwrap();
    let settings = pathtrace::tracer::TraceSettings::default();
    job.set_view(camera, settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    assert!(image.pixels.iter().all(|p| p[3] == 1.));
    let albedo = image.albedo.as_ref().unwrap();
    let normals = image.normals.as_ref().unwrap();
    assert!(
        albedo
            .iter()
            .zip(normals)
            .any(|(a, n)| *a == [0.; 3] && *n == [0.; 3])
    );
    assert!(albedo.iter().any(|a| a[0] > 0.));
    job.set_view(
        TraceCamera {
            far: Some(2.),
            ..camera
        },
        pathtrace::tracer::TraceSettings {
            background_mode: 4,
            ..settings
        },
        (16, 16),
    );
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    assert_eq!((image.width, image.height), (16, 16));
    assert!(
        image
            .albedo
            .as_ref()
            .unwrap()
            .iter()
            .chain(image.normals.as_ref().unwrap())
            .all(|v| *v == [0.; 3])
    );
    let mut input = scene_input();
    input.meshes[0] = guide_quad("invalid beauty", -4., 4., 0., [0., 0., 1.]);
    input.environment.intensity = 0.;
    input.lights = vec![TraceLight::Directional {
        direction: [0., 0., -1.],
        radiance: [1e30; 3],
    }];
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let mut job = RenderJob::new(domain.clone(), scene, camera, 32, 32, 1).unwrap();
    job.set_view(
        camera,
        pathtrace::tracer::TraceSettings {
            background_mode: 4,
            max_bounces: 1,
            ..settings
        },
        (32, 32),
    );
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    assert_eq!(image.invalid_samples, 1024);
    assert!(image.pixels.iter().all(|p| *p == [0.; 4]));
    assert!(
        image
            .albedo
            .as_ref()
            .unwrap()
            .iter()
            .chain(image.normals.as_ref().unwrap())
            .all(|v| *v == [0.; 3]),
        "invalid radiance cannot leave partial guides"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn display_profiles_resolve_published_hdr_without_reset_and_match_cpu_composition() {
    use cell_3d::render_recipe::{RecipeDisplayProfile, ShadowCatcher};
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    let camera = job.camera;
    for background_mode in [0, 1, 2, 3, 4] {
        let settings = pathtrace::tracer::TraceSettings {
            background_mode,
            shadow_catcher: (background_mode != 0).then_some(ShadowCatcher {
                ground_height: -1.5,
            }),
            ..Default::default()
        };
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let mut image = (**job.image.as_ref().unwrap()).clone();
        image.albedo = None;
        image.normals = None;
        image.pixels.fill([0.2, 0.01, 0.05, 0.25]);
        image.shadow_catcher = (background_mode != 0).then(|| vec![[2., 1., 0.75]; 1024]);
        // Valid finite HDR is allowed to overflow after conditionalization/EV;
        // the output curve must saturate, rather than inf/inf -> black.
        for i in 0..32 {
            image.pixels[i] = [f32::MAX, 1e20, 1e18, 0.25];
        }
        // Presentation stores finite means directly, even when mean * SPP would overflow.
        image.samples.fill(64);
        let raw = image.pixels.clone();
        let samples = image.samples.clone();
        job.tracer
            .queue_denoised_image(Arc::new(image.clone()))
            .unwrap();
        until(&mut job, &admission, |j| !j.tracer.has_pending_denoise());
        for &profile in RecipeDisplayProfile::ALL {
            for ev in [-20., 0., 20.] {
                let cpu = image
                    .tone_mapped_rgba8_profile_admitted(ev, profile, |_| Ok(()))
                    .unwrap()
                    .0;
                let gpu = resolve_profile_pixels(&mut job, 32, ev, profile);
                for (i, pixel) in gpu.iter().enumerate() {
                    let alpha = cpu[i * 4 + 3] as f32 / 255.;
                    for c in 0..3 {
                        let v = cpu[i * 4 + c] as f32 / 255.;
                        let linear = if v <= 0.04045 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        };
                        let expected = linear * if background_mode == 4 { alpha } else { 1. };
                        assert!(
                            (pixel[c] as f32 / 255. - expected).abs() < 0.009,
                            "bg{background_mode}/{profile:?}/ev{ev}/pixel{i} {pixel:?} != {expected}"
                        );
                    }
                    assert_eq!(pixel[3], cpu[i * 4 + 3]);
                }
                assert!(job.is_complete());
                assert!(!job.tracer.has_pending_denoise());
                assert_eq!(image.pixels, raw);
                assert_eq!(image.samples, samples);
                assert_eq!(job.settings, settings);
            }
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
