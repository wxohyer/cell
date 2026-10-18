//! Manual actual-device reproduction of tiny local geometry at normal world scale.
//! Explicit execution returns 1 for a captured equivalence defect, 101 for a
//! harness/adapter failure, and 0 when the scale-expression regression passes.
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
mod gpu_repro {
    use cell_3d::asset::{
        DecodedPrimitive, PbrExtensions, PbrTransmission, PbrTransmissionProfile,
    };
    use render::{
        core::{
            device_profile::{self, GpuRequirements},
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
    use std::{
        fmt::Write as _,
        path::Path,
        sync::Arc,
        time::{Duration, Instant},
    };

    const EDGE: u32 = 64;
    const SPP: u32 = 8;
    const SEED: u32 = 137;

    fn domain(slots: u32) -> (Arc<DeviceResources>, String) {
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
                .expect("scaled-geometry regression requires a real compute adapter");
            let adapter_description = format!("{:?}", adapter.get_info());
            let mut profile = device_profile::for_adapter(
                &adapter,
                GpuRequirements {
                    required_compute_storage_buffers: slots,
                    preferred_compute_storage_buffers: slots,
                },
            )
            .expect("adapter supports requested storage-buffer ABI");
            profile.limits.max_storage_buffers_per_shader_stage = slots;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("scaled geometry exact ABI"),
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .expect("create exact ABI device");
            assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
            (
                DeviceResources::new(instance, device, queue, Default::default()),
                adapter_description,
            )
        })
    }

    fn scene(local_scale: f32) -> Arc<PreparedScene> {
        let mut world = IDENTITY;
        // Reciprocal in f64 preserves the original finite f32 source coordinates.
        // The binary case is exactly equivalent; decimal 1e-15 is equivalent within
        // the f32 instance upload precision and is the originally reported case.
        for (axis, column) in world.iter_mut().enumerate().take(3) {
            column[axis] = 1. / f64::from(local_scale);
        }
        let mut input = TraceScene {
            name: format!("opaque local scale {local_scale:e}"),
            meshes: vec![TraceMesh {
                name: "one finite nonzero triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![
                        [-local_scale, -local_scale, 0.],
                        [local_scale, -local_scale, 0.],
                        [0., local_scale, 0.],
                    ],
                    normals: Some(vec![[0., 0., 1.]; 3]),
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
                world,
            }],
            materials: vec![TraceMaterial {
                base_color: [0.7, 0.4, 0.2, 1.],
                emissive: [0.8, 0.25, 0.1],
                roughness: 1.,
                ..Default::default()
            }],
            environment: TraceEnvironment {
                pixels: vec![[0.; 3]],
                ..Default::default()
            },
            default_camera: TraceCamera {
                position: [0., 0., 3.],
                target: [0.; 3],
                projection: TraceProjection::Orthographic { half_height: 1.25 },
                ..Default::default()
            },
            ..Default::default()
        };
        let closed = std::env::var_os("CELL_PATHTRACE_SCALE_CLOSED").is_some();
        if closed {
            // A qualified, offscreen closed shell activates the scene-wide solid
            // traversal, including for this visible ordinary tiny triangle.
            let mut cube = input.meshes[0].geometry.clone();
            cube.positions = vec![
                [-1., -1., -1.],
                [1., -1., -1.],
                [1., 1., -1.],
                [-1., 1., -1.],
                [-1., -1., 1.],
                [1., -1., 1.],
                [1., 1., 1.],
                [-1., 1., 1.],
            ];
            cube.normals = None;
            cube.indices = vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0,
                5, 4, 3, 7, 6, 3, 6, 2,
            ];
            input.meshes.push(TraceMesh {
                name: "qualified offscreen closed shell".into(),
                geometry: cube,
            });
            let mut world = IDENTITY;
            world[3][0] = 10.;
            input.instances.push(TraceInstance {
                mesh: 1,
                material: 1,
                world,
            });
            input.materials.push(TraceMaterial {
                base_color: [1.; 4],
                roughness: 0.,
                double_sided: true,
                extensions: PbrExtensions {
                    transmission: PbrTransmission {
                        profile: PbrTransmissionProfile::Solid,
                        factor: 1.,
                    },
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        let glass = std::env::var_os("CELL_PATHTRACE_SCALE_GLASS").is_some();
        if glass {
            assert!(
                closed,
                "glass regression also requires CELL_PATHTRACE_SCALE_CLOSED"
            );
            input.meshes[1]
                .geometry
                .positions
                .iter_mut()
                .for_each(|p| p.iter_mut().for_each(|v| *v *= local_scale));
            input.meshes.remove(0);
            input.materials.remove(0);
            input.instances = vec![TraceInstance {
                mesh: 0,
                material: 0,
                world,
            }];
            input.environment.pixels = vec![[1.; 3]];
            input.default_camera.projection = TraceProjection::Orthographic { half_height: 0.125 };
        }
        let prepared = prepare::prepare(&input)
            .unwrap_or_else(|error| panic!("scale {local_scale:e} preparation failed: {error}"));
        assert_eq!(
            prepared.triangle_count(),
            if glass {
                12
            } else if closed {
                13
            } else {
                1
            },
            "must retain finite triangles"
        );
        assert_eq!(
            prepared.instance_count(),
            if closed && !glass { 2 } else { 1 }
        );
        assert_eq!(prepared.blas_count(), if closed && !glass { 2 } else { 1 });
        Arc::new(prepared)
    }

    fn tick(job: &mut RenderJob, admission: &GpuWorkClient) {
        job.domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if !job.needs_encode() {
            admission.withdraw();
            return;
        }
        if !job.domain.has_submission_capacity() {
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
        let Some(batch) = job
            .encode_next(&mut encoder, &mut pins, &mut budget)
            .unwrap()
        else {
            return;
        };
        job.domain.submit_tracked(encoder.finish(), pins).unwrap();
        let complete = batch.into_completion();
        job.domain.queue().on_submitted_work_done(move || {
            complete();
            drop(permit);
        });
    }

    fn render(
        domain: &Arc<DeviceResources>,
        admission: &GpuWorkClient,
        prepared: &Arc<PreparedScene>,
        abi: TraceAbi,
        debug_mode: u32,
    ) -> Arc<TraceImage> {
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let candidate = RenderJob::new_with_abi(
            domain.clone(),
            prepared.clone(),
            prepared.default_camera(),
            EDGE,
            EDGE,
            SPP,
            abi,
        );
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        assert!(
            pollster::block_on(validation.pop()).is_none(),
            "pipeline validation"
        );
        let mut job = candidate.unwrap();
        assert_eq!(job.actual_abi(), abi);
        job.tile_pixels = 257;
        let glass = std::env::var_os("CELL_PATHTRACE_SCALE_GLASS").is_some();
        let depth = if glass { 16 } else { 1 };
        job.settings = TraceSettings {
            seed: SEED,
            max_bounces: depth,
            diffuse_bounces: depth,
            glossy_bounces: depth,
            roulette_start: depth + 1,
            debug_mode,
            background_mode: 4,
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !job.is_complete() {
            assert!(
                Instant::now() < deadline,
                "GPU timeout: {abi:?} debug={debug_mode} spp={} pending={} upload={:?}",
                job.completed_spp(),
                job.pending(),
                job.tracer.preparation_progress()
            );
            tick(&mut job, admission);
            std::thread::sleep(Duration::from_millis(1));
        }
        let image = job.image.as_ref().expect("real completed readback").clone();
        assert_eq!(image.samples.len(), (EDGE * EDGE) as usize);
        assert!(image.samples.iter().all(|&n| n == SPP));
        image
    }

    fn save(out: &Path, label: &str, image: &TraceImage) {
        std::fs::write(
            out.join(format!("{label}.rgba32f")),
            bytemuck::cast_slice(&image.pixels),
        )
        .unwrap();
        std::fs::write(
            out.join(format!("{label}.samples-u32")),
            bytemuck::cast_slice(&image.samples),
        )
        .unwrap();
        let preview: Vec<u8> = image
            .pixels
            .iter()
            .flat_map(|p| {
                [p[0], p[1], p[2]].map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8)
            })
            .collect();
        image::save_buffer(
            out.join(format!("{label}.png")),
            &preview,
            EDGE,
            EDGE,
            image::ColorType::Rgb8,
        )
        .unwrap();
        if let Some(albedo) = &image.albedo {
            std::fs::write(
                out.join(format!("{label}.albedo-rgb32f")),
                bytemuck::cast_slice(albedo),
            )
            .unwrap();
        }
        if let Some(normals) = &image.normals {
            std::fs::write(
                out.join(format!("{label}.normals-rgb32f")),
                bytemuck::cast_slice(normals),
            )
            .unwrap();
        }
    }

    fn hit_coverage(pixel: &[f32; 4], mode: u32) -> f32 {
        if mode == 0 {
            pixel[3]
        } else {
            // Production depth diagnostics are opaque even for misses; misses have
            // zero RGB, while this fixture's depth is safely above zero.
            u8::from(pixel[0] > 1e-5) as f32
        }
    }

    fn interior_coverage(image: &TraceImage, mode: u32) -> f32 {
        (24..40)
            .flat_map(|y| {
                (24..40).map(move |x| hit_coverage(&image.pixels[(y * EDGE + x) as usize], mode))
            })
            .sum::<f32>()
            / 256.
    }

    pub fn run() -> bool {
        let out = std::env::var_os("CELL_PATHTRACE_SCALE_CAPTURE_DIR")
            .map(std::path::PathBuf::from)
            .expect(
                "set CELL_PATHTRACE_SCALE_CAPTURE_DIR to a task directory under /Volumes/App/codex",
            );
        std::fs::create_dir_all(&out).unwrap();
        let variants = [
            ("reference", 1.),
            ("binary-tiny", 2.0_f32.powi(-50)),
            ("decimal-tiny", 1e-15),
            ("binary-tinier", 2.0_f32.powi(-80)),
            ("binary-large", 2.0_f32.powi(16)),
        ];
        let scenes: Vec<_> = variants.iter().map(|(_, scale)| scene(*scale)).collect();
        let mut report = format!(
            "64x64; SPP={SPP}; seed={SEED}; camera={:?}; closed={}; glass={}; raw files use native little-endian floats/u32 on this host\n",
            scenes[0].default_camera(),
            std::env::var_os("CELL_PATHTRACE_SCALE_CLOSED").is_some(),
            std::env::var_os("CELL_PATHTRACE_SCALE_GLASS").is_some()
        );
        for ((label, scale), prepared) in variants.iter().zip(&scenes) {
            writeln!(report, "{label}: local_scale={scale:e}; origin={:?}; bounds={:?}; triangles={}; instances={}; diagnostics={:?}",
            prepared.origin(), prepared.bounds(), prepared.triangle_count(), prepared.instance_count(), prepared.diagnostics()).unwrap();
        }
        let mut failures = vec![];
        for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
            let (domain, adapter) = domain(slots);
            writeln!(report, "{abi:?}; exact_slots={slots}; adapter={adapter}").unwrap();
            eprintln!("{abi:?}: {adapter}");
            let scheduler = domain.shared(GpuWorkScheduler::default);
            let admission = scheduler.register(GpuWorkPriority::Interactive);
            // Debug 2 executes production nearest-hit traversal and records depth.
            // Beauty additionally exercises shading normals, emission and guides.
            for (mode, mode_name) in [(0, "beauty"), (2, "closest-depth")] {
                // Closed-medium transport formally admits Beauty only.
                if mode != 0 && std::env::var_os("CELL_PATHTRACE_SCALE_CLOSED").is_some() {
                    continue;
                }
                let mut reference: Option<Arc<TraceImage>> = None;
                for ((label, _), prepared) in variants.iter().zip(&scenes) {
                    let image = render(&domain, &admission, prepared, abi, mode);
                    if std::env::var_os("CELL_PATHTRACE_SCALE_GLASS").is_some() {
                        assert!(
                            image.normals.as_ref().unwrap().iter().all(|n| n[2] > 0.99),
                            "every primary ray must hit the closed shell"
                        );
                        assert!(
                            image
                                .pixels
                                .iter()
                                .all(|p| p[..3].iter().all(|v| (*v - 1.).abs() < 1e-5)),
                            "lossless closed glass in unit environment must retain unit radiance"
                        );
                    }
                    let capture = format!("{abi:?}-{mode_name}-{label}");
                    save(&out, &capture, &image);
                    let covered = image
                        .pixels
                        .iter()
                        .filter(|p| hit_coverage(p, mode) > 0.)
                        .count();
                    let coverage = interior_coverage(&image, mode);
                    let finite = image.pixels.iter().flatten().all(|v| v.is_finite());
                    let energy: f64 = image
                        .pixels
                        .iter()
                        .map(|p| f64::from(p[0] + p[1] + p[2]))
                        .sum();
                    writeln!(report, "{capture}: covered={covered}; interior_coverage={coverage}; rgb_sum={energy}; finite={finite}; invalid={}; diagnostics=0x{:x}",
                    image.invalid_samples, image.diagnostics.bits()).unwrap();
                    if image.invalid_samples != 0 || image.diagnostics.bits() != 0 || !finite {
                        failures.push(format!("{capture}: invalid/numeric image"));
                    }
                    if let Some(reference) = &reference {
                        let mut max_delta = 0_f32;
                        let mut differing = 0;
                        for (a, b) in reference.pixels.iter().zip(&image.pixels) {
                            let delta = a
                                .iter()
                                .zip(b)
                                .map(|(a, b)| (a - b).abs())
                                .fold(0_f32, f32::max);
                            max_delta = max_delta.max(delta);
                            differing += usize::from(delta > 1e-4);
                        }
                        writeln!(report, "{capture}: comparison max_rgba_delta={max_delta:e}; pixels_over_1e-4={differing}").unwrap();
                        if differing != 0 || coverage < 0.999 {
                            failures.push(format!("{capture}: scale expression changes nearest-hit/beauty; max_delta={max_delta:e}; differing={differing}; interior={coverage}"));
                        }
                    } else {
                        // A fully empty pair must never satisfy the equivalence check.
                        assert!(
                            covered > 500
                                && (covered < 3_000
                                    || std::env::var_os("CELL_PATHTRACE_SCALE_GLASS").is_some()),
                            "nonempty reference: {capture}, covered={covered}"
                        );
                        assert!(
                            coverage > 0.999 && energy > 1.,
                            "reference central rays hit: {capture}"
                        );
                        reference = Some(image);
                    }
                    std::fs::write(out.join("capture.txt"), &report).unwrap();
                }
            }
        }
        writeln!(report, "failures={failures:#?}").unwrap();
        std::fs::write(out.join("capture.txt"), &report).unwrap();
        eprintln!("{report}");
        failures.is_empty()
    }
}
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
fn main() {
    if !gpu_repro::run() {
        eprintln!("Scale-expression equivalence failed; captured evidence is available.");
        std::process::exit(1);
    }
}
#[cfg(not(all(feature = "pathtrace", not(target_arch = "wasm32"))))]
fn main() {
    eprintln!("This reproducer requires a native target and --features pathtrace.");
    std::process::exit(2);
}

#[cfg(all(test, feature = "pathtrace", not(target_arch = "wasm32")))]
#[test]
#[ignore = "actual two-ABI scale-expression regression; set capture directory and serialize GPU"]
fn scale_expression_actual_gpu_regression() {
    assert!(
        gpu_repro::run(),
        "scale expression changed production closest-hit/Beauty"
    );
}
