//! Read-only shader echo from the same uploaded formal controlled Job owners.
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
use super::*;
use crate::core::{
    device_profile::{self, GpuRequirements},
    frame_resources::FrameResourceLimits,
};
use crate::pathtrace::{controlled_rough::tests as fixture, job::RenderJob};
use std::path::{Path, PathBuf};
use wgpu::util::DeviceExt;
const PROBE: &str = r#"
fn echo_binding(index:u32,b:TextureBinding){pixels[index].count=b.image;pixels[index+1u].count=bitcast<vec4<u32>>(b.transform);pixels[index+2u].count=bitcast<vec4<u32>>(b.rotation);pixels[index+3u].count=b.sampling;}
@compute @workgroup_size(1)
fn controlled_material_echo(){
 let instance=load_instance(0u);let material=load_material(instance.header.y);
 pixels[0u].count=bitcast<vec4<u32>>(material.base_color);pixels[1u].count=bitcast<vec4<u32>>(material.emission);
 pixels[2u].count=bitcast<vec4<u32>>(material.factors);pixels[3u].count=material.flags;
 for(var i=0u;i<4u;i++){echo_binding(4u+4u*i,material.maps[i]);}
 pixels[20u].count=bitcast<vec4<u32>>(material.extension_factors);pixels[21u].count=bitcast<vec4<u32>>(material.specular_color);
 for(var i=0u;i<2u;i++){echo_binding(22u+4u*i,material.specular_maps[i]);}
 pixels[30u].count=bitcast<vec4<u32>>(material.coat_factors);pixels[31u].count=bitcast<vec4<u32>>(material.coat_tint);
 pixels[32u].count=instance.header;pixels[33u].count=p.record_offsets;pixels[34u].count=p.env;
}
"#;

fn write(path: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(path.join(name), bytes).unwrap();
}

fn multispp_domain(abi: TraceAbi, output: &Path) -> Arc<DeviceResources> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        apply_limit_buckets: false,
        ..Default::default()
    }))
    .unwrap();
    let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
    let mut profile = device_profile::for_adapter(
        &adapter,
        GpuRequirements {
            required_compute_storage_buffers: slots,
            preferred_compute_storage_buffers: slots,
        },
    )
    .unwrap();
    profile.limits.max_storage_buffers_per_shader_stage = slots;
    write(output, "adapter.txt", format!("{:?}", adapter.get_info()));
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: profile.limits,
        ..Default::default()
    }))
    .unwrap();
    DeviceResources::new(instance, device, queue, Default::default())
}

fn wait_multispp(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
}

#[test]
#[ignore = "actual finite world-axis controlled jobs; requires explicit output and frozen reference"]
fn controlled_world_axes_preserve_actual_normals_and_two_abi_pixels() {
    let root = PathBuf::from(std::env::var_os("CELL_CONTROLLED_AXES_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    let names = ["+Z", "-Z", "+X", "+Y", "-X", "-Y"];
    let mut compact_pixels = Vec::new();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let output = root.join(format!("{abi:?}"));
        std::fs::create_dir(&output).unwrap();
        let domain = multispp_domain(abi, &output);
        let errors = Arc::new(AtomicU64::new(0));
        let observed = errors.clone();
        domain.device().on_uncaptured_error(Arc::new(move |_| {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        for (axis, name) in names.into_iter().enumerate() {
            let source = fixture::axis_scene(axis);
            let normal: [f32; 3] = std::array::from_fn(|i| source.instances[0].world[2][i] as f32);
            let mut job = RenderJob::new_controlled_normalview_r1(
                domain.clone(),
                &source,
                fixture::axis_camera(axis),
                fixture::settings(),
                (64, 64),
                1,
                abi,
                Some(FrameResourceLimits {
                    cpu_prepare_bytes: 32768,
                    upload_bytes: 32768,
                }),
            )
            .unwrap();
            assert_eq!(job.actual_abi(), abi);
            let start = std::time::Instant::now();
            let mut samples = 0;
            let mut readbacks = 0;
            while !job.is_complete() {
                assert!(start.elapsed() < std::time::Duration::from_secs(30));
                wait_multispp(&domain);
                job.retire_completed().unwrap();
                if job.is_complete() {
                    break;
                }
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = job.new_static_recipe_frame().unwrap();
                if let Some(batch) = job
                    .encode_next(&mut encoder, &mut pins, &mut budget)
                    .unwrap()
                {
                    if let Some(tile) = batch.sampling_tile() {
                        assert_eq!((tile.start, tile.count), (0, 4096));
                        samples += 1;
                    }
                    let signals = budget.take_readback_signals();
                    if !signals.is_empty() {
                        assert_eq!(signals.len(), 1);
                        assert!(batch.sampling_tile().is_none());
                        assert!(
                            !signals[0]
                                .on_complete(|| panic!("NoWake signal accepted subscription"))
                        );
                        readbacks += 1;
                    }
                    domain.submit_tracked(encoder.finish(), pins).unwrap();
                    domain
                        .queue()
                        .on_submitted_work_done(batch.into_completion());
                }
            }
            assert_eq!((samples, readbacks, job.snapshot_serial), (1, 1, 1));
            assert!(!job.pending());
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0);
            assert_eq!((image.width, image.height, image.epoch), (64, 64, 1));
            assert!(image.samples.iter().all(|s| *s == 1));
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 1.)
            );
            let normals = image.normals.as_ref().unwrap();
            assert!(
                normals.iter().all(|n| *n == normal),
                "actual {name} surface normal"
            );
            assert!(image.albedo.as_ref().unwrap().iter().all(|v| *v == [0.; 3]));
            let rgba = bytemuck::cast_slice::<_, u8>(&image.pixels).to_vec();
            if abi == TraceAbi::Compact4 {
                compact_pixels.push(rgba.clone());
            } else {
                assert_eq!(rgba, compact_pixels[axis], "{name} ABI pixels");
            }
            write(&output, &format!("axis{name}-rgba.bin"), &rgba);
            write(
                &output,
                &format!("axis{name}-normals.bin"),
                bytemuck::cast_slice::<_, u8>(normals),
            );
            write(
                &output,
                &format!("axis{name}-counts.bin"),
                bytemuck::cast_slice::<_, u8>(&image.samples),
            );
            write(
                &output,
                &format!("axis{name}-receipts.txt"),
                format!(
                    "samples={samples} readbacks={readbacks} snapshots={} invalid={} epoch={} pending={} complete={} normal={normal:?}\n",
                    job.snapshot_serial,
                    image.invalid_samples,
                    image.epoch,
                    job.pending(),
                    job.is_complete()
                ),
            );
            drop(job);
            wait_multispp(&domain);
            assert_eq!(domain.budget().submitted_frame_count(), 0);
        }
        let i = pollster::block_on(internal.pop());
        let o = pollster::block_on(oom.pop());
        let v = pollster::block_on(validation.pop());
        let n = errors.load(Ordering::SeqCst);
        write(
            &output,
            "scopes.txt",
            format!("internal={i:?} oom={o:?} validation={v:?} uncaptured={n}"),
        );
        assert!(i.is_none() && o.is_none() && v.is_none() && n == 0);
    }
}

#[test]
#[ignore = "actual controlled multispp GPU/readback lifecycle; requires explicit output"]
fn controlled_multispp_keeps_each_verified_sweep_and_drains_cancelled_readback() {
    let root = PathBuf::from(std::env::var_os("CELL_CONTROLLED_MULTISPP_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    let mut compact_pixels = Vec::new();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let output = root.join(format!("{abi:?}"));
        std::fs::create_dir(&output).unwrap();
        let domain = multispp_domain(abi, &output);
        let errors = Arc::new(AtomicU64::new(0));
        let observed = errors.clone();
        domain.device().on_uncaptured_error(Arc::new(move |_| {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        let mut case = 0;
        for seed in [0, 1] {
            for spp in [2, 16, 64] {
                let mut settings = fixture::settings();
                settings.seed = seed;
                let mut job = RenderJob::new_controlled_normalview_r1(
                    domain.clone(),
                    &fixture::scene(),
                    fixture::camera(),
                    settings,
                    (64, 64),
                    spp,
                    abi,
                    Some(FrameResourceLimits {
                        cpu_prepare_bytes: 32768,
                        upload_bytes: 32768,
                    }),
                )
                .unwrap();
                let start = std::time::Instant::now();
                let mut samples = 0;
                let mut readbacks = 0;
                while !job.is_complete() {
                    assert!(start.elapsed() < std::time::Duration::from_secs(30));
                    wait_multispp(&domain);
                    job.retire_completed().unwrap();
                    if job.is_complete() {
                        break;
                    }
                    let mut encoder = domain.device().create_command_encoder(&Default::default());
                    let mut pins = domain.new_frame().unwrap();
                    let mut budget = job.new_static_recipe_frame().unwrap();
                    if let Some(batch) = job
                        .encode_next(&mut encoder, &mut pins, &mut budget)
                        .unwrap()
                    {
                        if let Some(tile) = batch.sampling_tile() {
                            assert_eq!((tile.start, tile.count), (0, 4096));
                            // 每轮仍须验证；只有首次和周期快照创建 CPU 图像。
                            assert_eq!(job.completed_spp(), samples);
                            assert_eq!(
                                job.snapshot_serial,
                                if samples == 0 { 0 } else { 1 + u64::from(samples / 64) }
                            );
                            samples += 1;
                        }
                        let signals = budget.take_readback_signals();
                        if !signals.is_empty() {
                            assert_eq!(signals.len(), 1);
                            assert!(batch.sampling_tile().is_none());
                            assert_eq!(job.completed_spp(), readbacks + 1);
                            assert!(
                                !signals[0].on_complete(|| panic!("NoWake signal accepted wake"))
                            );
                            readbacks += 1;
                        }
                        domain.submit_tracked(encoder.finish(), pins).unwrap();
                        domain
                            .queue()
                            .on_submitted_work_done(batch.into_completion());
                    }
                }
                assert_eq!(
                    (samples, readbacks, job.snapshot_serial),
                    (spp, spp, 2)
                );
                assert!(!job.pending());
                let image = job.image.as_ref().unwrap();
                image.validate_diagnostics().unwrap();
                assert_eq!(image.invalid_samples, 0);
                assert_eq!((image.width, image.height, image.epoch), (64, 64, 1));
                assert!(image.samples.iter().all(|n| *n == spp));
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 1.)
                );
                let bytes = bytemuck::cast_slice::<_, u8>(&image.pixels).to_vec();
                if abi == TraceAbi::Compact4 {
                    compact_pixels.push(bytes.clone());
                } else {
                    assert_eq!(bytes, compact_pixels[case], "seed{seed}/spp{spp}");
                }
                write(&output, &format!("seed{seed}-spp{spp}-rgba.bin"), &bytes);
                write(
                    &output,
                    &format!("seed{seed}-spp{spp}-counts.bin"),
                    bytemuck::cast_slice::<_, u8>(&image.samples),
                );
                write(
                    &output,
                    &format!("seed{seed}-spp{spp}-receipts.txt"),
                    format!(
                        "samples={samples} readbacks={readbacks} snapshots={} invalid={} epoch={} pending={} complete={}\n",
                        job.snapshot_serial,
                        image.invalid_samples,
                        image.epoch,
                        job.pending(),
                        job.is_complete()
                    ),
                );
                case += 1;
                drop(job);
                wait_multispp(&domain);
                assert_eq!(domain.budget().submitted_frame_count(), 0);
            }
        }
        // Cancel while the second validation copy/map and its batch receipt are owned.
        // Earlier verified CPU output may remain; a late map must not replace it.
        let mut job = RenderJob::new_controlled_normalview_r1(
            domain.clone(),
            &fixture::scene(),
            fixture::camera(),
            fixture::settings(),
            (64, 64),
            64,
            abi,
            Some(FrameResourceLimits {
                cpu_prepare_bytes: 32768,
                upload_bytes: 32768,
            }),
        )
        .unwrap();
        let start = std::time::Instant::now();
        let mut readbacks = 0;
        loop {
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            wait_multispp(&domain);
            job.retire_completed().unwrap();
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = job.new_static_recipe_frame().unwrap();
            if let Some(batch) = job
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
            {
                let signals = budget.take_readback_signals();
                readbacks += u32::from(!signals.is_empty());
                if readbacks == 2 {
                    assert_eq!(
                        batch.work_summary().readback.unwrap().raw_bytes,
                        validation::SUMMARY_BYTES
                    );
                }
                domain.submit_tracked(encoder.finish(), pins).unwrap();
                domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
                if readbacks == 2 {
                    assert_eq!(job.snapshot_serial, 1);
                    assert!(job.pending());
                    job.cancel();
                    break;
                }
            }
        }
        let retained = job.image.as_ref().unwrap().clone();
        while job.pending() {
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            wait_multispp(&domain);
            job.retire_completed_with_image_admission(
                |_| -> Result<(), String> { panic!("cancelled late map admitted CPU decode") },
                |_, ()| -> Result<Arc<TraceImage>, String> {
                    panic!("cancelled late map froze new output")
                },
            )
            .unwrap();
        }
        assert_eq!(job.snapshot_serial, 1);
        assert!(Arc::ptr_eq(&retained, job.image.as_ref().unwrap()));
        assert!(!job.active() && !job.is_complete());
        assert!(job.new_static_recipe_frame().is_err());
        assert!(job.validate_static_recipe_for_export().is_err());
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().unwrap();
        let mut budget = crate::core::frame_resources::FrameResourceBudget::new(Default::default());
        assert!(
            job.encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
                .is_none()
        );
        drop(pins);
        drop(encoder);
        drop(job);
        wait_multispp(&domain);
        assert_eq!(domain.budget().submitted_frame_count(), 0);
        let i = pollster::block_on(internal.pop());
        let o = pollster::block_on(oom.pop());
        let v = pollster::block_on(validation.pop());
        let n = errors.load(Ordering::SeqCst);
        write(
            &output,
            "scopes.txt",
            format!("internal={i:?} oom={o:?} validation={v:?} uncaptured={n}"),
        );
        assert!(i.is_none() && o.is_none() && v.is_none() && n == 0);
        write(
            &output,
            "cancel-drain.txt",
            "second validation readback cancelled; first verified output retained; late map discarded; pending/submitted drained; new work rejected\n",
        );
    }
}
#[test]
#[ignore = "actual same formalJob bindings GPU echo; requires explicit output"]
fn actual_controlled_r1_same_job_uploaded_material_echo() {
    let root = PathBuf::from(std::env::var_os("CELL_CONTROLLED_R1_ECHO_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = root.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            ..Default::default()
        }))
        .unwrap();
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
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
        let domain = DeviceResources::new(instance, device, queue, Default::default());
        write(&path, "adapter.txt", format!("{:?}", adapter.get_info()));
        let errors = Arc::new(AtomicU64::new(0));
        let e = errors.clone();
        domain.device().on_uncaptured_error(Arc::new(move |_| {
            e.fetch_add(1, Ordering::SeqCst);
        }));
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        let source = fixture::scene();
        let mut job = RenderJob::new_controlled_normalview_r1(
            domain.clone(),
            &source,
            fixture::camera(),
            fixture::settings(),
            (64, 64),
            1,
            abi,
            Some(FrameResourceLimits {
                cpu_prepare_bytes: 32768,
                upload_bytes: 32768,
            }),
        )
        .unwrap();
        let start = std::time::Instant::now();
        while !job.is_complete() {
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            domain.device().poll(wgpu::PollType::Poll).unwrap();
            job.retire_completed().unwrap();
            if job.is_complete() {
                break;
            }
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = job.new_static_recipe_frame().unwrap();
            if let Some(batch) = job
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
            {
                domain.submit_tracked(encoder.finish(), pins).unwrap();
                domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(30)),
                    })
                    .unwrap();
            }
        }
        job.image.as_ref().unwrap().validate_diagnostics().unwrap();
        let tracer = &job.tracer;
        assert_eq!(tracer.uploaded, tracer.upload_total);
        assert!(tracer.static_profile.is_some());
        assert!(tracer.scene.controlled_r1.is_some());
        let shader_source = format!(
            "{}\n{PROBE}",
            super::super::shader_sources_for_abi(abi)[0].1
        );
        write(&path, "source.wgsl", &shader_source);
        let shader = domain
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("readonly formal material echo"),
                source: wgpu::ShaderSource::Wgsl(shader_source.into()),
            });
        let layout = domain
            .device()
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&tracer.trace.resource.layout)],
                immediate_size: 0,
            });
        let pipeline = domain
            .device()
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&layout),
                module: &shader,
                entry_point: Some("controlled_material_echo"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("CELL_THIN_TRANSPORT", 0.), ("CELL_COAT_TRANSPORT", 0.)],
                    ..Default::default()
                },
                cache: None,
            });
        let mut uniform = TraceUniform::zeroed();
        uniform.record_offsets = tracer.scene.record_offsets;
        uniform.env = [
            tracer.scene.env_offset,
            tracer.scene.env_width,
            tracer.scene.env_height,
            tracer.scene.bsdf_table_offset(abi),
        ];
        let uniform_buffer =
            domain
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::bytes_of(&uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
        let output = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 35 * ACCUMULATION_PIXEL_BYTES as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 35 * ACCUMULATION_PIXEL_BYTES as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let entries =
            TraceDispatchBindings::new(abi, &uniform_buffer, &tracer.scene_buffers, &output)
                .unwrap();
        let group = domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &tracer.trace.resource.layout,
                entries: entries.as_slice(),
            });
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(
            &output,
            0,
            &staging,
            0,
            35 * ACCUMULATION_PIXEL_BYTES as u64,
        );
        let mut pins = domain.new_frame().unwrap();
        tracer.pin(&mut pins).unwrap();
        tracer.track_scene_use(&mut encoder).unwrap();
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            tx.send(r).unwrap();
        });
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        rx.recv().unwrap().unwrap();
        let raw = staging.slice(..).get_mapped_range().unwrap();
        write(&path, "raw-storage96.bin", &raw);
        let fields = storage_wire::project_fields(&raw, ACCUMULATION_PIXEL_BYTES);
        write(&path, "raw-output.bin", &fields);
        let words: Vec<u32> = fields
            .chunks_exact(4)
            .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
            .collect();
        let at = |i: usize| -> &[u32] { &words[i * 20 + 4..i * 20 + 8] };
        let expected =
            bytemuck::cast_slice::<_, u32>(std::slice::from_ref(&tracer.scene.materials[0]));
        for i in 0..32 {
            assert_eq!(at(i), &expected[i * 4..i * 4 + 4], "materialrecord{i}");
        }
        assert_eq!(
            at(30),
            &[1f32.to_bits(), 1f32.to_bits(), 1.5f32.to_bits(), 0]
        );
        assert_eq!(at(31), &[0; 4]);
        assert_eq!(at(32), &tracer.scene.instances[0].meta);
        assert_eq!(at(33), &tracer.scene.record_offsets);
        assert_eq!(at(34), &uniform.env);
        drop(raw);
        staging.unmap();
        drop(job);
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        assert_eq!(domain.budget().submitted_frame_count(), 0);
        let i = pollster::block_on(internal.pop());
        let o = pollster::block_on(oom.pop());
        let v = pollster::block_on(validation.pop());
        let n = errors.load(Ordering::SeqCst);
        write(
            &path,
            "scopes.txt",
            format!("internal={i:?} oom={o:?} validation={v:?} uncaptured={n}"),
        );
        assert!(i.is_none() && o.is_none() && v.is_none() && n == 0);
    }
    write(
        &root,
        "capture-complete.txt",
        "same original formal Job uploaded buffers readonly echo; no public read-write source API",
    );
}
