use super::*;
use crate::{DeviceResources, core::resource_budget::ConsumerKind};
use std::sync::Arc;

#[test]
#[ignore = "requires native Vulkan, DX12 or Metal with HDR readback"]
fn fire_temporal_filters_only_valid_history_and_keeps_hdr_alpha() {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("history adapter {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let resources = DeviceResources::new(instance, device, queue, Default::default());
    let consumer = resources
        .scoped_consumer("temporal-fixture", ConsumerKind::Scene, Default::default())
        .unwrap();
    let binding = Binding {
        resources: resources.clone(),
        consumer,
        options: Default::default(),
        camera: None,
        seek: 0,
    };
    let device = resources.device();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = TemporalGpu::new(&binding, [32, 32]).unwrap();
    let size = wgpu::Extent3d {
        width: 32,
        height: 32,
        depth_or_array_layers: 1,
    };
    let texture = |format, usage| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fire.history.fixture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    use wgpu::TextureUsages as U;
    gpu.current = texture(COLOR, U::TEXTURE_BINDING | U::COPY_DST);
    let hdr = texture(COLOR, U::RENDER_ATTACHMENT | U::COPY_SRC);
    let depth = texture(DEPTH, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let read_pixel = |valid: bool, opaque: f32, movement: f64, flat: bool| {
        // A brighter red neighbour permits a small luminance update within the 3x3 clamp.
        let mut data = [[0x3400u16, 0, 0, 0x3800]; 32 * 32];
        if !flat {
            data[16 * 32 + 17][0] = 0x3600;
        }
        resources.queue().write_texture(
            gpu.current.texture().as_image_copy(),
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(32),
            },
            size,
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut clear =
            |color: &wgpu::TextureView, value: wgpu::Color, z: &wgpu::TextureView, depth: f32| {
                let mut c = attachment(color, false);
                c.ops.load = wgpu::LoadOp::Clear(value);
                let mut d = depth_attachment(z);
                d.depth_ops.as_mut().unwrap().load = wgpu::LoadOp::Clear(depth);
                drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(c)],
                    depth_stencil_attachment: Some(d),
                    ..Default::default()
                }));
            };
        clear(
            &hdr,
            wgpu::Color {
                a: 0.25,
                ..wgpu::Color::BLACK
            },
            &depth,
            opaque,
        );
        clear(
            &gpu.slots[0].premultiplied,
            wgpu::Color {
                r: 0.375,
                a: 0.5,
                ..wgpu::Color::BLACK
            },
            &gpu.slots[0].opaque,
            1.,
        );
        for i in 0..2 {
            clear(
                &gpu.slots[i].motion,
                wgpu::Color {
                    r: movement,
                    g: 0.,
                    b: -2.,
                    a: -2.,
                },
                &gpu.z,
                1.,
            );
        }
        gpu.resolve_colors(&mut encoder, &hdr, &depth, valid);
        let mut source = hdr.texture().as_image_copy();
        source.origin = wgpu::Origin3d { x: 16, y: 16, z: 0 };
        encoder.copy_texture_to_buffer(
            source,
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let mut pins = resources.new_frame().unwrap();
        pins.retain_resource(&gpu.lease).unwrap();
        resources.submit_tracked(encoder.finish(), pins).unwrap();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let rgba: [u16; 4] =
            bytemuck::pod_read_unaligned(&read.slice(..).get_mapped_range().unwrap()[..8]);
        read.unmap();
        assert_eq!(rgba[3], 0x3400, "HDR alpha belongs to the host");
        rgba[0]
    };
    let unfiltered = read_pixel(false, 1., 0., false);
    let filtered = read_pixel(true, 1., 0., false);
    eprintln!("history red f16 bits {unfiltered} -> {filtered}");
    assert_eq!(unfiltered, 0x3400);
    assert!(filtered > unfiltered && filtered < 0x3600);
    assert_eq!(read_pixel(true, 0.25, 0., false), unfiltered, "occluder");
    assert_eq!(read_pixel(true, 1., 0.9, false), unfiltered, "fast pan");
    assert_eq!(read_pixel(true, 1., 0., true), unfiltered, "neighbourhood");
    assert!(pollster::block_on(scope.pop()).is_none());
}
