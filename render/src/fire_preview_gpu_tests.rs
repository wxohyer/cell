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
const ORIGIN: [f64; 3] = [1e10, -1e10, 1e10];

fn camera(orthographic: bool, far: f32) -> StaticCamera {
    let projection = if orthographic {
        Mat4::orthographic_rh(-1.5, 1.5, -1.5, 1.5, 0.05, far)
    } else {
        Mat4::perspective_rh(0.75, 1., 0.05, far)
    };
    let view = Mat4::look_at_rh(Point3::new(0., 0., 3.), Point3::new(0., 0., 0.), Vec3::Y);
    StaticCamera {
        view_projection: projection.mul_mat4(&view).to_cols_array_2d(),
        origin: ORIGIN,
        forward: [0., 0., -1.],
    }
}

fn matrix(cols: [[f32; 4]; 4]) -> Mat4 {
    let [a, b, c, d] = cols.map(Vec4::from);
    Mat4::from_cols(a, b, c, d)
}

#[test]
fn scene_projection_round_trips_relative_positions_and_rejects_invalid_transforms() {
    let mut anchor = [
        [0., 0.5, 0., 0.],
        [-1., 0., 0., 0.],
        [0.25, 0., -1.5, 0.],
        [ORIGIN[0] + 0.625, ORIGIN[1] - 0.125, ORIGIN[2], 1.],
    ];
    for ortho in [true, false] {
        let camera = camera(ortho, 12.);
        let (inverse, sun) = scene_projection(camera, anchor).unwrap();
        let local = Vec4::new(0.5, 0.5, 0.25, 1.);
        let relative = Vec4::new(0.1875, 0.125, -0.375, 1.);
        let clip = matrix(camera.view_projection).mul_vec4(relative);
        let recovered = matrix(inverse).mul_vec4(clip / clip.w);
        assert!((recovered / recovered.w - local).length() < 1e-4);
        assert!((sun[..3].iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 1e-6);
        assert!(
            scene_projection(
                StaticCamera {
                    view_projection: [[0.; 4]; 4],
                    ..camera
                },
                anchor
            )
            .is_err()
        );
    }
    anchor[0] = [0.; 4];
    assert!(scene_projection(camera(true, 12.), anchor).is_err());
}

#[derive(Clone, Copy)]
struct SceneDraw {
    camera: StaticCamera,
    tint: [f32; 4],
    mask_left: bool,
}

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

        let visible = compose(&domain, &mut preview, &scene, 1.0, None);
        let occluded = compose(&domain, &mut preview, &scene, 0.0, None);
        assert!(visible.iter().any(|p| p[0] > 0), "未遮挡时应有线性火焰颜色");
        assert!(
            occluded.iter().all(|p| *p == [0; 3]),
            "近裁剪面深度应挡住烟火"
        );
        for ortho in [false, true] {
            let mut options = scene.options();
            options.rendering.half_resolution = !ortho;
            scene.configure(options).unwrap();
            let draw = SceneDraw {
                camera: camera(ortho, 12.),
                tint: [2., 0., 0., 0.75],
                mask_left: false,
            };
            let mut render = |draw| compose(&domain, &mut preview, &scene, 1., Some(draw));
            let open = render(draw);
            let masked = render(SceneDraw {
                mask_left: true,
                ..draw
            });
            let mut lit = [0; 2];
            for (i, &rgb) in open.iter().enumerate() {
                let side = usize::from(i % SIZE as usize >= SIZE as usize / 2);
                assert_eq!(rgb[1..], [0, 0], "实例色应仅保留红色");
                if rgb[0] > 0 {
                    lit[side] += 1;
                }
                assert_eq!(masked[i], if side == 0 { [0; 3] } else { rgb });
            }
            assert!(
                lit.iter().all(|&count| count > 0),
                "旋转后的烟火应跨过遮挡边界 {lit:?}"
            );
            let transparent = render(SceneDraw {
                tint: [1., 1., 1., 0.],
                ..draw
            });
            assert!(transparent.iter().all(|p| *p == [0; 3]));
            let clipped = render(SceneDraw {
                camera: camera(ortho, 1.5),
                ..draw
            });
            assert!(clipped.iter().all(|p| *p == [0; 3]), "烟火超出远裁剪面");

            // 让不透明平面穿过发射器中心，前半段仍然必须贡献辐亮度。
            let plane = matrix(draw.camera.view_projection).mul_vec4(Vec4::new(0., 0., 0., 1.));
            let inside = compose(&domain, &mut preview, &scene, plane.z / plane.w, Some(draw));
            assert!(
                open.iter()
                    .zip(&inside)
                    .any(|(full, part)| part[0] > 0 && part[0] < full[0]),
                "体积内部深度应截断射线积分"
            );
        }
        assert!(validation.pop().await.is_none());
    });
}

fn compose(
    domain: &DeviceResources,
    preview: &mut FirePreview,
    scene: &FireSimulation,
    opaque_depth: f32,
    draw: Option<SceneDraw>,
) -> Vec<[u16; 3]> {
    let pixels = compose_with(domain, opaque_depth, |encoder, color_view, depth_view| {
        let device = domain.device();
        if let Some(draw) = draw {
            if draw.mask_left {
                let plane =
                    matrix(draw.camera.view_projection).mul_vec4(Vec4::new(0., 0., 1.5, 1.));
                mask_left(device, encoder, depth_view, plane.z / plane.w);
            }
            let anchor = [
                [0., 0.75, 0., 0.],
                [-1., 0., 0., 0.],
                [0., 0., 0.8, 0.],
                [ORIGIN[0] + 0.7, ORIGIN[1], ORIGIN[2], 1.],
            ];
            preview
                .encode_transformed(
                    scene,
                    encoder,
                    draw.camera,
                    anchor,
                    draw.tint,
                    color_view,
                    depth_view,
                )
                .unwrap();
        } else {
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
                    encoder,
                    &VolumeView {
                        inverse_view_projection: inverse,
                        size: [SIZE; 2],
                        color: color_view,
                        depth: depth_view,
                        sunlight: [0.0, 1.0, 0.0, 0.0],
                        sunlight_color: [0.0; 4],
                        ambient: [0.0; 4],
                        material_params: [0.0; 4],
                    },
                )
                .unwrap();
        }
    });
    preview.submitted();
    pixels
}

fn compose_with(
    domain: &DeviceResources,
    opaque_depth: f32,
    encode: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
) -> Vec<[u16; 3]> {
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
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    a: 0.25,
                    ..wgpu::Color::BLACK
                }),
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
    encode(&mut encoder, &color_view, &depth_view);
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
    let (sender, receiver) = std::sync::mpsc::channel();
    let bytes = readback.slice(..);
    bytes.map_async(wgpu::MapMode::Read, move |result| {
        sender.send(result).unwrap()
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(
                if std::env::var_os("CELL_LIGHT_QA_TIMEOUT_SECS").is_some() {
                    180
                } else {
                    10
                },
            )),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = bytes.get_mapped_range().unwrap();
    mapped
        .chunks_exact(8)
        .map(|pixel| {
            assert_eq!(
                u16::from_le_bytes([pixel[6], pixel[7]]),
                0x3400,
                "保留宿主 alpha"
            );
            std::array::from_fn(|i| u16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]))
        })
        .collect()
}

// 在左半屏绘制投影到给定深度的真实不透明平面。右侧保留宿主清屏深度。
fn mask_left(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    depth: f32,
) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("烟火遮挡回归"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                r#"
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
                let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
                return vec4f(p * 2. - 1., {depth}, 1.);
            }}"#
            )
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("烟火遮挡回归"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });
    pass.set_pipeline(&pipeline);
    pass.set_scissor_rect(0, 0, SIZE / 2, SIZE);
    pass.draw(0..3, 0..1);
}

/// Exercise real sparse fields at one frozen step. Reverse the GPU slots
/// themselves so the host's stable admission order cannot mask an order bug.
#[test]
#[ignore = "需要支持稀疏烟火的 GPU 及 HDR 回读"]
fn fire_joint_camera_mixes_coincident_disjoint_and_mirrored_domains() {
    use cell_fire::library::scene_volume_renderer::joint::JointVolumeRenderer;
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
        let mut joint = JointVolumeRenderer::new(domain.device(), domain.queue()).unwrap();
        let mut solvers = Vec::new();
        for _ in 0..4 {
            let mut preview = FirePreview::new(
                domain.device(),
                domain.queue(),
                FORMAT,
                FirePreviewLimits::default(),
            )
            .unwrap();
            let mut options = SimulationOptions::default();
            options.grid.max_voxels = 65_536;
            options.flame.brightness = 0.;
            options.smoke.color = [0.5; 3];
            options.rendering.ray_steps = 64;
            let mut scene = FireSimulation::new(
                SimulationGrid {
                    brick_size: BrickSize::Eight,
                    voxel_size: 0.08,
                    seed: 202602,
                    ..Default::default()
                },
                options,
            )
            .unwrap();
            let mut smoke = EmitterOptions::preset(EmitterKind::Smoke);
            smoke.emission.heat = 0.;
            scene
                .add_emitter(smoke, RigidTransform::translation([0., 0.65, 0.]).unwrap())
                .unwrap();
            for _ in 0..6 {
                assert!(preview.step(&mut scene).unwrap());
            }
            solvers.push((preview, scene));
        }
        for (count, ortho, half, spacing, z) in [
            (2, false, false, 0., 0.), // exact overlap
            (2, true, true, 0.13, 0.),
            (2, true, false, 0.70, 0.),    // separated
            (4, false, true, 0.10, 0.),    // mirrored non-uniform scales
            (4, false, false, 0.05, 2.95), // near plane inside smoke
        ] {
            let camera = camera(ortho, 12.);
            let mut sample = |reverse: bool, mask: bool| {
                let pixels = compose_with(&domain, 1., |encoder, color, depth| {
                    if mask {
                        mask_left(domain.device(), encoder, depth, 0.);
                    }
                    let mut media = Vec::new();
                    for (i, (preview, scene)) in solvers.iter_mut().take(count).enumerate() {
                        let mut options = scene.options();
                        options.rendering.half_resolution = half;
                        scene.configure(options).unwrap();
                        preview.begin_scene_frame();
                        let tint = if i % 2 == 0 {
                            [1., 0., 0., 1.]
                        } else {
                            [0., 0., 1., 1.]
                        };
                        let x = if i % 2 == 0 { spacing } else { -spacing };
                        let anchor = [
                            [if i < 2 { 1. } else { -0.8 }, 0., 0., 0.],
                            [0., 1., 0., 0.],
                            [0., 0., if i < 2 { 1. } else { 1.5 }, 0.],
                            [ORIGIN[0] + x, ORIGIN[1] - 0.65, ORIGIN[2] + z, 1.],
                        ];
                        media.push(
                            preview
                                .prepare_joint_transformed(
                                    scene,
                                    encoder,
                                    camera,
                                    anchor,
                                    tint,
                                    color,
                                    depth,
                                    Some(64),
                                )
                                .unwrap()
                                .unwrap(),
                        );
                    }
                    if reverse {
                        media.reverse();
                    }
                    joint
                        .encode(
                            encoder,
                            scene_inverse(camera).unwrap().to_cols_array_2d(),
                            color,
                            depth,
                            &media,
                        )
                        .unwrap();
                });
                for (preview, _) in solvers.iter_mut().take(count) {
                    preview.submitted();
                }
                pixels
            };
            let open = sample(false, false);
            let reversed = sample(true, false);
            let masked = sample(false, true);
            let mut overlap = 0;
            let mut max_ulp = [0; 2];
            for (i, (&rgb, &other)) in open.iter().zip(&reversed).enumerate() {
                let both = rgb[0] > 0 && rgb[2] > 0;
                overlap += usize::from(both);
                for c in 0..3 {
                    assert!(rgb[c] < 0x7c00, "非有限或负辐亮度");
                    let error = &mut max_ulp[usize::from(!both)];
                    *error = (*error).max(rgb[c].abs_diff(other[c]));
                }
                if spacing == 0. {
                    assert_eq!(rgb[0], rgb[2], "重合的红蓝烟必须对称");
                }
                assert_eq!(
                    masked[i],
                    if i % (SIZE as usize) < SIZE as usize / 2 {
                        [0; 3]
                    } else {
                        rgb
                    }
                );
            }
            eprintln!(
                "joint domains={count} ortho={ortho} half={half} x={spacing} z={z} overlap={overlap} max_ulp[overlap,edge]={max_ulp:?}"
            );
            assert!(
                max_ulp.iter().all(|&x| x <= 2),
                "反转槽位后重叠区或边缘颜色变化"
            );
            if spacing < 0.5 {
                assert!(overlap > 0);
            } else {
                assert_eq!(overlap, 0);
                assert!(open.iter().any(|rgb| rgb[0] > 0) && open.iter().any(|rgb| rgb[2] > 0));
            }
        }
        assert!(validation.pop().await.is_none());
    });
}
