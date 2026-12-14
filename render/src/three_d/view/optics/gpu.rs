//! Native GPU regression for independent switches, stable pausing, foreground,
//! letterbox and scene alpha. Uses engine simulation and Rgba16Float readback.
use super::*;
use cell_fire::{
    engine::{
        pool_layout::{BrickSize, GridDivisor},
        sparse_fluid::SparseFluid,
    },
    library::{
        fire_simulation::{FIXED_DT, FireSimulation, SimulationBackend},
        handles::RigidTransform,
        options::{EmitterKind, EmitterOptions, SimulationGrid, SimulationOptions},
        scene_volume_renderer::{SceneVolumeRenderer, VolumeView},
    },
};
use math::core::{Mat4, Point3, Vec3};

const EDGE: u32 = 64;
const IMAGE: (u32, u32) = (EDGE, EDGE);
const ROW: u32 = EDGE * 8;
const LAYOUT: wgpu::TexelCopyBufferLayout = wgpu::TexelCopyBufferLayout {
    offset: 0,
    bytes_per_row: Some(ROW),
    rows_per_image: Some(EDGE),
};

fn mask_left(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(POST.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("fullscreen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Format::Depth32Float,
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
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });
    pass.set_pipeline(&pipeline);
    pass.set_scissor_rect(0, 0, EDGE / 2, EDGE);
    pass.draw(0..3, 0..1);
}

fn capture(name: &str, values: &[[u16; 4]]) {
    let Some(path) = std::env::var_os("CELL_LIGHT_QA") else {
        return;
    };
    // RGB here is nonnegative, finite binary16. Save linear bytes as well as
    // one shared diagnostic mapping, independent of the author's exposure.
    let base = std::path::Path::new(&path).join(format!("optics-{name}"));
    std::fs::write(
        base.with_extension("rgba16f"),
        bytemuck::cast_slice::<[u16; 4], u8>(values),
    )
    .unwrap();
    let map = |v: u16| {
        let exponent = i32::from(v >> 10);
        assert!(exponent < 31);
        let linear = if exponent == 0 {
            f32::from(v) / 16777216.
        } else {
            (1. + f32::from(v & 1023) / 1024.) * 2f32.powi(exponent - 15)
        };
        (255. * (linear / (1. + linear)).sqrt()).round() as u8
    };
    ::image::RgbImage::from_fn(EDGE, EDGE, |x, y| {
        let [r, g, b, _] = values[(y * EDGE + x) as usize];
        ::image::Rgb([map(r), map(g), map(b)])
    })
    .save(base.with_extension("png"))
    .unwrap();
}

#[test]
#[ignore = "requires sparse fire GPU and HDR readback"]
fn fire_optics_checkerboard_heat_bloom_and_flow() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        println!("{:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: crate::fire_preview::OPTIONAL_FEATURES,
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let grid = SimulationGrid {
            seed: 37,
            brick_size: BrickSize::Eight,
            voxel_size: 0.08,
            smoke_divisor: GridDivisor::Half,
            ..Default::default()
        };
        let mut backend = SparseFluid::new(&device, &queue, grid, 128, 128).unwrap();
        let mut options = SimulationOptions::default();
        options.grid.max_voxels = 65_536;
        options.rendering.half_resolution = false;
        let mut scene = FireSimulation::new(grid, options).unwrap();
        let mut emitter = EmitterOptions::preset(EmitterKind::Smoke);
        emitter.emission.heat = 6.;
        scene
            .add_emitter(
                emitter,
                RigidTransform::translation([0., 0.65, 0.]).unwrap(),
            )
            .unwrap();
        for _ in 0..6 {
            assert!(scene.update(FIXED_DT, &mut backend).unwrap());
        }
        let mut renderer = SceneVolumeRenderer::with_write_mask(
            &device,
            &queue,
            Format::Rgba16Float,
            None,
            wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE,
        )
        .unwrap();
        let heat = Heat::new(&device, IMAGE);
        let bloom = Bloom::new(&device, IMAGE);
        let hdr = image(
            &device,
            "checker",
            IMAGE,
            Format::Rgba16Float,
            Usage::RENDER_ATTACHMENT | Usage::COPY_SRC | Usage::COPY_DST,
        );
        let depth = image(
            &device,
            "occluder",
            IMAGE,
            Format::Depth32Float,
            Usage::RENDER_ATTACHMENT,
        );
        let camera = Mat4::look_at_rh(
            Point3::new(0., 0.65, 3.),
            Point3::new(0., 0.65, 0.),
            Vec3::Y,
        );
        let inverse = Mat4::orthographic_rh(-1., 1., -1., 1., 0.05, 12.)
            .mul_mat4(&camera)
            .inverse()
            .unwrap()
            .to_cols_array_2d();
        let volume = VolumeView {
            inverse_view_projection: inverse,
            size: [EDGE; 2],
            color: &hdr,
            depth: &depth,
            sunlight: [0., 1., 0., 0.],
            sunlight_color: [0.; 4],
            ambient: [0.3; 4],
            material_params: [0.; 4],
        };
        let board = (0..EDGE * EDGE)
            .map(|i| {
                let (x, y) = (i % EDGE, i / EDGE);
                let rgb: u16 = if x == 52 && y == 10 {
                    0x4c00
                }
                // 16.0
                else if !(8..56).contains(&y) {
                    0
                } else if (x / 3 + y / 3) % 2 == 0 {
                    0x3a00
                } else {
                    0x2800
                };
                [rgb, rgb, rgb, 0x3400]
            })
            .collect::<Vec<_>>();
        let mut render = |name: &str, thermal: bool, detail: f32, glow: bool, empty: bool| {
            queue.write_texture(
                hdr.texture().as_image_copy(),
                bytemuck::cast_slice(&board),
                LAYOUT,
                hdr.texture().size(),
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            mask_left(&device, &mut encoder, &depth);
            renderer.set_flow_detail(backend.velocity(), detail);
            if thermal {
                let mut sources = vec![];
                if !empty {
                    sources.push(
                        renderer
                            .prepare_heat(
                                &queue,
                                &mut encoder,
                                &backend.render_source(),
                                grid,
                                options,
                                volume.sunlight,
                                inverse,
                                1.0,
                            )
                            .unwrap()
                            .unwrap(),
                    );
                }
                heat.project(&device, &mut encoder, &sources, &depth);
                heat.snapshot(&mut encoder, &hdr);
                heat.refract(&device, &mut encoder, &hdr, &depth);
            }
            if !empty {
                scene
                    .encode_volume(&queue, &mut encoder, &backend, &mut renderer, &volume)
                    .unwrap();
            }
            if glow {
                let params = bloom.params(&device, Default::default(), Some([0., 8., 64., 48.]));
                for down in [true, false] {
                    bloom.encode(&device, &mut encoder, &hdr, &params, down);
                }
            }
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(ROW * EDGE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                hdr.texture().as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: LAYOUT,
                },
                hdr.texture().size(),
            );
            queue.submit(Some(encoder.finish()));
            renderer.submitted();
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels =
                bytemuck::cast_slice::<u8, [u16; 4]>(&slice.get_mapped_range().unwrap()).to_vec();
            assert!(pixels.iter().all(|p| p[3] == 0x3400), "host alpha");
            capture(name, &pixels);
            pixels
        };
        let base = render("base", false, 0., false, false);
        let hot = render("heat", true, 0., false, false);
        let fine = render("detail", false, 0.25, false, false);
        let bright = render("bloom", false, 0., true, false);
        let all = render("all", true, 0.25, true, false);
        for (name, image) in [
            ("heat", &hot),
            ("detail", &fine),
            ("bloom", &bright),
            ("all", &all),
        ] {
            let changed = image.iter().zip(&base).filter(|(a, b)| a != b).count();
            println!("{name} changed {changed} pixels");
            assert!(changed > 8);
        }
        for (i, pixel) in base.iter().enumerate() {
            let x = i as u32 % EDGE;
            let y = i as u32 / EDGE;
            if x < EDGE / 2 {
                assert_eq!(&hot[i], pixel, "foreground");
            }
            if !(8..56).contains(&y) {
                assert_eq!(&bright[i], pixel, "letterbox");
            }
        }
        assert!(bright[10 * 64 + 53][0] > base[10 * 64 + 53][0], "HDR halo");
        assert_eq!(all, render("paused", true, 0.25, true, false));
        assert_eq!(base, render("reset", false, 0., false, false));
        assert_eq!(board, render("cleared", true, 0., false, true));
        assert_eq!(backend.render_source().step, 6);
    });
}

/// Exercise actual target admission, exposure, display mapping and frame pins.
#[test]
#[ignore = "requires a native GPU adapter"]
fn fire_optics_bloom_resize_exposure_and_fallback() {
    use crate::{RenderContext, UiMeshRenderer, three_d::PreviewDisplay};
    use cell_graphics::paint_image::ExternalImageId;
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let ctx = RenderContext::new(instance, device, queue, None, None);
        let renderer = StaticSceneRenderer::new(&ctx, Default::default());
        let mut view = StaticSceneView::new(&renderer, Default::default());
        view.set_edge_antialiasing(false);
        view.set_preview_display(PreviewDisplay {
            content_size: Some((128, 128)),
            ..Default::default()
        })
        .unwrap();
        view.set_fire_optics(FireOptics {
            bloom_threshold: 0.25,
            bloom_knee: 0.1,
            bloom_intensity: 0.5,
            ..Default::default()
        });
        let camera = StaticCamera {
            view_projection: Mat4::IDENTITY.to_cols_array_2d(),
            origin: [0.; 3],
            forward: [0., 0., -1.],
        };
        let format = Format::Rgba8UnormSrgb;
        for size in [(35u32, 55u32), (61, 85)] {
            let (w, h) = size;
            let output = UiMeshRenderer::new_with_format(&ctx, format)
                .external_images_mut()
                .create_target(ExternalImageId::new(), w, h, format)
                .unwrap();
            let required = pixels(size) * 8;
            let mut sample = |gain, light, glow, limited| {
                view.limits.max_hdr_bytes = required + if limited { 0 } else { bloom_bytes(size) };
                view.set_shading(ShadingSettings {
                    mode: ShadingMode::Scene,
                    exposure: gain,
                    tone_mapping: false,
                });
                view.set_bloom(glow);
                let mut encoder = ctx.device().create_command_encoder(&Default::default());
                renderer
                    .encode(
                        &mut view,
                        &mut encoder,
                        &output,
                        camera,
                        [light, light, light, 1.],
                    )
                    .unwrap();
                let stats = view.stats();
                assert_eq!(stats.bloom_budget_limited, glow && limited);
                assert_eq!(
                    stats.bloom_bytes,
                    if glow && !limited {
                        bloom_bytes(size)
                    } else {
                        0
                    }
                );
                let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: u64::from(256 * h),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                encoder.copy_texture_to_buffer(
                    output.texture().as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            bytes_per_row: Some(256),
                            ..Default::default()
                        },
                    },
                    output.texture().size(),
                );
                let mut pins = ctx.device_resources().new_frame().unwrap();
                renderer.pin_frame(&mut pins).unwrap();
                view.pin_frame(&mut pins).unwrap();
                output.pin_frame(&mut pins).unwrap();
                ctx.device_resources()
                    .submit_tracked(encoder.finish(), pins)
                    .unwrap();
                let slice = readback.slice(..);
                slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
                ctx.device()
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                let data = slice.get_mapped_range().unwrap();
                (data[0], data[((h / 2) * 256 + (w / 2) * 4) as usize])
            };
            let mut previous = 0;
            for gain in [0.4, 1.] {
                let base = sample(gain, 0.5, false, false);
                let bright = sample(gain, 0.5, true, false);
                assert_eq!(base.0, bright.0, "letterbox unchanged");
                assert!(bright.1 > base.1 && base.1 > previous, "exposure and gain");
                assert_eq!(
                    sample(gain, 0.5, true, true),
                    base,
                    "base survives budget pressure"
                );
                assert_eq!(
                    sample(gain, 0.0001, true, false),
                    sample(gain, 0.0001, false, false),
                    "no dark glow"
                );
                previous = base.1;
            }
        }
    });
}
