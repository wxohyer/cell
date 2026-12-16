//! Real linear-color and shared-depth acceptance for host-owned render passes.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use math::core::Affine3d;
use render::{RenderContext, UiMeshRenderer, three_d::*, ui::external_image::ExternalImageTarget};
use std::{cell::Cell, sync::Arc};
use wgpu::util::DeviceExt;

const SIZE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

async fn context() -> RenderContext<'static> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("linear-overlay acceptance requires a real GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("linear-overlay GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("linear-overlay GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("linear-overlay acceptance requires a real GPU device");
    RenderContext::new(instance, device, queue, None, None)
}

fn local(name: &str) -> LocalId {
    LocalId::new(name).unwrap()
}

struct Source {
    model_version: ResourceVersion,
    material_version: ResourceVersion,
    model: ModelAsset,
    material: MaterialAsset,
    bytes: Vec<u8>,
    reads: Cell<usize>,
}

impl SceneRenderSource for Source {
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        [self.model_version, self.material_version]
            .into_iter()
            .find(|v| {
                v.asset == reference.asset && reference.revision.is_none_or(|r| r == v.revision)
            })
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        (version == self.model_version).then_some(&self.model)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        (version == self.material_version).then_some(&self.material)
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.reads.set(self.reads.get() + 1);
        (block == &self.model.blocks[0]).then_some(self.bytes.as_slice())
    }
}

fn fixture() -> (Source, SceneProjection) {
    let mut ids = SequenceIdGenerator::new(7_300_000);
    let model_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let material_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let mut bytes: Vec<_> = [-0.8_f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let index_offset = bytes.len() as u64;
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let stream = |format: ElementFormat, offset, len| TypedStream {
        format,
        count: 3,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len,
        }],
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        lighting: None,
        skinning: None,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: local("node"),
            name: "Opaque red triangle".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: local("mesh"),
            primitives: vec![MeshPrimitive {
                id: local("primitive"),
                positions: stream(ElementFormat::F32x3, 0, index_offset),
                indices: stream(ElementFormat::U32, index_offset, 12),
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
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
    model.validate().unwrap();
    let projection = SceneProjection {
        draws: vec![StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("node"),
                primitive: local("primitive"),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: PrimitiveKey {
                model: model_version,
                primitive: local("primitive"),
            }
            .into(),
            world: Affine3d::from_scale_rotation_translation(
                [1.; 3],
                [0., 0., 0., 1.],
                [0., 0., 0.5],
            ),
            material: Some(AssetRef {
                asset: material_version.asset,
                revision: Some(material_version.revision),
            }),
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        }],
        unique_primitives: 1,
        ..Default::default()
    };
    (
        Source {
            model_version,
            material_version,
            model,
            material: MaterialAsset {
                model: MaterialModel::Unlit {
                    color: [1., 0., 0., 1.],
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: vec![],
            },
            bytes,
            reads: Cell::new(0),
        },
        projection,
    )
}

fn camera(offset_x: f32) -> StaticCamera {
    StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [offset_x, 0., 0., 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., 1.],
    }
}

fn pipeline(device: &wgpu::Device) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("linear-overlay test uniform layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(96),
            },
            count: None,
        }],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("linear-overlay test shader"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
struct Parameters { matrix: mat4x4<f32>, color: vec4<f32>, depth: vec4<f32> }
@group(0) @binding(0) var<uniform> parameters: Parameters;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let points = array<vec2<f32>, 3>(vec2<f32>(-0.8, -0.8), vec2<f32>(0.8, -0.8), vec2<f32>(0.0, 0.8));
    return parameters.matrix * vec4<f32>(points[index], parameters.depth.x, 1.0);
}
@fragment fn fs_main() -> @location(0) vec4<f32> { return parameters.color; }
"#
            .into(),
        ),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("linear-overlay test pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("linear-overlay test pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, layout)
}

fn binding(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: StaticCamera,
    color: [f32; 4],
    depth: f32,
) -> wgpu::BindGroup {
    // Immutable per-encode bindings prevent later frames overwriting an earlier encoded pass.
    let mut values: Vec<_> = camera.view_projection.into_iter().flatten().collect();
    values.extend(color);
    values.extend([depth, 0., 0., 0.]);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("linear-overlay test prepared parameters"),
        contents: bytemuck::cast_slice(&values),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("linear-overlay test prepared binding"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

fn copy(
    ctx: &RenderContext<'_>,
    encoder: &mut wgpu::CommandEncoder,
    target: &ExternalImageTarget,
) -> wgpu::Buffer {
    copy_square(ctx, encoder, target, SIZE)
}

fn copy_square(
    ctx: &RenderContext<'_>,
    encoder: &mut wgpu::CommandEncoder,
    target: &ExternalImageTarget,
    edge: u32,
) -> wgpu::Buffer {
    assert!((edge * 4).is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("linear-overlay pixel snapshot"),
        size: u64::from(edge * edge * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: target.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(edge * 4),
                rows_per_image: Some(edge),
            },
        },
        wgpu::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: 1,
        },
    );
    buffer
}

async fn read(ctx: &RenderContext<'_>, buffer: wgpu::Buffer) -> Vec<u8> {
    #[cfg(target_arch = "wasm32")]
    let _ = ctx;
    let (tx, rx) = flume::bounded(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .expect("GPU readback timed out");
    rx.recv_async()
        .await
        .expect("GPU map callback dropped")
        .expect("GPU map failed");
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    bytes
}

fn pixel(bytes: &[u8], x: usize, y: usize, expected: [u8; 4]) {
    let offset = (y * SIZE as usize + x) * 4;
    let actual = &bytes[offset..offset + 4];
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(&a, b)| a.abs_diff(b) <= 4),
        "pixel ({x}, {y}): {actual:?}, expected {expected:?}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn linear_overlay_shares_mesh_depth_color_and_encoder_order() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (source, projection) = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer.update(&projection, &source).unwrap();
    let resources = renderer.stats();
    let reads = source.reads.get();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
        .unwrap();
    let (pipeline, layout) = pipeline(ctx.device());
    let front = binding(ctx.device(), &layout, camera(0.), [0., 0., 0.5, 0.5], 0.25);
    let behind = binding(ctx.device(), &layout, camera(0.), [0., 0.5, 0., 0.5], 0.75);
    let shifted = binding(
        ctx.device(),
        &layout,
        camera(0.85),
        [0., 0., 0.5, 0.5],
        0.25,
    );
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let calls = Cell::new(0);
    let mut snapshots = Vec::new();
    for (camera, binding) in [
        (camera(0.), &front),
        (camera(0.), &behind),
        (camera(0.85), &shifted),
    ] {
        renderer
            .encode_with_linear_overlay(
                &mut view,
                &mut encoder,
                render::three_d::StaticSceneFrame {
                    target: &target,
                    camera,
                    clear: [0., 0., 0., 1.],
                },
                None,
                |pass| {
                    calls.set(calls.get() + 1);
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, binding, &[]);
                    pass.draw(0..3, 0..1);
                },
            )
            .unwrap();
        snapshots.push(copy(&ctx, &mut encoder, &target));
    }
    let accepted_stats = view.stats();
    let mut invalid = camera(0.);
    invalid.origin[0] = f64::NAN;
    assert!(matches!(
        renderer.encode_with_linear_overlay(
            &mut view,
            &mut encoder,
            render::three_d::StaticSceneFrame {
                target: &target,
                camera: invalid,
                clear: [0., 0., 0., 1.]
            },
            None,
            |_| calls.set(calls.get() + 1),
        ),
        Err(StaticRenderError::NonFinite)
    ));
    assert_eq!(calls.get(), 3);
    assert_eq!(view.stats(), accepted_stats);
    snapshots.push(copy(&ctx, &mut encoder, &target));
    renderer
        .encode(
            &mut view,
            &mut encoder,
            &target,
            camera(0.),
            [0., 0., 0., 1.],
        )
        .unwrap();
    snapshots.push(copy(&ctx, &mut encoder, &target));
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 0.5,
        tone_mapping: false,
    });
    renderer
        .encode_with_linear_overlay(
            &mut view,
            &mut encoder,
            render::three_d::StaticSceneFrame {
                target: &target,
                camera: camera(0.),
                clear: [0., 0., 0., 1.],
            },
            None,
            |pass| {
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &front, &[]);
                pass.draw(0..3, 0..1);
            },
        )
        .unwrap();
    snapshots.push(copy(&ctx, &mut encoder, &target));
    ctx.queue().submit(Some(encoder.finish()));
    let mut pixels = Vec::new();
    for snapshot in snapshots {
        pixels.push(read(&ctx, snapshot).await);
    }
    // 50% blue blends over the red mesh in linear space, then one sRGB encoding produces 188.
    pixel(&pixels[0], 32, 32, [188, 0, 188, 255]);
    pixel(&pixels[1], 32, 32, [255, 0, 0, 255]);
    // Camera changes affect both producers while earlier encoded pixel copies remain unchanged.
    pixel(&pixels[2], 32, 32, [0, 0, 0, 255]);
    pixel(&pixels[2], 51, 32, [188, 0, 188, 255]);
    assert_eq!(pixels[2], pixels[3], "invalid input changed prior output");
    pixel(&pixels[4], 32, 32, [255, 0, 0, 255]);
    // Both mesh and overlay receive the single display exposure after their linear blend.
    pixel(&pixels[5], 32, 32, [137, 0, 137, 255]);
    assert_eq!(
        source.reads.get(),
        reads,
        "encode reread immutable resource bytes"
    );
    assert_eq!(
        renderer.stats(),
        resources,
        "overlay changed mesh resources"
    );
    assert_eq!(
        view.stats().draw_calls,
        1,
        "overlay leaked into mesh draw stats"
    );
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn linear_overlay_shares_mesh_depth_color_and_encoder_order_native() {
    pollster::block_on(linear_overlay_shares_mesh_depth_color_and_encoder_order());
}

fn sampled_depth_pipeline(device: &wgpu::Device) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("section acceptance sampled opaque depth"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("section acceptance finite background layer"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
@group(0) @binding(0) var opaque_depth: texture_depth_2d;
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1., -1.), vec2<f32>(3., -1.), vec2<f32>(-1., 3.));
    return vec4<f32>(p[i], 0.75, 1.);
}
@fragment fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    // A finite layer behind the opaque mesh; its density interval must stop at opaque depth.
    if textureLoad(opaque_depth, vec2<i32>(p.xy), 0) < 0.75 { discard; }
    return vec4<f32>(0., 0., 1., 1.);
}
"#
            .into(),
        ),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("section sampled depth layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("section sampled depth pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, layout)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn section_plane_and_sampled_depth_agree_for_opaque_mask_and_blend() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (sampled_pipeline, sampled_layout) = sampled_depth_pipeline(ctx.device());
    let (attached_pipeline, attached_layout) = pipeline(ctx.device());
    let behind = binding(
        ctx.device(),
        &attached_layout,
        camera(0.),
        [0., 1., 0., 1.],
        0.75,
    );
    for alpha in [
        AlphaMode::Opaque,
        AlphaMode::Mask { cutoff: 0.5 },
        AlphaMode::Blend,
    ] {
        let (mut source, mut projection) = fixture();
        source.material.alpha = alpha.clone();
        projection.draws[0].section_plane = Some(ProjectedSectionPlane {
            owner: projection.draws[0].entity,
            plane: [1., 0., 0., 0.],
        });
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        renderer.update(&projection, &source).unwrap();
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        let target = ui
            .external_images_mut()
            .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
            .unwrap();
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        renderer
            .encode(
                &mut view,
                &mut encoder,
                &target,
                camera(0.),
                [0., 0., 0., 1.],
            )
            .unwrap();
        view.pin_frame(&mut pins).unwrap();
        let clipped = copy(&ctx, &mut encoder, &target);
        renderer
            .encode_with_linear_depth_overlay(
                &mut view,
                &mut encoder,
                StaticSceneFrame {
                    target: &target,
                    camera: camera(0.),
                    clear: [0., 0., 0., 1.],
                },
                None,
                |encoder, hdr, depth| {
                    let binding = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("section sampled depth binding"),
                        layout: &sampled_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(depth),
                        }],
                    });
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("section sampled depth acceptance"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: hdr,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&sampled_pipeline);
                    pass.set_bind_group(0, &binding, &[]);
                    pass.draw(0..3, 0..1);
                    drop(pass);

                    // A separate pass can test against the same snapshot as a read-only attachment.
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("section read-only depth acceptance"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: hdr,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: depth,
                            depth_ops: None,
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&attached_pipeline);
                    pass.set_bind_group(0, &behind, &[]);
                    pass.draw(0..3, 0..1);
                },
            )
            .unwrap();
        view.pin_frame(&mut pins).unwrap();
        assert_eq!(view.stats().depth_bytes, u64::from(SIZE * SIZE * 8));
        assert!(view.graph_pass_names().contains(&"DepthSnapshot"));
        let sampled = copy(&ctx, &mut encoder, &target);
        // Releasing the host view cannot free an encoded frame's tracked physical resources.
        let resident = ctx.device_resources().budget().stats().physical_bytes;
        view.release_targets();
        assert_eq!(
            ctx.device_resources().budget().stats().physical_bytes,
            resident
        );
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        let clipped = read(&ctx, clipped).await;
        pixel(&clipped, 24, 32, [0, 0, 0, 255]);
        pixel(&clipped, 40, 32, [255, 0, 0, 255]);
        let sampled = read(&ctx, sampled).await;
        pixel(&sampled, 12, 32, [0, 0, 255, 255]); // Sampled pass outside the overlay triangle.
        pixel(&sampled, 24, 32, [0, 255, 0, 255]); // Depth attachment permits the clipped side.
        pixel(
            &sampled,
            40,
            32,
            if matches!(alpha, AlphaMode::Blend) {
                [0, 255, 0, 255]
            } else {
                [255, 0, 0, 255]
            },
        );
    }
    let (source, projection) = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer.update(&projection, &source).unwrap();
    let mut view = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            max_depth_bytes: u64::from(SIZE * SIZE * 4),
            ..Default::default()
        },
    );
    let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
        .unwrap();
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    renderer
        .encode(
            &mut view,
            &mut encoder,
            &target,
            camera(0.),
            [0., 0., 0., 1.],
        )
        .unwrap();
    let previous = view.stats();
    let calls = Cell::new(0);
    assert!(matches!(
        renderer.encode_with_linear_depth_overlay(
            &mut view,
            &mut encoder,
            StaticSceneFrame {
                target: &target,
                camera: camera(0.),
                clear: [0., 0., 0., 1.]
            },
            None,
            |_, _, _| calls.set(calls.get() + 1)
        ),
        Err(StaticRenderError::Budget(_))
    ));
    assert_eq!(calls.get(), 0);
    assert_eq!(view.stats(), previous);
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn section_plane_and_sampled_depth_agree_for_opaque_mask_and_blend_native() {
    pollster::block_on(section_plane_and_sampled_depth_agree_for_opaque_mask_and_blend());
}

// The Scene fire overlay samples this same immutable opaque-depth snapshot.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn fluid_surface_precedes_the_scene_depth_snapshot() {
    use cell_3d::effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset};
    use render::{
        core::frame_resources::{FrameResourceBudget, FrameResourceLimits},
        effects::{EffectRenderInput, EffectRenderResources},
        fluid_scene::SceneFluidRenderer,
    };
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
        .unwrap();
    let (pipeline, layout) = sampled_depth_pipeline(ctx.device());
    let mut fluid = SceneFluidRenderer::default();
    let mut pins = ctx.device_resources().new_frame().unwrap();
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut snapshots = Vec::new();
    let offset = 1e10;
    let camera = StaticCamera {
        view_projection: [
            [0.2, 0., 0., 0.],
            [0., 0., -0.1, 0.],
            [0., -0.2, 0., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [offset, 8., offset],
        forward: [0., -1., 0.],
    };
    for initial_depth in [1., 0.25, 0.] {
        let mut def = FluidPreset::Still.build();
        def.initial_depth = initial_depth;
        def.resolution = 64;
        let mut frame = EffectFrame::default();
        frame.fluid.push(FluidDraw {
            system: local("water"),
            definition: Arc::new(def),
            local_to_world: EffectTransform {
                translation: [offset, 0., offset],
                ..Default::default()
            }
            .matrix(),
            local_wind: Default::default(),
            seed: 0,
            tint: [0., 8., 0., 1.],
            phase_ticks: 0.,
            cycle: 0,
        });
        let resources = EffectRenderResources::default();
        let inputs = [EffectRenderInput {
            instance_id: 1,
            frame: &frame,
            resources: &resources,
        }];
        let mut prepare = |budget: &mut FrameResourceBudget| {
            fluid.prepare(
                &ctx,
                &inputs,
                camera,
                &mut view,
                budget,
                &mut pins,
                renderer.consumer(),
            )
        };
        let mut tiny = FrameResourceBudget::new(FrameResourceLimits {
            upload_bytes: 8,
            ..Default::default()
        });
        assert!(prepare(&mut tiny).is_err());
        let mut used = FrameResourceBudget::new(Default::default());
        used.reserve_dynamic_upload(used.upload_remaining())
            .unwrap();
        let before = used.stats();
        assert_eq!(prepare(&mut used).unwrap(), None);
        assert_eq!(used.stats(), before);
        assert_eq!(
            prepare(&mut FrameResourceBudget::new(Default::default())).unwrap(),
            Some(true)
        );
        renderer
            .encode_with_linear_depth_overlay(
                &mut view,
                &mut encoder,
                StaticSceneFrame {
                    target: &target,
                    camera,
                    clear: [0., 0., 0., 1.],
                },
                None,
                |encoder, hdr, depth| {
                    let group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fluid sampled depth"),
                        layout: &layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(depth),
                        }],
                    });
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("fluid sampled depth"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: hdr,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    });
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    pass.draw(0..3, 0..1);
                },
            )
            .unwrap();
        fluid.mark_encoded(true);
        view.pin_frame(&mut pins).unwrap();
        snapshots.push(copy(&ctx, &mut encoder, &target));
    }
    renderer.pin_frame(&mut pins).unwrap();
    target.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    fluid.presented();
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
    for (i, snapshot) in snapshots.into_iter().enumerate() {
        let pixels = read(&ctx, snapshot).await;
        // The synthetic blue layer is at 0.75. One metre of water reaches 0.70,
        // the shallower surface is at 0.775 and dry cells write no depth.
        pixel(
            &pixels,
            32,
            32,
            if i == 0 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            },
        );
        pixel(&pixels, 1, 1, [0, 0, 255, 255]);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fluid_surface_precedes_the_scene_depth_snapshot_native() {
    pollster::block_on(fluid_surface_precedes_the_scene_depth_snapshot());
}

// The same red model is above a shallow pool and submerged in a deeper one.
// Verify the frozen background survives the round trip and is attenuated.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn fluid_surface_material_and_tracer_quality() {
    use cell_3d::{
        display::QualityProfile::{Balanced, High, Low},
        effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset},
    };
    use render::{
        core::frame_resources::FrameResourceBudget,
        effects::{EffectRenderInput, EffectRenderResources},
        fluid_scene::SceneFluidRenderer,
    };
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (source, mut projection) = fixture();
    projection.draws[0].world = Affine3d::from_scale_rotation_translation(
        [3.; 3],
        [
            -std::f64::consts::FRAC_1_SQRT_2,
            0.,
            0.,
            std::f64::consts::FRAC_1_SQRT_2,
        ],
        [0., 0.5, 0.],
    );
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer.update(&projection, &source).unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), SIZE, SIZE, FORMAT)
        .unwrap();
    let camera = StaticCamera {
        view_projection: [
            [0.2, 0., 0., 0.],
            [0., 0., -0.1, 0.],
            [0., -0.2, 0., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0., 8., 0.],
        forward: [0., -1., 0.],
    };
    let mut fluid = SceneFluidRenderer::default();
    let resources = EffectRenderResources::default();
    let mut snapshots = vec![];
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    for (tier, depth, absorb, tracers, oblique_bend) in [
        (High, 0.25, 0., 0, None),
        (High, 1., 0., 0, None),
        (High, 1., 8., 0, None),
        (High, 1., 8., 512, None),
        (Balanced, 1., 8., 0, None),
        (Low, 1., 8., 0, None),
        (High, 1., 0., 0, Some(0.)),
        (High, 1., 0., 0, Some(1.)),
    ] {
        view.set_raster_quality(tier);
        view.set_edge_antialiasing(false);
        let mut def = FluidPreset::Still.build();
        def.initial_depth = depth;
        def.surface.opacity = 0.;
        def.surface.absorption = [absorb; 3];
        let mut camera = camera;
        if let Some(bend) = oblique_bend {
            let k = std::f64::consts::FRAC_1_SQRT_2;
            camera.forward = [k, -k, 0.];
            camera.view_projection[1][0] = 0.2;
            camera.view_projection[3][0] = 1.4;
            def.surface.refraction = bend;
        }
        def.tracer_count = tracers;
        let mut frame = EffectFrame::default();
        frame.fluid.push(FluidDraw {
            system: local("water"),
            definition: Arc::new(def),
            local_to_world: EffectTransform::default().matrix(),
            local_wind: Default::default(),
            seed: 0,
            tint: [1.; 4],
            phase_ticks: 0.,
            cycle: 0,
        });
        let inputs = [EffectRenderInput {
            instance_id: 1,
            frame: &frame,
            resources: &resources,
        }];
        assert_eq!(
            fluid
                .prepare(
                    &ctx,
                    &inputs,
                    camera,
                    &mut view,
                    &mut FrameResourceBudget::default(),
                    &mut pins,
                    renderer.consumer()
                )
                .unwrap(),
            Some(true)
        );
        renderer
            .encode(&mut view, &mut encoder, &target, camera, [0., 0., 0., 1.])
            .unwrap();
        let stats = view.stats();
        match tier {
            Low => assert_eq!(stats.transmission_bytes, 0),
            Balanced => assert_eq!(stats.transmission_bytes, u64::from(SIZE).pow(2) * 12),
            High => assert_eq!(stats.transmission_mip_draw_calls, 6),
        }
        view.pin_frame(&mut pins).unwrap();
        snapshots.push(copy(&ctx, &mut encoder, &target));
    }
    renderer.pin_frame(&mut pins).unwrap();
    target.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
    let mut images = vec![];
    for snapshot in snapshots {
        images.push(read(&ctx, snapshot).await);
    }
    pixel(&images[0], 32, 32, [255, 0, 0, 255]);
    let center = 4 * (32 * SIZE as usize + 32);
    assert!(
        images[1][center] > 220,
        "clear water should transmit the submerged triangle"
    );
    assert!(
        images[2][center] < 130,
        "absorbing water should attenuate the triangle"
    );
    let markers = images[3]
        .chunks_exact(4)
        .zip(images[2].chunks_exact(4))
        .filter(|(a, b)| a[0] > 210 && a[1] > 130 && a != b)
        .count();
    assert!(markers > 4, "no visible surface tracers");
    let bent = images[6]
        .chunks_exact(4)
        .zip(images[7].chunks_exact(4))
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 24)
        .count();
    assert!(
        bent > 8,
        "oblique refraction did not displace the submerged triangle"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fluid_surface_material_and_tracer_quality_native() {
    pollster::block_on(fluid_surface_material_and_tracer_quality());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn fluid_whitewater_keeps_five_presented_presets_stable_when_paused() {
    use cell_3d::{
        display::QualityProfile,
        effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset},
    };
    use render::{
        core::frame_resources::FrameResourceBudget,
        effects::{EffectRenderInput, EffectRenderResources},
        fluid_scene::SceneFluidRenderer,
    };
    const EDGE: u32 = 256;
    const END: u32 = 48;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (source, mut projection) = fixture();
    projection.draws.clear();
    projection.bounds = None;
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer.update(&projection, &source).unwrap();
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_raster_quality(QualityProfile::High);
    let mut ui = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), EDGE, EDGE, FORMAT)
        .unwrap();
    let camera = StaticCamera {
        view_projection: [
            [0.219, 0., 0., 0.],
            [0., 0., -0.085, 0.],
            [0., -0.219, 0., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0., 8., 0.],
        forward: [0., -1., 0.],
    };
    let resources = EffectRenderResources::default();
    for (name, preset) in [
        ("still", FluidPreset::Still),
        ("ripples", FluidPreset::Ripples),
        ("dam", FluidPreset::Dam),
        ("baffle", FluidPreset::Baffle),
        ("inlet", FluidPreset::Inlet),
    ] {
        let mut fluid = SceneFluidRenderer::default();
        let mut definition = preset.build();
        definition.resolution = 64;
        definition.tracer_count = 0;
        let mut frame = EffectFrame::default();
        frame.fluid.push(FluidDraw {
            system: local("water"),
            definition: Arc::new(definition),
            local_to_world: EffectTransform::default().matrix(),
            local_wind: Default::default(),
            seed: 11,
            tint: [1.; 4],
            phase_ticks: f64::from(END * 2),
            cycle: 0,
        });
        let inputs = [EffectRenderInput {
            instance_id: 1,
            frame: &frame,
            resources: &resources,
        }];
        let mut captured = Vec::new();
        for i in 0..=END.div_ceil(4) {
            let mut pins = ctx.device_resources().new_frame().unwrap();
            assert_eq!(
                fluid
                    .prepare(
                        &ctx,
                        &inputs,
                        camera,
                        &mut view,
                        &mut FrameResourceBudget::default(),
                        &mut pins,
                        renderer.consumer()
                    )
                    .unwrap(),
                Some(true)
            );
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            renderer
                .encode(
                    &mut view,
                    &mut encoder,
                    &target,
                    camera,
                    [0.06, 0.08, 0.12, 1.],
                )
                .unwrap();
            fluid.mark_encoded(true);
            view.pin_frame(&mut pins).unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            target.pin_frame(&mut pins).unwrap();
            let snap =
                (i >= END.div_ceil(4) - 1).then(|| copy_square(&ctx, &mut encoder, &target, EDGE));
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            fluid.presented();
            if let Some(snap) = snap {
                captured.push(read(&ctx, snap).await);
            }
            #[cfg(not(target_arch = "wasm32"))]
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(60)),
                })
                .unwrap();
            #[cfg(target_arch = "wasm32")]
            {
                let (tx, rx) = flume::bounded(1);
                ctx.queue().on_submitted_work_done(move || {
                    let _ = tx.send(());
                });
                rx.recv_async().await.unwrap();
            }
        }
        assert!(fluid.warning().is_none(), "{name}: {:?}", fluid.warning());
        assert!(!fluid.pending());
        assert!(
            fluid
                .diagnostics(1, &local("water"))
                .unwrap()
                .contains("48/48")
        );
        assert_eq!(captured.len(), 2);
        assert!(captured[0] == captured[1], "{name}: frozen water changed");
        let pixels = &captured[0];
        assert!(
            pixels
                .chunks_exact(4)
                .filter(|p| *p != &pixels[..4])
                .count()
                > 256
        );
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = std::env::var_os("CELL_FLUID_QA") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            image::save_buffer(
                dir.join(format!("{name}.png")),
                pixels,
                EDGE,
                EDGE,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    assert!(scope.pop().await.is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fluid_whitewater_keeps_five_presented_presets_stable_when_paused_native() {
    pollster::block_on(fluid_whitewater_keeps_five_presented_presets_stable_when_paused());
}
