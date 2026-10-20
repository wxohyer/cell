//! Real prepared-CDF GPU selectors and frozen dark-hemisphere RenderJob regression.
//! Probe uploads only original PreparedScene buffers and appends one entry point
//! to the public production WGSL; it does not reconstruct or patch the CDF.
use super::*;
use crate::{
    core::{device_resources::DeviceResources, frame_resources::FrameResourceBudget},
    pathtrace::{TraceAbi, input::*, job::RenderJob, tracer::TraceSettings},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use wgpu::util::DeviceExt;
const K: u32 = 1 << 24;
const STRIDE: usize = crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
const HARNESS: &str = r#"
@compute @workgroup_size(1) fn environment_probe(@builtin(global_invocation_id) id:vec3<u32>) {
    let row=pixels[id.x];
    let u=vec3<f32>(f32(row.count.x)*0.000000059604644775390625,0.375,0.625);
    let sample=sample_environment(u);
    let selected=environment_index(sample.direction);
    var out:Pixel;
    out.sum=vec4<f32>(sample.radiance,sample.pdf);
    out.count=vec4<u32>(selected,row.count.x,0u,0u);
    out.catcher=vec4<f32>(sample.direction,environment_pixel_pdf(selected));
    pixels[id.x]=out;
}
"#;
fn source(pixels: Vec<[f32; 3]>, height: u32) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "Lambert plane".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [0.5, 0.5, 0.5, 1.],
            metallic: 0.,
            roughness: 0.5,
            extensions: cell_3d::asset::PbrExtensions {
                ior: 1.,
                specular_weight: 0.,
                ..Default::default()
            },
            ..Default::default()
        }],
        environment: TraceEnvironment {
            width: (pixels.len() as u32) / height,
            height,
            pixels,
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    }
}

fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("Adapter {abi:?}: {:?}", adapter.get_info());
    let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
    let mut profile = crate::core::device_profile::for_adapter(
        &adapter,
        crate::core::device_profile::GpuRequirements {
            required_compute_storage_buffers: slots,
            preferred_compute_storage_buffers: slots,
        },
    )
    .unwrap();
    profile.limits.max_storage_buffers_per_shader_stage = slots;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: profile.limits,
        ..Default::default()
    }))
    .unwrap();
    DeviceResources::new(instance, device, queue, Default::default())
}
fn wait(d: &DeviceResources) {
    d.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(60)),
        })
        .unwrap();
}
fn omega(index: usize, width: u32, height: u32) -> f64 {
    let row = index as u32 / width;
    let cap = row.min(height - 1 - row);
    let step = std::f64::consts::PI / f64::from(height);
    4. * std::f64::consts::PI / f64::from(width)
        * ((f64::from(cap) + 0.5) * step).sin()
        * (0.5 * step).sin()
}
fn params(s: &PreparedScene, abi: TraceAbi) -> [[u32; 4]; 16] {
    let mut p = [[0; 4]; 16];
    p[6] = [
        0,
        s.tlas_root,
        s.lights.len() as u32,
        s.instances.len() as u32,
    ];
    p[7] = [
        s.env_offset,
        s.env_width,
        s.env_height,
        s.bsdf_table_offset(abi),
    ];
    p[8] = [1f32.to_bits(), 0, s.env_intensity.to_bits(), 0];
    p[10] = s.record_offsets;
    p[14] = [
        s.light_power[0].to_bits(),
        s.light_power[1].to_bits(),
        1f32.to_bits(),
        0,
    ];
    p
}
fn entry(binding: u32, pixel: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: if binding == 0 {
                wgpu::BufferBindingType::Uniform
            } else {
                wgpu::BufferBindingType::Storage {
                    read_only: binding != pixel,
                }
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
#[derive(Debug)]
struct Probe {
    index: usize,
    selector: u32,
    rgb: [f32; 3],
    pdf: f32,
    direction: [f32; 3],
    pixel_pdf: f32,
}
fn probe(
    d: &DeviceResources,
    s: &PreparedScene,
    abi: TraceAbi,
    selectors: &[u32],
    out: &Path,
) -> Vec<Probe> {
    let device = d.device();
    let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
    let text = format!(
        "{}\n{HARNESS}",
        crate::pathtrace::shader_sources_for_abi(abi)[0].1
    );
    std::fs::write(out.join("probe.wgsl"), &text).unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &(0..=slots).map(|n| entry(n, slots)).collect::<Vec<_>>(),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("environment_probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let p = params(s, abi);
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&p),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let mut buffers = vec![];
    for slot in 0..(slots - 1) as usize {
        let original = s.gpu_scene_bytes(abi, slot);
        std::fs::write(out.join(format!("scene-slot-{slot}.bin")), original).unwrap();
        let mut bytes = original.to_vec();
        if bytes.is_empty() {
            bytes.resize(256, 0);
        }
        buffers.push(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE,
            }),
        );
    }
    let mut input = vec![0u8; STRIDE * selectors.len()];
    for (n, v) in selectors.iter().enumerate() {
        assert!(*v < K);
        input[n * STRIDE + 16..n * STRIDE + 20].copy_from_slice(&v.to_le_bytes());
    }
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &input,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: input.len() as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut entries = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    }];
    entries.extend(
        buffers
            .iter()
            .enumerate()
            .map(|(n, b)| wgpu::BindGroupEntry {
                binding: n as u32 + 1,
                resource: b.as_entire_binding(),
            }),
    );
    entries.push(wgpu::BindGroupEntry {
        binding: slots,
        resource: output.as_entire_binding(),
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &entries,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(selectors.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, input.len() as u64);
    d.queue().submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        tx.send(r).unwrap();
    });
    wait(d);
    rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    let data = staging.slice(..).get_mapped_range().unwrap();
    std::fs::write(out.join("probe-output.bin"), &data).unwrap();
    data.chunks_exact(STRIDE)
        .map(|p| {
            let f = |o| f32::from_le_bytes(p[o..o + 4].try_into().unwrap());
            let u = |o| u32::from_le_bytes(p[o..o + 4].try_into().unwrap());
            Probe {
                index: u(16) as usize,
                selector: u(20),
                rgb: [f(0), f(4), f(8)],
                pdf: f(12),
                direction: [f(32), f(36), f(40)],
                pixel_pdf: f(44),
            }
        })
        .collect()
}
fn selectors(s: &PreparedScene) -> Vec<u32> {
    let mut values = vec![0, K - 1, K / 100, 99 * (K / 100)];
    let env =
        &s.texels[s.env_offset as usize..(s.env_offset + s.env_width * s.env_height) as usize];
    let mut before = 0u32;
    for texel in env {
        let end = (f64::from(texel[3]) * f64::from(K)).round() as u32;
        if end > before {
            values.extend([before, end - 1, before + (end - before) / 2]);
        }
        if end < K {
            values.push(end);
        }
        before = end;
    }
    values.sort_unstable();
    values.dedup();
    values
}
fn inspect(
    s: &PreparedScene,
    pixels: &[[f32; 3]],
    samples: &[Probe],
    failures: &mut Vec<String>,
    name: &str,
) {
    let env =
        &s.texels[s.env_offset as usize..(s.env_offset + s.env_width * s.env_height) as usize];
    let mut previous = 0.;
    for (index, (texel, rgb)) in env.iter().zip(pixels).enumerate() {
        assert_eq!(&texel[..3], rgb, "author RGB changed");
        let mass = texel[3] - previous;
        previous = texel[3];
        if rgb.iter().any(|v| *v > 0.) && mass <= 0. {
            failures.push(format!("{name} positive texel{index} has zero mass"));
        }
        if f64::from(texel[3]) * f64::from(K) != (f64::from(texel[3]) * f64::from(K)).round() {
            failures.push(format!("{name} CDF{index} off u24 grid"));
        }
    }
    assert_eq!(previous, 1.);
    for sample in samples {
        let selected = env
            .iter()
            .position(|t| t[3] > sample.selector as f32 / K as f32)
            .unwrap_or(env.len() - 1);
        if sample.index != selected {
            failures.push(format!(
                "{name} GPU selector mismatch {sample:?} CPUstoredCDF={selected}"
            ));
            continue;
        }
        let before = if selected == 0 {
            0.
        } else {
            env[selected - 1][3]
        };
        let expected =
            f64::from(env[selected][3] - before) / omega(selected, s.env_width, s.env_height);
        if (f64::from(sample.pdf) - expected).abs() > expected.abs() * 2e-5 + 1e-8 {
            failures.push(format!(
                "{name} stored-mass PDF mismatch {sample:?} expected{expected}"
            ));
        }
        if (sample.pixel_pdf - sample.pdf).abs() > sample.pdf.abs() * 2e-5 + 1e-8 {
            failures.push(format!("{name} direction/PDF mismatch {sample:?}"));
        }
        if sample.rgb != pixels[selected].map(|v| v * s.env_intensity) {
            failures.push(format!("{name} radiance mismatch {sample:?}"));
        }
    }
}
fn physical(
    d: Arc<DeviceResources>,
    abi: TraceAbi,
    seed: u32,
    path: &Path,
    failures: &mut Vec<String>,
) -> Vec<u8> {
    let scene = Arc::new(prepare(&source(vec![[1e8; 3], [1.; 3]], 1)).unwrap());
    let camera = TraceCamera {
        position: [0., 0., 2.],
        target: [0.; 3],
        projection: TraceProjection::Orthographic { half_height: 0.5 },
        near: 0.01,
        ..Default::default()
    };
    let mut job = RenderJob::new_with_abi(d.clone(), scene, camera, 32, 32, 1024, abi).unwrap();
    job.settings = TraceSettings {
        seed,
        max_bounces: 1,
        diffuse_bounces: 1,
        glossy_bounces: 1,
        roulette_start: 2,
        ..Default::default()
    };
    job.presentation_enabled = false;
    job.tile_pixels = 1024;
    let start = Instant::now();
    let mut dispatches = 0;
    while !job.is_complete() {
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "physical Job timeout"
        );
        wait(&d);
        job.retire_completed().unwrap();
        if job.is_complete() {
            break;
        }
        let mut encoder = d.device().create_command_encoder(&Default::default());
        let mut pins = d.new_frame().unwrap();
        if let Some(batch) = job
            .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
            .unwrap()
        {
            dispatches += u32::from(batch.sampling_tile().is_some());
            d.submit_tracked(encoder.finish(), pins).unwrap();
            d.queue().on_submitted_work_done(batch.into_completion());
        }
    }
    let image = job.image.as_ref().unwrap();
    image.validate_diagnostics().unwrap();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|s| *s == 1024));
    assert_eq!(dispatches, 1024);
    assert!(
        image
            .pixels
            .iter()
            .all(|p| p[3] == 1. && p.iter().all(|v| v.is_finite() && *v >= 0.))
    );
    let mean: [f64; 3] = std::array::from_fn(|channel| {
        image
            .pixels
            .iter()
            .map(|p| f64::from(p[channel]))
            .sum::<f64>()
            / 1024.
    });
    let passed = mean.iter().all(|v| (*v - 0.5).abs() <= 0.025);
    let metrics = format!(
        "abi={abi:?} seed={seed} actual_samples_per_pixel1024 dispatches={dispatches} invalid0 mean={mean:?} expected0.5 abs_tol0.025 passed={passed} elapsed={:?}\n",
        start.elapsed()
    );
    println!("{metrics}");
    std::fs::write(path.join("metrics.txt"), metrics).unwrap();
    let mut raw = bytemuck::cast_slice::<_, u8>(&image.pixels).to_vec();
    raw.extend_from_slice(bytemuck::cast_slice(&image.samples));
    std::fs::write(path.join("image-raw.bin"), &raw).unwrap();
    if !passed {
        failures.push(format!(
            "{abi:?}/seed{seed} dark-hemisphere mean{mean:?} outside frozen[0.475,0.525]"
        ));
    }
    raw
}
#[test]
#[ignore = "real production-CDF GPU selectors and fixed physical dark hemisphere Jobs, explicit fresh output"]
fn prepared_environment_support_and_dark_hemisphere_jobs() {
    let root = PathBuf::from(std::env::var_os("CELL_ENV_CDF_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    let mut failures = vec![];
    let mut compact = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(abi);
        let v = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let o = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let i = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
        let cases = [
            ("bright-first", vec![[1e8; 3], [1.; 3]], 1),
            ("bright-last", vec![[1.; 3], [1e8; 3]], 1),
            ("black", vec![[0.; 3]; 2], 1),
            ("uniform", vec![[1.; 3]; 8], 2),
            ("poles", vec![[1.; 3]; 8192], 8192),
        ];
        for (name, pixels, height) in cases {
            let p = path.join(name);
            std::fs::create_dir(&p).unwrap();
            let prepared = prepare(&source(pixels.clone(), height)).unwrap();
            let values = selectors(&prepared);
            let samples = probe(&d, &prepared, abi, &values, &p);
            std::fs::write(p.join("samples.txt"), format!("{samples:#?}")).unwrap();
            inspect(&prepared, &pixels, &samples, &mut failures, name);
            // These selectors are frozen independently of the production CDF:
            // the proposal contract assigns ~2.5% to each dim half sphere.
            let target = match name {
                "bright-first" => Some((99 * (K / 100), 1)),
                "bright-last" => Some((K / 100, 0)),
                _ => None,
            };
            if let Some((selector, index)) = target {
                let sample = samples.iter().find(|p| p.selector == selector).unwrap();
                if sample.index != index || sample.pdf <= 0. || sample.rgb != [1.; 3] {
                    failures.push(format!(
                        "{abi:?}/{name}: frozen dark selector failed {sample:?}"
                    ));
                }
            }
        }
        // Run every physical Job even after a selector/support failure, so old
        // code records both its collapsed proposal and its actual black image.
        for (seed_index, seed) in [143, 83991].into_iter().enumerate() {
            let p = path.join(format!("physical-{seed}"));
            std::fs::create_dir(&p).unwrap();
            let raw = physical(d.clone(), abi, seed, &p, &mut failures);
            if abi == TraceAbi::Compact4 {
                compact.push(raw);
            } else if raw != compact[seed_index] {
                failures.push(format!("two ABI raw mismatch seed{seed}"));
            }
        }
        wait(&d);
        assert!(pollster::block_on(i.pop()).is_none());
        assert!(pollster::block_on(o.pop()).is_none());
        assert!(pollster::block_on(v.pop()).is_none());
    }
    std::fs::write(root.join("failures.txt"), failures.join("\n")).unwrap();
    assert!(
        failures.is_empty(),
        "{} failures; first eight: {} (complete list in failures.txt)",
        failures.len(),
        failures
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    );
}
