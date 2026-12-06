use std::{sync::Arc, time::Duration};

use cell_fire::{
    engine::pool_layout::BrickSize,
    library::{
        handles::RigidTransform,
        options::{EmitterKind, EmitterOptions, SimulationOptions},
    },
};
use math::core::{Mat4, Point3, Vec3};

use super::*;
use crate::{DeviceResources, core::resource_budget::DeviceBudgetLimits};

const SIZE: u32 = 32;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const ROW_BYTES: u32 = SIZE * 8;

#[test]
#[ignore = "需要支持稀疏烟火的真实 GPU"]
fn shared_preview_composites_hdr_fire_with_the_hosts_opaque_depth() {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: OPTIONAL_FEATURES,
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let domain = DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default());
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut preview = FirePreview::new(
            domain.device(),
            domain.queue(),
            FORMAT,
            FirePreviewLimits::default(),
        )
        .unwrap();
        let mut options = SimulationOptions::default();
        options.grid.max_voxels = 65_536;
        let mut scene = FireSimulation::new(
            SimulationGrid {
                brick_size: BrickSize::Eight,
                voxel_size: 0.08,
                ..Default::default()
            },
            options,
        )
        .unwrap();
        scene
            .add_emitter(
                EmitterOptions::preset(EmitterKind::Fire),
                RigidTransform::translation([0.0, 0.65, 0.0]).unwrap(),
            )
            .unwrap();
        for _ in 0..6 {
            assert!(preview.step(&mut scene).unwrap());
        }
        assert!((preview.stats(&scene).unwrap().simulation_time - 6.0 * FIXED_DT).abs() < 1e-12);

        let visible = compose(&domain, &mut preview, &scene, 1.0);
        let occluded = compose(&domain, &mut preview, &scene, 0.0);
        assert!(visible > 0, "未遮挡时应有线性火焰颜色");
        assert_eq!(occluded, 0, "近裁剪面深度应挡住烟火");
        assert!(validation.pop().await.is_none());
    });
}

fn compose(
    domain: &DeviceResources,
    preview: &mut FirePreview,
    scene: &FireSimulation,
    opaque_depth: f32,
) -> usize {
    use wgpu::{BufferUsages, TextureFormat, TextureUsages as Usage};

    let device = domain.device();
    let extent = wgpu::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let texture = |format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("共享烟火回归目标"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: Usage::RENDER_ATTACHMENT | usage,
            view_formats: &[],
        })
    };
    let color = texture(FORMAT, Usage::COPY_SRC);
    let depth = texture(TextureFormat::Depth32Float, Usage::TEXTURE_BINDING);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(opaque_depth),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    }));
    let camera = Mat4::look_at_rh(
        Point3::new(0.0, 0.7, 3.0),
        Point3::new(0.0, 0.7, 0.0),
        Vec3::Y,
    );
    let inverse = Mat4::perspective_rh(0.75, 1.0, 0.05, 12.0)
        .mul_mat4(&camera)
        .inverse()
        .unwrap()
        .to_cols_array_2d();
    preview
        .encode(
            scene,
            &mut encoder,
            &VolumeView {
                inverse_view_projection: inverse,
                size: [SIZE; 2],
                color: &color_view,
                depth: &depth_view,
                sunlight: [0.0, 1.0, 0.0, 0.0],
                sunlight_color: [0.0; 4],
                ambient: [0.0; 4],
                material_params: [0.0; 4],
            },
        )
        .unwrap();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("共享烟火回归读回"),
        size: u64::from(ROW_BYTES * SIZE),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: Some(SIZE),
            },
        },
        extent,
    );
    domain
        .submit_tracked(encoder.finish(), domain.new_frame().unwrap())
        .unwrap();
    preview.submitted();
    let (sender, receiver) = std::sync::mpsc::channel();
    let bytes = readback.slice(..);
    bytes.map_async(wgpu::MapMode::Read, move |result| {
        sender.send(result).unwrap()
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = bytes.get_mapped_range().unwrap();
    mapped
        .chunks_exact(8)
        .filter(|pixel| pixel[..6].iter().any(|&byte| byte != 0))
        .count()
}
