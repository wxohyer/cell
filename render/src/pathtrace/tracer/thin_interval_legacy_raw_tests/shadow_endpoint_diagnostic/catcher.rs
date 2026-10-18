//! Isolated artifact reproduction and corrected radiometry mesh-catcher gate.
//! Physical fixture functions below are copied literally from pathtrace_radiometry.rs.
use super::*;
use cell_3d::render_recipe::{RecipeSampling, ShadowCatcher};
const RECEIVER_HALF_EXTENT: f32 = 1. / 16384.;
const SPP: u32 = 256;
const SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];
const MAX_EVENTS: usize = 32;
const CATCHER_STORAGE: usize = (PIXELS + 1 + MAX_EVENTS * EVENT_RECORDS) * ACCUMULATION_PIXEL_BYTES;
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

fn black_environment() -> TraceEnvironment {
    TraceEnvironment {
        width: 1,
        height: 1,
        pixels: vec![[0.; 3]],
        intensity: 1.,
        rotation: 0.,
    }
}

fn black_mirror(emission: [f32; 3]) -> TraceMaterial {
    TraceMaterial {
        base_color: [0., 0., 0., 1.],
        metallic: 1.,
        roughness: 0.,
        emissive: emission,
        ..Default::default()
    }
}

fn area_light_scene(mesh_light: bool) -> TraceScene {
    // The required geometry is below the receiver and faces downward. Primary
    // camera rays see its culled back face; it cannot block upward light rays.
    let mut input = TraceScene {
        meshes: vec![TraceMesh {
            name: "culled geometry below receiver".into(),
            geometry: geometry(
                vec![
                    [-1., -1., -1.],
                    [1., -1., -1.],
                    [1., -1., 1.],
                    [-1., -1., 1.],
                ],
                [0., -1., 0.],
            ),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![black_mirror([0.; 3])],
        default_camera: TraceCamera {
            position: [0., 0.5, 0.],
            target: [0.; 3],
            up: [0., 0., -1.],
            projection: TraceProjection::Orthographic {
                half_height: RECEIVER_HALF_EXTENT,
            },
            ..Default::default()
        },
        environment: black_environment(),
        ..Default::default()
    };
    if mesh_light {
        input.meshes.push(TraceMesh {
            name: "two triangles of the known rectangle".into(),
            geometry: geometry(
                vec![[-1., 1., -1.], [1., 1., -1.], [1., 1., 1.], [-1., 1., 1.]],
                [0., -1., 0.],
            ),
        });
        input.materials.push(black_mirror([1.; 3]));
        input.instances.push(TraceInstance {
            mesh: 1,
            material: 1,
            world: IDENTITY,
        });
    } else {
        input.lights.push(TraceLight::Rectangle {
            corner: [-1., 1., -1.],
            u: [2., 0., 0.],
            v: [0., 0., 2.],
            radiance: [1.; 3],
        });
    }
    input
}

fn source_with_catcher_log(abi: TraceAbi, pixel: u32) -> String {
    let production = current_source(abi);
    let needle = "if shadow_scene(shadow.ray,shadow.maximum) {result.y=weight;}";
    assert_eq!(production.matches(needle).count(), 1);
    let injected = r#"let diagnostic_blocked=shadow_scene(shadow.ray,shadow.maximum);
    if diagnostic_blocked {
      var diagnostic_surface:Surface;
      diagnostic_surface.position=position;diagnostic_surface.geometric=vec3<f32>(0.0,1.0,0.0);
      diagnostic_surface.normal=vec3<f32>(0.0,1.0,0.0);diagnostic_surface.base=vec3<f32>(1.0);
      endpoint_diagnostic(diagnostic_surface,direct,epsilon,0u,key,shadow,diagnostic_blocked,weight);
      result.y=weight;
    }"#;
    let log=LOG.replace("new_blocked:bool) {","new_blocked:bool,weight:f32) {")
        .replace("key.index>=2u","key.index>=256u || !new_blocked")
        .replace("SAMPLE_SHADOW_ALPHA,depth","SAMPLE_RECEIVER_SHADOW,0u")
        .replace(" if old_blocked==new_blocked {return;}\n", "")
        .replace("let head=256u+key.index*17u;","let head=256u;")
        .replace("if slot>=4u","if slot>=32u")
        .replace("d.albedo=selected.p2;d.normal=selected.emission;","d.albedo=selected.p2;d.normal=selected.emission;d.compensation=vec4<f32>(weight,1.0,0.0,1.0);");
    assert!(!log.contains("old_blocked==new_blocked"));
    format!(
        "{}\nconst DIAGNOSTIC_PIXEL:u32={pixel}u;\n{log}",
        production.replace(needle, injected)
    )
}
#[test]
fn source_and_exact_radiometry_fixture_validate_without_gpu() {
    assert_eq!(CATCHER_STORAGE, 36_960);
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = source_with_catcher_log(abi, 0);
        let parsed = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&parsed)
        .unwrap();
        let scene = prepare(&area_light_scene(true)).unwrap();
        assert_eq!(scene.instances.len(), 2);
        assert_eq!(scene.lights.len(), 2);
        let resident: usize = scene_minimum_bytes(abi)
            .iter()
            .enumerate()
            .map(|(slot, min)| scene.gpu_scene_bytes(abi, slot).len().max(*min))
            .sum();
        assert!(
            resident
                + 3 * CURRENT_PIXEL_BYTES
                + 2 * CATCHER_STORAGE
                + 16 * std::mem::size_of::<TraceUniform>()
                < LIMIT
        );
    }
}
fn actual_job(
    domain: Arc<DeviceResources>,
    abi: TraceAbi,
    seed: u32,
    previous: Option<crate::pathtrace::job::RenderJob>,
) -> Result<(crate::pathtrace::job::RenderJob, Vec<TraceUniform>), String> {
    let mut job = if let Some(previous) = previous {
        previous
    } else {
        let scene = Arc::new(prepare(&area_light_scene(true))?);
        let mut job = crate::pathtrace::job::RenderJob::new_with_abi(
            domain.clone(),
            scene.clone(),
            scene.default_camera(),
            16,
            16,
            SPP,
            abi,
        )?;
        job.tile_pixels = 256;
        job.settings = TraceSettings {
            seed: 81,
            sampling: RecipeSampling::CounterHash,
            max_bounces: 1,
            diffuse_bounces: 1,
            glossy_bounces: 1,
            roulette_start: 32,
            background_mode: 4,
            shadow_catcher: Some(ShadowCatcher {
                ground_height: -scene.origin()[1] as f32,
            }),
            ..Default::default()
        };
        job
    };
    // Match radiometry's reused Job and ordered per-seed set_view calls.
    let settings = TraceSettings {
        seed,
        ..job.settings
    };
    job.set_view(job.camera, settings, (16, 16));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let mut uniforms = Vec::with_capacity(SPP as usize);
    while !job.is_complete() {
        if std::time::Instant::now() > deadline {
            return Err("256 SPP catcher Job timeout".into());
        }
        wait(domain.device())?;
        job.retire_completed()?;
        if !job.needs_encode() {
            continue;
        }
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().map_err(|e| e.to_string())?;
        let mut budget = FrameResourceBudget::default();
        // Preserve the parent's two-uniform bound: each short capture surrounds
        // one actual encode, rather than extending its global capture contract.
        let capture = Capture::begin();
        let encoded = job.encode_next(&mut encoder, &mut pins, &mut budget)?;
        uniforms.extend(capture.finish());
        if let Some(batch) = encoded {
            domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| e.to_string())?;
            drop(budget.take_readback_signals());
            domain
                .queue()
                .on_submitted_work_done(batch.into_completion());
        }
    }
    if uniforms.len() != SPP as usize {
        return Err(format!(
            "actual catcher uniform count {} != {SPP}",
            uniforms.len()
        ));
    }
    for uniform in &uniforms {
        if uniform.image != [16, 16, 0, 256]
            || uniform.settings != [seed, 1, 1, 1]
            || uniform.misc[0] != 32
            || uniform.state[3] != 4
            || uniform.sampling[0] != 0
            || uniform.catcher[1] != 1.
        {
            return Err("actual uniform differs from frozen radiometry workload".into());
        }
    }
    Ok((job, uniforms))
}
fn replay(
    tracer: &PathTracer,
    uniforms: &[TraceUniform],
    source: &str,
    tail: bool,
    path: &Path,
    prefix: &str,
) -> Result<Vec<u8>, String> {
    let device = tracer.domain.device();
    let queue = tracer.domain.queue();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("artifact-only catcher diagnosis"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&tracer.trace.resource.layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("trace_main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: tracer.compiled_transport().constants(),
            ..Default::default()
        },
        cache: None,
    });
    let size = if tail {
        CATCHER_STORAGE
    } else {
        CURRENT_PIXEL_BYTES
    };
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &vec![0u8; size],
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    // Sixteen immutable uniform buffers per retired command buffer bound replay
    // staging; the original 256 sample addresses/epochs are never synthesized.
    for chunk in uniforms.chunks(16) {
        let mut encoder = device.create_command_encoder(&Default::default());
        for uniform in chunk {
            let u = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bindings =
                TraceDispatchBindings::new(tracer.actual_abi, &u, &tracer.scene_buffers, &output)?;
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &tracer.trace.resource.layout,
                entries: bindings.as_slice(),
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(4, 1, 1);
        }
        queue.submit([encoder.finish()]);
        wait(device)?;
    }
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, size as u64);
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(device)?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let view = staging
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let bytes = view.to_vec();
    drop(view);
    staging.unmap();
    write(path, &format!("{prefix}-storage96.bin"), &bytes);
    Ok(bytes)
}
fn geometry_evidence(
    bytes: &[u8],
    scene: &PreparedScene,
    path: &Path,
    prefix: &str,
) -> Result<usize, String> {
    let u = |offset| -> [u32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let f = |offset| -> [f32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let xyz = |v: [f32; 4]| -> [f64; 3] { [v[0] as f64, v[1] as f64, v[2] as f64] };
    let count = u(CURRENT_PIXEL_BYTES + 16)[0] as usize;
    if count > MAX_EVENTS {
        return Err(format!(
            "catcher blocked-event overflow {count}>{MAX_EVENTS}: capture incomplete"
        ));
    }
    let mut text = format!(
        "selected pixel covers all256 original samples; current blocked events={count}. Independent f64 line-plane/Gram; strict(0,1), no epsilon or alpha assumptions. Endpoint and ray-parameter segments evaluated separately.\n"
    );
    for slot in 0..count {
        let a = CURRENT_PIXEL_BYTES
            + ACCUMULATION_PIXEL_BYTES
            + slot * EVENT_RECORDS * ACCUMULATION_PIXEL_BYTES;
        let b = a + 96;
        let c = b + 96;
        let d = c + 96;
        let selected = u(a + 16);
        let origin = xyz(f(a + 64));
        let endpoint = xyz(f(a + 80));
        let direction = xyz(f(b + 32));
        let maximum = f(b + 32)[3] as f64;
        let param_endpoint = std::array::from_fn(|i| origin[i] + direction[i] * maximum);
        writeln!(&mut text,"event={slot} pixel/sample/depth/seed={:?} selected index/type/instance/triangle={selected:?} old-hit kind/instance/triangle/light={:?} new-hit={:?} old/new-blocked={:?}",u(a),u(b+16),u(c+16),f(b+80)).unwrap();
        for (name, offset) in [
            ("receiver/epsilon", a + 32),
            ("old-origin/max", a + 48),
            ("new-origin/max", a + 64),
            ("actual-endpoint/pdf", a + 80),
            ("physical-direction/distance", b),
            ("new-direction/max", b + 32),
            ("old-hit-t/bary", b + 48),
            ("radiance/delta", b + 64),
            ("old-direction/max", c),
            ("new-hit-t/bary", c + 32),
            ("light-p0", d),
            ("light-p1", d + 32),
            ("light-p2", d + 48),
            ("light-emission", d + 64),
            ("weight/presence", d + 80),
        ] {
            writeln!(&mut text, "{name}={:?}", f(offset)).unwrap();
        }
        writeln!(
            &mut text,
            "actual_endpoint={endpoint:?} f64_ray_parameter_endpoint={param_endpoint:?} delta={:?}",
            dsub(param_endpoint, endpoint)
        )
        .unwrap();
        let mut actual_others = 0;
        let mut param_others = 0;
        for (instance_index, instance) in scene.instances.iter().enumerate() {
            let mut stack = vec![instance.meta[0] as usize];
            while let Some(index) = stack.pop() {
                let node = &scene.nodes[index];
                if node.links[3] == 0 {
                    stack.push(node.links[0] as usize);
                    stack.push(node.links[1] as usize);
                    continue;
                }
                for triangle_index in node.links[2]..node.links[2] + node.links[3] {
                    let tri = &scene.triangles[triangle_index as usize];
                    let world = tri.positions.map(|p| {
                        std::array::from_fn(|axis| {
                            let row = instance.world[axis];
                            f64::from(row[0]) * f64::from(p[0])
                                + f64::from(row[1]) * f64::from(p[1])
                                + f64::from(row[2]) * f64::from(p[2])
                                + f64::from(row[3])
                        })
                    });
                    let exact_selected = selected[1] == 4
                        && selected[2] == instance_index as u32
                        && selected[3] == triangle_index;
                    let exact = segment_triangle(origin, endpoint, world);
                    let param = segment_triangle(origin, param_endpoint, world);
                    actual_others += usize::from(!exact_selected && exact.is_some());
                    param_others += usize::from(!exact_selected && param.is_some());
                    let material = &scene.materials[instance.meta[1] as usize];
                    writeln!(&mut text,"world instance={instance_index} triangle={triangle_index} selected={exact_selected} material={} alpha={} points={world:?} actual_endpoint_segment_hit={exact:?} shadow_parameter_segment_hit={param:?}",instance.meta[1],material.factors[3]).unwrap();
                }
            }
        }
        writeln!(&mut text,"other_geometry_candidates_actual_endpoint={actual_others} other_geometry_candidates_shadow_parameter={param_others}\n").unwrap();
    }
    write(
        path,
        &format!("{prefix}-events-and-independent-f64.txt"),
        text,
    );
    Ok(count)
}
#[test]
#[ignore = "artifact-only reproduction of catcher failure seed corpus; exclusive GPU; fresh CELL_CATCHER_ENDPOINT_DIAGNOSTIC_OUTPUT"]
fn actual_mesh_catcher_seed_corpus_logs_blocked_samples_without_changing_canonical_pixels() {
    let path = PathBuf::from(
        std::env::var_os("CELL_CATCHER_ENDPOINT_DIAGNOSTIC_OUTPUT")
            .expect("fresh output directory"),
    );
    assert!(path.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&path).unwrap();
    write(
        &path,
        "radiometry-source.rs",
        include_str!("../../../../../tests/pathtrace_radiometry.rs"),
    );
    let mut receipt = String::from(
        "Diagnostic reproduces failure; does not pass/replace radiometry zero-blocked gate. The earlier seed81-only harness did not reproduce it; actual source loop identifies the first failing seed from81..88 without presuming81. CounterHash16x16 256SPP halfheight1/16384 max/diffuse/glossy1 roulette32 background4 catcherworld0. Reuse one Job per ABI across the ordered original seed corpus.\n",
    );
    let mut reproduced = 0;
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let domain = domain(slots, &path);
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        write(
            &path,
            &format!("{abi:?}-production.wgsl"),
            current_source(abi),
        );
        write(
            &path,
            &format!("{abi:?}-production.sha256"),
            hash(current_source(abi).as_bytes()),
        );
        let mut previous = None;
        let mut found = None;
        for seed in SEEDS {
            let prefix = format!("{abi:?}-seed{seed}");
            let (job, uniforms) = actual_job(domain.clone(), abi, seed, previous.take()).unwrap();
            let tracer = &job.tracer;
            if seed == 81 {
                for slot in 0..scene_minimum_bytes(abi).len() {
                    write(
                        &path,
                        &format!("{abi:?}-scene-{slot}.bin"),
                        tracer.scene.gpu_scene_bytes(abi, slot),
                    );
                }
            }
            write(
                &path,
                &format!("{prefix}-actual-uniforms256.bin"),
                bytemuck::cast_slice(&uniforms),
            );
            write(
                &path,
                &format!("{prefix}-configuration.txt"),
                format!(
                    "abi={abi:?} seed={seed} camera={:?} settings={:?} source_origin={:?}",
                    job.camera,
                    job.settings,
                    tracer.scene.origin()
                ),
            );
            let actual = raw(
                domain.device(),
                domain.queue(),
                &tracer.accumulation.buffer,
                &path,
                &format!("{prefix}-actual-current"),
            )
            .unwrap();
            for pixel in raw_pixels(&actual) {
                assert_eq!(pixel.count[0], SPP);
                assert_eq!(pixel.count[2], 0);
                assert_eq!(pixel.sum, [0.; 4]);
                assert_eq!(pixel.catcher[2], SPP as f32);
            }
            let abnormal: Vec<_> = raw_pixels(&actual)
                .enumerate()
                .filter_map(|(i, pixel)| {
                    (pixel.catcher[1] > 0.).then_some((i, pixel.catcher[1] / SPP as f32))
                })
                .collect();
            let plain = replay(
                tracer,
                &uniforms,
                current_source(abi),
                false,
                &path,
                &format!("{prefix}-plain"),
            )
            .unwrap();
            let actual96 =
                std::fs::read(path.join(format!("{prefix}-actual-current-storage96.bin"))).unwrap();
            assert_eq!(
                actual96, plain,
                "actual256SPP Job/full Pixel96 plain replay identity for every scanned seed"
            );
            writeln!(&mut receipt,"{abi:?} seed={seed} actual_uniforms=256 actual_plain_canonical96_equal=true abnormal_pixels={abnormal:?}").unwrap();
            write(&path, "receipt.txt", &receipt);
            if !abnormal.is_empty() {
                found = Some((job, uniforms, plain, abnormal, prefix, seed));
                break;
            }
            previous = Some(job);
        }
        if let Some((job, uniforms, plain, abnormal, prefix, seed)) = found {
            reproduced += 1;
            let tracer = &job.tracer;
            let selected = abnormal[0].0;
            let source = source_with_catcher_log(abi, selected as u32);
            write(&path, &format!("{prefix}-logging.wgsl"), &source);
            write(
                &path,
                &format!("{prefix}-logging.sha256"),
                hash(source.as_bytes()),
            );
            let logged = replay(
                tracer,
                &uniforms,
                &source,
                true,
                &path,
                &format!("{prefix}-logging"),
            )
            .unwrap();
            assert_eq!(
                &logged[..CURRENT_PIXEL_BYTES],
                plain.as_slice(),
                "catcher instrumentation changed full first256 Pixel96; cannot claim event identity"
            );
            let events = geometry_evidence(&logged, &tracer.scene, &path, &prefix).unwrap();
            assert!(events > 0);
            writeln!(&mut receipt,"{abi:?} first_failing_seed={seed} actual_plain_logging_canonical96_equal=true selected_pixel={selected} all256_samples_captured=true blocked_events={events} original_zero_blocked_gate_still_fails=true").unwrap();
        } else {
            writeln!(
                &mut receipt,
                "{abi:?} no_blocked_reproduced_in_all8_original_seeds; no_event_proof_for_this_ABI"
            )
            .unwrap();
        }
        write(&path, "receipt.txt", &receipt);
        let scopes = pollster::block_on(async {
            (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            )
        });
        assert!(
            scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
            "{scopes:?}"
        );
    }
    assert!(
        reproduced > 0,
        "original nonzero blocked catcher was not reproduced in either ABI's entire ordered seed corpus; cannot explain original failure"
    );
}

fn rectangle_irradiance(a: f64, b: f64, h: f64) -> f64 {
    let ah = (a * a + h * h).sqrt();
    let bh = (b * b + h * h).sqrt();
    2. * (a / ah * (b / ah).atan() + b / bh * (a / bh).atan())
}

fn assert_seed_mean(label: &str, values: &[f64], expected: f64, deterministic_budget: f64) {
    assert_eq!(values.len(), SEEDS.len());
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance =
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (values.len() - 1) as f64;
    let sem = (variance / values.len() as f64).sqrt();
    let tolerance = deterministic_budget + 6. * sem;
    eprintln!(
        "radiometry {label}: n={} mean={mean:.10} SEM={sem:.10} expected={expected:.10} deterministic_budget={deterministic_budget:.10} tolerance={tolerance:.10} per_seed={values:?}",
        values.len()
    );
    assert!(mean.is_finite() && sem.is_finite());
    // Keep a broken/high-variance estimator from granting itself a loose oracle.
    assert!(sem < 0.002, "{label}: seed SEM too large: {sem}");
    assert!(
        (mean - expected).abs() <= tolerance,
        "{label}: {mean} differs from {expected}; SEM={sem}, tolerance={tolerance}"
    );
}

fn function_text<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source.find(&format!("fn {name}(")).unwrap();
    let open = source[start..].find('{').unwrap() + start;
    let mut depth = 1usize;
    for (offset, byte) in source.as_bytes()[open + 1..].iter().enumerate() {
        if *byte == b'{' {
            depth += 1;
        } else if *byte == b'}' {
            depth -= 1;
        }
        if depth == 0 {
            return &source[start..open + 2 + offset];
        }
    }
    panic!("unbalanced qualified function {name}");
}
#[test]
fn corrected_gate_keeps_original_physical_fixture_and_integral_sem_contract() {
    let original = include_str!("../../../../../tests/pathtrace_radiometry.rs");
    let own = include_str!("catcher.rs");
    for name in [
        "geometry",
        "black_environment",
        "black_mirror",
        "area_light_scene",
        "rectangle_irradiance",
        "assert_seed_mean",
    ] {
        assert_eq!(
            function_text(original, name),
            function_text(own, name),
            "qualified literal {name} drifted from original radiometry gate"
        );
    }
    assert!(original.contains("const SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];"));
    assert!(original.contains("const RECEIVER_HALF_EXTENT: f32 = 1. / 16384.;"));
    let irradiance = rectangle_irradiance(1., 1., 1.);
    assert!((irradiance - 1.740839502734206).abs() < 1e-12);
    assert!((irradiance / std::f64::consts::PI - 0.554126423979572).abs() < 1e-12);
}
#[test]
#[ignore = "corrected catcher gate: original eight seeds, both ABIs, actual GPU; fresh CELL_CATCHER_ENDPOINT_CORRECTED_OUTPUT"]
fn actual_corrected_mesh_catcher_all_original_seeds_and_abis_keep_zero_blocked_and_integral() {
    let path = PathBuf::from(
        std::env::var_os("CELL_CATCHER_ENDPOINT_CORRECTED_OUTPUT")
            .expect("fresh corrected output directory"),
    );
    assert!(path.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&path).unwrap();
    let irradiance = rectangle_irradiance(1., 1., 1.);
    let expected = irradiance / std::f64::consts::PI;
    assert!((irradiance - 1.740839502734206).abs() < 1e-12);
    assert!((expected - 0.554126423979572).abs() < 1e-12);
    // Copy the original gate's deterministic budget exactly: analytic footprint
    // displacement plus its fixed f32 allowance. No observed output sets a gate.
    let r = 1. / 5f64.sqrt();
    let gradient_bound = 4. * r / (1. + r * r).powi(3);
    let footprint_budget =
        4. / std::f64::consts::PI * gradient_bound * 2f64.sqrt() * f64::from(RECEIVER_HALF_EXTENT);
    let deterministic_budget = footprint_budget + 5e-5;
    let mut receipt = format!(
        "Corrected actual RenderJob gate, separate from retained failing-source diagnostics and original unchanged radiometry test. Original SEEDS={SEEDS:?},16x16,256SPP,CounterHash,halfheight1/16384,max/diffuse/glossy1,roulette32,background4,catcherworld0. expected={expected:.17} deterministic_budget={deterministic_budget:.17}; original SEM<.002, absolute mean error <= budget+6SEM. Every pixel blocked exactly0.\n"
    );
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let domain = domain(slots, &path);
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        write(
            &path,
            &format!("{abi:?}-production.wgsl"),
            current_source(abi),
        );
        write(
            &path,
            &format!("{abi:?}-production.sha256"),
            hash(current_source(abi).as_bytes()),
        );
        let mut previous = None;
        let mut means = Vec::with_capacity(SEEDS.len());
        for seed in SEEDS {
            let prefix = format!("{abi:?}-seed{seed}");
            let (job, uniforms) = actual_job(domain.clone(), abi, seed, previous.take()).unwrap();
            let tracer = &job.tracer;
            if seed == SEEDS[0] {
                for slot in 0..scene_minimum_bytes(abi).len() {
                    write(
                        &path,
                        &format!("{abi:?}-scene-{slot}.bin"),
                        tracer.scene.gpu_scene_bytes(abi, slot),
                    );
                }
            }
            write(
                &path,
                &format!("{prefix}-actual-uniforms256.bin"),
                bytemuck::cast_slice(&uniforms),
            );
            write(
                &path,
                &format!("{prefix}-configuration.txt"),
                format!(
                    "abi={abi:?} seed={seed} camera={:?} settings={:?} source_origin={:?}",
                    job.camera,
                    job.settings,
                    tracer.scene.origin()
                ),
            );
            let actual = raw(
                domain.device(),
                domain.queue(),
                &tracer.accumulation.buffer,
                &path,
                &format!("{prefix}-actual-current"),
            )
            .unwrap();
            let mut sum = 0.;
            for (index, pixel) in raw_pixels(&actual).enumerate() {
                assert_eq!(pixel.count[0], SPP, "{prefix} pixel{index} sample count");
                assert_eq!(
                    pixel.count[1], uniforms[0].state[0],
                    "{prefix} pixel{index} epoch"
                );
                assert_eq!(pixel.count[2], 0, "{prefix} pixel{index} invalid samples");
                assert_eq!(pixel.count[3], 0, "{prefix} pixel{index} diagnostic faults");
                assert_eq!(pixel.sum, [0.; 4], "{prefix} pixel{index} black beauty");
                assert_eq!(
                    pixel.catcher[2], SPP as f32,
                    "{prefix} pixel{index} raw receiver coverage"
                );
                let receiver = [
                    pixel.catcher[0] / SPP as f32,
                    pixel.catcher[1] / SPP as f32,
                    pixel.catcher[2] / SPP as f32,
                ];
                crate::pathtrace::tracer::validate_catcher_mean(receiver, 0.).unwrap();
                assert_eq!(
                    receiver[1], 0.,
                    "{prefix} pixel{index} receiver must be exactly unoccluded"
                );
                assert_eq!(
                    receiver[2], 1.,
                    "{prefix} pixel{index} every sample reaches receiver"
                );
                sum += f64::from(receiver[0]);
            }
            let mean = sum / PIXELS as f64;
            means.push(mean);
            let plain = replay(
                tracer,
                &uniforms,
                current_source(abi),
                false,
                &path,
                &format!("{prefix}-plain"),
            )
            .unwrap();
            let actual96 =
                std::fs::read(path.join(format!("{prefix}-actual-current-storage96.bin"))).unwrap();
            assert_eq!(
                actual96, plain,
                "{prefix} actual/full Pixel96 plain replay identity"
            );
            writeln!(&mut receipt,"{prefix} actual_uniforms=256 sample_epoch_invalid_diagnostic_beauty_coverage_checked=true blocked_exactly_zero_all256_pixels=true actual_plain_canonical96_equal=true mean={mean:.17}").unwrap();
            write(&path, "receipt.txt", &receipt);
            previous = Some(job);
        }
        assert_seed_mean(
            &format!("corrected two emissive triangles {abi:?}"),
            &means,
            expected,
            deterministic_budget,
        );
        let mean = means.iter().sum::<f64>() / means.len() as f64;
        let variance =
            means.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (means.len() - 1) as f64;
        let sem = (variance / means.len() as f64).sqrt();
        writeln!(&mut receipt,"{abi:?} all8_actual_seeds_pass=true per_seed={means:?} mean={mean:.17} SEM={sem:.17} tolerance={:.17}\n",deterministic_budget+6.*sem).unwrap();
        write(&path, "receipt.txt", &receipt);
        let scopes = pollster::block_on(async {
            (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            )
        });
        assert!(
            scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
            "{scopes:?}"
        );
    }
}
