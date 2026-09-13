//! Real single-sample HDR/depth pixel regression. No window, simulated GPU or scene clock.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use cell_3d::{
    asset::{DecodedTextureMip, LocalId},
    effects::{
        AtlasFrame, BlendMode, EffectFrame, EvaluatedOutput, ParticleDraw, ParticleId, SurfaceDraw,
        SurfaceGeometry, UvTransform,
    },
};
use render::{effects::*, three_d::StaticCamera};
use std::{collections::BTreeMap, sync::Arc};
const WIDTH: u32 = 32;
fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn output(blend: BlendMode) -> EvaluatedOutput {
    EvaluatedOutput {
        texture: id("image"),
        blend,
        intensity: 1.,
        uv: UvTransform::default(),
        time_seconds: 0.,
        frame: None,
    }
}
fn particle(index: u32, z: f64, color: [f32; 4], blend: BlendMode) -> ParticleDraw {
    ParticleDraw {
        id: ParticleId {
            emitter: id("emitter"),
            cycle: 0,
            kind: 0,
            index,
        },
        position: [0., 0., z],
        size: 1.8,
        color,
        output: output(blend),
    }
}
fn resources(width: u32, height: u32, rgba8: Vec<u8>) -> EffectRenderResources {
    EffectRenderResources {
        textures: BTreeMap::from([(
            id("image"),
            Arc::new(DecodedTextureMip {
                width,
                height,
                rgba8,
            }),
        )]),
        ..Default::default()
    }
}
fn camera() -> EffectCamera {
    EffectCamera {
        scene: StaticCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            forward: [0., 0., -1.],
        },
        right: [1., 0., 0.],
        up: [0., 1., 0.],
    }
}
async fn context() -> (Arc<wgpu::Device>, wgpu::Queue) {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("effects regression requires a real GPU adapter");
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("effects GPU: {:?}", adapter.get_info());
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("effects GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    (Arc::new(device), queue)
}
async fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &EffectRenderer,
    frame: &PreparedEffects,
    depth: f32,
) -> Vec<[f32; 4]> {
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: WIDTH,
        depth_or_array_layers: 1,
    };
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("effect.test.hdr"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("effect.test.depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let color_view = color.create_view(&Default::default());
    let depth_view = depth_texture.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("effect.test.readback"),
        size: (WIDTH * WIDTH * 8) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effect.test.opaque-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.,
                        g: 0.,
                        b: 0.25,
                        a: 0.7,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(depth),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effect.test.readonly-depth-overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.encode(frame, &mut pass);
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 8),
                rows_per_image: Some(WIDTH),
            },
        },
        size,
    );
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = flume::bounded(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    #[cfg(not(target_arch = "wasm32"))]
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap().unwrap();
    let bytes = buffer.slice(..).get_mapped_range().to_vec();
    buffer.unmap();
    bytes
        .chunks_exact(8)
        .map(|pixel| {
            std::array::from_fn(|i| half(u16::from_le_bytes([pixel[i * 2], pixel[i * 2 + 1]])))
        })
        .collect()
}
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1. } else { 1. };
    let exponent = ((bits >> 10) & 31) as i32;
    let fraction = (bits & 1023) as f32 / 1024.;
    if exponent == 0 {
        sign * fraction * 2f32.powi(-14)
    } else {
        sign * (1. + fraction) * 2f32.powi(exponent - 15)
    }
}
fn near(actual: [f32; 4], expected: [f32; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 0.004),
        "{actual:?} != {expected:?}"
    );
}
async fn regression() {
    let (device, queue) = context().await;
    let mut renderer = EffectRenderer::new(device.clone(), EffectRenderLimits::default());
    let white = resources(1, 1, vec![255; 4]);
    // Our orthographic projection looks along +Z, so sort forward must also point +Z.
    let mut camera = camera();
    camera.scene.forward = [0., 0., 1.];
    camera.right = [-1., 0., 0.];
    let mut frame = EffectFrame {
        particles: vec![
            particle(2, 0.2, [0., 1., 0., 0.5], BlendMode::Alpha),
            particle(0, 0.8, [1., 1., 1., 1.], BlendMode::Alpha), // hidden by opaque depth
            particle(1, 0.4, [1., 0., 0., 0.5], BlendMode::Alpha),
        ],
        surfaces: vec![],
    };
    let prepare =
        |renderer: &mut EffectRenderer, frame: &EffectFrame, res: &EffectRenderResources| {
            renderer
                .prepare(
                    &queue,
                    &[EffectRenderInput {
                        instance_id: 1,
                        frame,
                        resources: res,
                    }],
                    camera,
                )
                .unwrap()
        };
    let first = prepare(&mut renderer, &frame, &white);
    assert_eq!(first.stats().draw_calls, 1);
    assert_eq!(first.stats().texture_upload_bytes, 4);
    let result = pixels(&device, &queue, &renderer, &first, 0.5).await;
    near(result[16 * WIDTH as usize + 16], [0.25, 0.5, 0.0625, 0.7]);
    // Frozen GPU frames are unaffected by another prepare, queue writes or an empty sample.
    frame.particles.reverse();
    let repeat = prepare(&mut renderer, &frame, &white);
    assert_eq!(repeat.stats().texture_upload_bytes, 0);
    assert_eq!(repeat.stats().geometry_upload_bytes, 0);
    assert_eq!(
        result,
        pixels(&device, &queue, &renderer, &repeat, 0.5).await
    );
    let empty = prepare(&mut renderer, &EffectFrame::default(), &white);
    assert_eq!(empty.stats().draw_calls, 0);
    assert_eq!(
        result,
        pixels(&device, &queue, &renderer, &first, 0.5).await
    );
    drop((first, repeat, empty));
    renderer.clear_unused();
    assert_eq!(renderer.resident_bytes(), (0, 0));
    // Equal-depth sorting remains deterministic across independent effect namespaces.
    let red = EffectFrame {
        particles: vec![particle(0, 0.3, [1., 0., 0., 0.5], BlendMode::Alpha)],
        surfaces: vec![],
    };
    let green = EffectFrame {
        particles: vec![particle(0, 0.3, [0., 1., 0., 0.5], BlendMode::Alpha)],
        surfaces: vec![],
    };
    let sorted = renderer
        .prepare(
            &queue,
            &[
                EffectRenderInput {
                    instance_id: 9,
                    frame: &green,
                    resources: &white,
                },
                EffectRenderInput {
                    instance_id: 2,
                    frame: &red,
                    resources: &white,
                },
            ],
            camera,
        )
        .unwrap();
    let result = pixels(&device, &queue, &renderer, &sorted, 0.5).await;
    near(result[16 * WIDTH as usize + 16], [0.25, 0.5, 0.0625, 0.7]);
    drop(sorted);
    renderer.clear_unused();
    // sRGB is decoded exactly once; additive uses opacity and preserves target alpha.
    let gray = resources(1, 1, vec![128, 128, 128, 128]);
    let frame = EffectFrame {
        particles: vec![particle(0, 0.2, [1., 0., 0., 0.5], BlendMode::Additive)],
        surfaces: vec![],
    };
    let frame = prepare(&mut renderer, &frame, &gray);
    let result = pixels(&device, &queue, &renderer, &frame, 0.5).await;
    near(
        result[16 * WIDTH as usize + 16],
        [0.21586 * (128. / 255.) * 0.5, 0., 0.25, 0.7],
    );
    drop(frame);
    renderer.clear_unused();
    // Surface quad, top-left atlas indexing and repeated scrolling confined to the blue cell.
    let atlas = resources(
        4,
        2,
        [
            255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255,
        ]
        .repeat(2),
    );
    let mut out = output(BlendMode::Alpha);
    out.frame = Some(AtlasFrame {
        columns: 2,
        rows: 1,
        index: 1,
        padding_pixels: 0,
    });
    out.uv.scale = [7., 9.];
    out.uv.scroll_per_second = [3., -2.];
    out.uv.address = cell_3d::effects::UvAddress::Repeat;
    out.time_seconds = 0.173;
    let frame = EffectFrame {
        particles: vec![],
        surfaces: vec![SurfaceDraw {
            id: id("proxy"),
            transform: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0.2, 1.],
            ],
            geometry: SurfaceGeometry::Quad { size: [1.8, 1.8] },
            color: [1.; 4],
            output: out,
        }],
    };
    let prepared = prepare(&mut renderer, &frame, &atlas);
    let result = pixels(&device, &queue, &renderer, &prepared, 0.5).await;
    for y in 4..28 {
        for x in 4..28 {
            near(result[y * WIDTH as usize + x], [0., 0., 1., 0.7]);
        }
    }
    // A failed replacement cannot displace a valid retained sample.
    let mut invalid = frame.clone();
    invalid.surfaces[0]
        .output
        .frame
        .as_mut()
        .unwrap()
        .padding_pixels = 1;
    assert!(
        renderer
            .prepare(
                &queue,
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &invalid,
                    resources: &atlas
                }],
                camera
            )
            .is_err()
    );
    assert_eq!(
        result,
        pixels(&device, &queue, &renderer, &prepared, 0.5).await
    );
    drop(prepared);
    renderer.clear_unused();
    assert_eq!(renderer.resident_bytes(), (0, 0));
    // Cylinder pivot is applied to actual geometry, including the visible inner wall.
    let surface = SurfaceDraw {
        id: id("carrier"),
        transform: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0.3, 1.],
        ],
        geometry: SurfaceGeometry::CylinderShell {
            radius: 0.2,
            height: 0.8,
            segments: 16,
            pivot: cell_3d::effects::CylinderPivot::Top,
        },
        color: [0., 1., 0., 1.],
        output: output(BlendMode::Alpha),
    };
    let cylinder = EffectFrame {
        particles: vec![],
        surfaces: vec![surface.clone()],
    };
    let prepared = prepare(&mut renderer, &cylinder, &white);
    let result = pixels(&device, &queue, &renderer, &prepared, 1.).await;
    near(result[20 * WIDTH as usize + 16], [0., 1., 0., 0.7]);
    near(result[10 * WIDTH as usize + 16], [0., 0., 0.25, 0.7]);
    drop(prepared);
    renderer.clear_unused();
    // Static Model primitive uses UV0 and caller-resolved local geometry, without its material.
    let key = EffectPrimitiveKey {
        model: id("model"),
        node: id("node"),
        primitive: id("primitive"),
    };
    let mut mesh_resources = white.clone();
    mesh_resources.primitives.insert(
        key.clone(),
        Arc::new(cell_3d::asset::DecodedPrimitive {
            positions: vec![[-0.8, -0.8, 0.], [0.8, -0.8, 0.], [0., 0.8, 0.]],
            normals: None,
            tangents: None,
            texcoords: vec![vec![[0., 1.], [1., 1.], [0.5, 0.]]],
            colors: None,
            joints: None,
            weights: None,
            indices: vec![0, 1, 2],
        }),
    );
    let mesh = EffectFrame {
        particles: vec![],
        surfaces: vec![SurfaceDraw {
            geometry: SurfaceGeometry::ModelPrimitive {
                model: key.model,
                node: key.node,
                primitive: key.primitive,
            },
            ..surface
        }],
    };
    let prepared = prepare(&mut renderer, &mesh, &mesh_resources);
    let result = pixels(&device, &queue, &renderer, &prepared, 1.).await;
    near(result[16 * WIDTH as usize + 16], [0., 1., 0., 0.7]);
    drop(prepared);
    renderer.clear_unused();
    assert_eq!(renderer.resident_bytes(), (0, 0));
    let mut tiny = EffectRenderer::new(
        device.clone(),
        EffectRenderLimits {
            max_texture_bytes: 4,
            ..Default::default()
        },
    );
    assert!(
        tiny.prepare(
            &queue,
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &atlas
            }],
            camera
        )
        .is_err()
    );
    assert_eq!(tiny.resident_bytes(), (0, 0));
    let simple = EffectFrame {
        particles: vec![particle(0, 0.2, [1., 0., 0., 1.], BlendMode::Alpha)],
        surfaces: vec![],
    };
    let retained = prepare(&mut tiny, &simple, &white);
    tiny.clear_unused();
    assert_eq!(tiny.resident_bytes().0, 4);
    assert!(
        tiny.prepare(
            &queue,
            &[EffectRenderInput {
                instance_id: 1,
                frame: &simple,
                resources: &gray
            }],
            camera
        )
        .is_err()
    );
    let result = pixels(&device, &queue, &tiny, &retained, 1.).await;
    near(result[16 * WIDTH as usize + 16], [1., 0., 0., 0.7]);
    drop(retained);
    tiny.clear_unused();
    assert_eq!(tiny.resident_bytes(), (0, 0));
    let replacement = prepare(&mut tiny, &simple, &gray);
    assert_eq!(replacement.stats().texture_upload_bytes, 4);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn effects_hdr_depth_atlas_sort_and_resource_lifetime() {
    pollster::block_on(regression());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn effects_hdr_depth_atlas_sort_and_resource_lifetime() {
    regression().await;
}
