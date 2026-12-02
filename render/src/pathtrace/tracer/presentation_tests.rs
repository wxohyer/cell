//! Presentation ABI and the production pack kernel; raw snapshots stay Pixel96.
use super::*;

fn validated(source: &str) -> wgpu::naga::Module {
    let module = wgpu::naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
    module
}

#[test]
fn pack_and_resolve_use_the_same32_byte_means_without_guide_fields() {
    for source in [
        crate::pathtrace::PRESENTATION_PACK_SOURCE,
        crate::pathtrace::RESOLVE_SOURCE,
    ] {
        let module = validated(source);
        let record = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("PresentationPixel"))
            .unwrap()
            .1;
        let wgpu::naga::TypeInner::Struct { members, span } = &record.inner else {
            panic!("presentation must retain its explicit ABI");
        };
        assert_eq!(*span as usize, PRESENTATION_PIXEL_BYTES);
        assert_eq!(
            members
                .iter()
                .map(|member| (member.name.as_deref().unwrap(), member.offset))
                .collect::<Vec<_>>(),
            [("mean", 0), ("catcher", 16)]
        );
    }
    assert_eq!(std::mem::size_of::<PresentationPixel>(), 32);
    assert_eq!(std::mem::size_of::<Pixel>(), 96);
    assert_eq!(
        16 * 16 * (ACCUMULATION_PIXEL_BYTES + 2 * PRESENTATION_PIXEL_BYTES),
        40_960
    );
}

#[test]
fn pack_reuses_trace_uniform_offsets_with_only_two_storage_bindings() {
    let module = validated(crate::pathtrace::PRESENTATION_PACK_SOURCE);
    let parameters = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("Parameters"))
        .unwrap()
        .1;
    let wgpu::naga::TypeInner::Struct { members, span } = &parameters.inner else {
        panic!("pack uniform must retain its explicit ABI");
    };
    assert_eq!(*span as usize, std::mem::size_of::<TraceUniform>());
    for (name, offset) in [
        ("image", std::mem::offset_of!(TraceUniform, image)),
        ("state", std::mem::offset_of!(TraceUniform, state)),
    ] {
        assert_eq!(
            members
                .iter()
                .find(|member| member.name.as_deref() == Some(name))
                .unwrap()
                .offset as usize,
            offset
        );
    }
    let mut storage = module
        .global_variables
        .iter()
        .filter(|(_, value)| matches!(value.space, wgpu::naga::AddressSpace::Storage { .. }))
        .map(|(_, value)| value.binding.as_ref().unwrap().binding)
        .collect::<Vec<_>>();
    storage.sort_unstable();
    assert_eq!(storage, [1, 2]);
    assert_eq!(module.entry_points[0].workgroup_size, [64, 1, 1]);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn presentation32_pack_filters_epochs_and_leaves_all96_raw_bytes_unchanged() {
    use crate::core::device_profile::{self, GpuRequirements};
    use std::time::{Duration, Instant};

    let domain = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 4,
                preferred_compute_storage_buffers: 4,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = 4;
        eprintln!("presentation pack adapter: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    });
    let device = domain.device();
    assert_eq!(device.limits().max_storage_buffers_per_shader_stage, 4);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let (layout, pipeline_layout, shader) =
        crate::pathtrace::pipelines::pack_pipeline_parts(device);
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("presentation32 regression"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some("pack_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let base = Pixel {
        sum: [0.5, 1., 2., 0.5],
        count: [2, 7, 0, 0],
        catcher: [4., 2., 1., 0.],
        albedo: [0.25, 0.5, 0.75, 0.5],
        normal: [-0.5, 0.25, 0.75, 0.],
        compensation: [1e-6, -1e-6, 2e-6, 0.],
    };
    let pixels = [
        base,
        Pixel {
            count: [0, 7, 0, 0],
            ..base
        },
        Pixel {
            count: [2, 6, 0, 0],
            ..base
        },
        Pixel {
            sum: [1., 2., 3., 0.5],
            count: [4, 7, 0, 0],
            catcher: [16., 2., 2., 0.],
            ..base
        },
    ];
    let mut params = TraceUniform::zeroed();
    params.image = [2, 2, 0, 4];
    params.state[0] = 7;
    let inputs = pixels
        .chunks_exact(2)
        .map(|page| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pack regression Pixel96 page"),
                contents: bytemuck::cast_slice(page),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            })
        })
        .collect::<Vec<_>>();
    let uniforms = (0..2)
        .map(|page| {
            // 第二页同时设置旧薄层低位，验证 page_base 解码不会混入该标志。
            params.sampling[3] = ((page * 2) << 1) | page;
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pack regression page parameters"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        })
        .collect::<Vec<_>>();
    let input_bytes = 4 * ACCUMULATION_PIXEL_BYTES as u64;
    let output_bytes = 4 * PRESENTATION_PIXEL_BYTES as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pack regression Presentation32"),
        size: output_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pack regression readback"),
        size: input_bytes + output_bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    for (page, (uniform, input)) in uniforms.iter().zip(&inputs).enumerate() {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pack regression page bindings"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        drop(pass);
        encoder.copy_buffer_to_buffer(
            input,
            0,
            &readback,
            page as u64 * input.size(),
            input.size(),
        );
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, input_bytes, output_bytes);
    let (sender, receiver) = std::sync::mpsc::channel();
    encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |result| {
        // A failed watchdog may drop the receiver while the driver is still draining.
        let _ = sender.send(result);
    });
    domain
        .submit_tracked(encoder.finish(), domain.new_frame().unwrap())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        device.poll(wgpu::PollType::Poll).unwrap();
        if let Ok(result) = receiver.try_recv() {
            result.unwrap();
            break;
        }
        assert!(Instant::now() < deadline, "presentation pack readback timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let raw_bytes = input_bytes as usize;
    assert_eq!(&mapped[..raw_bytes], bytemuck::cast_slice::<_, u8>(&pixels));
    let packed = mapped[raw_bytes..]
        .chunks_exact(PRESENTATION_PIXEL_BYTES)
        .map(bytemuck::pod_read_unaligned::<PresentationPixel>)
        .collect::<Vec<_>>();
    assert_eq!(packed[0].mean, [0.25, 0.5, 1., 0.25]);
    assert_eq!(packed[0].catcher, [2., 1., 0.5, 0.]);
    for pixel in &packed[1..3] {
        assert_eq!(pixel.mean, [0.; 4]);
        assert_eq!(pixel.catcher, [0.; 4]);
    }
    assert_eq!(packed[3].mean, [0.25, 0.5, 0.75, 0.125]);
    assert_eq!(packed[3].catcher, [4., 0.5, 0.5, 0.]);
    drop(mapped);
    readback.unmap();
    assert!(pollster::block_on(scope.pop()).is_none());
}
