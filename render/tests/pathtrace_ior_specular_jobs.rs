#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Actual Job coverage of the extension BSDF and NEE/MIS. Targets are analytic
//! Lambert limits or f64 area quadrature; no image serves as a truth renderer.
#[path = "support/ior_specular_numerics.rs"]
mod reference;
mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}
use cell_3d::{
    asset::{DecodedPrimitive, PbrExtensions},
    render_recipe::RecipeSampling,
};
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::{TraceImage, TraceSettings},
    },
};
use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
const SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];
fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let slots = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        assert!(adapter.limits().max_storage_buffers_per_shader_stage >= slots);
        eprintln!(
            "IOR Job ABI={abi:?} adapter={:?} exactStorageLimit={slots}",
            adapter.get_info()
        );
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits {
                    max_storage_buffers_per_shader_stage: slots,
                    ..Default::default()
                },
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    })
}
fn geometry(positions: Vec<[f32; 3]>, normal: [f32; 3]) -> DecodedPrimitive {
    let normals = Some(vec![normal; positions.len()]);
    DecodedPrimitive {
        positions,
        indices: vec![0, 1, 2, 0, 2, 3],
        normals,
        tangents: None,
        texcoords: vec![],
        colors: None,
        joints: None,
        weights: None,
    }
}
fn scene(material: TraceMaterial, emitter: bool, env: [f32; 3]) -> TraceScene {
    let mut scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "actual BSDF receiver".into(),
            geometry: geometry(
                vec![[-2., 0., -2.], [-2., 0., 2.], [2., 0., 2.], [2., 0., -2.]],
                [0., 1., 0.],
            ),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![material],
        default_camera: TraceCamera {
            position: [0., 0.5, 0.],
            target: [0.; 3],
            up: [0., 0., -1.],
            projection: TraceProjection::Orthographic {
                half_height: 0.0001,
            },
            ..Default::default()
        },
        environment: TraceEnvironment {
            width: 1,
            height: 1,
            pixels: vec![env],
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    };
    if emitter {
        scene.meshes.push(TraceMesh {
            name: "actual emissive rectangle behind primary camera".into(),
            geometry: geometry(
                vec![[-1., 1., -1.], [1., 1., -1.], [1., 1., 1.], [-1., 1., 1.]],
                [0., -1., 0.],
            ),
        });
        scene.materials.push(TraceMaterial {
            base_color: [0., 0., 0., 1.],
            metallic: 1.,
            roughness: 0.,
            emissive: [1.; 3],
            ..Default::default()
        });
        scene.instances.push(TraceInstance {
            mesh: 1,
            material: 1,
            world: IDENTITY,
        });
    } else if env == [0.; 3] {
        scene.lights.push(TraceLight::Rectangle {
            corner: [-1., 1., -1.],
            u: [2., 0., 0.],
            v: [0., 0., 2.],
            radiance: [1.; 3],
        });
    }
    scene
}
fn finish(job: &mut RenderJob, client: &GpuWorkClient) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "IOR Job watchdog");
        job.domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if !job.needs_encode() {
            client.withdraw();
        } else if job.domain.has_submission_capacity() {
            if let Some(permit) = client.try_acquire() {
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
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == job.target_spp));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert!(image.pixels.iter().all(|p| p[..3].iter().all(|v| *v >= 0.)));
    image
}
fn render(
    domain: &Arc<DeviceResources>,
    prepared: &Arc<PreparedScene>,
    abi: TraceAbi,
    seed: u32,
    depth: u32,
) -> Arc<TraceImage> {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        prepared.clone(),
        prepared.default_camera(),
        16,
        16,
        256,
        abi,
    )
    .unwrap();
    assert_eq!(job.actual_abi(), abi);
    job.presentation_enabled = false;
    job.tile_pixels = 256;
    job.settings = TraceSettings {
        seed,
        sampling: RecipeSampling::CounterHash,
        max_bounces: depth,
        diffuse_bounces: depth,
        glossy_bounces: depth,
        roulette_start: 32,
        background_mode: 4,
        ..Default::default()
    };
    let client = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let image = finish(&mut job, &client);
    image
}
fn mean(image: &TraceImage, ch: usize) -> f64 {
    image.pixels.iter().map(|p| f64::from(p[ch])).sum::<f64>() / image.pixels.len() as f64
}
fn check(label: &str, images: &[Arc<TraceImage>], expected: [f64; 3], deterministic: f64) {
    for ch in 0..3 {
        let values: Vec<_> = images.iter().map(|i| mean(i, ch)).collect();
        let (avg, sem) = reference::mean_sem(&values);
        eprintln!(
            "IOR real Job {label} ch{ch}: target={} mean={avg} SEM={sem} deterministic={deterministic} seeds={values:?}",
            expected[ch]
        );
        assert!(
            sem < 0.002,
            "existing radiometry SEM cap {label} ch{ch}: {sem}"
        );
        assert!(
            (avg - expected[ch]).abs() <= deterministic + 6. * sem,
            "{label} {ch}: {avg} vs {}",
            expected[ch]
        );
    }
}
fn rectangle_irradiance() -> f64 {
    let d = 2f64.sqrt();
    4. / d * (1. / d).atan()
}
fn area_target(material: &TraceMaterial, n: usize) -> [f64; 3] {
    area_point(material, n, 0., 0.)
}
fn area_point(material: &TraceMaterial, n: usize, px: f64, pz: f64) -> [f64; 3] {
    let (d0, d90) = reference::endpoints(
        material.extensions.ior,
        material.extensions.specular_weight,
        material.extensions.specular_color,
    );
    let m = reference::Material {
        base: [
            material.base_color[0],
            material.base_color[1],
            material.base_color[2],
        ]
        .map(f64::from),
        metal: material.metallic as f64,
        rough: material.roughness as f64,
        d0: d0.map(|x| f64::from(x as f32)),
        d90: d90 as f32 as f64,
    };
    let table = &coefficients::ENERGY_TABLE;
    let state = reference::prepare(m, 1., table, true, true);
    let mut result = [0.; 3];
    let nodes = reference::gauss(n);
    for &(x, wx) in &nodes {
        for &(z, wz) in &nodes {
            let x = 2. * x - 1. - px;
            let z = 2. * z - 1. - pz;
            let r2 = x * x + z * z + 1.;
            let wi = reference::unit([x, z, 1.]);
            let f = reference::terms(m, state, [0., 0., 1.], wi, table, true, true).total();
            for ch in 0..3 {
                result[ch] += 4. * wx * wz * f[ch] / (r2 * r2);
            }
        }
    }
    result
}
fn footprint_target(material: &TraceMaterial, area_steps: usize, pixel_steps: usize) -> [f64; 3] {
    let mut result = [0.; 3];
    let nodes = reference::gauss(pixel_steps);
    for &(x, wx) in &nodes {
        for &(z, wz) in &nodes {
            let sample = area_point(
                material,
                area_steps,
                (2. * x - 1.) * 0.0001,
                (2. * z - 1.) * 0.0001,
            );
            for ch in 0..3 {
                result[ch] += wx * wz * sample[ch];
            }
        }
    }
    result
}

fn tilted_near_mirror_scene(material: TraceMaterial) -> TraceScene {
    let mut input = scene(material, true, [0.; 3]);
    let normal = [
        15f64.to_radians().sin() as f32,
        15f64.to_radians().cos() as f32,
        0.,
    ];
    input.meshes[0].geometry.normals = Some(vec![normal; 4]);
    input.default_camera.position = [(0.5 * 7.5f64.to_radians().tan()) as f32, 0.5, 0.];
    input
}
/// Independently integrate SS by projected NDF, so an alpha=.001024 peak
/// cannot vanish between uniformly spaced light-area nodes. The remaining
/// smooth MS/D terms use area quadrature. ns/ng clipping stays unconditional.
fn tilted_near_mirror_target(
    material: &TraceMaterial,
    polar: usize,
    azimuth: usize,
    area_steps: usize,
) -> [f64; 3] {
    let input = tilted_near_mirror_scene(material.clone());
    let normal = input.meshes[0].geometry.normals.as_ref().unwrap()[0];
    let tilt = f64::from(normal[0]).atan2(f64::from(normal[1]));
    let view = f64::from(input.default_camera.position[0])
        .atan2(f64::from(input.default_camera.position[1]));
    let (c, s) = (tilt.cos(), tilt.sin());
    let wo = [(view - tilt).sin(), 0., (view - tilt).cos()];
    let (d0, d90) = reference::endpoints(
        material.extensions.ior,
        material.extensions.specular_weight,
        material.extensions.specular_color,
    );
    let m = reference::Material {
        base: [
            material.base_color[0],
            material.base_color[1],
            material.base_color[2],
        ]
        .map(f64::from),
        metal: material.metallic as f64,
        rough: material.roughness as f64,
        d0: d0.map(|v| v as f32 as f64),
        d90: d90 as f32 as f64,
    };
    let table = &coefficients::ENERGY_TABLE;
    let state = reference::prepare(m, wo[2], table, true, true);
    let alpha = (m.rough * m.rough).max(0.001);
    let gv = reference::g1(wo[2], alpha);
    let mut result = [0.; 3];
    let phi: Vec<_> = (0..azimuth)
        .map(|j| {
            let p = 2. * reference::PI * (j as f64 + 0.5) / azimuth as f64;
            (p.cos(), p.sin())
        })
        .collect();
    for (q, w) in reference::gauss(polar) {
        let hz = ((1. - q) / (1. + (alpha * alpha - 1.) * q)).sqrt();
        let xy = (1. - hz * hz).sqrt();
        for &(cp, sp) in &phi {
            let h = [xy * cp, xy * sp, hz];
            let voh = reference::dot(wo, h);
            if voh <= 0. {
                continue;
            }
            let wi: reference::V3 = std::array::from_fn(|ch| 2. * voh * h[ch] - wo[ch]);
            let world = [c * wi[0] + s * wi[2], wi[1], -s * wi[0] + c * wi[2]];
            if wi[2] <= 0.
                || world[2] <= 0.
                || (world[0] / world[2]).abs() > 1.
                || (world[1] / world[2]).abs() > 1.
            {
                continue;
            }
            let g = gv * reference::g1(wi[2], alpha) * voh / (wo[2] * hz) * w / azimuth as f64;
            for ch in 0..3 {
                result[ch] += reference::schlick(state.f0[ch], state.f90, voh) * g;
            }
        }
    }
    let nodes = reference::gauss(area_steps);
    for &(x, wx) in &nodes {
        for &(z, wz) in &nodes {
            let x = 2. * x - 1.;
            let z = 2. * z - 1.;
            let r2 = x * x + z * z + 1.;
            let world = reference::unit([x, z, 1.]);
            let wi = [
                c * world[0] - s * world[2],
                world[1],
                s * world[0] + c * world[2],
            ];
            let f = reference::terms(m, state, wo, wi, table, true, true);
            let geometry = wi[2] * world[2] / r2;
            for ch in 0..3 {
                result[ch] += 4. * wx * wz * (f.multiple[ch] + f.diffuse[ch]) * geometry;
            }
        }
    }
    result
}

#[test]
fn independent_area_quadrature_agrees_with_closed_lambert_limit() {
    let material = TraceMaterial {
        base_color: [0.4, 0.6, 0.8, 1.],
        extensions: PbrExtensions {
            specular_weight: 0.,
            ..Default::default()
        },
        ..Default::default()
    };
    let actual = area_target(&material, 64);
    let expected = material.base_color[..3]
        .iter()
        .map(|v| f64::from(*v) * rectangle_irradiance() / reference::PI)
        .collect::<Vec<_>>();
    for ch in 0..3 {
        assert!(
            (actual[ch] - expected[ch]).abs() < 1e-12,
            "{actual:?} {expected:?}"
        );
    }
}

#[test]
fn independent_tilted_near_mirror_ndf_target_resolves_concentrated_single_scattering() {
    let material = TraceMaterial {
        base_color: [0.8, 0.3, 0.05, 1.],
        metallic: 0.5,
        roughness: 0.032,
        extensions: PbrExtensions {
            ior: 2.5,
            specular_weight: 0.25,
            specular_color: [0.2, 1., 4.],
            ..Default::default()
        },
        ..Default::default()
    };
    let coarse = tilted_near_mirror_target(&material, 512, 2048, 64);
    let fine = tilted_near_mirror_target(&material, 1024, 4096, 128);
    let error = (0..3)
        .map(|ch| (fine[ch] - coarse[ch]).abs())
        .fold(0., f64::max);
    assert!(
        error < 0.0001,
        "near-mirror quadrature not qualified: {coarse:?} {fine:?} error={error}"
    );
    assert!(fine.iter().all(|v| v.is_finite() && *v >= 0. && *v <= 1.));
    eprintln!(
        "independent near-mirror rectangle NDF+MS/D area: coarse={coarse:?} fine={fine:?} convergence={error}; no rendered image is the target"
    );
}

#[test]
#[ignore = "actual BSDF NEE/MIS and mirror Job radiometry, serialize GPU"]
fn extension_actual_jobs_match_independent_lambert_rough_direct_and_delta_on_both_abis() {
    let diffuse = TraceMaterial {
        base_color: [0.4, 0.6, 0.8, 1.],
        metallic: 0.,
        roughness: 0.3,
        extensions: PbrExtensions {
            specular_weight: 0.,
            ..Default::default()
        },
        ..Default::default()
    };
    let rough = TraceMaterial {
        base_color: [0.8, 0.3, 0.05, 1.],
        metallic: 0.5,
        roughness: 0.6,
        extensions: PbrExtensions {
            ior: 2.5,
            specular_weight: 0.25,
            specular_color: [0.2, 1., 4.],
            ..Default::default()
        },
        ..Default::default()
    };
    let mirror = TraceMaterial {
        base_color: [1.; 4],
        metallic: 1.,
        roughness: 0.,
        extensions: PbrExtensions {
            ior: 0.,
            specular_weight: 0.25,
            specular_color: [100., 1., 0.],
            ..Default::default()
        },
        ..Default::default()
    };
    let mut first: Option<Vec<Arc<TraceImage>>> = None;
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scope = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut all = Vec::new();
        let source = render::pathtrace::shader_sources_for_abi(abi)[0].1;
        eprintln!(
            "COMPILED_JOB_SHADER ABI={abi:?} sha256={:x}",
            Sha256::digest(source.as_bytes())
        );
        reference::artifact(&format!("jobs/{abi:?}/shader.wgsl"), source.as_bytes());
        for (material, emitter, depth, label) in [
            (&diffuse, false, 1, "Lambert rectangle NEE only"),
            (&diffuse, true, 1, "Lambert emissive NEE only"),
            (&rough, true, 1, "nonneutral rough emissive NEE only"),
            (
                &rough,
                true,
                2,
                "nonneutral rough emissive two-technique MIS",
            ),
        ] {
            let prepared =
                Arc::new(prepare::prepare(&scene(material.clone(), emitter, [0.; 3])).unwrap());
            let images: Vec<_> = SEEDS
                .into_iter()
                .map(|seed| render(&domain, &prepared, abi, seed, depth))
                .collect();
            let expected = footprint_target(material, 128, 8);
            let coarse = footprint_target(material, 64, 4);
            let error = (0..3)
                .map(|ch| (expected[ch] - coarse[ch]).abs())
                .fold(0., f64::max);
            assert!(error < 1e-7, "area oracle not qualified: {error}");
            // Integrate the entire orthographic pixel jitter footprint, not
            // only its center. The remaining fixed budget covers f32 and the
            // production offset-ray approximation, not an oracle image.
            check(label, &images, expected, 2e-4 + 2. * error);
            all.extend(images);
        }
        let near = TraceMaterial {
            roughness: 0.032,
            ..rough.clone()
        };
        let prepared = Arc::new(prepare::prepare(&tilted_near_mirror_scene(near.clone())).unwrap());
        let images: Vec<_> = SEEDS
            .into_iter()
            .map(|seed| render(&domain, &prepared, abi, seed, 2))
            .collect();
        let expected = tilted_near_mirror_target(&near, 1024, 4096, 128);
        let coarse = tilted_near_mirror_target(&near, 512, 2048, 64);
        let convergence = (0..3)
            .map(|ch| (expected[ch] - coarse[ch]).abs())
            .fold(0., f64::max);
        assert!(
            convergence < 0.0001,
            "near-mirror projected-NDF oracle unresolved {convergence}"
        );
        // Tiny footprint and existing origin offset remain explicit approximations;
        // the independent concentrated SS quadrature resolves the mirror region.
        check(
            "tilt15 view7.5 rho.032 near-mirror actual MIS",
            &images,
            expected,
            0.0002 + 2. * convergence,
        );
        all.extend(images);
        let env = [0.7, 3., 10.];
        let prepared = Arc::new(prepare::prepare(&scene(mirror.clone(), false, env)).unwrap());
        let images: Vec<_> = SEEDS
            .into_iter()
            .map(|seed| render(&domain, &prepared, abi, seed, 2))
            .collect();
        check(
            "delta-only reflected HDR (NEE continuous f is zero)",
            &images,
            env.map(f64::from),
            0.0005,
        );
        all.extend(images);
        assert!(pollster::block_on(scope.pop()).is_none());
        for (index, image) in all.iter().enumerate() {
            reference::artifact(
                &format!("jobs/{abi:?}/{index:02}/raw.f32le"),
                bytemuck::cast_slice(&image.pixels),
            );
            reference::artifact(
                &format!("jobs/{abi:?}/{index:02}/samples.u32le"),
                bytemuck::cast_slice(&image.samples),
            );
            reference::artifact(
                &format!("jobs/{abi:?}/{index:02}/albedo.f32le"),
                bytemuck::cast_slice(image.albedo.as_ref().expect("completed Job albedo guide")),
            );
            reference::artifact(
                &format!("jobs/{abi:?}/{index:02}/normals.f32le"),
                bytemuck::cast_slice(image.normals.as_ref().expect("completed Job normal guide")),
            );
        }
        if let Some(first) = &first {
            for (a, b) in first.iter().zip(&all) {
                assert_eq!(a.pixels, b.pixels);
                assert_eq!(a.samples, b.samples);
                assert_eq!(a.albedo, b.albedo);
                assert_eq!(a.normals, b.normals);
            }
        } else {
            first = Some(all);
        }
    }
}

/// A uniform change of length units preserves area-light solid angle and
/// Lambert radiance. This specifically covers the reference viewer's apparent
/// model unit normalization; the target remains the independent area integral.
#[test]
#[ignore = "requires actual GPU: 3 uniform scales, 2 ABIs, 8 fixed seeds"]
fn uniform_world_scale_preserves_real_lambert_radiance_on_both_abis() {
    let diffuse = TraceMaterial {
        base_color: [0.4, 0.6, 0.8, 1.],
        metallic: 0.,
        roughness: 0.3,
        extensions: PbrExtensions {
            specular_weight: 0.,
            ..Default::default()
        },
        ..Default::default()
    };
    let expected = footprint_target(&diffuse, 128, 8);
    let coarse = footprint_target(&diffuse, 64, 4);
    let error = (0..3)
        .map(|ch| (expected[ch] - coarse[ch]).abs())
        .fold(0., f64::max);
    assert!(error < 1e-7, "area oracle not qualified: {error}");
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scope = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        for scale in [0.01f32, 1., 100.] {
            let mut input = scene(diffuse.clone(), true, [0.; 3]);
            for mesh in &mut input.meshes {
                for position in &mut mesh.geometry.positions {
                    for coordinate in position {
                        *coordinate *= scale;
                    }
                }
            }
            for coordinate in &mut input.default_camera.position {
                *coordinate *= scale;
            }
            for coordinate in &mut input.default_camera.target {
                *coordinate *= scale;
            }
            input.default_camera.near *= scale;
            input.default_camera.far = input.default_camera.far.map(|v| v * scale);
            match &mut input.default_camera.projection {
                TraceProjection::Orthographic { half_height } => *half_height *= scale,
                _ => panic!("uniform-scale fixture must stay orthographic"),
            }
            let prepared = Arc::new(prepare::prepare(&input).unwrap());
            let images: Vec<_> = SEEDS
                .into_iter()
                .map(|seed| render(&domain, &prepared, abi, seed, 1))
                .collect();
            let label = format!("uniform-scale emissive Lambert {abi:?} scale={scale}");
            // Retain the established deterministic and SEM acceptance bounds.
            check(&label, &images, expected, 2e-4 + 2. * error);
        }
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}
