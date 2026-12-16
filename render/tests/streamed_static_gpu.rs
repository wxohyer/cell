//! Budgeted static geometry/texture acceptance, identical native and browser body.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use cell_3d::projection::*;
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::{AssetId, BlobId};
use render::core::{
    resource_budget::{ConsumerKind, ResourceClass},
    upload_scheduler::UploadScheduler,
};
use render::three_d::*;
use render::{
    RenderContext, UiMeshRenderer,
    three_d::{StaticCamera, StaticSceneView, StaticViewLimits},
    ui::external_image::ExternalImageTarget,
};
use std::cell::Cell;
use std::{collections::BTreeMap, sync::Arc};
const WIDTH: u32 = 64;
const HEIGHT: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
use math::core::Affine3d;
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
    RenderContext::new(instance, device, queue, None, None)
}
async fn limited_context(bytes: u64) -> RenderContext<'static> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance.request_adapter(&Default::default()).await.unwrap();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    let domain = render::DeviceResources::new(
        instance,
        device,
        queue,
        render::core::resource_budget::DeviceBudgetLimits {
            max_physical_bytes: bytes,
            ..Default::default()
        },
    );
    RenderContext::from_device_resources(domain, None, None)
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
        lighting: None,
        skinning: None,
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
    (model, bytes)
}
fn skinned_triangle() -> (ModelAsset, Vec<u8>, [[f32; 4]; 4]) {
    let (mut model, mut bytes) = triangle();
    let joints = append(
        &mut bytes,
        ElementFormat::U16x4,
        [0_u16, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect(),
    );
    let weights = append(
        &mut bytes,
        ElementFormat::F32x4,
        [0.5_f32, 0.5, 0., 0.]
            .into_iter()
            .cycle()
            .take(12)
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    let blob = BlobId::for_bytes(&bytes);
    model.blocks[0] = DataBlock {
        role: "geometry".into(),
        blob,
        len: bytes.len() as u64,
    };
    model.meshes[0].primitives[0].joints = Some(joints);
    model.meshes[0].primitives[0].weights = Some(weights);
    model.nodes.push(ModelNode {
        id: local("joint"),
        name: "Joint".into(),
        parent: None,
        transform: Transform::default(),
        mesh: None,
    });
    model.skinning = Some(cell_3d::skinning::SkinnedModel {
        skeleton: cell_3d::skinning::Skeleton {
            id: local("skeleton"),
            joints: vec![local("node"), local("joint")],
            parents: vec![None, None],
            rest_pose: vec![cell_3d::document::SceneTransform::default(); 2],
        },
        bindings: vec![cell_3d::skinning::SkinBinding {
            skeleton: local("skeleton"),
            joint_nodes: vec![local("node"), local("joint")],
            inverse_bind: vec![[[1., 0., 0., 0.]; 4]; 2],
        }],
    });
    model.validate().unwrap();
    let translate = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0.5, 0., 0., 1.],
    ];
    (model, bytes, translate)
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
    demand: cell_3d::display::ResourceDemand,
    verified_primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
    verified_mips: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
    models: BTreeMap<ResourceVersion, ModelAsset>,
    materials: BTreeMap<ResourceVersion, MaterialAsset>,
    textures: BTreeMap<ResourceVersion, TextureAsset>,
    heads: BTreeMap<AssetId, ResourceVersion>,
    blocks: BTreeMap<BlobId, Vec<u8>>,
    reads: Cell<usize>,
    ignore_pin: bool,
}
impl SceneRenderSource for Source {
    fn decoded_primitive(&self, key: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.verified_primitives.get(key).cloned()
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.verified_mips.get(&version).cloned()
    }
    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.demand
    }
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        if !self.ignore_pin
            && let Some(revision) = r.revision
        {
            return Some(ResourceVersion {
                asset: r.asset,
                revision,
            });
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
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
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
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    let mut commands = encoder(ctx);
    renderer
        .encode(view, &mut commands, target, camera, [0., 0., 0., 0.])
        .unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    let buffer = copy(ctx, &mut commands, target);
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    read(ctx, buffer).await
}

fn fixture(copies: usize) -> (Source, SceneProjection, u64, u64) {
    let mut ids = SequenceIdGenerator::new(9_000_000 + copies as u128 * 100);
    let mv = version(&mut ids);
    let mat = version(&mut ids);
    let tv = version(&mut ids);
    let (mut model, _) = triangle();
    let mut bytes = Vec::new();
    let mut positions = append(
        &mut bytes,
        ElementFormat::F32x3,
        [-0.8f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0.]
            .into_iter()
            .cycle()
            .take(copies * 9)
            .flat_map(f32::to_le_bytes)
            .collect(),
    );
    positions.count = (copies * 3) as u64;
    let mut uv = append(&mut bytes, ElementFormat::F32x2, vec![0u8; copies * 3 * 8]);
    uv.count = (copies * 3) as u64;
    let mut indices = append(
        &mut bytes,
        ElementFormat::U32,
        (0..copies as u32 * 3).flat_map(u32::to_le_bytes).collect(),
    );
    indices.count = (copies * 3) as u64;
    let primitive = &mut model.meshes[0].primitives[0];
    primitive.positions = positions;
    primitive.texcoords = vec![uv];
    primitive.indices = indices;
    model.blocks[0] = DataBlock {
        role: "geometry".into(),
        blob: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
    };
    let key = PrimitiveKey {
        model: mv,
        primitive: local("primitive"),
    };
    let decoded = Arc::new(
        model
            .decode_verified_primitive(&key.primitive, 16 * 1024 * 1024, |_| Some(bytes.as_slice()))
            .unwrap(),
    );
    let pixels = [220u8, 20, 10, 255].repeat(64 * 64);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 64,
            height: 64,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    };
    let mips = Arc::new(
        texture
            .decode_verified_mips(1024 * 1024, |_| Some(pixels.as_slice()))
            .unwrap(),
    );
    let mut material = unlit([1.; 4], AlphaMode::Opaque);
    material.textures.push(binding(tv));
    let source = Source {
        models: BTreeMap::from([(mv, model)]),
        materials: BTreeMap::from([(mat, material)]),
        textures: BTreeMap::from([(tv, texture)]),
        heads: BTreeMap::from([(mat.asset, mat), (tv.asset, tv)]),
        verified_primitives: BTreeMap::from([(key.clone(), decoded)]),
        verified_mips: BTreeMap::from([(tv, mips)]),
        ..Default::default()
    };
    let projection = SceneProjection {
        draws: vec![StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("node"),
                primitive: local("primitive"),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: key.into(),
            world: world([1.; 3], [0., 0., 0.5]),
            material: Some(reference(mat)),
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        }],
        unique_primitives: 1,
        ..Default::default()
    };
    (
        source,
        projection,
        (copies * 3 * (88 + 16 + 4)) as u64,
        pixels.len() as u64,
    )
}
async fn complete(ctx: &RenderContext<'_>) {
    let (tx, rx) = flume::bounded(1);
    ctx.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap();
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_static_large_resources_share_cancel_and_render() {
    let ctx = context().await;
    let domain = ctx.device_resources().clone();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let consumer = || {
        domain
            .budget()
            .register_consumer(ConsumerKind::Scene, Default::default())
            .unwrap()
    };
    let mut a = StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer()).unwrap();
    let mut b = StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer()).unwrap();
    complete(&ctx).await;
    let (source, projection, geometry_bytes, texture_bytes) = fixture(128);
    let first = a.begin_streamed_update(&projection, &source).unwrap();
    let second = b.begin_streamed_update(&projection, &source).unwrap();
    assert!(first.pending && second.pending);
    assert_eq!(first.destination_bytes, geometry_bytes + texture_bytes);
    assert_eq!(
        domain
            .budget()
            .stats()
            .by_class
            .get(&ResourceClass::Geometry)
            .copied()
            .unwrap_or(0),
        0,
        "CPU-only preparation does not allocate GPU destinations"
    );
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
    assert_eq!(
        source.reads.get(),
        0,
        "streamed preparation must never decode/read raw payloads"
    );
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let mut packed = 0;
    let mut payload = 0;
    let mut finished = false;
    for frame in 0..2000 {
        let mut frame_budget = render::core::frame_resources::FrameResourceBudget::new(
            render::core::frame_resources::FrameResourceLimits {
                cpu_prepare_bytes: 1024,
                upload_bytes: 2048,
            },
        );
        if b.finish_streamed_uploads_with_budget(&mut frame_budget)
            .unwrap()
        {
            assert_eq!(
                frame_budget.stats().dynamic_upload_reserved_bytes,
                b.streamed_status().commit_upload_bytes
            );
            finished = true;
            break;
        }
        if frame < 3 {
            let report = a.prepare_streamed_uploads(512).unwrap();
            assert!(report.cpu_packed_bytes <= 512);
            packed += report.cpu_packed_bytes;
            frame_budget
                .report_cpu_prepared(report.cpu_packed_bytes)
                .unwrap();
        } else if frame == 3 {
            a.cancel_streamed_update();
        }
        if frame == 2 {
            b.update_streamed_projection(&projection, &source).unwrap();
        }
        let report = b.prepare_streamed_uploads(512).unwrap();
        assert!(report.cpu_packed_bytes <= 512);
        packed += report.cpu_packed_bytes;
        frame_budget
            .report_cpu_prepared(report.cpu_packed_bytes)
            .unwrap();
        assert!(report.status.cpu_packed_source_bytes <= geometry_bytes);
        let upload = scheduler
            .pump(frame_budget.begin_upload_pump().unwrap())
            .unwrap();
        frame_budget
            .finish_upload_pump(
                upload.staging_bytes,
                upload.payload_bytes,
                upload.blocked.is_some(),
            )
            .unwrap();
        assert!(upload.staging_bytes <= 2048);
        payload += upload.payload_bytes;
        // Completion is deliberately asynchronous: encoded payload alone is never published.
        if upload.payload_bytes > 0 {
            assert!(b.streamed_status().pending);
        }
        complete(&ctx).await;
        assert_eq!(
            b.stats().update_generation,
            0,
            "old accepted scene stays intact until readiness"
        );
    }
    assert!(finished);
    assert_eq!(packed, geometry_bytes);
    assert_eq!(payload, geometry_bytes + texture_bytes);
    assert!(!b.streamed_status().pending);
    assert_eq!(b.streamed_status().ready_resources, 2);
    assert_eq!(b.shared_pool_stats().0.adoptions, 1);
    assert_eq!(b.shared_pool_stats().1.adoptions, 1);
    assert_eq!(b.stats().draws, 1);
    assert_eq!(
        b.stats().geometry_upload_bytes,
        0,
        "commit must not upload the streamed geometry again"
    );
    let mut view = StaticSceneView::new(&b, StaticViewLimits::default());
    let target = target(&ctx);
    let image = pixels(&ctx, &b, &mut view, &target, camera()).await;
    let at = (32 * 64 + 32) * 4;
    assert!(
        image[at] > 150 && image[at + 1] < 50 && image[at + 3] > 240,
        "streamed packed geometry/UV/texture must render correct pixels"
    );
    let mut shared =
        StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer()).unwrap();
    assert!(
        shared
            .begin_streamed_update(&projection, &source)
            .unwrap()
            .pending
    );
    assert!(
        shared
            .finish_streamed_uploads_with_budget(
                &mut render::core::frame_resources::FrameResourceBudget::default()
            )
            .unwrap()
    );
    assert_eq!(shared.shared_pool_stats().0.adoptions, 1);
    assert_eq!(scheduler.pump(2048).unwrap().payload_bytes, 0);
    let mut invalid = projection.clone();
    invalid.draws[0].world = world([f64::NAN; 3], [0.; 3]);
    let generation = b.stats().update_generation;
    assert!(b.begin_streamed_update(&invalid, &source).is_err());
    assert_eq!(b.stats().update_generation, generation);
    let (replacement, replacement_projection, _, _) = fixture(65);
    b.begin_streamed_update(&replacement_projection, &replacement)
        .unwrap();
    let before = b.pump_streamed(65536, 512).unwrap();
    assert!(before.status.pending);
    assert_eq!(before.device_upload.payload_bytes, 512);
    b.cancel_streamed_update();
    complete(&ctx).await;
    scheduler.collect_unused();
    assert_eq!(b.stats().update_generation, generation);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Geometry],
        geometry_bytes
    );
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn streamed_static_large_resources_share_cancel_and_render_native() {
    pollster::block_on(streamed_static_large_resources_share_cancel_and_render());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_material_and_skin_commits_obey_shared_frame_and_device_budget() {
    use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
    let ctx = context().await;
    let domain = ctx.device_resources().clone();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    complete(&ctx).await;
    let (mut source, mut projection, _, _) = fixture(1);
    let (model, bytes, _) = skinned_triangle();
    let key = projection.draws[0]
        .geometry
        .model()
        .expect("skinned fixture uses an imported Model primitive")
        .clone();
    let decoded = Arc::new(
        model
            .decode_verified_primitive(&key.primitive, 1024 * 1024, |_| Some(bytes.as_slice()))
            .unwrap(),
    );
    source.models.insert(key.model, model);
    source.verified_primitives.insert(key, decoded);
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    projection.draws[0].skin_palette = Some(vec![identity, identity]);
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let mut rejected = false;
    for _ in 0..100 {
        renderer.prepare_streamed_uploads(2048).unwrap();
        scheduler.pump(4096).unwrap();
        complete(&ctx).await;
        let mut frame = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 2048,
            upload_bytes: 128,
        });
        match renderer.finish_streamed_uploads_with_budget(&mut frame) {
            Err(StreamedResourceError::CommitBudgetExceeded { required, limit }) => {
                assert!(required > limit);
                rejected = true;
                break;
            }
            Ok(false) => {}
            other => panic!("unexpected admission {other:?}"),
        }
    }
    assert!(rejected);
    assert!(!renderer.streamed_status().pending);
    assert_eq!(renderer.stats().update_generation, 0);
    assert_eq!(
        domain
            .budget()
            .stats()
            .by_class
            .get(&ResourceClass::Instance)
            .copied()
            .unwrap_or(0),
        0
    );
    assert!(
        renderer
            .begin_streamed_update(&projection, &source)
            .unwrap()
            .pending,
        "cached resources must not silently commit"
    );
    let mut busy = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 65536,
    });
    busy.reserve_dynamic_upload(65535).unwrap();
    assert!(matches!(
        renderer.finish_streamed_uploads_with_budget(&mut busy),
        Err(StreamedResourceError::Frame(
            render::core::frame_resources::FrameResourceError::UploadBudgetExceeded
        ))
    ));
    assert!(renderer.streamed_status().pending);
    assert_eq!(renderer.stats().update_generation, 0);
    let mut frame = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 65536,
    });
    assert!(
        renderer
            .finish_streamed_uploads_with_budget(&mut frame)
            .unwrap()
    );
    let palette_bytes = renderer.stats().skin_palette_upload_bytes;
    assert!(palette_bytes > 0);
    assert_eq!(
        frame.stats().dynamic_upload_reserved_bytes,
        palette_bytes + renderer.stats().material_upload_bytes
    );
    assert_eq!(
        renderer.streamed_status().commit_upload_bytes,
        frame.stats().dynamic_upload_reserved_bytes
    );
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Instance],
        palette_bytes
    );
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let mut zero = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: 0,
    });
    assert!(
        renderer
            .finish_streamed_uploads_with_budget(&mut zero)
            .unwrap()
    );
    assert_eq!(renderer.stats().skin_palette_allocations, 0);
    assert_eq!(zero.stats().dynamic_upload_reserved_bytes, 0);
    let mut pins = domain.new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    let receipt = pins.submit().unwrap();
    let accepted = renderer.stats().update_generation;
    projection.draws[0].skin_palette.as_mut().unwrap()[1][3][0] = 0.2;
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let mut small = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: palette_bytes - 1,
    });
    assert!(matches!(
        renderer.finish_streamed_uploads_with_budget(&mut small),
        Err(StreamedResourceError::CommitBudgetExceeded { .. })
    ));
    assert_eq!(renderer.stats().update_generation, accepted);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Instance],
        palette_bytes
    );
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let mut exact = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: 0,
        upload_bytes: palette_bytes,
    });
    assert!(
        renderer
            .finish_streamed_uploads_with_budget(&mut exact)
            .unwrap()
    );
    assert_eq!(renderer.stats().skin_palette_allocations, 1);
    assert_eq!(exact.stats().dynamic_upload_reserved_bytes, palette_bytes);
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Instance],
        palette_bytes * 2,
        "in-flight old pose remains charged"
    );
    receipt.complete();
    assert_eq!(
        domain.budget().stats().by_class[&ResourceClass::Instance],
        palette_bytes
    );
    assert!(scope.pop().await.is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn streamed_material_and_skin_commits_obey_shared_frame_and_device_budget_native() {
    pollster::block_on(streamed_material_and_skin_commits_obey_shared_frame_and_device_budget());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn streamed_admission_reclaims_idle_cache_but_keeps_requested_shared_texture() {
    let ctx = limited_context(96 * 1024).await;
    let scheduler = UploadScheduler::shared(ctx.device_resources()).unwrap();
    let (first_source, first_projection, _, _) = fixture(128);
    let mut first = StaticSceneRenderer::new(&ctx, Default::default());
    complete(&ctx).await;
    first
        .begin_streamed_update(&first_projection, &first_source)
        .unwrap();
    for _ in 0..2000 {
        first.prepare_streamed_uploads(4096).unwrap();
        scheduler.pump(2048).unwrap();
        complete(&ctx).await;
        if first
            .finish_streamed_uploads_with_budget(
                &mut render::core::frame_resources::FrameResourceBudget::default(),
            )
            .unwrap()
        {
            break;
        }
    }
    assert!(!first.streamed_status().pending);
    let before = first.shared_pool_stats();
    // Closing a renderer explicitly prunes unused pools. Accept an empty scene instead,
    // leaving a real idle cache for the next admission to reclaim under budget pressure.
    first
        .update(&SceneProjection::default(), &first_source)
        .unwrap();
    assert_eq!(first.stats().draws, 0);
    assert_eq!(first.stats().geometries, 0);
    assert_eq!(first.stats().textures, 0);
    assert_eq!(first.stats().geometry_bytes, 0);
    assert_eq!(first.stats().texture_bytes, 0);
    scheduler.collect_unused();
    assert_eq!(first.shared_pool_stats(), before);
    assert_eq!(before.0.resources, 1, "idle geometry remains cached");
    assert_eq!(before.1.resources, 1, "shared texture remains cached");
    let (source, projection, geometry_bytes, _) = fixture(100);
    let budget = ctx.device_resources().budget();
    assert!(budget.stats().physical_bytes + geometry_bytes > budget.limits().max_physical_bytes);
    let mut next = StaticSceneRenderer::new(&ctx, Default::default());
    next.begin_streamed_update(&projection, &source).unwrap();
    assert_eq!(
        next.shared_pool_stats().0.evictions,
        before.0.evictions + 1,
        "idle geometry should make room before rejecting budget"
    );
    assert_eq!(
        next.shared_pool_stats().1.evictions,
        before.1.evictions,
        "requested canonical texture remains pinned"
    );
    for _ in 0..2000 {
        next.prepare_streamed_uploads(4096).unwrap();
        scheduler.pump(2048).unwrap();
        complete(&ctx).await;
        if next
            .finish_streamed_uploads_with_budget(
                &mut render::core::frame_resources::FrameResourceBudget::default(),
            )
            .unwrap()
        {
            break;
        }
    }
    assert!(!next.streamed_status().pending);
    assert_eq!(next.stats().draws, 1);
    assert_eq!(next.stats().shared_texture_hits, 1);
    assert_eq!(next.stats().texture_upload_bytes, 0);
    let after = next.shared_pool_stats().1;
    assert_eq!(after.adoptions, before.1.adoptions);
    assert_eq!(after.allocations, before.1.allocations);
    assert_eq!(after.evictions, before.1.evictions);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn streamed_admission_reclaims_idle_cache_but_keeps_requested_shared_texture_native() {
    pollster::block_on(streamed_admission_reclaims_idle_cache_but_keeps_requested_shared_texture());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn suspended_background_pack_owner_does_not_block_foreground_upload() {
    let ctx = context().await;
    let domain = ctx.device_resources().clone();
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let bg = domain
        .budget()
        .register_consumer(ConsumerKind::Thumbnail, Default::default())
        .unwrap();
    let fg = domain
        .budget()
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let mut background = StaticSceneRenderer::with_consumer(&ctx, Default::default(), bg).unwrap();
    let mut foreground = StaticSceneRenderer::with_consumer(&ctx, Default::default(), fg).unwrap();
    complete(&ctx).await;
    let (source, projection, geometry_bytes, _) = fixture(128);
    background
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let started = background.prepare_streamed_uploads(512).unwrap();
    assert!(started.cpu_packed_bytes > 0);
    foreground
        .set_streamed_upload_priority(render::core::upload_scheduler::UploadPriority::Critical);
    foreground
        .begin_streamed_update(&projection, &source)
        .unwrap();
    for _ in 0..2000 {
        foreground.prepare_streamed_uploads(4096).unwrap();
        scheduler.pump(4096).unwrap();
        complete(&ctx).await;
        if foreground
            .finish_streamed_uploads_with_budget(
                &mut render::core::frame_resources::FrameResourceBudget::default(),
            )
            .unwrap()
        {
            break;
        }
    }
    assert!(
        !foreground.streamed_status().pending,
        "foreground must finish without ever pumping the background renderer again"
    );
    assert_eq!(foreground.shared_pool_stats().0.adoptions, 1);
    assert_eq!(foreground.stats().geometry_bytes, geometry_bytes);
    assert!(background.streamed_status().pending);
    background.cancel_streamed_update();
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn suspended_background_pack_owner_does_not_block_foreground_upload_native() {
    pollster::block_on(suspended_background_pack_owner_does_not_block_foreground_upload());
}

#[path = "streamed_static/preparation.rs"]
mod preparation;

#[path = "streamed_static/material_updates.rs"]
mod material_updates;
