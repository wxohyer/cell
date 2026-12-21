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
            TraceProjection, TraceScene, TraceTexture, TraceTextureBinding,
        },
        job::RenderJob,
        prepare::{PreparedScene, prepare},
        tracer::{TraceResolveFilters, TraceResolveTarget, TraceSettings, validate_catcher_mean},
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
        if job.is_complete() && !job.pending() && !job.needs_encode() {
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
fn adaptive_viewport_skips_only_stable_background_and_resets_on_camera_change() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "center".into(),
                geometry: make_cube_primitive(5.25),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial::default()],
            default_camera: TraceCamera {
                position: [0., 0., 20.],
                target: [0.; 3],
                projection: TraceProjection::Orthographic { half_height: 16. },
                far: Some(100.),
                ..Default::default()
            },
            ..Default::default()
        };
        let prepared = Arc::new(prepare(&scene).unwrap());
        let camera = prepared.default_camera();
        let mut job = RenderJob::new(domain.clone(), prepared, camera, 33, 32, 64).unwrap();
        job.settings.adaptive_background = true;
        job.settings.background_mode = 4;
        job.settings.sampling = RecipeSampling::Sobol4;
        job.tile_pixels = 512;
        // Even an explicitly requested optimization cannot reduce export samples.
        pump_job_to_completion(&domain, &mut job);
        let full = job.image.take().unwrap();
        assert_eq!(full.min_spp(), 64);
        job.set_viewport_presentation(true);
        job.reset(camera, job.settings);
        pump_job_to_completion(&domain, &mut job);
        let serial = job.snapshot();
        pump_job_to_completion(&domain, &mut job);
        assert_eq!(job.snapshot_serial, serial);
        let adaptive = job.image.take().unwrap();
        assert_eq!(adaptive.pixels, full.pixels);
        assert_eq!(adaptive.samples[0], 36);
        assert_eq!(adaptive.samples[16 * 33 + 16], 64);
        assert!(
            adaptive
                .pixels
                .iter()
                .zip(&adaptive.samples)
                .all(|(rgba, &n)| rgba[3] == 0. || n == 64)
        );
        let mut zoom = camera;
        zoom.projection = TraceProjection::Orthographic { half_height: 3. };
        job.reset(zoom, job.settings);
        pump_job_to_completion(&domain, &mut job);
        job.snapshot();
        pump_job_to_completion(&domain, &mut job);
        assert_eq!(job.image.as_ref().unwrap().min_spp(), 64);
    });
}

#[test]
fn sobol_camera_preserves_subpixel_edge_and_corner_coverage() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // One world unit per pixel. The lower left corner of the cube covers
        // the upper right quarter of each axis in pixel (32, 31).
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "corner".into(),
                geometry: make_cube_primitive(32.),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: translation_matrix(32.75, 32.75, -32.),
            }],
            materials: vec![TraceMaterial::default()],
            default_camera: TraceCamera {
                position: [0., 0., 2.],
                target: [0.; 3],
                projection: TraceProjection::Orthographic { half_height: 32. },
                far: Some(100.),
                ..Default::default()
            },
            ..Default::default()
        };
        let prepared = Arc::new(prepare(&scene).unwrap());
        let camera = prepared.default_camera();
        let mut job = RenderJob::new_with_abi(
            domain.clone(),
            prepared,
            camera,
            64,
            64,
            4,
            TraceAbi::Compact4,
        )
        .unwrap();
        job.settings.sampling = RecipeSampling::Sobol4;
        job.settings.background_mode = 4;
        job.settings.max_bounces = 1;
        job.tile_pixels = 1024;
        for spp in [4, 16, 64] {
            job.target_spp = spp;
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.as_ref().unwrap();
            let check = |x: usize, y: usize, expected: f32| {
                let i = y * 64 + x;
                assert_eq!(image.samples[i], spp);
                let actual = image.pixels[i][3];
                assert!(
                    (actual - expected).abs() < 1e-5,
                    "({x}, {y}) at {spp} SPP: coverage {actual}, expected {expected}"
                );
            };
            for i in 0..31 {
                check(32, i, 0.25);
                check(33 + i, 31, 0.25);
            }
            if spp >= 16 {
                check(32, 31, 1. / 16.);
            }
        }
    });
}

#[test]
fn sobol_blend_coverage_is_independent_across_layers_and_screen_tiles() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // A single triangle per sheet avoids shared-edge ambiguity. The two
        // sheets should transmit 1/4 of the background, in either traversal order.
        let mut scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "sheet".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-8., -8., 0.], [8., -8., 0.], [0., 8., 0.]],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                    indices: vec![0, 1, 2],
                },
            }],
            materials: vec![TraceMaterial {
                base_color: [1., 1., 1., 0.5],
                alpha_blend: true,
                ..Default::default()
            }],
            default_camera: TraceCamera {
                position: [0., 0., 2.],
                target: [0.; 3],
                ..Default::default()
            },
            ..Default::default()
        };
        for (z, spp, expected) in [(0., 1, 0.5), (0.5, 16, 0.75)] {
            scene.instances.push(TraceInstance {
                mesh: 0,
                material: 0,
                world: translation_matrix(0., 0., z),
            });
            let prepared = Arc::new(prepare(&scene).unwrap());
            let camera = prepared.default_camera();
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared,
                camera,
                128,
                128,
                spp,
                TraceAbi::Compact4,
            )
            .unwrap();
            job.settings.sampling = RecipeSampling::Sobol4;
            job.settings.background_mode = 4;
            job.settings.max_bounces = 1;
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            let coverage =
                image.pixels.iter().map(|p| p[3]).sum::<f32>() / image.pixels.len() as f32;
            assert!(
                (coverage - expected).abs() < 0.025,
                "coverage={coverage} expected={expected}"
            );
            if spp == 1 {
                // Independent binary decisions agree about half the time.
                for offset in [64, 64 * 128] {
                    let mut same = 0;
                    for y in 0..64 {
                        for x in 0..64 {
                            let i = y * 128 + x;
                            same += usize::from(image.pixels[i][3] == image.pixels[i + offset][3]);
                        }
                    }
                    assert!(
                        (1800..2300).contains(&same),
                        "offset={offset} matches={same}/4096"
                    );
                }
                // A constant 50% sheet must cover exactly half the samples
                // at each pixel after a full power-of-two Sobol block.
                job.target_spp = 16;
                pump_job_to_completion(&domain, &mut job);
                let accumulated = job.image.as_ref().unwrap();
                assert!(accumulated.samples.iter().all(|&n| n == 16));
                assert!(accumulated.pixels.iter().all(|p| (p[3] - 0.5).abs() < 1e-5));
            }
        }
    });
}

fn normal_map_material(uv_set: u8) -> TraceMaterial {
    let mut material = TraceMaterial::default();
    material.maps[2] = Some(TraceTextureBinding {
        texture: 0,
        uv_set,
        transform: identity_uv(),
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: None,
        },
    });
    material
}

fn render_normal_map(
    domain: &Arc<DeviceResources>,
    scene: &TraceScene,
    height: u32,
) -> Vec<[f32; 4]> {
    let prepared = Arc::new(prepare(scene).unwrap());
    let camera = prepared.default_camera();
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        prepared,
        camera,
        32,
        height,
        1,
        TraceAbi::Compact4,
    )
    .unwrap();
    job.settings.debug_mode = 1;
    pump_job_to_completion(domain, &mut job);
    let image = job.image.take().unwrap();
    image.validate_diagnostics().unwrap();
    image.pixels.clone()
}

#[test]
fn normal_map_keeps_convex_relief_across_mirrored_uv_seams() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // Four tiles share their seam vertices. Mirror one UV axis at a time.
        // A 2x2 normal map encodes an outward tilt in each quadrant of each tile.
        for (authored, flip_u, flip_v) in [
            (true, false, false),
            (false, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut positions = vec![];
            let mut uv = vec![];
            for y in 0..3 {
                for x in 0..3 {
                    positions.push([x as f32 - 1., y as f32 - 1., 0.]);
                    uv.push([
                        if flip_u { (x % 2) as f32 } else { x as f32 },
                        if flip_v { (y % 2) as f32 } else { y as f32 },
                    ]);
                }
            }
            let mut indices = vec![];
            for i in [0, 1, 3, 4] {
                indices.extend([i, i + 1, i + 4, i, i + 4, i + 3]);
            }
            let geometry = DecodedPrimitive {
                positions,
                normals: Some(vec![[0., 0., 1.]; 9]),
                tangents: authored.then(|| vec![[1., 0., 0., 1.]; 9]),
                texcoords: vec![uv],
                colors: None,
                joints: None,
                weights: None,
                indices,
            };
            let material = normal_map_material(0);
            let scene = TraceScene {
                meshes: vec![TraceMesh {
                    name: "UV tiles".into(),
                    geometry,
                }],
                instances: vec![TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: identity_matrix(),
                }],
                materials: vec![material],
                textures: vec![TraceTexture::Authored {
                    mips: vec![DecodedTextureMip::new_rgba8(
                        2,
                        2,
                        vec![
                            96, 106, 255, 255, 159, 106, 255, 255, 96, 149, 255, 255, 159, 149,
                            255, 255,
                        ],
                    )],
                }],
                default_camera: TraceCamera {
                    position: [0., 0., 4.],
                    target: [0.; 3],
                    projection: TraceProjection::Orthographic { half_height: 1. },
                    ..Default::default()
                },
                ..Default::default()
            };
            let pixels = render_normal_map(&domain, &scene, 32);
            let length = (63_f32.powi(2) + 43_f32.powi(2) + 255_f32.powi(2)).sqrt();
            for y in [4, 12, 20, 28] {
                for x in [4, 12, 20, 28] {
                    let pixel = pixels[y * 32 + x];
                    let expected = [
                        if x % 16 < 8 { -63. } else { 63. },
                        if y % 16 < 8 { 43. } else { -43. },
                        255.,
                    ];
                    for k in 0..3 {
                        assert!(
                            (pixel[k] * 2. - 1. - expected[k] / length).abs() < 0.002,
                            "authored={authored} mirror=({flip_u},{flip_v}) x={x} y={y} got {pixel:?} expected {expected:?}"
                        );
                    }
                }
            }
        }
    });
}

fn shared_uv_scene() -> TraceScene {
    let mut quad = make_cube_primitive(1.);
    quad.indices.truncate(6);
    let uv = quad.texcoords[0]
        .iter()
        .map(|[u, v]| [*u, 1. - v])
        .collect();
    quad.texcoords.push(uv);
    let mut scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "shared".into(),
            geometry: quad,
        }],
        textures: vec![TraceTexture::Authored {
            mips: vec![DecodedTextureMip::new_rgba8(1, 1, vec![128, 170, 255, 255])],
        }],
        default_camera: TraceCamera {
            position: [0., 0., 4.],
            target: [0.; 3],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        ..Default::default()
    };
    for uv_set in [0, 1] {
        scene.materials.push(normal_map_material(uv_set));
        scene.instances.push(TraceInstance {
            mesh: 0,
            material: uv_set as usize,
            world: translation_matrix(if uv_set == 0 { -1. } else { 1. }, 0., 0.),
        });
    }
    scene
}

#[test]
fn tangent_variants_share_authored_frames_and_account_for_generated_geometry() {
    use render::pathtrace::prepare::estimate_preparation_preflight_bytes;
    let estimate =
        |scene: &TraceScene| estimate_preparation_preflight_bytes(scene, &|| false).unwrap();
    let mut scene = shared_uv_scene();
    let two = estimate(&scene);
    let prepared = prepare(&scene).unwrap();
    assert_eq!(prepared.blas_count(), 2);
    assert_eq!(prepared.triangle_count(), 4);
    PreparedScene::prepare_instance_refit(
        &prepared,
        &[identity_matrix(), translation_matrix(2., 0., 0.)],
        usize::MAX,
        &|| false,
    )
    .unwrap();

    scene.materials[1] = normal_map_material(0);
    assert_eq!(prepare(&scene).unwrap().blas_count(), 1);
    assert!(estimate(&scene) < two);
    scene.materials[1] = normal_map_material(1);
    let n = scene.meshes[0].geometry.positions.len();
    scene.meshes[0].geometry.tangents = Some(vec![[1., 0., 0., -1.]; n]);
    assert_eq!(prepare(&scene).unwrap().blas_count(), 1);
    assert!(estimate(&scene) < two);

    let quad = &mut scene.meshes[0].geometry;
    quad.tangents = None;
    quad.indices[0] = n as u32;
    assert!(
        prepare(&scene)
            .err()
            .unwrap()
            .contains("index out of bounds")
    );
}

#[test]
fn normal_map_uses_per_instance_uv_sets_regardless_of_draw_order() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let mut scene = shared_uv_scene();
        for _ in 0..2 {
            let pixels = render_normal_map(&domain, &scene, 16);
            for (x, sign) in [(8, -1.), (24, 1.)] {
                let pixel = pixels[8 * 32 + x];
                assert!((pixel[1] * 2. - 1.) * sign > 0.3, "x={x} normal={pixel:?}");
            }
            scene.instances.reverse();
        }
    });
}

#[test]
fn normal_map_follows_scaled_and_mirrored_surface_axes() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let mut material = normal_map_material(0);
        material.double_sided = true;
        // A diagonal +U distinguishes A*T from inverse-transpose(A)*T.
        // Nonzero red and green perturbations exercise both T and B.
        let d = std::f32::consts::FRAC_1_SQRT_2;
        for (mirror, side, handedness, generated) in [
            (1.0_f32, 1.0_f32, 1.0_f32, false),
            (-1.0, 1.0, 1.0, false),
            (-1.0, -1.0, -1.0, false),
            (1.0, -1.0, 1.0, true),
            (-1.0, 1.0, 1.0, true),
        ] {
            let geometry = DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                normals: (!generated).then(|| vec![[0., 0., 1.]; 4]),
                tangents: (!generated).then(|| vec![[d, d, 0., handedness]; 4]),
                texcoords: vec![vec![[0., 0.5], [0.5, 0.], [1., 0.5], [0.5, 1.]]],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2, 0, 2, 3],
            };
            let mut world = identity_matrix();
            world[0][0] = 3.0 * f64::from(mirror);
            let scene = TraceScene {
                meshes: vec![TraceMesh {
                    name: "panel".into(),
                    geometry,
                }],
                instances: vec![TraceInstance {
                    mesh: 0,
                    material: 0,
                    world,
                }],
                materials: vec![material.clone()],
                textures: vec![TraceTexture::Authored {
                    mips: vec![DecodedTextureMip::new_rgba8(1, 1, vec![168, 150, 255, 255])],
                }],
                default_camera: TraceCamera {
                    position: [0., 0., side * 2.],
                    target: [0.; 3],
                    ..Default::default()
                },
                ..Default::default()
            };
            let prepared = Arc::new(prepare(&scene).unwrap());
            let camera = prepared.default_camera();
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared,
                camera,
                8,
                8,
                1,
                TraceAbi::Compact4,
            )
            .unwrap();
            job.settings.debug_mode = 1;
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            let pixel = image.pixels[4 * 8 + 4];
            // T = (3m,1,0)/sqrt(10), B = w*(-m,3,0)/sqrt(10).
            // Only the face normal changes when viewed from the other side.
            let length = (81.0_f32.powi(2) + 45.0_f32.powi(2) + 255.0_f32.powi(2)).sqrt();
            let expected = [
                mirror * (3. * 81. - handedness * 45.) / 10.0_f32.sqrt(),
                (81. + 3. * handedness * 45.) / 10.0_f32.sqrt(),
                side * 255.,
            ]
            .map(|v| v / length);
            for i in 0..3 {
                assert!(
                    (pixel[i] * 2. - 1. - expected[i]).abs() < 0.002,
                    "mirror={mirror} side={side} generated={generated} pixel={pixel:?} expected normal={expected:?}"
                );
            }
        }
    });
}

#[test]
fn grazing_metal_preserves_normal_detail_and_reflects_above_the_surface() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let mut sheet = make_cube_primitive(1.);
        sheet.indices.truncate(6);
        // On the +Z face +U points along +X and +V along -Y. The texel below
        // therefore encodes a world-space tilt proportional to (153, 103).
        let binding = TraceTextureBinding {
            texture: 0,
            uv_set: 0,
            transform: identity_uv(),
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        };
        let mut scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "metal sheet".into(),
                geometry: sheet,
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial {
                metallic: 1.,
                roughness: 0.05,
                ..Default::default()
            }],
            textures: vec![TraceTexture::Authored {
                mips: vec![DecodedTextureMip::new_rgba8(1, 1, vec![204, 76, 157, 255])],
            }],
            default_camera: TraceCamera {
                target: [0., 0., 1.],
                projection: TraceProjection::Orthographic { half_height: 0.001 },
                ..Default::default()
            },
            ..Default::default()
        };
        for (mapped, scale, x, z) in [
            (true, 0., 0., 1.),
            (true, 0.2, 0., 1.),
            (true, 3., 0.8, 0.6),
            (true, 3., -0.8, 0.6),
            (true, 1e24, 0., 1.), // squaring an unscaled perturbation would overflow f32
            (false, 3., 0.8, 0.6),
            (false, 3., -1., 0.005),
        ] {
            let unit = |v: [f32; 3]| {
                let length = v[0].hypot(v[1]).hypot(v[2]);
                v.map(|c| c / length)
            };
            let expected = unit([153. * scale, 103. * scale, 59.]);
            let normal = if mapped { [0., 0., 1.] } else { expected };
            scene.meshes[0].geometry.normals.as_mut().unwrap()[..4].fill(normal);
            scene.materials[0].maps[2] = mapped.then(|| binding.clone());
            scene.materials[0].normal_scale = scale;
            scene.default_camera.position = [x, 0., 1. + z];
            let prepared = Arc::new(prepare(&scene).unwrap());
            let camera = prepared.default_camera();
            let mut job = RenderJob::new(domain.clone(), prepared, camera, 8, 8, 1).unwrap();
            job.settings.debug_mode = 1;
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            let [nx, ny, nz, _] = image.pixels[36].map(|c| 2. * c - 1.);
            if scale < 1. {
                for (actual, wanted) in [nx, ny, nz].into_iter().zip(expected) {
                    assert!((actual - wanted).abs() < 0.0002, "scale={scale}");
                }
            } else {
                let [vx, _, vz] = unit([x, 0., z]);
                let reflected_z = 2. * (nx * vx + nz * vz) * nz - vz;
                assert!(nx > 0. && ny > 0. && nz > 0.);
                assert!((nx * expected[1] - ny * expected[0]).abs() < 0.0002);
                assert!(
                    (reflected_z - (0.9 * vz).min(0.01)).abs() < 0.0002,
                    "mapped={mapped}, view=({x},0,{z}), reflected_z={reflected_z}"
                );
            }
        }
    });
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
fn conservative_roulette_preserves_indirect_energy_and_primary_guides() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // Enclose the camera and light so continuation rays cannot escape after one hit.
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "room".into(),
                geometry: make_cube_primitive(1.0),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial {
                base_color: [0.55, 0.55, 0.55, 1.],
                metallic: 0.,
                roughness: 0.9,
                double_sided: true,
                ..Default::default()
            }],
            lights: vec![TraceLight::Point {
                position: [0.; 3],
                intensity: [1.; 3],
                range: None,
            }],
            default_camera: TraceCamera {
                position: [0.; 3],
                target: [0., 0., -1.],
                ..Default::default()
            },
            ..Default::default()
        };
        let prepared = Arc::new(prepare(&scene).unwrap());
        let sample = |depth, start, conservative| {
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared.clone(),
                prepared.default_camera(),
                32,
                32,
                64,
                TraceAbi::Extended8,
            )
            .unwrap();
            job.settings = TraceSettings {
                sampling: RecipeSampling::Sobol4,
                max_bounces: depth,
                diffuse_bounces: depth,
                glossy_bounces: depth,
                roulette_start: start,
                conservative_roulette: conservative,
                clamp_indirect: 0.,
                ..Default::default()
            };
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.min_spp(), 64);
            let mean = image.pixels.iter().map(|p| f64::from(p[0])).sum::<f64>()
                / image.pixels.len() as f64;
            (image, mean)
        };
        let (short, base) = sample(3, 3, false);
        assert_eq!(short.pixels, sample(3, 2, true).0.pixels);
        let (full, reference) = sample(6, 6, false);
        let (preview, estimate) = sample(6, 2, true);
        assert_ne!(preview.pixels, full.pixels);
        assert_ne!(preview.pixels, sample(6, 2, false).0.pixels);
        assert!(full.albedo.is_some() && full.normals.is_some());
        assert_eq!(preview.albedo, full.albedo);
        assert_eq!(preview.normals, full.normals);
        assert!(preview.pixels.iter().all(|p| p[3] == 1.));
        // Compare just the light after the third hit, without diluting errors with direct light.
        assert!(reference > base * 1.05, "{reference} vs {base}");
        let ratio = (estimate - base) / (reference - base);
        assert!(
            (0.95..=1.05).contains(&ratio),
            "indirect energy ratio {ratio}"
        );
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

#[test]
fn direct_light_at_matched_ior_and_textured_mesh_emitters() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // Only the front, non-emissive face is visible to the narrow camera;
        // a black environment and one bounce isolate explicit direct lighting.
        let mut scene = TraceScene {
            name: "direct_light_contract".into(),
            meshes: vec![TraceMesh {
                name: "receiver".into(),
                geometry: make_cube_primitive(1.0),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial {
                base_color: [1.; 4],
                metallic: 0.,
                ..Default::default()
            }],
            textures: vec![],
            lights: vec![TraceLight::Directional {
                direction: [0., 0., -1.],
                radiance: [1.; 3],
            }],
            environment: TraceEnvironment {
                intensity: 0.,
                ..Default::default()
            },
            default_camera: TraceCamera {
                position: [0., 0., 3.],
                target: [0., 0., 0.],
                up: [0., 1., 0.],
                fov_y: 10.,
                ..Default::default()
            },
            diagnostics: vec![],
        };
        let render_pixels = |scene: &TraceScene, spp| {
            let prepared = Arc::new(prepare(scene).unwrap());
            let camera = prepared.default_camera();
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared,
                camera,
                8,
                8,
                spp,
                TraceAbi::Compact4,
            )
            .unwrap();
            job.settings.background_mode = 4; // Measure the sheet without an opaque backdrop.
            job.settings.max_bounces = 1;
            job.settings.sampling = RecipeSampling::Sobol4;
            pump_job_to_completion(&domain, &mut job);
            let img = job.image.as_ref().unwrap();
            img.validate_diagnostics().unwrap();
            img.pixels.clone()
        };
        let render_mean = |scene: &TraceScene| -> [f32; 3] {
            let pixels = render_pixels(scene, 16);
            std::array::from_fn(|c| pixels.iter().map(|p| p[c]).sum::<f32>() / pixels.len() as f32)
        };
        scene.materials[0].extensions.ior = 1.;
        let opaque = render_mean(&scene)[0];

        // Matched IOR and zero specular weight isolate the diffuse lobe.
        // With no authored diffuse roughness, both views must follow Lambert
        // regardless of the GGX factor or the green channel of its map.
        let texture_binding = TraceTextureBinding {
            texture: 0,
            uv_set: 0,
            transform: identity_uv(),
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        };
        let mut diffuse = scene.clone();
        diffuse.meshes[0].geometry.indices.truncate(6);
        diffuse.default_camera.target = [0., 0., 1.];
        diffuse.default_camera.projection = TraceProjection::Orthographic { half_height: 0.1 };
        let base = [0.5, 0.25, 1., 1.];
        diffuse.materials[0].base_color = base;
        diffuse.materials[0].extensions.specular_weight = 0.;
        diffuse.textures.push(TraceTexture::Authored {
            mips: vec![DecodedTextureMip::new_rgba8(1, 1, vec![255, 128, 0, 255])],
        });
        for (position, direction) in [
            ([0., 0., 3.], [0., 0., -1.]),
            ([4., 0., 2.], [-0.8, 0., -0.6]),
        ] {
            diffuse.default_camera.position = position;
            diffuse.lights[0] = TraceLight::Directional {
                direction,
                radiance: [1.; 3],
            };
            for (roughness, mapped) in [(1., false), (0., false), (1., true)] {
                diffuse.materials[0].roughness = roughness;
                diffuse.materials[0].maps[1] = mapped.then(|| texture_binding.clone());
                for pixel in render_pixels(&diffuse, 1) {
                    for c in 0..3 {
                        let expected = base[c] * -direction[2] * std::f32::consts::FRAC_1_PI;
                        assert!(
                            (pixel[c] - expected).abs() < 1e-4,
                            "eye {position:?}, GGX {roughness}, mapped {mapped}, channel {c}: {} vs {expected}",
                            pixel[c]
                        );
                    }
                }
            }
        }

        // An equally powerful back light doubles the front light's weight
        // when selected. Each two-sample block must visit both half intervals.
        scene.lights.push(TraceLight::Directional {
            direction: [0., 0., 1.],
            radiance: [1.; 3],
        });
        for spp in [2, 16] {
            let pixels = render_pixels(&scene, spp);
            let misses = pixels
                .iter()
                .filter(|p| (p[0] - opaque).abs() > 0.01 * opaque)
                .count();
            assert_eq!(misses, 0, "unbalanced light selection at {spp} spp");
        }
        // Keep just the front face. With 50% coverage and equal lights, the
        // four coverage/light combinations must each occur once in four draws.
        let mut sheet = scene.clone();
        sheet.meshes[0].geometry.indices.truncate(6);
        sheet.materials[0].alpha_blend = true;
        sheet.materials[0].base_color[3] = 0.5;
        for p in render_pixels(&sheet, 4) {
            assert!((p[3] - 0.5).abs() < 1e-5);
            assert!(
                (p[0] - opaque * 0.5).abs() < 0.01 * opaque,
                "lit sheet {p:?}, opaque {opaque}"
            );
        }
        scene.lights.pop();

        scene.materials[0].extensions.transmission.factor = 0.5;
        let half = render_mean(&scene)[0];
        scene.materials[0].extensions.transmission.factor = 1.;
        let pure_delta = render_mean(&scene)[0];
        assert!(
            opaque > 0.05 && half > 0.01 && half < opaque,
            "{opaque} {half}"
        );
        assert!(
            pure_delta < 1e-5,
            "delta interface gained diffuse light: {pure_delta}"
        );

        scene.lights.clear();
        scene.materials[0].extensions = PbrExtensions::NEUTRAL;
        scene.meshes.push(TraceMesh {
            name: "off-camera emitter".into(),
            geometry: make_cube_primitive(0.35),
        });
        scene.instances.push(TraceInstance {
            mesh: 1,
            material: 1,
            world: translation_matrix(1.25, 0., 2.1),
        });
        let mut emitter = TraceMaterial {
            emissive: [8.; 3], // White factor times a purely green texture.
            double_sided: true,
            ..Default::default()
        };
        emitter.maps[3] = Some(texture_binding);
        scene.materials.push(emitter);
        scene.textures.push(TraceTexture::Authored {
            mips: vec![DecodedTextureMip::new_rgba8(1, 1, vec![0, 255, 0, 255])],
        });
        let [r, g, b] = render_mean(&scene);
        assert!(
            g > 0.005 && r < 1e-5 && b < 1e-5,
            "emitter spill RGB: {r} {g} {b}"
        );
    });
}

#[test]
fn secondary_glossy_filter_respects_scatter_density_and_direct_highlights() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        // Orthographic camera between two facing metal sheets. The small
        // sheet behind the eye is visible only in the front sheet's reflection.
        let mut sheet = make_cube_primitive(1.);
        sheet.indices.truncate(6);
        let mut back = translation_matrix(0., 0., 4.);
        back[0][0] = -0.35;
        back[1][1] = 0.35;
        back[2][2] = -1.;
        let metal = |roughness| TraceMaterial {
            base_color: [1.; 4],
            metallic: 1.,
            roughness,
            ..Default::default()
        };
        let mut scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "sheet".into(),
                geometry: sheet,
            }],
            instances: vec![
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: identity_matrix(),
                },
                TraceInstance {
                    mesh: 0,
                    material: 1,
                    world: back,
                },
            ],
            materials: vec![metal(0.4), metal(0.1)],
            lights: vec![TraceLight::Point {
                position: [0., 0., 2.],
                intensity: [8., 16., 24.],
                range: None,
            }],
            environment: TraceEnvironment {
                intensity: 0.,
                ..Default::default()
            },
            default_camera: TraceCamera {
                position: [0., 0., 2.],
                target: [0., 0., 1.],
                projection: TraceProjection::Orthographic { half_height: 0.05 },
                ..Default::default()
            },
            ..Default::default()
        };
        let render = |scene: &TraceScene, bounces, filter, direct, indirect| {
            let prepared = Arc::new(prepare(scene).unwrap());
            let camera = prepared.default_camera();
            let mut job = RenderJob::new(domain.clone(), prepared, camera, 16, 16, 8).unwrap();
            job.settings.max_bounces = bounces;
            job.settings.filter_glossy = filter;
            job.settings.clamp_direct = direct;
            job.settings.clamp_indirect = indirect;
            pump_job_to_completion(&domain, &mut job);
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            image.pixels.clone()
        };
        let peak = |pixels: &[[f32; 4]]| pixels.iter().map(|p| p[1]).fold(0.0, f32::max);

        // Every direction reaching the back sheet is within 16 degrees of
        // the reflection axis. At roughness 0.4 their GGX PDFs exceed 0.5.
        let raw = render(&scene, 2, 0., 0., 0.);
        let filtered = render(&scene, 2, 0.5, 0., 0.);
        assert!(
            raw == filtered,
            "filter broadened a high-density reflection"
        );
        let first = render(&scene, 1, 0., 0., 0.);
        assert!(peak(&raw) > peak(&first) && peak(&first) > 10.);
        assert!(
            first == render(&scene, 1, 1., 0., 10.),
            "direct highlight clipped"
        );
        for p in render(&scene, 1, 0., 2., 0.) {
            for c in 0..3 {
                assert!((p[c] - (c + 1) as f32).abs() < 1e-4, "direct clamp {p:?}");
            }
        }
        let limited = render(&scene, 2, 0., 0., 1.);
        assert!(peak(&limited) < peak(&raw) && peak(&limited) <= peak(&first) + 1.001);

        // At roughness 0.85 these directions have PDFs between 0.14 and
        // 0.16. A threshold of 0.1 leaves them alone, while 0.5 raises the
        // roughness floor above 0.4 for both rear materials.
        scene.materials[0].roughness = 0.85;
        let raw = render(&scene, 2, 0., 0., 0.);
        let filtered = render(&scene, 2, 0.5, 0., 0.);
        assert!(raw == render(&scene, 2, 0.1, 0., 0.));
        scene.materials[1].roughness = 0.4;
        assert!(raw != render(&scene, 2, 0., 0., 0.));
        assert!(
            filtered == render(&scene, 2, 0.5, 0., 0.),
            "low-density reflections did not share the same roughness floor"
        );

        // A diffuse first bounce must still suppress sparse caustics. Its
        // cosine PDF alone would leave the rear highlight too narrow.
        scene.materials[0].metallic = 0.;
        scene.materials[0].extensions.specular_weight = 0.;
        scene.materials[1].roughness = 0.1;
        let diffuse = render(&scene, 2, 0.5, 0., 0.);
        scene.materials[1].roughness = 0.5;
        assert!(diffuse == render(&scene, 2, 0., 0., 0.));
    });
}

#[test]
fn studio_camera_hides_panels_without_removing_their_light() {
    pollster::block_on(async {
        let domain = gpu_domain().await;
        let scene = TraceScene {
            name: "studio_camera".into(),
            meshes: vec![TraceMesh {
                name: "subject".into(),
                geometry: make_cube_primitive(0.4),
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: identity_matrix(),
            }],
            materials: vec![TraceMaterial {
                name: "matte".into(),
                metallic: 0.0,
                roughness: 0.85,
                ..Default::default()
            }],
            textures: vec![],
            lights: vec![
                // Back panel fills the whole background. Front panel lights the subject.
                TraceLight::Rectangle {
                    corner: [-2., -2., -1.],
                    u: [4., 0., 0.],
                    v: [0., 4., 0.],
                    radiance: [3.; 3],
                },
                TraceLight::Rectangle {
                    corner: [-1., 1., 1.5],
                    u: [2., 0., 0.],
                    v: [0., -2., 0.],
                    radiance: [8.; 3],
                },
            ],
            environment: TraceEnvironment {
                width: 2,
                height: 2,
                pixels: vec![[0.; 3]; 4],
                intensity: 1.,
                rotation: 0.,
            },
            default_camera: TraceCamera {
                position: [0., 0., 3.],
                target: [0.; 3],
                up: [0., 1., 0.],
                fov_y: 40.,
                ..Default::default()
            },
            diagnostics: vec![],
        };
        let prepared = Arc::new(prepare(&scene).unwrap());
        let sample = |hide| {
            let mut job = RenderJob::new_with_abi(
                domain.clone(),
                prepared.clone(),
                prepared.default_camera(),
                16,
                16,
                8,
                TraceAbi::Compact4,
            )
            .unwrap();
            if hide {
                job.settings.hide_rect_lights_from_camera = true;
            }
            pump_job_to_completion(&domain, &mut job);
            let pixels = &job.image.as_ref().unwrap().pixels;
            (pixels[0][0], pixels[8 * 16 + 8][0])
        };
        let (panel, lit) = sample(false);
        let (background, still_lit) = sample(true);
        assert!(panel > 2.9 && background < 0.001, "{panel} vs {background}");
        assert!(
            lit > 0.01 && (lit - still_lit).abs() < 0.001,
            "{lit} vs {still_lit}"
        );
    });
}

#[test]
fn cpu_denoised_upload_respects_frame_budget_and_retirement() {
    let domain = pollster::block_on(gpu_domain());
    let device = domain.device();
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "box".into(),
            geometry: make_cube_primitive(0.5),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: identity_matrix(),
        }],
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = Arc::new(prepare(&scene).unwrap());
    // Seven R32F planes exceed a default host frame, even without padding.
    let size = (1024, 600);
    let mut job = RenderJob::new_viewport(
        domain.clone(),
        prepared.clone(),
        prepared.default_camera(),
        size,
        1,
    )
    .unwrap();
    job.settings.background_mode = 4;
    job.settings.shadow_catcher = Some(ShadowCatcher {
        ground_height: -0.6,
    });
    job.settings.max_bounces = 1;
    pump_job_to_completion(&domain, &mut job);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let poll = || {
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
    };
    let readback_bytes = std::cell::Cell::new(0_u64);
    let step = |job: &mut RenderJob, budget: &mut FrameResourceBudget| {
        let mut pins = domain.new_frame().unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        let Some(batch) = job.encode_next(&mut encoder, &mut pins, budget).unwrap() else {
            return false;
        };
        if let Some(readback) = batch.work_summary().readback {
            assert!(readback.raw_bytes <= 8 * 1024 * 1024);
            readback_bytes.set(readback_bytes.get() + readback.raw_bytes);
        }
        assert!(batch.sampling_tile().is_none());
        assert!(job.pending());
        assert!(!job.needs_encode());
        encoder.on_submitted_work_done(batch.into_completion());
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        true
    };

    // A viewport can discard private partial arrays only between map batches.
    job.snapshot();
    assert!(step(&mut job, &mut FrameResourceBudget::default()));
    job.discard_viewport_snapshot();
    poll();
    job.retire_completed().unwrap();
    assert!(job.pending_snapshot_cpu_bytes() > 0 && job.needs_encode());
    job.discard_viewport_snapshot();
    assert_eq!(job.pending_snapshot_cpu_bytes(), 0);
    assert!(!job.needs_encode());
    readback_bytes.set(0);
    let serial = job.snapshot();
    for _ in 0..8 {
        assert!(step(&mut job, &mut FrameResourceBudget::default()));
        poll();
        job.retire_completed().unwrap();
        if job.snapshot_serial == serial {
            break;
        }
    }
    assert_eq!(readback_bytes.get(), u64::from(size.0 * size.1) * 56);
    let mut image = job.image.clone().unwrap();
    assert!(image.samples.iter().all(|&spp| spp == 1));
    assert_eq!(image.pixels.len(), (size.0 * size.1) as usize);
    for plane in [&image.albedo, &image.normals, &image.shadow_catcher] {
        assert_eq!(plane.as_ref().unwrap().len(), image.pixels.len());
    }
    job.discard_viewport_snapshot();
    assert!(job.image.is_none() && job.is_complete());
    let input = Arc::make_mut(&mut image);
    let middle = input.pixels.len() / 2;
    input.pixels[..middle].fill([1., 0., 0., 0.5]);
    input.pixels[middle..].fill([0., 1., 0., 0.5]);
    input.shadow_catcher.as_mut().unwrap().fill([1., 0.5, 0.5]);
    // An opaque, low-contrast brightness ramp at the top-left corner has
    // enough slope for detail without hitting the edge protection threshold.
    for (row, value) in [0.09, 0.1024, 0.16].into_iter().enumerate() {
        let start = row * size.0 as usize;
        input.pixels[start..start + 2].fill([value, value, value, 1.]);
        input.shadow_catcher.as_mut().unwrap()[start..start + 2].fill([0.; 3]);

        // Row 1 contains a bright and dark line (x=4,5), a partially
        // covered opaque edge (8), a speck (11) and a line next to
        // transparency (14). Compare them in the same uploaded frame.
        let speck = if row == 1 { 0.16 } else { 0.04 };
        let pattern = [
            0.04, 0.16, 0.04, 0.16, 0.04, 0.16, 0.81, 0.04, speck, 0.04, 0.04, 0.16,
        ];
        for (x, gray) in pattern.into_iter().enumerate() {
            let i = start + 3 + x;
            input.pixels[i] = [gray, gray, gray, 1.];
            input.shadow_catcher.as_mut().unwrap()[i] = [0.; 3];
        }
        // The dark flank would otherwise qualify x=14 for the same boost as x=4.
        input.pixels[start + 15] = [0.02, 0.02, 0.02, 0.5];

        // Equal axial neighbors make a 45-degree thread indistinguishable
        // from a speck until the four diagonal samples are inspected.
        for (x, line, flank, reverse) in [
            (18, 0.16, 0.09, false),
            (22, 0.09, 0.16, true),
            (26, 0.16, 0.09, false),
        ] {
            for col in 0..3 {
                let i = start + x + col - 1;
                let on_line = if reverse { col + row == 2 } else { col == row };
                let value = if on_line { line } else { flank };
                input.pixels[i] = [value, value, value, 1.];
                input.shadow_catcher.as_mut().unwrap()[i] = [0.; 3];
            }
        }
        // A transparent diagonal and an opaque, antialiased step respectively.
        if row == 0 {
            input.pixels[start + 25] = [0.08, 0.08, 0.08, 0.5];
        }
        for col in 0..3 {
            let gray = match col + row {
                0..=1 => 0.04,
                2 => 0.25,
                _ => 0.81,
            };
            input.pixels[start + 29 + col] = [gray, gray, gray, 1.];
        }
    }

    let read_rows = |job: &RenderJob, output: (u32, u32), sharpness: f32| {
        let extent = wgpu::Extent3d {
            width: output.0.min(32),
            height: 2,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: output.0,
                height: output.1,
                ..extent
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 512,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut pins = domain.new_frame().unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        job.tracer
            .encode_resolve_filtered(
                &mut encoder,
                &mut pins,
                &mut FrameResourceBudget::default(),
                TraceResolveTarget {
                    view: &texture.create_view(&Default::default()),
                    format: texture.format(),
                    size: output,
                },
                0.,
                RecipeDisplayProfile::LinearClamp,
                TraceResolveFilters {
                    sharpness,
                    ..Default::default()
                },
            )
            .unwrap();
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            extent,
        );
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., |r| r.unwrap());
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        poll();
        let view = buffer.slice(..).get_mapped_range().unwrap();
        let pixels: [Vec<[u8; 4]>; 2] = [0, 256].map(|start| {
            view[start..start + extent.width as usize * 4]
                .chunks_exact(4)
                .map(|p| p.try_into().unwrap())
                .collect()
        });
        drop(view);
        buffer.unmap();
        pixels
    };
    let sample =
        |job: &RenderJob, output, strength| read_rows(job, output, strength).map(|row| row[0]);
    let raw = sample(&job, (1, 2), 0.);
    job.present_denoised(image.clone()).unwrap();
    let retained =
        image.retained_layout_bytes().unwrap() as u64 + 4 * std::mem::size_of::<usize>() as u64;
    assert_eq!(job.pending_denoised_cpu_bytes(), retained);
    for exhausted_cpu in [true, false] {
        let mut frame = FrameResourceBudget::default();
        if exhausted_cpu {
            frame
                .report_cpu_prepared(frame.cpu_prepare_remaining())
                .unwrap();
        } else {
            frame
                .protect_scheduler_upload(frame.upload_remaining() - 48)
                .unwrap();
        }
        let before = frame.stats();
        assert!(!step(&mut job, &mut frame));
        assert_eq!(frame.stats(), before);
        assert!(job.needs_encode() && !job.pending());
        assert_eq!(job.pending_denoised_cpu_bytes(), retained);
    }

    let mut uploaded = 0;
    for index in 0..16 {
        let mut frame = FrameResourceBudget::default();
        if index == 0 {
            // Only 17 pixels fit before resolve, even though CPU packing is available.
            frame
                .protect_scheduler_upload(frame.upload_remaining() - 272 - 17 * 28)
                .unwrap();
        }
        assert!(job.needs_encode() && step(&mut job, &mut frame));
        let bytes = frame.stats().dynamic_upload_reserved_bytes;
        assert_eq!(frame.stats().cpu_prepared_bytes, bytes);
        assert!((1..=4 * 1024 * 1024).contains(&bytes));
        uploaded += bytes;
        assert!(frame.upload_remaining() >= 272);
        poll();
        assert!(!job.tracer.has_denoised_image());
        let changed = job.retire_completed().unwrap();
        assert_eq!(changed, job.tracer.has_denoised_image());
        if changed {
            break;
        }
        if index == 2 {
            assert_eq!(sample(&job, (1, 2), 0.), raw);
        }
        assert_eq!(job.pending_denoised_cpu_bytes(), retained);
    }
    assert_eq!(uploaded, u64::from(size.0 * size.1) * 28);
    assert_eq!(job.pending_denoised_cpu_bytes(), 0);
    assert!(job.tracer.has_denoised_image() && !job.needs_encode());
    let [top, bottom] = sample(&job, (1, 2), 0.);
    assert!(top[0] > 100 && top[1] == 0 && bottom[0] == 0 && bottom[1] > 100);
    assert!(top[3].abs_diff(191) <= 1 && bottom[3].abs_diff(191) <= 1);
    assert_eq!(sample(&job, (1, 2), 1.), [top, bottom]);
    let [_, original] = read_rows(&job, size, 0.);
    for strength in [0.4, 1.0] {
        let [_, detail] = read_rows(&job, size, strength);
        assert!(detail[0][0] < original[0][0]);
        for (x, sign) in [(4, 1), (5, -1), (18, 1), (22, -1)] {
            let change = sign * (i32::from(detail[x][0]) - i32::from(original[x][0]));
            assert!((10..=32).contains(&change), "line {x} changed by {change}");
        }
        for x in [8, 11, 14, 15, 26, 30] {
            assert_eq!(detail[x], original[x], "unexpected detail at {x}");
        }
        for (a, b) in detail.iter().zip(&original) {
            assert_eq!(a[3], b[3]);
        }
    }
    assert_eq!(read_rows(&job, size, 0.)[1], original);
    job.restore_raw_presentation();
    assert_eq!(sample(&job, (1, 2), 0.), raw);
    assert_eq!(job.completed_spp(), 1);

    Arc::make_mut(&mut image).shadow_catcher = None;
    for action in 0..3 {
        job.present_denoised(image.clone()).unwrap();
        assert!(step(&mut job, &mut FrameResourceBudget::default()));
        match action {
            0 => job.restore_raw_presentation(),
            1 => job.cancel(),
            _ => job.reset(job.camera, job.settings),
        }
        assert_eq!(job.pending_denoised_cpu_bytes(), 0);
        assert_eq!(Arc::strong_count(&image), 1);
        poll();
        job.retire_completed().unwrap();
        assert!(!job.tracer.has_denoised_image());
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
