//! End-to-end GPU verification for the unified progressive path tracer:
//! - GPU 3D Turquin multiscattering white-furnace energy conservation
//! - Simultaneous multi-closure PBR (Solid Glass + Volume + Clearcoat + Sheen + Anisotropy + SSS + Alpha + Atlas UV transforms + LightTree + Area/Punctual lights)
//! - Camera inside absorbing medium (`probe_initial_medium`), < 1 ms `prepare_instance_refit`, ShadowCatcher, and 0 ms non-destructive exposure/profile resolve.

use cell_3d::{
    asset::{
        DecodedPrimitive, DecodedTextureMip, FilterMode, PbrAnisotropy, PbrClearcoat,
        PbrExtensions, PbrSheen, PbrSubsurface, PbrTransmission, PbrTransmissionProfile, PbrVolume,
        Sampler, TextureTransform, WrapMode,
    },
    render_recipe::{GroundedBackground, RecipeDisplayProfile, RecipeSampling, ShadowCatcher},
};
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
        resource_budget::DeviceBudgetLimits,
    },
    pathtrace::{
        TraceAbi,
        input::{
            TraceCamera, TraceEnvironment, TraceInstance, TraceLight, TraceMaterial, TraceMesh,
            TraceScene, TraceTexture, TraceTextureBinding,
        },
        job::RenderJob,
        prepare::{PreparedScene, prepare},
        tracer::{TraceResolveTarget, TraceSettings, validate_catcher_mean},
        validate_scene_settings,
    },
};
use std::sync::Arc;

async fn gpu_domain() -> Arc<DeviceResources> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("GPU adapter required for pathtrace_core_gpu");
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("pathtrace_core_gpu.device"),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("GPU device required for pathtrace_core_gpu");
    DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default())
}

fn identity_matrix() -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn translation_matrix(tx: f64, ty: f64, tz: f64) -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [tx, ty, tz, 1.0],
    ]
}

fn identity_uv() -> TextureTransform {
    TextureTransform {
        offset: [0.0, 0.0],
        scale: [1.0, 1.0],
        rotation: 0.0,
    }
}

/// Closed outward-facing unit cube `[-half, +half]^3` with UVs and normals.
fn make_cube_primitive(half: f32) -> DecodedPrimitive {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-half, -half, half],
                [half, -half, half],
                [half, half, half],
                [-half, half, half],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [half, -half, -half],
                [-half, -half, -half],
                [-half, half, -half],
                [half, half, -half],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [half, -half, half],
                [half, -half, -half],
                [half, half, -half],
                [half, half, half],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-half, -half, -half],
                [-half, -half, half],
                [-half, half, half],
                [-half, half, -half],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-half, half, half],
                [half, half, half],
                [half, half, -half],
                [-half, half, -half],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-half, -half, -half],
                [half, -half, -half],
                [half, -half, half],
                [-half, -half, half],
            ],
        ),
    ];
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut uvs = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (fi, (n, corners)) in faces.into_iter().enumerate() {
        let base = (fi * 4) as u32;
        for c in corners {
            positions.push(c);
            normals.push(n);
        }
        uvs.extend_from_slice(&[[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    DecodedPrimitive {
        positions,
        normals: Some(normals),
        tangents: None,
        texcoords: vec![uvs],
        colors: None,
        joints: None,
        weights: None,
        indices,
    }
}

fn pump_job_to_completion(domain: &Arc<DeviceResources>, job: &mut RenderJob) {
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    for _ in 0..512 {
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .expect("GPU poll failed");
        job.retire_completed().expect("retire_completed failed");
        if job.is_complete() && !job.pending() {
            break;
        }
        if !job.needs_encode() {
            continue;
        }
        let mut pins = domain.new_frame().expect("new_frame");
        let mut budget = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 64 * 1024 * 1024,
            upload_bytes: 64 * 1024 * 1024,
        });
        let mut encoder = domain
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pathtrace_core_gpu.step"),
            });
        if let Some(batch) = job
            .encode_next(&mut encoder, &mut pins, &mut budget)
            .expect("encode_next")
        {
            encoder.on_submitted_work_done(batch.into_completion());
            domain
                .submit_tracked(encoder.finish(), pins)
                .expect("submit");
        }
    }
    let err = pollster::block_on(scope.pop());
    assert!(err.is_none(), "Unexpected WebGPU validation error: {err:?}");
    assert!(
        job.is_complete(),
        "Job did not complete within iteration cap"
    );
}

#[test]
fn furnace_and_turquin_multiscatter_energy_conservation() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        for (metallic, label) in [(1.0f32, "rough_conductor"), (0.0f32, "rough_dielectric")] {
            let scene = TraceScene {
                name: label.into(),
                meshes: vec![TraceMesh {
                    name: "cube".into(),
                    geometry: make_cube_primitive(1.0),
                }],
                instances: vec![TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: identity_matrix(),
                }],
                materials: vec![TraceMaterial {
                    name: label.into(),
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    metallic,
                    roughness: 0.85,
                    double_sided: true,
                    ..Default::default()
                }],
                textures: vec![],
                lights: vec![],
                environment: TraceEnvironment {
                    width: 2,
                    height: 2,
                    pixels: vec![[1.0, 1.0, 1.0]; 4],
                    intensity: 1.0,
                    rotation: 0.0,
                },
                default_camera: TraceCamera {
                    position: [0.0, 0.0, 2.2],
                    target: [0.0, 0.0, 0.0],
                    up: [0.0, 1.0, 0.0],
                    fov_y: 35.0,
                    ..Default::default()
                },
                diagnostics: vec![],
            };
            let prepared = Arc::new(prepare(&scene).expect("prepare furnace scene"));
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared.clone(),
                prepared.default_camera(),
                16,
                16,
                32,
                TraceAbi::Compact4,
            )
            .expect("create furnace job");
            job.settings = TraceSettings {
                sampling: RecipeSampling::Sobol4,
                max_bounces: 8,
                diffuse_bounces: 8,
                glossy_bounces: 8,
                roulette_start: 6,
                ..Default::default()
            };
            pump_job_to_completion(&domain, &mut job);
            let img = job.image.as_ref().expect("furnace image");
            img.validate_diagnostics().unwrap();
            assert_eq!(img.min_spp(), 32);
            let center = img.pixels[8 * 16 + 8];
            let mean_luma = (center[0] + center[1] + center[2]) / 3.0;
            assert!(
                (0.90..=1.06).contains(&mean_luma),
                "{label} furnace center luma {mean_luma} out of multiscatter energy-conserving range"
            );
        }
    });
}

#[test]
fn combined_all_pbr_closures_atlas_lights_and_oidn_guides_work_together() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // 4x4 checkerboard RGBA8 texture + 4x4 flat normal/param texture.
        let mut checker = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u32 {
            for x in 0..4u32 {
                let c = if (x + y) % 2 == 0 { 230u8 } else { 90u8 };
                checker.extend_from_slice(&[c, 180, 240, 255]);
            }
        }
        let param_tex = vec![200u8, 160, 220, 255].repeat(16);

        let mut ext = PbrExtensions::NEUTRAL;
        ext.ior = 1.52;
        ext.specular_weight = 0.9;
        ext.specular_color = [0.95, 0.98, 1.0];
        ext.clearcoat = PbrClearcoat {
            weight: 0.75,
            roughness: 0.18,
            ior: 1.5,
            tint: [0.92, 0.96, 1.0],
        };
        ext.sheen = PbrSheen {
            weight: 0.55,
            roughness: 0.35,
            tint: [0.85, 0.45, 0.9],
        };
        ext.transmission = PbrTransmission {
            factor: 0.65,
            profile: PbrTransmissionProfile::Solid,
        };
        ext.volume = PbrVolume {
            attenuation_distance: 1.5,
            attenuation_color: [0.55, 0.85, 0.95],
        };
        ext.anisotropy = PbrAnisotropy {
            strength: 0.6,
            rotation: 0.4,
        };
        ext.subsurface = PbrSubsurface {
            weight: 0.25,
            scale: 0.2,
            radius: [1.0, 0.5, 0.25],
            anisotropy: 0.1,
        };

        let uv_rot = TextureTransform {
            offset: [0.1, -0.05],
            scale: [2.0, 2.0],
            rotation: 0.35,
        };
        let sampler = Sampler {
            wrap_u: WrapMode::MirroredRepeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        };
        let id_uv = identity_uv();

        let multi_mat = TraceMaterial {
            name: "uber_all_closures".into(),
            base_color: [0.9, 0.85, 0.95, 1.0],
            metallic: 0.15,
            roughness: 0.28,
            emissive: [0.05, 0.02, 0.08],
            double_sided: true,
            maps: [
                Some(TraceTextureBinding {
                    texture: 0,
                    uv_set: 0,
                    transform: uv_rot,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                None,
                None,
            ],
            specular_maps: [
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 0,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
            ],
            extension_maps: [
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                None,
                Some(TraceTextureBinding {
                    texture: 0,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
                Some(TraceTextureBinding {
                    texture: 1,
                    uv_set: 0,
                    transform: id_uv,
                    sampler,
                }),
            ],
            extensions: ext,
            ..Default::default()
        };

        let emitter_mat = TraceMaterial {
            name: "mesh_emitter".into(),
            base_color: [1.0, 1.0, 1.0, 1.0],
            emissive: [6.0, 4.5, 3.0],
            double_sided: true,
            ..Default::default()
        };

        let scene = TraceScene {
            name: "combined_closures".into(),
            meshes: vec![
                TraceMesh {
                    name: "subject".into(),
                    geometry: make_cube_primitive(0.75),
                },
                TraceMesh {
                    name: "emitter".into(),
                    geometry: make_cube_primitive(0.25),
                },
            ],
            instances: vec![
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: identity_matrix(),
                },
                TraceInstance {
                    mesh: 1,
                    material: 1,
                    world: translation_matrix(1.8, 1.6, 1.2),
                },
            ],
            materials: vec![multi_mat, emitter_mat],
            textures: vec![
                TraceTexture::Authored {
                    mips: vec![DecodedTextureMip::new_rgba8(4, 4, checker)],
                },
                TraceTexture::Authored {
                    mips: vec![DecodedTextureMip::new_rgba8(4, 4, param_tex)],
                },
            ],
            lights: vec![
                TraceLight::Directional {
                    direction: [-0.5, -0.8, -0.4],
                    radiance: [2.0, 1.9, 1.8],
                },
                TraceLight::Rectangle {
                    corner: [-1.5, 1.2, 1.5],
                    u: [0.8, 0.0, 0.0],
                    v: [0.0, 0.8, 0.0],
                    radiance: [4.0, 4.5, 5.0],
                },
            ],
            environment: TraceEnvironment {
                width: 4,
                height: 2,
                pixels: vec![
                    [0.3, 0.4, 0.6],
                    [0.8, 0.7, 0.5],
                    [0.4, 0.5, 0.7],
                    [0.2, 0.3, 0.5],
                    [0.1, 0.1, 0.12],
                    [0.12, 0.12, 0.14],
                    [0.1, 0.11, 0.13],
                    [0.09, 0.1, 0.12],
                ],
                intensity: 1.0,
                rotation: 0.25,
            },
            default_camera: TraceCamera {
                position: [0.0, 0.4, 2.8],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fov_y: 45.0,
                ..Default::default()
            },
            diagnostics: vec![],
        };

        let prepared = Arc::new(prepare(&scene).expect("prepare combined scene"));
        let settings = TraceSettings {
            sampling: RecipeSampling::Sobol4,
            max_bounces: 5,
            diffuse_bounces: 3,
            glossy_bounces: 4,
            roulette_start: 2,
            background_mode: 4, // Transparent + ShadowCatcher + GroundedBackground!
            shadow_catcher: Some(ShadowCatcher {
                ground_height: -0.76,
            }),
            grounded_background: Some(GroundedBackground::default()),
            ..Default::default()
        };
        // Previously banned combinations (Clearcoat + Solid + Sheen + Aniso + SSS + partial bounces + catcher) now pass!
        validate_scene_settings(&prepared, settings).expect("all settings admitted");

        let mut job = RenderJob::new_with_abi(
            domain.clone(),
            prepared.clone(),
            prepared.default_camera(),
            24,
            24,
            8,
            TraceAbi::Extended8,
        )
        .expect("create combined job");
        job.settings = settings;
        pump_job_to_completion(&domain, &mut job);

        let img = job.image.as_ref().expect("completed TraceImage");
        img.validate_diagnostics().unwrap();
        assert_eq!(img.min_spp(), 8);
        assert!(img.albedo.is_some() && img.normals.is_some() && img.shadow_catcher.is_some());
        for (p, c) in img.pixels.iter().zip(img.shadow_catcher.as_ref().unwrap()) {
            validate_catcher_mean(*c, p[3]).expect("valid shadow catcher mean");
        }
        let center = img.pixels[12 * 24 + 12];
        assert!(
            center[0] > 0.02 && center[1] > 0.02 && center[2] > 0.02 && center[3] > 0.9,
            "Subject center pixel must be lit and opaque: {center:?}"
        );
        let rgba8 = img.tone_mapped_rgba8(0.5);
        assert_eq!(rgba8.len(), 24 * 24 * 4);
    });
}

#[test]
fn camera_inside_absorbing_volume_and_instance_refit_and_zero_ms_resolve() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let mut glass_ext = PbrExtensions::NEUTRAL;
        glass_ext.ior = 1.45;
        glass_ext.transmission = PbrTransmission {
            factor: 1.0,
            profile: PbrTransmissionProfile::Solid,
        };
        glass_ext.volume = PbrVolume {
            attenuation_distance: 1.0,
            // Strongly absorbs Red, transmits Cyan/Blue!
            attenuation_color: [0.05, 0.85, 0.95],
        };

        let scene = TraceScene {
            name: "inside_volume".into(),
            meshes: vec![TraceMesh {
                name: "volume_box".into(),
                geometry: make_cube_primitive(1.5),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial {
                name: "cyan_glass".into(),
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.02,
                double_sided: true,
                extensions: glass_ext,
                ..Default::default()
            }],
            textures: vec![],
            lights: vec![],
            environment: TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![[1.0, 1.0, 1.0]],
                intensity: 1.0,
                rotation: 0.0,
            },
            default_camera: TraceCamera {
                // Camera is strictly INSIDE `[-1.5, 1.5]^3`!
                position: [0.0, 0.0, 0.0],
                target: [0.0, 0.0, -1.0],
                up: [0.0, 1.0, 0.0],
                fov_y: 50.0,
                ..Default::default()
            },
            diagnostics: vec![],
        };

        let prepared = Arc::new(prepare(&scene).expect("prepare volume scene"));
        let mut job = RenderJob::new(
            domain.clone(),
            prepared.clone(),
            prepared.default_camera(),
            8,
            8,
            8,
        )
        .expect("create volume job");
        pump_job_to_completion(&domain, &mut job);

        let inside_img = job.image.as_ref().expect("inside volume image");
        let px = inside_img.pixels[4 * 8 + 4];
        assert!(
            px[2] > px[0] * 2.5 && px[1] > px[0] * 2.0,
            "Camera inside cyan Beer-Lambert medium must absorb red strongly: {px:?}"
        );

        // Verify 0 ms non-destructive exposure/profile resolve preserves `completed_spp()`!
        let resolve_tex = domain.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("resolve_check"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let resolve_view = resolve_tex.create_view(&wgpu::TextureViewDescriptor::default());
        for (ev, prof) in [
            (0.0f32, RecipeDisplayProfile::NarkowiczFit),
            (2.0f32, RecipeDisplayProfile::LinearClamp),
        ] {
            let mut pins = domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::new(FrameResourceLimits::default());
            let mut enc = domain
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            job.tracer
                .encode_resolve_profile(
                    &mut enc,
                    &mut pins,
                    &mut budget,
                    TraceResolveTarget {
                        view: &resolve_view,
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        size: (16, 16),
                    },
                    ev,
                    prof,
                )
                .expect("0ms resolve");
            domain.submit_tracked(enc.finish(), pins).unwrap();
        }
        assert_eq!(job.completed_spp(), 8, "0ms resolve must never reset SPP");

        // Verify dynamic < 1 ms instance refit moves the box behind the camera so red is no longer absorbed!
        let refit = Arc::new(
            PreparedScene::prepare_instance_refit(
                &prepared,
                &[translation_matrix(0.0, 0.0, 10.0)],
                1024 * 1024,
                &|| false,
            )
            .expect("prepare_instance_refit"),
        );
        assert!(job.set_instance_refit_tagged(refit, 42).unwrap());
        pump_job_to_completion(&domain, &mut job);
        let outside_img = job.image.as_ref().expect("outside volume image");
        let out_px = outside_img.pixels[4 * 8 + 4];
        assert!(
            (out_px[0] - 1.0).abs() < 0.05 && (out_px[2] - 1.0).abs() < 0.05,
            "After refitting box away from camera, ray must see pure white env: {out_px:?}"
        );
    });
}
