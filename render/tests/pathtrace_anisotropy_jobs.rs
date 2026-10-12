#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Actual prepare/RenderJob geometry, author tangent, transform and NEE/MIS.
//! SS is independent f64 GGX; MS consumes the separately qualified energy table.
#[path = "support/anisotropy_reference.rs"]
mod reference;
mod bsdf_energy_data {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}
#[path = "../src/pathtrace/anisotropy_energy.rs"]
mod production_energy;
use cell_3d::{
    asset::{DecodedPrimitive, PbrAnisotropy, PbrExtensions},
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
const SEEDS: [u32; 3] = [11, 37, 101];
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
            "Anisotropy Job ABI={abi:?} adapter={:?} exactStorageLimit={slots}",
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
fn finish(job: &mut RenderJob, client: &GpuWorkClient) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "Anisotropy Job watchdog");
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

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    tangent: Option<[f32; 4]>,
    scale: [f64; 3],
    rotation: f32,
}
fn cases() -> Vec<Case> {
    let x = Some([1., 0., 0., 1.]);
    vec![
        Case {
            name: "identity0",
            tangent: x,
            scale: [1.; 3],
            rotation: 0.,
        },
        Case {
            name: "identity45",
            tangent: x,
            scale: [1.; 3],
            rotation: std::f32::consts::FRAC_PI_4,
        },
        Case {
            name: "identity90",
            tangent: x,
            scale: [1.; 3],
            rotation: std::f32::consts::FRAC_PI_2,
        },
        Case {
            name: "authored_y",
            tangent: Some([0., 1., 0., 1.]),
            scale: [1.; 3],
            rotation: 0.,
        },
        Case {
            name: "negative_handedness",
            tangent: Some([1., 0., 0., -1.]),
            scale: [1.; 3],
            rotation: std::f32::consts::FRAC_PI_4,
        },
        Case {
            name: "mirrored_x",
            tangent: x,
            scale: [-1., 1., 1.],
            rotation: std::f32::consts::FRAC_PI_4,
        },
        Case {
            name: "nonuniform",
            tangent: Some([
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
                0.,
                1.,
            ]),
            scale: [2., 0.5, 1.],
            rotation: 0.3,
        },
        Case {
            name: "fallback_local_x",
            tangent: None,
            scale: [1.; 3],
            rotation: 0.,
        },
    ]
}
fn scene(case: Case, emitter: bool, furnace: bool) -> TraceScene {
    let mut s = TraceScene {
        meshes: vec![TraceMesh {
            name: "authored tangent receiver".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: Some(vec![[0., 0., 1.]; 4]),
                tangents: case.tangent.map(|t| vec![t; 4]),
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: [
                [case.scale[0], 0., 0., 0.],
                [0., case.scale[1], 0., 0.],
                [0., 0., case.scale[2], 0.],
                [0., 0., 0., 1.],
            ],
        }],
        materials: vec![TraceMaterial {
            base_color: [1.; 4],
            metallic: 1.,
            roughness: 0.35,
            double_sided: true,
            extensions: PbrExtensions {
                anisotropy: PbrAnisotropy {
                    strength: 0.75,
                    rotation: f64::from(case.rotation),
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        default_camera: TraceCamera {
            position: [0., 0., 0.5],
            target: [0.; 3],
            projection: TraceProjection::Orthographic {
                half_height: 0.0001,
            },
            ..Default::default()
        },
        environment: TraceEnvironment {
            pixels: vec![if furnace { [1.; 3] } else { [0.; 3] }],
            ..Default::default()
        },
        ..Default::default()
    };
    if !furnace {
        if emitter {
            s.meshes.push(TraceMesh {
                name: "non-symmetric emissive rectangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![
                        [0.3, -0.4, 1.],
                        [0.3, 0.6, 1.],
                        [1.5, 0.6, 1.],
                        [1.5, -0.4, 1.],
                    ],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    normals: Some(vec![[0., 0., -1.]; 4]),
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            });
            s.materials.push(TraceMaterial {
                base_color: [0., 0., 0., 1.],
                metallic: 1.,
                roughness: 0.,
                emissive: [1.; 3],
                ..Default::default()
            });
            s.instances.push(TraceInstance {
                mesh: 1,
                material: 1,
                world: IDENTITY,
            });
        } else {
            s.lights.push(TraceLight::Rectangle {
                corner: [0.3, -0.4, 1.],
                u: [0., 1., 0.],
                v: [1.2, 0., 0.],
                radiance: [1.; 3],
            });
        }
    }
    s
}
fn local(case: Case, v: [f64; 3]) -> [f64; 3] {
    let t = case.tangent.unwrap_or([1., 0., 0., 1.]);
    let t = reference::unit([
        f64::from(t[0]) * case.scale[0],
        f64::from(t[1]) * case.scale[1],
        0.,
    ]);
    let sign = f64::from(case.tangent.unwrap_or([1., 0., 0., 1.])[3])
        * case.scale.iter().product::<f64>().signum();
    let b = [-t[1] * sign, t[0] * sign, 0.];
    let theta = f64::from(case.rotation);
    let (c, s) = (theta.cos(), theta.sin());
    let rt = std::array::from_fn(|i| t[i] * c + b[i] * s);
    let rb = std::array::from_fn(|i| b[i] * c - t[i] * s);
    [reference::dot(v, rt), reference::dot(v, rb), v[2]]
}
fn target(case: Case, table: &[[f32; 4]], n: usize) -> f64 {
    let wo = local(case, [0., 0., 1.]);
    let eo = reference::tabulated_energy(table, wo);
    let axes = reference::Axes::new(0.35f32 as f64, 0.75);
    let nodes = reference::gauss(n);
    let mut sum = 0.;
    for &(x, wx) in &nodes {
        for &(y, wy) in &nodes {
            let (x, y) = (0.3 + 1.2 * x, -0.4 + y);
            let r2 = x * x + y * y + 1.;
            let wi = local(case, reference::unit([x, y, 1.]));
            let ei = reference::tabulated_energy(table, wi);
            let ss = reference::single_scatter(wo, wi, axes, 1.);
            let ms = (1. - eo[0]) * (1. - ei[0]) / (reference::PI * (1. - eo[2]));
            sum += 1.2 * wx * wy * (ss + ms) / (r2 * r2);
        }
    }
    sum
}
fn save(root: &std::path::Path, name: &str, image: &TraceImage) {
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flatten()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    std::fs::write(root.join(format!("{name}.f32le")), bytes).unwrap();
}
#[test]
fn area_reference_converges_and_distinguishes_authored_frames() {
    let table = production_energy::build(0.35, 0.75, &|| false).unwrap();
    let targets: Vec<_> = cases()
        .iter()
        .map(|c| {
            let a = target(*c, &table, 96);
            let b = target(*c, &table, 192);
            assert!((a - b).abs() < 0.00001, "{} {a} {b}", c.name);
            eprintln!("ANISO_TARGET {} {b:.12}", c.name);
            b
        })
        .collect();
    assert!((targets[0] - targets[2]).abs() > 0.03);
    assert!((targets[2] - targets[3]).abs() < 1e-7);
    assert!((targets[4] - targets[5]).abs() < 1e-7);
    assert_eq!(targets[0], targets[7]);
}
#[test]
#[ignore = "requires actual GPU; run only in allocated queue slot"]
fn anisotropy_actual_jobs_frames_area_nee_mis_and_two_abis() {
    let root = std::path::PathBuf::from(
        std::env::var("CELL_ANISOTROPY_JOB_OUTPUT").expect("explicit generated output directory"),
    );
    std::fs::create_dir_all(&root).unwrap();
    let table = production_energy::build(0.35, 0.75, &|| false).unwrap();
    let mut report = String::from("abi,case,emitter,depth,expected,mean,sem,seed_values\n");
    let mut hashes = std::collections::BTreeMap::new();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let d = domain(abi);
        for case in cases() {
            for emitter in [false, true] {
                let prepared = Arc::new(prepare::prepare(&scene(case, emitter, false)).unwrap());
                let expected = target(case, &table, 192);
                for depth in [1, 2] {
                    if depth == 1 && case.name != "identity45" {
                        continue;
                    }
                    let mut values = vec![];
                    for seed in SEEDS {
                        let im = render(&d, &prepared, abi, seed, depth);
                        values.push(mean(&im, 0));
                        let name = format!("{abi:?}-{}-{emitter}-{depth}-{seed}", case.name);
                        save(&root, &name, &im);
                        let hash = Sha256::digest(
                            im.pixels
                                .iter()
                                .flatten()
                                .flat_map(|x| x.to_le_bytes())
                                .collect::<Vec<u8>>(),
                        );
                        let key = format!("{}-{emitter}-{depth}-{seed}", case.name);
                        if abi == TraceAbi::Compact4 {
                            hashes.insert(key, hash);
                        } else {
                            assert_eq!(hashes[&key], hash, "two ABI actual raw image {name}");
                        }
                    }
                    let avg = values.iter().sum::<f64>() / values.len() as f64;
                    let sem = (values.iter().map(|v| (v - avg).powi(2)).sum::<f64>()
                        / ((values.len() - 1) * values.len()) as f64)
                        .sqrt();
                    eprintln!(
                        "ANISO_JOB {abi:?} {} emitter={emitter} depth={depth} target={expected:.9} mean={avg:.9} sem={sem:.9}",
                        case.name
                    );
                    assert!(sem < 0.003);
                    assert!((avg - expected).abs() < 0.003 + 6. * sem);
                    report.push_str(&format!(
                        "{abi:?},{},{emitter},{depth},{expected},{avg},{sem},{values:?}\n",
                        case.name
                    ));
                }
            }
        }
        let prepared = Arc::new(prepare::prepare(&scene(cases()[6], false, true)).unwrap());
        for seed in SEEDS {
            let im = render(&d, &prepared, abi, seed, 2);
            let value = mean(&im, 0);
            assert!((value - 1.).abs() < 0.025);
            save(&root, &format!("{abi:?}-furnace-{seed}"), &im);
        }
    }
    std::fs::write(root.join("summary.csv"), report).unwrap();
}
