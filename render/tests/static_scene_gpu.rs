//! Actual GPU readbacks; the same asynchronous acceptance bodies run on native and Chrome WebGPU.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::{AssetId, BlobId};
use math::core::Affine3d;
use render::{RenderContext, UiMeshRenderer, three_d::*, ui::external_image::ExternalImageTarget};
use std::{cell::Cell, collections::BTreeMap, sync::Arc};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 64;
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
        .expect("static-scene pixels require an actual GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("static-scene GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("static-scene GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("static-scene pixels require a real GPU device");
    RenderContext::new(instance, Arc::new(device), Arc::new(queue), None, None)
}
fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn version(ids: &mut SequenceIdGenerator) -> ResourceVersion {
    ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    }
}
fn reference(version: ResourceVersion) -> AssetRef {
    AssetRef {
        asset: version.asset,
        revision: Some(version.revision),
    }
}
fn world(scale: [f64; 3], translation: [f64; 3]) -> Affine3d {
    Affine3d::from_scale_rotation_translation(scale, [0., 0., 0., 1.], translation)
}
fn camera() -> StaticCamera {
    StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., 1.],
    }
}
fn append(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<u8>) -> TypedStream {
    let offset = bytes.len() as u64;
    let len = values.len() as u64;
    bytes.extend(values);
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
}
fn triangle() -> (ModelAsset, Vec<u8>) {
    let mut bytes = Vec::new();
    let positions = append(
        &mut bytes,
        ElementFormat::F32x3,
        [-0.8_f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    let uv0 = append(
        &mut bytes,
        ElementFormat::F32x2,
        [0.25_f32; 6]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    let uv1 = append(
        &mut bytes,
        ElementFormat::F32x2,
        [0.75_f32; 6]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    let indices = append(
        &mut bytes,
        ElementFormat::U32,
        [0_u32, 1, 2]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
    );
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: local("node"),
            name: "GPU triangle".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: local("mesh"),
            primitives: vec![MeshPrimitive {
                id: local("primitive"),
                positions,
                normals: None,
                tangents: None,
                texcoords: vec![uv0, uv1],
                colors: None,
                indices,
                material_slot: None,
                bounds: Bounds {
                    min: [-1., -1., 0.],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
    };
    model.validate().unwrap();
    (model, bytes)
}
fn texture(pixels: [u8; 16]) -> TextureAsset {
    TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&pixels),
            len: 16,
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 16,
            }],
        }],
    }
}
fn unlit(color: [f64; 4], alpha: AlphaMode) -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Unlit { color },
        alpha,
        double_sided: false,
        textures: vec![],
    }
}
fn binding(texture: ResourceVersion) -> TextureBinding {
    TextureBinding {
        id: local("base"),
        texture: AssetRef {
            asset: texture.asset,
            revision: None,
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
    }
}
#[derive(Default)]
struct Source {
    models: BTreeMap<ResourceVersion, ModelAsset>,
    materials: BTreeMap<ResourceVersion, MaterialAsset>,
    textures: BTreeMap<ResourceVersion, TextureAsset>,
    heads: BTreeMap<AssetId, ResourceVersion>,
    blocks: BTreeMap<BlobId, Vec<u8>>,
    reads: Cell<usize>,
    ignore_pin: bool,
}
impl SceneRenderSource for Source {
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        if !self.ignore_pin {
            if let Some(revision) = r.revision {
                return Some(ResourceVersion {
                    asset: r.asset,
                    revision,
                });
            }
        }
        self.heads.get(&r.asset).copied()
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        self.models.get(&v)
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        self.materials.get(&v)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        self.textures.get(&v)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.reads.set(self.reads.get() + 1);
        self.blocks.get(&block.blob).map(Vec::as_slice)
    }
}
struct Fixture {
    ids: SequenceIdGenerator,
    source: Source,
    projection: SceneProjection,
    model: ResourceVersion,
    material: ResourceVersion,
    texture: ResourceVersion,
}
impl Fixture {
    fn new(count: usize) -> Self {
        let mut ids = SequenceIdGenerator::new(700_000);
        let model = version(&mut ids);
        let material = version(&mut ids);
        let tex = version(&mut ids);
        let (document, bytes) = triangle();
        let pixels = [255, 0, 0, 255].repeat(4).try_into().unwrap();
        let texture_doc = texture(pixels);
        let mut material_doc = unlit([1.; 4], AlphaMode::Opaque);
        material_doc.textures.push(binding(tex));
        let source = Source {
            models: BTreeMap::from([(model, document)]),
            materials: BTreeMap::from([(material, material_doc)]),
            textures: BTreeMap::from([(tex, texture_doc)]),
            heads: BTreeMap::from([(material.asset, material), (tex.asset, tex)]),
            blocks: BTreeMap::from([
                (BlobId::for_bytes(&bytes), bytes),
                (BlobId::for_bytes(&pixels), pixels.to_vec()),
            ]),
            ..Default::default()
        };
        let draws = (0..count)
            .map(|_| StaticDraw {
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: local("node"),
                    primitive: local("primitive"),
                },
                entity: ProjectedEntityId::Author(ids.generate()),
                geometry: PrimitiveKey {
                    model,
                    primitive: local("primitive"),
                },
                world: world([1.; 3], [0., 0., 0.5]),
                material: Some(reference(material)),
                cast_shadows: false,
                receive_shadows: false,
            })
            .collect();
        Self {
            ids,
            source,
            projection: SceneProjection {
                draws,
                unique_primitives: 1,
                ..Default::default()
            },
            model,
            material,
            texture: tex,
        }
    }
    fn add_material(&mut self, document: MaterialAsset) -> ResourceVersion {
        let key = version(&mut self.ids);
        self.source.materials.insert(key, document);
        self.source.heads.insert(key.asset, key);
        key
    }
    fn replace_texture(&mut self, pixels: [u8; 16]) -> ResourceVersion {
        let key = ResourceVersion {
            asset: self.texture.asset,
            revision: self.ids.generate(),
        };
        self.source.textures.insert(key, texture(pixels));
        self.source
            .blocks
            .insert(BlobId::for_bytes(&pixels), pixels.to_vec());
        self.source.heads.insert(key.asset, key);
        key
    }
}
fn target(ctx: &RenderContext<'_>) -> Arc<ExternalImageTarget> {
    // Registry-produced targets exercise the real external-image ownership and format contract.
    UiMeshRenderer::new_with_format(ctx, FORMAT)
        .external_images_mut()
        .create_target(ExternalImageId::new(), WIDTH, HEIGHT, FORMAT)
        .unwrap()
}
fn encoder(ctx: &RenderContext<'_>) -> wgpu::CommandEncoder {
    ctx.device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("static-scene GPU acceptance"),
        })
}
fn copy(
    ctx: &RenderContext<'_>,
    encoder: &mut wgpu::CommandEncoder,
    target: &ExternalImageTarget,
) -> wgpu::Buffer {
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("static-scene pixel readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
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
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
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
            tx.send(result).unwrap();
        });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .expect("GPU readback timed out");
    rx.recv_async()
        .await
        .expect("GPU map callback dropped")
        .expect("GPU map failed");
    let bytes = buffer.slice(..).get_mapped_range().to_vec();
    buffer.unmap();
    bytes
}
async fn pixels(
    ctx: &RenderContext<'_>,
    renderer: &StaticSceneRenderer,
    view: &mut StaticSceneView,
    target: &ExternalImageTarget,
    camera: StaticCamera,
) -> Vec<u8> {
    let mut commands = encoder(ctx);
    renderer
        .encode(view, &mut commands, target, camera, [0., 0., 0., 0.])
        .unwrap();
    let buffer = copy(ctx, &mut commands, target);
    ctx.queue().submit(Some(commands.finish()));
    read(ctx, buffer).await
}
fn at(bytes: &[u8], x: usize, y: usize) -> &[u8] {
    let offset = (y * WIDTH as usize + x) * 4;
    &bytes[offset..offset + 4]
}
fn near(actual: &[u8], expected: [u8; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(&a, b)| a.abs_diff(b) <= 4),
        "actual {actual:?}, expected {expected:?}"
    );
}
async fn validation(scope: wgpu::ErrorScopeGuard) {
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn shared_instances_transform_updates_and_floating_texture_revision_have_real_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1000);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(
        fixture.source.reads.get(),
        2,
        "one geometry block and one texture block"
    );
    let initial = renderer.stats();
    assert_eq!(
        (
            initial.draws,
            initial.geometries,
            initial.materials,
            initial.textures
        ),
        (1000, 1, 1, 1)
    );
    assert_eq!(initial.texture_bytes, 16);
    assert!(initial.geometry_upload_bytes > 0);
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [255, 0, 0, 255],
    );
    assert_eq!(
        (
            view.stats().instances,
            view.stats().draw_calls,
            view.stats().triangles
        ),
        (1000, 1, 1000)
    );
    for draw in &mut fixture.projection.draws {
        draw.world = world([0.5, 0.5, 1.], [0.5, 0., 0.5]);
    }
    fixture.source.reads.set(0);
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(fixture.source.reads.get(), 0);
    let changed = renderer.stats();
    assert_eq!(
        (
            changed.geometry_upload_bytes,
            changed.texture_upload_bytes,
            changed.material_upload_bytes
        ),
        (0, 0, 0)
    );
    let transformed = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&transformed, 32, 32), [0; 4]);
    near(at(&transformed, 48, 32), [255, 0, 0, 255]);
    assert_eq!(view.stats().instance_upload_bytes, 1000 * 64);
    let green = fixture.replace_texture([0, 255, 0, 255].repeat(4).try_into().unwrap());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(fixture.source.reads.get(), 1);
    assert_eq!(renderer.stats().geometry_upload_bytes, 0);
    assert_eq!(renderer.stats().texture_upload_bytes, 16);
    assert!(
        renderer.stats().material_upload_bytes > 0,
        "same material revision must bind its newly resolved floating texture"
    );
    assert_ne!(green, fixture.texture);
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            48,
            32,
        ),
        [0, 255, 0, 255],
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_instances_transform_updates_and_floating_texture_revision_have_real_pixels_native() {
    pollster::block_on(
        shared_instances_transform_updates_and_floating_texture_revision_have_real_pixels(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn failed_missing_pin_uv_and_budget_updates_preserve_the_accepted_scene() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(
        &ctx,
        StaticSceneLimits {
            max_draws: 1,
            max_textures: 1,
            max_texture_bytes: 16,
            ..Default::default()
        },
    );
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let accepted = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let accepted_stats = renderer.stats();
    for case in 0..7 {
        let mut failed = fixture.projection.clone();
        let mut removed_model = None;
        let mut removed_texture = None;
        match case {
            0 => failed.draws[0].geometry.model = version(&mut fixture.ids),
            1 => {
                fixture.source.ignore_pin = true;
                fixture.source.heads.insert(
                    fixture.material.asset,
                    ResourceVersion {
                        asset: fixture.material.asset,
                        revision: fixture.ids.generate(),
                    },
                );
            }
            2 => {
                let mut document = fixture.source.materials[&fixture.material].clone();
                document.textures[0].uv_set = 2;
                failed.draws[0].material = Some(reference(fixture.add_material(document)));
            }
            3 => failed.draws.push(failed.draws[0].clone()),
            4 => {
                let key = ResourceVersion {
                    asset: fixture.model.asset,
                    revision: fixture.ids.generate(),
                };
                let mut model = fixture.source.models[&fixture.model].clone();
                model.blocks[0].blob = BlobId::for_bytes(b"missing geometry bytes");
                fixture.source.models.insert(key, model);
                failed.draws[0].geometry.model = key;
            }
            5 => removed_model = fixture.source.models.remove(&fixture.model),
            6 => removed_texture = fixture.source.textures.remove(&fixture.texture),
            _ => unreachable!(),
        }
        assert!(
            renderer.update(&failed, &fixture.source).is_err(),
            "case {case} must reject"
        );
        assert_eq!(
            renderer.stats(),
            accepted_stats,
            "case {case} changed accepted counters"
        );
        assert_eq!(
            pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            accepted,
            "case {case} changed accepted pixels"
        );
        fixture.source.ignore_pin = false;
        if let Some(model) = removed_model {
            fixture.source.models.insert(fixture.model, model);
        }
        if let Some(texture) = removed_texture {
            fixture.source.textures.insert(fixture.texture, texture);
        }
        fixture
            .source
            .heads
            .insert(fixture.material.asset, fixture.material);
    }
    // Each resource cap admits the old scene exactly, then rejects a larger revision.
    for kind in ["geometry", "texture", "decode"] {
        let mut budget_fixture = Fixture::new(1);
        let mut limits = StaticSceneLimits::default();
        match kind {
            "geometry" => limits.max_geometry_bytes = accepted_stats.geometry_bytes,
            "texture" => limits.max_texture_bytes = accepted_stats.texture_bytes,
            // 3 positions (36), two UV sets (48), three indices (12), texture (16).
            "decode" => limits.max_decode_bytes = 112,
            _ => unreachable!(),
        }
        let mut limited = StaticSceneRenderer::new(&ctx, limits);
        limited
            .update(&budget_fixture.projection, &budget_fixture.source)
            .unwrap();
        let mut limited_view = StaticSceneView::new(&limited, StaticViewLimits::default());
        let prior = pixels(&ctx, &limited, &mut limited_view, &output, camera()).await;
        let stats = limited.stats();
        if kind == "texture" {
            let bytes = [0, 255, 0, 255].repeat(8);
            let mut document = budget_fixture.source.textures[&budget_fixture.texture].clone();
            document.mips[0].width = 4;
            document.mips[0].chunks[0].len = 32;
            document.blocks[0].len = 32;
            document.blocks[0].blob = BlobId::for_bytes(&bytes);
            document.validate().unwrap();
            let key = ResourceVersion {
                asset: budget_fixture.texture.asset,
                revision: budget_fixture.ids.generate(),
            };
            budget_fixture
                .source
                .blocks
                .insert(BlobId::for_bytes(&bytes), bytes);
            budget_fixture.source.textures.insert(key, document);
            budget_fixture.source.heads.insert(key.asset, key);
        } else {
            let mut document = budget_fixture.source.models[&budget_fixture.model].clone();
            let mut bytes = budget_fixture.source.blocks[&document.blocks[0].blob].clone();
            // Six duplicate triangles increase only the validated index stream.
            for _ in 0..5 {
                bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
            }
            let indices = &mut document.meshes[0].primitives[0].indices;
            indices.count = 18;
            indices.chunks[0].len = 18 * 4;
            document.blocks[0].len = bytes.len() as u64;
            document.blocks[0].blob = BlobId::for_bytes(&bytes);
            document.validate().unwrap();
            let key = ResourceVersion {
                asset: budget_fixture.model.asset,
                revision: budget_fixture.ids.generate(),
            };
            budget_fixture
                .source
                .blocks
                .insert(BlobId::for_bytes(&bytes), bytes);
            budget_fixture.source.models.insert(key, document);
            budget_fixture.projection.draws[0].geometry.model = key;
        }
        assert!(
            limited
                .update(&budget_fixture.projection, &budget_fixture.source)
                .is_err(),
            "{kind} budget must reject"
        );
        assert_eq!(
            limited.stats(),
            stats,
            "{kind} budget changed accepted resource stats"
        );
        assert_eq!(
            pixels(&ctx, &limited, &mut limited_view, &output, camera()).await,
            prior,
            "{kind} budget changed accepted pixels"
        );
    }
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn failed_missing_pin_uv_and_budget_updates_preserve_the_accepted_scene_native() {
    pollster::block_on(failed_missing_pin_uv_and_budget_updates_preserve_the_accepted_scene());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn independent_views_and_repeated_view_encoding_keep_camera_and_depth_in_encoder_order() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    // Large world coordinates are rebased in f64 before the GPU conversion.
    fixture.projection.draws[0].world = world([0.5, 0.5, 1.], [1.0e12, 0., 0.5]);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output_a = target(&ctx);
    let output_b = target(&ctx);
    let mut view_a = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut view_b = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let mut center = camera();
    center.origin[0] = 1.0e12;
    let mut right = center;
    right.view_projection[3][0] = 0.5;
    for same_view in [false, true] {
        let mut commands = encoder(&ctx);
        renderer
            .encode(&mut view_a, &mut commands, &output_a, center, [0.; 4])
            .unwrap();
        let before = copy(&ctx, &mut commands, &output_a);
        renderer
            .encode(
                if same_view { &mut view_a } else { &mut view_b },
                &mut commands,
                &output_b,
                right,
                [0.; 4],
            )
            .unwrap();
        let after = copy(&ctx, &mut commands, &output_b);
        ctx.queue().submit(Some(commands.finish()));
        let a = read(&ctx, before).await;
        let b = read(&ctx, after).await;
        near(at(&a, 32, 32), [255, 0, 0, 255]);
        near(at(&a, 48, 32), [0; 4]);
        near(at(&b, 32, 32), [0; 4]);
        near(at(&b, 48, 32), [255, 0, 0, 255]);
    }
    assert_eq!(renderer.stats().geometries, 1);
    assert_eq!(view_b.stats().depth_bytes, u64::from(WIDTH * HEIGHT * 4));
    view_a.release_targets();
    assert_eq!(view_a.stats(), StaticViewStats::default());
    near(
        at(
            &pixels(&ctx, &renderer, &mut view_b, &output_b, center).await,
            32,
            32,
        ),
        [255, 0, 0, 255],
    );
    near(
        at(
            &pixels(&ctx, &renderer, &mut view_a, &output_a, center).await,
            32,
            32,
        ),
        [255, 0, 0, 255],
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn independent_views_and_repeated_view_encoding_keep_camera_and_depth_in_encoder_order_native() {
    pollster::block_on(
        independent_views_and_repeated_view_encoding_keep_camera_and_depth_in_encoder_order(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn linear_texture_alpha_depth_sort_and_mirror_contracts_match_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    // Decode sRGB 128 to linear, multiply by linear .5, then encode once: expected 92.
    fixture.replace_texture([128, 128, 128, 255].repeat(4).try_into().unwrap());
    let mut gray = fixture.source.materials[&fixture.material].clone();
    gray.model = MaterialModel::Unlit {
        color: [0.5, 0.5, 0.5, 1.],
    };
    let gray_key = fixture.add_material(gray);
    fixture.projection.draws[0].material = Some(reference(gray_key));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [92, 92, 92, 255],
    );
    // UV1 selects the bottom-right texel; UV0 would produce red instead.
    fixture.replace_texture([
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ]);
    let mut uv = fixture.source.materials[&fixture.material].clone();
    uv.textures[0].uv_set = 1;
    let uv_key = fixture.add_material(uv);
    fixture.projection.draws[0].material = Some(reference(uv_key));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [255, 255, 0, 255],
    );
    // Offset, scale and rotation apply to the selected UV in that order.
    // R90 * (.25,.25)*2 + (1.25,.25) = (.75,.75), the same yellow texel.
    let mut transformed_uv = fixture.source.materials[&fixture.material].clone();
    transformed_uv.textures[0].transform = TextureTransform {
        offset: [1.25, 0.25],
        scale: [2., 2.],
        rotation: std::f64::consts::FRAC_PI_2,
    };
    let transformed_key = fixture.add_material(transformed_uv);
    fixture.projection.draws[0].material = Some(reference(transformed_key));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [255, 255, 0, 255],
    );
    // A negative determinant flips front-face selection, preserving this single-sided triangle.
    fixture.projection.draws[0].world = world([-1., 1., 1.], [0., 0., 0.5]);
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [255, 255, 0, 255],
    );
    let red = fixture.add_material(unlit([1., 0., 0., 0.5], AlphaMode::Blend));
    let blue = fixture.add_material(unlit([0., 0., 1., 0.5], AlphaMode::Blend));
    let mut near_red = fixture.projection.draws[0].clone();
    near_red.world = world([1.; 3], [0., 0., 0.2]);
    near_red.material = Some(reference(red));
    let mut far_blue = near_red.clone();
    far_blue.world = world([1.; 3], [0., 0., 0.8]);
    far_blue.material = Some(reference(blue));
    // Input is deliberately near-first; back-to-front blend must yield linear (.5, 0, .25), alpha .75.
    fixture.projection.draws = vec![near_red.clone(), far_blue];
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [188, 0, 137, 191],
    );
    assert_eq!(view.stats().draw_calls, 2);
    let green = fixture.add_material(unlit([0., 1., 0., 1.], AlphaMode::Opaque));
    let mut occluder = near_red.clone();
    occluder.world = world([1.; 3], [0., 0., 0.1]);
    occluder.material = Some(reference(green));
    fixture.projection.draws.push(occluder.clone());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [0, 255, 0, 255],
    );
    // Rejected mask fragments must leave both color and depth available to an opaque surface behind.
    let mask = fixture.add_material(unlit([1., 0., 0., 0.4], AlphaMode::Mask { cutoff: 0.5 }));
    near_red.material = Some(reference(mask));
    near_red.world = world([1.; 3], [0., 0., 0.1]);
    occluder.world = world([1.; 3], [0., 0., 0.8]);
    fixture.projection.draws = vec![near_red, occluder];
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            32,
            32,
        ),
        [0, 255, 0, 255],
    );
    // Keep primitive-local transparent depth when rebasing an origin too large to add .2/.4.
    let mut distant_draws = Vec::new();
    for (local_z, material) in [(0.2_f32, red), (0.4_f32, blue)] {
        let mut model = fixture.source.models[&fixture.model].clone();
        let mut bytes = fixture.source.blocks[&model.blocks[0].blob].clone();
        for vertex in 0..3 {
            let offset = vertex * 12 + 8;
            bytes[offset..offset + 4].copy_from_slice(&local_z.to_le_bytes());
        }
        model.meshes[0].primitives[0].bounds.min[2] = f64::from(local_z);
        model.meshes[0].primitives[0].bounds.max[2] = f64::from(local_z);
        model.blocks[0].blob = BlobId::for_bytes(&bytes);
        let key = ResourceVersion {
            asset: fixture.model.asset,
            revision: fixture.ids.generate(),
        };
        fixture
            .source
            .blocks
            .insert(BlobId::for_bytes(&bytes), bytes);
        fixture.source.models.insert(key, model);
        let mut draw = fixture.projection.draws[0].clone();
        draw.geometry.model = key;
        draw.material = Some(reference(material));
        draw.world = world([1.; 3], [0., 0., 1e20]);
        distant_draws.push(draw);
    }
    fixture.projection.draws = distant_draws;
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let mut distant_camera = camera();
    distant_camera.origin[2] = 1e20;
    near(
        at(
            &pixels(&ctx, &renderer, &mut view, &output, distant_camera).await,
            32,
            32,
        ),
        [188, 0, 137, 191],
    );
    fixture.projection.draws[0].geometry.model = fixture.model;
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.5]);
    let pbr = fixture.add_material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0., 0., 1., 1.],
            metallic: 1.,
            roughness: 0.2,
            emissive: [10., 0., 0.],
            normal_scale: 1.,
            occlusion_strength: 1.,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    });
    fixture.projection.draws.truncate(1);
    fixture.projection.draws[0].material = Some(reference(pbr));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    assert_eq!(
        renderer.diagnostics(),
        &[PreviewDiagnostic::PbrBaseColorOnly(pbr)]
    );
    let pbr_pixels = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&pbr_pixels, 32, 32), [0, 0, 255, 255]);
    let mut matcap_binding = binding(fixture.texture);
    matcap_binding.usage = TextureUsage::MatCap;
    matcap_binding.channels = TextureChannels::Rgb;
    let matcap = fixture.add_material(MaterialAsset {
        model: MaterialModel::MatCap { tint: [1.; 4] },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![matcap_binding],
    });
    fixture.projection.draws[0].material = Some(reference(matcap));
    assert!(matches!(
        renderer.update(&fixture.projection, &fixture.source),
        Err(StaticRenderError::Unsupported(_))
    ));
    assert_eq!(
        renderer.diagnostics(),
        &[PreviewDiagnostic::PbrBaseColorOnly(pbr)]
    );
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        pbr_pixels
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn linear_texture_alpha_depth_sort_and_mirror_contracts_match_pixels_native() {
    pollster::block_on(linear_texture_alpha_depth_sort_and_mirror_contracts_match_pixels());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn rejected_view_inputs_preserve_prior_stats_and_target_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let fixture = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let stats = view.stats();
    let wrong_format = UiMeshRenderer::new_with_format(&ctx, FORMAT)
        .external_images_mut()
        .create_target(
            ExternalImageId::new(),
            WIDTH,
            HEIGHT,
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .unwrap();
    let foreign = context().await;
    let foreign_scope = foreign
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let foreign_target = target(&foreign);
    for case in 0..4 {
        let mut commands = encoder(&ctx);
        let mut invalid_camera = camera();
        let destination = match case {
            0 => &*wrong_format,
            1 => &*foreign_target,
            2 => {
                invalid_camera.view_projection[0][0] = f32::NAN;
                &*output
            }
            3 => {
                invalid_camera.origin[0] = 1e100;
                &*output
            }
            _ => unreachable!(),
        };
        let error = renderer
            .encode(
                &mut view,
                &mut commands,
                destination,
                invalid_camera,
                [0.; 4],
            )
            .unwrap_err();
        match case {
            0 => assert!(matches!(error, StaticRenderError::TargetFormat)),
            1 => assert!(matches!(error, StaticRenderError::WrongDevice)),
            _ => assert!(matches!(error, StaticRenderError::NonFinite)),
        }
        assert_eq!(
            view.stats(),
            stats,
            "case {case} mutated accepted view stats"
        );
        // Submit the rejected encoder plus a copy: even its encoded commands must be unchanged.
        let buffer = copy(&ctx, &mut commands, &output);
        ctx.queue().submit(Some(commands.finish()));
        assert_eq!(
            read(&ctx, buffer).await,
            prior,
            "case {case} mutated accepted output"
        );
    }
    let mut limited = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            max_instance_bytes: 63,
            ..Default::default()
        },
    );
    let mut commands = encoder(&ctx);
    assert!(matches!(
        renderer.encode(&mut limited, &mut commands, &output, camera(), [0.; 4]),
        Err(StaticRenderError::Budget("view instances"))
    ));
    assert_eq!(limited.stats(), StaticViewStats::default());
    let mut depth_limited = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            max_depth_bytes: 1,
            ..Default::default()
        },
    );
    assert!(matches!(
        renderer.encode(
            &mut depth_limited,
            &mut commands,
            &output,
            camera(),
            [0.; 4]
        ),
        Err(StaticRenderError::Budget("view depth"))
    ));
    let buffer = copy(&ctx, &mut commands, &output);
    ctx.queue().submit(Some(commands.finish()));
    assert_eq!(read(&ctx, buffer).await, prior);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        prior
    );
    validation(scope).await;
    validation(foreign_scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn rejected_view_inputs_preserve_prior_stats_and_target_pixels_native() {
    pollster::block_on(rejected_view_inputs_preserve_prior_stats_and_target_pixels());
}
