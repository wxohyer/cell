//! Real single-sample HDR/depth pixel regression. No window, simulated GPU or scene clock.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use cell_3d::{
    asset::*,
    effects::{
        AtlasFrame, BlendMode, EffectFrame, EvaluatedOutput, ParticleDraw, ParticleId, SurfaceDraw,
        SurfaceGeometry, UvTransform,
    },
    projection::{PrimitiveKey, ResourceVersion, Versioned, project_static_model},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use render::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, FrameResourceLimits},
    resource_budget::{ConsumerBudgetLimits, ConsumerKind, ResourceBudgetError, ResourceClass},
    upload_scheduler::{UploadPumpReport, UploadScheduler},
};
use render::{
    RenderContext,
    effects::*,
    three_d::{SceneRenderSource, StaticCamera, StaticSceneRenderer},
};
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
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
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
async fn managed_context() -> Arc<DeviceResources> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("managed FX needs real GPU");
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    DeviceResources::new(instance, device, queue, Default::default())
}
fn managed_renderer(domain: &Arc<DeviceResources>, bytes: u64) -> EffectRenderer {
    let consumer = domain
        .budget()
        .register_consumer(
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: bytes,
                max_resources: 128,
            },
        )
        .unwrap();
    EffectRenderer::with_consumer(domain.clone(), Default::default(), consumer).unwrap()
}
fn managed_camera() -> EffectCamera {
    let mut camera = camera();
    camera.scene.forward = [0., 0., 1.];
    camera.right = [-1., 0., 0.];
    camera
}
fn one_particle() -> EffectFrame {
    EffectFrame {
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
        particles: vec![particle(0, 0.2, [1.; 4], BlendMode::Alpha)],
        surfaces: vec![],
    }
}
async fn managed_pixels(
    domain: &DeviceResources,
    renderer: &EffectRenderer,
    frame: &PreparedEffects,
) -> Vec<[f32; 4]> {
    pixels_in_domain(
        domain.device(),
        domain.queue(),
        renderer,
        frame,
        1.,
        Some(domain),
    )
    .await
}
async fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &EffectRenderer,
    frame: &PreparedEffects,
    depth: f32,
) -> Vec<[f32; 4]> {
    pixels_in_domain(device, queue, renderer, frame, depth, None).await
}
async fn pixels_in_domain(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &EffectRenderer,
    frame: &PreparedEffects,
    depth: f32,
    domain: Option<&render::core::device_resources::DeviceResources>,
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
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
    if frame.has_volumes() {
        renderer
            .encode_with_depth(frame, &mut encoder, &color_view, &depth_view)
            .unwrap();
    } else {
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
    if let Some(domain) = domain {
        let mut pins = domain.new_frame().unwrap();
        frame.pin_frame(&mut pins).unwrap();
        domain.submit_tracked(encoder.finish(), pins).unwrap();
    } else {
        queue.submit(Some(encoder.finish()));
    }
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
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    bytes
        .as_chunks::<8>()
        .0
        .iter()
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
        particles: vec![particle(0, 0.3, [1., 0., 0., 0.5], BlendMode::Alpha)],
        surfaces: vec![],
    };
    let green = EffectFrame {
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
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

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn managed_fx_shares_immutable_data_but_keeps_frozen_cameras_and_frame_leases() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut first = managed_renderer(&domain, 1024 * 1024);
    let mut second = managed_renderer(&domain, 1024 * 1024);
    let a = resources(1, 1, vec![255; 4]);
    let b = resources(1, 1, vec![255; 4]); // Equal content, deliberately different Arc identity.
    let frame = one_particle();
    let camera = managed_camera();
    let before = first
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &a,
            }],
            camera,
        )
        .unwrap();
    assert_eq!(before.stats().texture_upload_bytes, 4);
    assert!(before.stats().geometry_upload_bytes > 0);
    let old_pixels = managed_pixels(&domain, &first, &before).await;
    near(old_pixels[16 * WIDTH as usize + 16], [1., 1., 1., 0.7]);
    let mut moved = camera;
    moved.scene.view_projection[3][0] = 0.8;
    let other = second
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 2,
                frame: &frame,
                resources: &b,
            }],
            moved,
        )
        .unwrap();
    assert_eq!(other.stats().texture_upload_bytes, 0);
    assert_eq!(other.stats().geometry_upload_bytes, 0);
    let moved_pixels = managed_pixels(&domain, &second, &other).await;
    assert_ne!(old_pixels, moved_pixels);
    assert_eq!(managed_pixels(&domain, &first, &before).await, old_pixels);
    let private_bytes = before.stats().frame_upload_bytes + other.stats().frame_upload_bytes;
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Instance],
        private_bytes
    );
    assert_eq!(domain.budget().stats().by_class[&ResourceClass::Texture], 4);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Geometry],
        before.stats().geometry_bytes
    );

    let pools = first.shared_pool_stats().unwrap();
    let new_image = resources(1, 1, vec![0, 255, 0, 255]);
    let mut invalid = frame.clone();
    let mut late = particle(1, 0.3, [1.; 4], BlendMode::Alpha);
    late.color[0] = f32::NAN;
    invalid.particles.push(late);
    assert!(
        first
            .prepare_managed(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &invalid,
                    resources: &new_image
                }],
                camera
            )
            .is_err()
    );
    assert_eq!(
        first.shared_pool_stats().unwrap(),
        pools,
        "late validation must precede all GPU creation"
    );
    assert_eq!(managed_pixels(&domain, &first, &before).await, old_pixels);

    let mut pins = domain.new_frame().unwrap();
    before.pin_frame(&mut pins).unwrap();
    let receipt = pins.submit().unwrap(); // Deterministic simulated outstanding frame.
    drop(before);
    drop(other);
    first.clear_unused();
    second.clear_unused();
    assert!(
        domain
            .budget()
            .stats()
            .by_class
            .get(&ResourceClass::Instance)
            .copied()
            .unwrap_or(0)
            >= private_bytes / 2
    );
    assert_eq!(domain.budget().stats().by_class[&ResourceClass::Texture], 4);
    assert!(receipt.complete());
    first.clear_unused();
    second.clear_unused();
    assert!(scope.pop().await.is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn managed_fx_shares_immutable_data_but_keeps_frozen_cameras_and_frame_leases_native() {
    pollster::block_on(
        managed_fx_shares_immutable_data_but_keeps_frozen_cameras_and_frame_leases(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn managed_fx_batch_budget_rejection_preserves_prior_frame_without_new_uploads() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let white = resources(1, 1, vec![255; 4]);
    let frame = one_particle();
    let camera = managed_camera();
    let mut probe = managed_renderer(&domain, 1024 * 1024);
    let sample = probe
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &white,
            }],
            camera,
        )
        .unwrap();
    let cost = sample.stats().texture_bytes
        + sample.stats().geometry_bytes
        + sample.stats().frame_upload_bytes;
    managed_pixels(&domain, &probe, &sample).await;
    drop(sample);
    drop(probe);
    let mut renderer = managed_renderer(&domain, cost + 4);
    let old = renderer
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &white,
            }],
            camera,
        )
        .unwrap();
    let previous = managed_pixels(&domain, &renderer, &old).await;
    let pools = renderer.shared_pool_stats().unwrap();
    let green = resources(1, 1, vec![0, 255, 0, 255]);
    let error = renderer
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &green,
            }],
            camera,
        )
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            EffectRenderError::ResourceBudget(ResourceBudgetError::ConsumerBudgetExceeded)
        ),
        "{error}"
    );
    assert_eq!(renderer.shared_pool_stats().unwrap(), pools);
    assert_eq!(domain.budget().stats().reservations, 0);
    assert_eq!(managed_pixels(&domain, &renderer, &old).await, previous);
    assert!(scope.pop().await.is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn managed_fx_batch_budget_rejection_preserves_prior_frame_without_new_uploads_native() {
    pollster::block_on(
        managed_fx_batch_budget_rejection_preserves_prior_frame_without_new_uploads(),
    );
}

/// Canonical two-level texture and static triangle, prepared through the authoritative decoder.
/// Static and FX consume the same immutable proofs with different binding/vertex layouts.
struct CanonicalFxFixture {
    model: Versioned<ModelAsset>,
    material: Versioned<MaterialAsset>,
    texture: Versioned<TextureAsset>,
    primitive: Arc<VerifiedPrimitive>,
    mips: Arc<VerifiedTextureMips>,
}
impl CanonicalFxFixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(8_200_000);
        let mut version = || ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let model_version = version();
        let material_version = version();
        let texture_version = version();
        let mut bytes = Vec::new();
        let mut append = |format: ElementFormat, data: Vec<u8>| {
            let offset = bytes.len() as u64;
            let len = data.len() as u64;
            bytes.extend(data);
            TypedStream {
                format,
                count: 3,
                stride: format.size() as u32,
                chunks: vec![BlobSpan {
                    role: "geometry".into(),
                    offset,
                    len,
                }],
            }
        };
        let positions = append(
            ElementFormat::F32x3,
            [-0.8_f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let uv = append(
            ElementFormat::F32x2,
            [0_f32, 1., 1., 1., 0.5, 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let indices = append(
            ElementFormat::U32,
            [0_u32, 1, 2]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        let model = ModelAsset {
            lighting: None,
            skinning: None,
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: id("node"),
                name: "Shared proxy".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(id("mesh")),
            }],
            meshes: vec![ModelMesh {
                id: id("mesh"),
                primitives: vec![MeshPrimitive {
                    id: id("primitive"),
                    positions,
                    normals: None,
                    tangents: None,
                    texcoords: vec![uv],
                    colors: None,
                    indices,
                    material_slot: None,
                    joints: None,
                    weights: None,
                    bounds: Bounds {
                        min: [-1., -1., 0.],
                        max: [1., 1., 0.],
                    },
                }],
            }],
            material_slots: vec![],
            thumbnail_view: Default::default(),
        };
        let primitive = Arc::new(
            model
                .decode_verified_primitive(&id("primitive"), 1024, |_| Some(bytes.as_slice()))
                .unwrap(),
        );
        let pixels = [[255, 0, 0, 255].repeat(4), vec![0, 255, 0, 255]].concat();
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: pixels.len() as u64,
            }],
            mips: vec![
                TextureMip {
                    width: 2,
                    height: 2,
                    chunks: vec![BlobSpan {
                        role: "pixels".into(),
                        offset: 0,
                        len: 16,
                    }],
                },
                TextureMip {
                    width: 1,
                    height: 1,
                    chunks: vec![BlobSpan {
                        role: "pixels".into(),
                        offset: 16,
                        len: 4,
                    }],
                },
            ],
        };
        let mips = Arc::new(
            texture
                .decode_verified_mips(1024, |_| Some(pixels.as_slice()))
                .unwrap(),
        );
        let material = MaterialAsset {
            model: MaterialModel::Unlit { color: [1.; 4] },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![TextureBinding {
                id: id("base"),
                texture: AssetRef {
                    asset: texture_version.asset,
                    revision: Some(texture_version.revision),
                },
                usage: TextureUsage::BaseColor,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgba,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::ClampToEdge,
                    wrap_v: WrapMode::ClampToEdge,
                    min: FilterMode::Nearest,
                    mag: FilterMode::Nearest,
                    mip: None,
                },
            }],
        };
        Self {
            model: Versioned {
                version: model_version,
                document: model,
            },
            material: Versioned {
                version: material_version,
                document: material,
            },
            texture: Versioned {
                version: texture_version,
                document: texture,
            },
            primitive,
            mips,
        }
    }
    fn fx_resources(&self) -> EffectRenderResources {
        let key = EffectPrimitiveKey {
            model: id("proxy"),
            node: id("node"),
            primitive: id("primitive"),
        };
        EffectRenderResources {
            textures: BTreeMap::from([(id("image"), self.mips[0].clone())]),
            verified_textures: BTreeMap::from([(id("image"), self.mips.clone())]),
            primitives: BTreeMap::from([(key.clone(), self.primitive.decoded_arc())]),
            verified_primitives: BTreeMap::from([(key, self.primitive.clone())]),
        }
    }
}
impl SceneRenderSource for CanonicalFxFixture {
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        [
            self.model.version,
            self.material.version,
            self.texture.version,
        ]
        .into_iter()
        .find(|v| v.asset == r.asset && r.revision.is_none_or(|revision| revision == v.revision))
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        (v == self.model.version).then_some(&self.model.document)
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        (v == self.material.version).then_some(&self.material.document)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        (v == self.texture.version).then_some(&self.texture.document)
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
    fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        (k.model == self.model.version && k.primitive == id("primitive"))
            .then(|| self.primitive.clone())
    }
    fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        (v == self.texture.version).then(|| self.mips.clone())
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn managed_fx_shares_static_full_mips_and_verified_proxy_without_proof_bypass() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = CanonicalFxFixture::new();
    let context = RenderContext::from_device_resources(domain.clone(), None, None);
    let mut mesh_renderer = StaticSceneRenderer::new(&context, Default::default());
    let mut projection =
        project_static_model(&fixture.model, Default::default(), &|| false).unwrap();
    for draw in &mut projection.draws {
        draw.material = Some(AssetRef {
            asset: fixture.material.version.asset,
            revision: Some(fixture.material.version.revision),
        });
    }
    mesh_renderer.update_model(&projection, &fixture).unwrap();
    assert_eq!(mesh_renderer.stats().texture_upload_bytes, 20);
    let mut first = managed_renderer(&domain, 1024 * 1024);
    let mut second = managed_renderer(&domain, 1024 * 1024);
    let resources = fixture.fx_resources();
    let mut tiny = one_particle();
    tiny.particles[0].size = 0.03;
    tiny.particles[0].position = [0.03125, -0.03125, 0.2]; // Covers the exact center of pixel (16,16).
    let prepared = first
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &tiny,
                resources: &resources,
            }],
            managed_camera(),
        )
        .unwrap();
    assert_eq!(
        prepared.stats().texture_upload_bytes,
        0,
        "same canonical full chain must share Static's allocation"
    );
    assert_eq!(
        prepared.stats().texture_bytes,
        20,
        "full chain, not only FX's 16-byte base level, is charged"
    );
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        20
    );
    near(
        managed_pixels(&domain, &first, &prepared).await[16 * WIDTH as usize + 16],
        [1., 0., 0., 0.7],
    );

    let mesh = EffectFrame {
        fire: vec![],
        fluid: vec![],
        volumes: vec![],
        particles: vec![],
        surfaces: vec![SurfaceDraw {
            id: id("proxy"),
            transform: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0.2, 1.],
            ],
            geometry: SurfaceGeometry::ModelPrimitive {
                model: id("proxy"),
                node: id("node"),
                primitive: id("primitive"),
            },
            color: [1.; 4],
            output: output(BlendMode::Alpha),
        }],
    };
    let proxy = first
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &mesh,
                resources: &resources,
            }],
            managed_camera(),
        )
        .unwrap();
    assert!(
        proxy.stats().geometry_upload_bytes > 0,
        "FX vertex layout is distinct from Static's layout"
    );
    let shared_proxy = second
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 2,
                frame: &mesh,
                resources: &resources,
            }],
            managed_camera(),
        )
        .unwrap();
    assert_eq!(shared_proxy.stats().geometry_upload_bytes, 0);
    assert_eq!(shared_proxy.stats().texture_upload_bytes, 0);
    let before = managed_pixels(&domain, &first, &proxy).await;
    assert_eq!(
        before,
        managed_pixels(&domain, &second, &shared_proxy).await
    );
    near(before[16 * WIDTH as usize + 16], [1., 0., 0., 0.7]);
    let pools = first.shared_pool_stats().unwrap();
    let mut forged_texture = resources.clone();
    forged_texture.textures.insert(
        id("image"),
        Arc::new(DecodedTextureMip {
            width: 2,
            height: 2,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm([0, 255, 0, 255].repeat(4)),
        }),
    );
    assert!(
        first
            .prepare_managed(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &mesh,
                    resources: &forged_texture
                }],
                managed_camera()
            )
            .is_err()
    );
    let mut forged_geometry = resources.clone();
    let key = EffectPrimitiveKey {
        model: id("proxy"),
        node: id("node"),
        primitive: id("primitive"),
    };
    let mut wrong = (*fixture.primitive.decoded_arc()).clone();
    wrong.positions[0][0] = -0.2;
    forged_geometry.primitives.insert(key, Arc::new(wrong));
    assert!(
        first
            .prepare_managed(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &mesh,
                    resources: &forged_geometry
                }],
                managed_camera()
            )
            .is_err()
    );
    assert_eq!(
        first.shared_pool_stats().unwrap(),
        pools,
        "unrelated valid proofs cannot authorize changed pixels or vertices"
    );
    assert_eq!(before, managed_pixels(&domain, &first, &proxy).await);
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn managed_fx_shares_static_full_mips_and_verified_proxy_without_proof_bypass_native() {
    pollster::block_on(
        managed_fx_shares_static_full_mips_and_verified_proxy_without_proof_bypass(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn managed_fx_auxiliary_is_lazy_shared_and_admitted_with_the_complete_frame() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    // First sample needs six ledger entries: image, quad, two frozen buffers,
    // one five-object support bundle, and its single Alpha pipeline.
    let consumer = domain
        .budget()
        .register_consumer(
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: 1024 * 1024,
                max_resources: 6,
            },
        )
        .unwrap();
    let mut first =
        EffectRenderer::with_consumer(domain.clone(), Default::default(), consumer.clone())
            .unwrap();
    let mut second = managed_renderer(&domain, 1024 * 1024);
    assert_eq!(
        first.shared_auxiliary_stats(),
        Some(EffectAuxiliaryStats::default())
    );
    assert_eq!(
        domain.budget().stats().physical_resources,
        0,
        "construction must not allocate GPU objects"
    );
    let white = resources(1, 1, vec![255; 4]);
    let alpha = one_particle();
    let too_small = domain
        .budget()
        .register_consumer(
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: 1024 * 1024,
                max_resources: 5,
            },
        )
        .unwrap();
    let mut rejected =
        EffectRenderer::with_consumer(domain.clone(), Default::default(), too_small.clone())
            .unwrap();
    assert!(
        rejected
            .prepare_managed(
                &[EffectRenderInput {
                    instance_id: 3,
                    frame: &alpha,
                    resources: &white
                }],
                managed_camera()
            )
            .is_err()
    );
    assert_eq!(
        rejected.shared_auxiliary_stats(),
        Some(EffectAuxiliaryStats::default())
    );
    assert_eq!(
        domain.budget().stats().physical_resources,
        0,
        "first batch rejection must create no support, pipeline or source allocations"
    );
    assert_eq!(too_small.stats().resources, 0);
    let old = first
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &alpha,
                resources: &white,
            }],
            managed_camera(),
        )
        .unwrap();
    let previous = managed_pixels(&domain, &first, &old).await;
    let first_stats = EffectAuxiliaryStats {
        pipeline_creations: 1,
        layout_creations: 3,
        sampler_creations: 1,
        shader_creations: 1,
    };
    assert_eq!(first.shared_auxiliary_stats(), Some(first_stats));
    assert_eq!(
        consumer.stats().resources,
        6,
        "support has one record, its real object count is reported separately"
    );

    let mut additive = alpha.clone();
    additive.particles[0].output.blend = BlendMode::Additive;
    let before_pools = first.shared_pool_stats();
    let error = first
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &additive,
                resources: &white,
            }],
            managed_camera(),
        )
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            EffectRenderError::ResourceBudget(ResourceBudgetError::ConsumerBudgetExceeded)
        ),
        "{error}"
    );
    assert_eq!(
        first.shared_auxiliary_stats(),
        Some(first_stats),
        "rejected batch must not compile Additive or create a replacement layout"
    );
    assert_eq!(first.shared_pool_stats(), before_pools);
    assert_eq!(consumer.stats().resources, 6);
    assert_eq!(previous, managed_pixels(&domain, &first, &old).await);

    let reused = second
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 2,
                frame: &alpha,
                resources: &white,
            }],
            managed_camera(),
        )
        .unwrap();
    assert_eq!(
        second.shared_auxiliary_stats(),
        Some(first_stats),
        "second view shares all support and Alpha pipeline objects"
    );
    assert_eq!(previous, managed_pixels(&domain, &second, &reused).await);
    let mut pins = domain.new_frame().unwrap();
    old.pin_frame(&mut pins).unwrap();
    let receipt = pins.submit().unwrap(); // Explicit completion, independent of callback timing.
    drop(old);
    first.clear_unused();
    assert_eq!(
        consumer.stats().resources,
        6,
        "in-flight frame retains auxiliary consumer responsibilities too"
    );
    assert!(receipt.complete());
    assert_eq!(consumer.stats().resources, 0);
    drop(first);
    assert_eq!(previous, managed_pixels(&domain, &second, &reused).await);

    let changed = second
        .prepare_managed(
            &[EffectRenderInput {
                instance_id: 2,
                frame: &additive,
                resources: &white,
            }],
            managed_camera(),
        )
        .unwrap();
    assert_eq!(
        second.shared_auxiliary_stats(),
        Some(EffectAuxiliaryStats {
            pipeline_creations: 2,
            ..first_stats
        })
    );
    near(
        managed_pixels(&domain, &second, &changed).await[16 * WIDTH as usize + 16],
        [1., 1., 1.25, 0.7],
    );
    assert_eq!(
        previous,
        managed_pixels(&domain, &second, &reused).await,
        "new blend must not overwrite old prepared state"
    );
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn managed_fx_auxiliary_is_lazy_shared_and_admitted_with_the_complete_frame_native() {
    pollster::block_on(managed_fx_auxiliary_is_lazy_shared_and_admitted_with_the_complete_frame());
}

fn stream_budget(domain: &Arc<DeviceResources>, cpu: u64, upload: u64) -> FrameResourceBudget {
    let mut budget = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: cpu,
        upload_bytes: upload,
    });
    if UploadScheduler::shared(domain)
        .unwrap()
        .work_status()
        .queued_jobs
        > 0
        && upload >= 4
    {
        budget
            .protect_scheduler_upload((upload / 2).max(4))
            .unwrap();
    }
    budget
}
async fn pump_fx_frame(
    domain: &Arc<DeviceResources>,
    budget: &mut FrameResourceBudget,
) -> UploadPumpReport {
    let scheduler = UploadScheduler::shared(domain).unwrap();
    let cap = budget.begin_upload_pump().unwrap();
    let report = scheduler.pump(cap).unwrap();
    assert!(report.staging_bytes <= cap);
    assert!(
        report.blocked.is_none(),
        "unexpected test admission failure: {:?}",
        report.blocked
    );
    budget
        .finish_upload_pump(
            report.staging_bytes,
            report.payload_bytes,
            report.blocked.is_some(),
        )
        .unwrap();
    assert_eq!(budget.stats().upload_pump_calls, 1);
    let (tx, rx) = flume::bounded(1);
    domain.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    #[cfg(not(target_arch = "wasm32"))]
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap();
    scheduler.collect_completed();
    scheduler.collect_unused();
    report
}
fn large_canonical_fx(size: u32) -> CanonicalFxFixture {
    let mut fixture = CanonicalFxFixture::new();
    let pixels = [255, 0, 0, 255].repeat((size * size) as usize);
    fixture.texture.document = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: size,
            height: size,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    };
    fixture.mips = Arc::new(
        fixture
            .texture
            .document
            .decode_verified_mips(pixels.len() as u64, |_| Some(pixels.as_slice()))
            .unwrap(),
    );
    fixture
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_fx_large_atlas_respects_host_cap_shares_static_and_defers_warm_buffers() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = large_canonical_fx(64);
    let data = fixture.fx_resources();
    let frame = one_particle();
    let mut first = managed_renderer(&domain, 1024 * 1024);
    let mut second = managed_renderer(&domain, 1024 * 1024);
    let mut accepted_a = None;
    let mut accepted_b = None;
    let mut packed = 0;
    let mut payload = 0;
    let mut frames = 0;
    for _ in 0..128 {
        frames += 1;
        let mut budget = stream_budget(&domain, 64, 1024);
        let a = first
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data,
                }],
                managed_camera(),
                &mut budget,
            )
            .unwrap();
        let b = second
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 2,
                    frame: &frame,
                    resources: &data,
                }],
                managed_camera(),
                &mut budget,
            )
            .unwrap();
        packed += budget.stats().cpu_prepared_bytes;
        assert!(budget.stats().cpu_prepared_bytes <= 64);
        let report = pump_fx_frame(&domain, &mut budget).await;
        payload += report.payload_bytes;
        if a.is_none() || b.is_none() {
            assert_eq!(
                budget.stats().dynamic_upload_reserved_bytes,
                0,
                "no frozen GPU buffers before the complete sample is ready"
            );
        }
        if a.is_some() && b.is_some() {
            accepted_a = a;
            accepted_b = b;
            break;
        }
    }
    let old = accepted_a.expect("bounded atlas upload completes");
    let other = accepted_b.unwrap();
    assert_eq!(
        UploadScheduler::shared(&domain).unwrap().cpu_source_bytes(),
        0,
        "accepted typed GPU resources no longer retain packed CPU upload buffers"
    );
    assert!(frames > 2, "atlas must span multiple host frames");
    assert_eq!(
        packed, 104,
        "both views share the unit quad's incremental pack job"
    );
    assert_eq!(
        payload,
        64 * 64 * 4 + 104,
        "one atlas and one packed geometry upload for both consumers"
    );
    assert_eq!(old.stats().texture_upload_bytes, 0);
    assert_eq!(old.stats().geometry_upload_bytes, 0);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        64 * 64 * 4
    );
    let pixels = managed_pixels(&domain, &first, &old).await;
    near(pixels[16 * WIDTH as usize + 16], [1., 0., 0., 0.7]);
    assert_eq!(pixels, managed_pixels(&domain, &second, &other).await);
    assert_eq!(first.shared_pool_stats().unwrap().0.adoptions, 1);
    assert_eq!(first.shared_pool_stats().unwrap().1.adoptions, 1);
    // Canonical FX completion enters the same typed TexturePool consumed by Static.
    let context = RenderContext::from_device_resources(domain.clone(), None, None);
    let mut mesh = StaticSceneRenderer::new(&context, Default::default());
    let mut projection =
        project_static_model(&fixture.model, Default::default(), &|| false).unwrap();
    for draw in &mut projection.draws {
        draw.material = Some(AssetRef {
            asset: fixture.material.version.asset,
            revision: Some(fixture.material.version.revision),
        });
    }
    mesh.update_model(&projection, &fixture).unwrap();
    assert_eq!(mesh.stats().texture_upload_bytes, 0);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        64 * 64 * 4
    );

    let before = domain.budget().stats().physical_bytes;
    let pools = first.shared_pool_stats();
    let aux = first.shared_auxiliary_stats();
    let mut exhausted = stream_budget(&domain, 64, 1024);
    exhausted.reserve_dynamic_upload(900).unwrap();
    assert!(
        first
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data
                }],
                managed_camera(),
                &mut exhausted
            )
            .unwrap()
            .is_none()
    );
    assert!(first.budget_deferred());
    assert!(!first.cpu_preparation_pending());
    assert_eq!(exhausted.stats().dynamic_upload_reserved_bytes, 900);
    assert_eq!(domain.budget().stats().physical_bytes, before);
    assert_eq!(first.shared_pool_stats(), pools);
    assert_eq!(first.shared_auxiliary_stats(), aux);
    assert_eq!(pixels, managed_pixels(&domain, &first, &old).await);
    let mut retry = stream_budget(&domain, 64, 1024);
    let restored = first
        .prepare_managed_with_budget(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &data,
            }],
            managed_camera(),
            &mut retry,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        retry.stats().dynamic_upload_reserved_bytes,
        restored.stats().frame_upload_bytes
    );
    assert_eq!(retry.stats().cpu_prepared_bytes, 0);
    assert_eq!(pump_fx_frame(&domain, &mut retry).await.staging_bytes, 0);
    // Bad namespaces are isolated; one malformed atlas does not stop the valid input.
    let invalid = resources(0, 0, vec![]);
    let mut next = stream_budget(&domain, 64, 1024);
    let valid = first
        .prepare_managed_with_budget(
            &[
                EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data,
                },
                EffectRenderInput {
                    instance_id: 99,
                    frame: &frame,
                    resources: &invalid,
                },
            ],
            managed_camera(),
            &mut next,
        )
        .unwrap()
        .unwrap();
    assert_eq!(first.resource_warnings().len(), 1);
    assert_eq!(first.resource_warnings()[0].instance_id, 99);
    assert_eq!(valid.stats().particles, 1);
    near(
        managed_pixels(&domain, &first, &valid).await[16 * WIDTH as usize + 16],
        [1., 0., 0., 0.7],
    );
    let mut impossible = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 64,
        upload_bytes: 191,
    });
    assert!(
        first
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data
                }],
                managed_camera(),
                &mut impossible
            )
            .is_err()
    );
    assert!(!first.budget_deferred());
    assert_eq!(impossible.stats().dynamic_upload_reserved_bytes, 0);
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn streamed_fx_large_atlas_respects_host_cap_shares_static_and_defers_warm_buffers_native() {
    pollster::block_on(
        streamed_fx_large_atlas_respects_host_cap_shares_static_and_defers_warm_buffers(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_fx_plain_sources_cancel_independently_and_pins_prevent_early_eviction() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let data = resources(32, 32, [0, 255, 0, 255].repeat(32 * 32));
    let frame = one_particle();
    let mut first = managed_renderer(&domain, 1024 * 1024);
    let mut second = managed_renderer(&domain, 1024 * 1024);
    let mut budget = stream_budget(&domain, 64, 1024);
    assert!(
        first
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data
                }],
                managed_camera(),
                &mut budget
            )
            .unwrap()
            .is_none()
    );
    assert!(
        second
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 2,
                    frame: &frame,
                    resources: &data
                }],
                managed_camera(),
                &mut budget
            )
            .unwrap()
            .is_none()
    );
    pump_fx_frame(&domain, &mut budget).await;
    first.cancel_pending_uploads();
    drop(first);
    let mut accepted = None;
    for _ in 0..32 {
        let mut budget = stream_budget(&domain, 64, 1024);
        let ready = second
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 2,
                    frame: &frame,
                    resources: &data,
                }],
                managed_camera(),
                &mut budget,
            )
            .unwrap();
        pump_fx_frame(&domain, &mut budget).await;
        if ready.is_some() {
            accepted = ready;
            break;
        }
    }
    let old = accepted.expect("the second consumer survives cancellation of the first");
    near(
        managed_pixels(&domain, &second, &old).await[16 * WIDTH as usize + 16],
        [0., 1., 0., 0.7],
    );
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        32 * 32 * 4
    );
    let mut cancelled = managed_renderer(&domain, 1024 * 1024);
    let blue = resources(32, 32, [0, 0, 255, 255].repeat(32 * 32));
    let mut budget = stream_budget(&domain, 64, 1024);
    assert!(
        cancelled
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 3,
                    frame: &frame,
                    resources: &blue
                }],
                managed_camera(),
                &mut budget
            )
            .unwrap()
            .is_none()
    );
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        2 * 32 * 32 * 4
    );
    cancelled.cancel_pending_uploads();
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        32 * 32 * 4,
        "unsubmitted blue destination retires without replacing green"
    );
    let mut pins = domain.new_frame().unwrap();
    old.pin_frame(&mut pins).unwrap();
    let receipt = pins.submit().unwrap(); // Deterministic pending submission, no callback timing assumption.
    drop(old);
    drop(second);
    cancelled.clear_unused();
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Texture],
        32 * 32 * 4
    );
    assert!(receipt.complete());
    cancelled.clear_unused();
    assert_eq!(
        domain
            .budget()
            .stats()
            .by_class
            .get(&ResourceClass::Texture)
            .copied()
            .unwrap_or(0),
        0
    );
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn streamed_fx_plain_sources_cancel_independently_and_pins_prevent_early_eviction_native() {
    pollster::block_on(
        streamed_fx_plain_sources_cancel_independently_and_pins_prevent_early_eviction(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_fx_proxy_buffers_match_legacy_quad_cylinder_and_model_pixels() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = CanonicalFxFixture::new();
    let data = fixture.fx_resources();
    let mut legacy = EffectRenderer::new(domain.shared_device(), Default::default());
    let mut streamed = managed_renderer(&domain, 1024 * 1024);
    for geometry in [
        SurfaceGeometry::Quad { size: [1.5, 1.5] },
        SurfaceGeometry::CylinderShell {
            radius: 0.6,
            height: 1.3,
            segments: 12,
            pivot: cell_3d::effects::CylinderPivot::Center,
        },
        SurfaceGeometry::ModelPrimitive {
            model: id("proxy"),
            node: id("node"),
            primitive: id("primitive"),
        },
    ] {
        let frame = EffectFrame {
            fire: vec![],
            fluid: vec![],
            volumes: vec![],
            particles: vec![],
            surfaces: vec![SurfaceDraw {
                id: id("surface"),
                transform: [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0.4, 1.],
                ],
                geometry,
                color: [1.; 4],
                output: output(BlendMode::Alpha),
            }],
        };
        let original = legacy
            .prepare(
                domain.queue(),
                &[EffectRenderInput {
                    instance_id: 1,
                    frame: &frame,
                    resources: &data,
                }],
                managed_camera(),
            )
            .unwrap();
        let expected = pixels(domain.device(), domain.queue(), &legacy, &original, 1.).await;
        let mut accepted = None;
        for _ in 0..96 {
            let mut budget = stream_budget(&domain, 64, 512);
            let result = streamed
                .prepare_managed_with_budget(
                    &[EffectRenderInput {
                        instance_id: 1,
                        frame: &frame,
                        resources: &data,
                    }],
                    managed_camera(),
                    &mut budget,
                )
                .unwrap();
            assert!(budget.stats().cpu_prepared_bytes <= 64);
            pump_fx_frame(&domain, &mut budget).await;
            if result.is_some() {
                accepted = result;
                break;
            }
        }
        let actual = managed_pixels(
            &domain,
            &streamed,
            &accepted.expect("proxy upload completes"),
        )
        .await;
        assert_eq!(
            expected, actual,
            "shared packed ranges preserve the original FX vertex/index ABI"
        );
    }
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn streamed_fx_proxy_buffers_match_legacy_quad_cylinder_and_model_pixels_native() {
    pollster::block_on(streamed_fx_proxy_buffers_match_legacy_quad_cylinder_and_model_pixels());
}

fn test_volume() -> cell_3d::effects::VolumeDraw {
    use cell_3d::effects::*;
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    VolumeDraw {
        id: id("gas"),
        local_to_world: identity,
        world_to_local: identity,
        bounds_min: [-0.8, -0.8, 0.1],
        bounds_max: [0.8, 0.8, 0.9],
        mask: VolumeMaskAtlas {
            texture: id("image"),
            dimensions: [2, 2, 2],
            columns: 2,
            rows: 1,
            bounds_min: [-0.8, -0.8, 0.1],
            bounds_max: [0.8, 0.8, 0.9],
        },
        ray_steps: 72,
        phase_seconds: 0.,
        seed: 512,
        tint: [1.; 4],
        intensity: 1.,
        chamber: VolumeChamberDraw {
            center_xz: [0., 0.5],
            radius: 2.,
            floor: -0.8,
            ceiling: 0.8,
            feather: [0.01, 0.01, 0.01],
            head_box: None,
            reference_height: 1.6,
            minimum_height: 0.01,
            fill: 1.,
            compression: 1.,
        },
        occluders: vec![],
        flows: vec![],
        noise: VolumeNoise {
            scale: 4.,
            advection: [0., 1., 0.],
            rotation_speed: 0.6,
            distortion_scale: 1.,
            distortion_strength: 1.,
            detail_scale: 6.,
            detail_advection: [0., 0.25, 0.],
            fill_threshold: 0.,
            fill_gain: 2.,
            flow_frequency: 6.,
            flow_twist: 18.,
        },
        optics: VolumeOptics {
            extinction: 2.,
            density: 1.,
            smoke_density: 1.,
            soot: 0.,
            billow: 0.,
            soot_color: [0.; 3],
            lighting: [0.38, 0.45, 0.24],
            lighting_noise_scale: 190.,
        },
        cold_color: [1., 0., 0.],
        smoke: 0.,
        ignition: None,
        light: None,
    }
}
async fn prepare_test_volume(
    domain: &Arc<DeviceResources>,
    renderer: &mut EffectRenderer,
    frame: &EffectFrame,
    resources: &EffectRenderResources,
) -> PreparedEffects {
    for _ in 0..16 {
        let mut budget = stream_budget(domain, 4096, 64 * 1024);
        let candidate = renderer
            .prepare_managed_with_budget(
                &[EffectRenderInput {
                    instance_id: 1,
                    frame,
                    resources,
                }],
                managed_camera(),
                &mut budget,
            )
            .unwrap();
        pump_fx_frame(domain, &mut budget).await;
        if let Some(candidate) = candidate {
            assert!(renderer.resource_warnings().is_empty());
            assert_eq!(candidate.stats().volumes, frame.volumes.len());
            return candidate;
        }
    }
    panic!("bounded mask upload did not complete");
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn volume_linear_atlas_depth_and_frozen_seek() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = managed_renderer(&domain, 4 * 1024 * 1024);
    let white = resources(4, 2, [255; 4].repeat(8));
    let gray = resources(4, 2, [128, 128, 128, 255].repeat(8));
    let mut frame = EffectFrame {
        fire: vec![],
        fluid: vec![],
        volumes: vec![test_volume()],
        particles: vec![],
        surfaces: vec![],
    };
    frame.volumes[0].validate().unwrap();
    let initial = prepare_test_volume(&domain, &mut renderer, &frame, &white).await;
    let initial_pixels = managed_pixels(&domain, &renderer, &initial).await;
    let center = 16 * WIDTH as usize + 16;
    assert!(
        initial_pixels[center][0] > 0.1,
        "real volume integration emits red radiance"
    );
    assert!(
        initial_pixels[center][2] < 0.24,
        "volume attenuates background"
    );
    assert!(
        (initial_pixels[center][3] - 0.7).abs() < 0.001,
        "overlay preserves target alpha"
    );
    // A ready atlas does not bypass the shared per-frame dynamic allowance. A deferred
    // candidate must keep the previous immutable frame usable and must not allocate buffers.
    let before = domain.budget().usage_summary().physical_bytes;
    let needed = initial.stats().frame_upload_bytes;
    let mut short = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 4096,
        upload_bytes: needed,
    });
    short.reserve_dynamic_upload(1).unwrap();
    let deferred = renderer
        .prepare_managed_with_budget(
            &[EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &white,
            }],
            managed_camera(),
            &mut short,
        )
        .unwrap();
    assert!(deferred.is_none() && renderer.budget_deferred());
    assert_eq!(
        before,
        domain.budget().usage_summary().physical_bytes,
        "deferred volume candidate allocates no frozen GPU buffers"
    );
    assert_eq!(
        initial_pixels,
        managed_pixels(&domain, &renderer, &initial).await
    );
    let gray_frame = prepare_test_volume(&domain, &mut renderer, &frame, &gray).await;
    let gray_pixels = managed_pixels(&domain, &renderer, &gray_frame).await;
    let tau_white = -(initial_pixels[center][2] / 0.25).ln();
    let tau_gray = -(gray_pixels[center][2] / 0.25).ln();
    assert!(
        (tau_gray / tau_white - 128. / 255.).abs() < 0.012,
        "mask data must stay linear: {tau_gray}/{tau_white}"
    );
    let hidden = pixels_in_domain(
        domain.device(),
        domain.queue(),
        &renderer,
        &initial,
        0.05,
        Some(&domain),
    )
    .await;
    near(hidden[center], [0., 0., 0.25, 0.7]);
    let partial = pixels_in_domain(
        domain.device(),
        domain.queue(),
        &renderer,
        &initial,
        0.5,
        Some(&domain),
    )
    .await;
    assert!(
        partial[center][2] > initial_pixels[center][2] && partial[center][2] < 0.25,
        "opaque depth truncates the ray instead of rejecting the entire field"
    );
    frame.volumes[0].phase_seconds = 4.22;
    let later = prepare_test_volume(&domain, &mut renderer, &frame, &white).await;
    let later_pixels = managed_pixels(&domain, &renderer, &later).await;
    assert_ne!(
        initial_pixels, later_pixels,
        "analytical noise follows the frozen time sample"
    );
    assert_eq!(
        initial_pixels,
        managed_pixels(&domain, &renderer, &initial).await,
        "new samples retain immutable old buffers"
    );
    frame.volumes[0].phase_seconds = 0.;
    let rewound = prepare_test_volume(&domain, &mut renderer, &frame, &white).await;
    assert_eq!(
        initial_pixels,
        managed_pixels(&domain, &renderer, &rewound).await,
        "reverse seek reconstructs the exact prior field"
    );
    // A black Z slice beside a white slice must not bleed across XY tile boundaries.
    let split = resources(
        4,
        2,
        vec![
            0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 0, 0,
            0, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        ],
    );
    frame.volumes[0].bounds_max[2] = 0.1008;
    frame.volumes[0].optics.extinction = 10_000.;
    let thin = prepare_test_volume(&domain, &mut renderer, &frame, &split).await;
    let thin_pixels = managed_pixels(&domain, &renderer, &thin).await;
    assert!(
        thin_pixels[16 * WIDTH as usize + 28][2] > 0.245,
        "half-texel clamp prevents cross-slice XY filtering"
    );
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn volume_linear_atlas_depth_and_frozen_seek_native() {
    pollster::block_on(volume_linear_atlas_depth_and_frozen_seek());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn volume_mask_voxel_centers_and_trilinear_impulse() {
    let domain = managed_context().await;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = managed_renderer(&domain, 4 * 1024 * 1024);
    let white = resources(4, 2, [255; 4].repeat(8));
    // 2x2x2 voxels, only voxel (0,0,0) is one. Slice 1 occupies the right-hand tile.
    let mut impulse_bytes = [0, 0, 0, 255].repeat(8);
    impulse_bytes[..4].copy_from_slice(&[255; 4]);
    let impulse = resources(4, 2, impulse_bytes);
    let mut gas = test_volume();
    // Put exact XY voxel centers on 32x32 target pixel centers: x=8/24, y=23/7.
    gas.mask.bounds_min = [-0.96875, -0.96875, 0.1];
    gas.mask.bounds_max = [1.03125, 1.03125, 0.9];
    gas.bounds_min = [-0.96875, -0.96875, 0.2999];
    gas.bounds_max = [1.03125, 1.03125, 0.3001];
    gas.chamber.floor = -0.96875;
    gas.chamber.ceiling = 1.03125;
    gas.chamber.reference_height = 2.;
    gas.optics.extinction = 10_000.;
    let mut frame = EffectFrame {
        fire: vec![],
        fluid: vec![],
        volumes: vec![gas],
        particles: vec![],
        surfaces: vec![],
    };
    for (z, z_weight) in [(0.3, 1.), (0.5, 0.5), (0.7, 0.)] {
        frame.volumes[0].bounds_min[2] = z - 0.0001;
        frame.volumes[0].bounds_max[2] = z + 0.0001;
        let full = prepare_test_volume(&domain, &mut renderer, &frame, &white).await;
        let sampled = prepare_test_volume(&domain, &mut renderer, &frame, &impulse).await;
        let full_pixels = managed_pixels(&domain, &renderer, &full).await;
        let sampled_pixels = managed_pixels(&domain, &renderer, &sampled).await;
        // First centers, opposite centers, and XY midpoints exercise all three axes.
        for (x, y, xy_weight) in [
            (8, 23, 1.),
            (24, 23, 0.),
            (8, 7, 0.),
            (16, 23, 0.5),
            (16, 15, 0.25),
        ] {
            let index = y * WIDTH as usize + x;
            let expected = xy_weight * z_weight;
            let white_tau = -(full_pixels[index][2] / 0.25).ln();
            let sample_tau = -(sampled_pixels[index][2] / 0.25).ln();
            assert!(
                white_tau > 0.2,
                "reference field must have enough optical thickness"
            );
            let actual = sample_tau / white_tau;
            assert!(
                (actual - expected).abs() < 0.008,
                "voxel-center trilinear sample at ({x},{y},{z}): expected {expected}, got {actual}"
            );
        }
    }
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn volume_mask_voxel_centers_and_trilinear_impulse_native() {
    pollster::block_on(volume_mask_voxel_centers_and_trilinear_impulse());
}
